//! 表表示（CSV / TSV）の状態機械。
//!
//! sans-IO。起きたこと（[`Event`]: キー・マウス・テキストの変化）と表の今の様子（[`View`]）を受け取り、
//! カーソル・選択・セルを書いている途中かどうかを進めて、画面に頼むこと（[`Command`]）を返す。
//!
//! テキストが正で、表はその見え方にすぎない。セルの編集はテキストの置き換え（[`Command::Replace`]）で頼み、
//! 画面は当たったあとのテキストから索引（[`Sheet`]）を作り直して [`Event::TextChanged`] で知らせる。
//! 置き換えのあとにすること（足した行にカーソルを置く・そのセルを書き始める）は、その知らせを受けてからする
//! （[`After`]。足した行は、当たるまで索引にないため）。自分が頼んでいない変化（元に戻す・置換・AI の
//! 書き換え）なら、変わったセルに付いていく。
//!
//! キーは 2 通り（[`Keymap`]）。Vim では `hjkl` で動き、`i` `a` で書き始め、`dd` `yy` `p` `v` `V` が使える。
//! Vim を使わないときは表計算ソフトと同じで、矢印で動き、打った文字でそのまま書き始める。

use std::fmt;
use std::iter;
use std::ops::Range;

use crate::config::EscapeSequence;
use crate::i18n::Message;
use crate::sheet::edit::Sort;
use crate::sheet::shown::Shown;
use crate::sheet::{CellPos, Quotes, Rect, Sheet, edit};
use crate::transform::edit::Replacement;
use crate::vim::{Millis, ModeKind};

use super::document::Access;

/// 回数の上限（`99999` まで）
const MAX_COUNT: usize = 99_999;
/// これより多い行をヤンク・削除・貼り付けしたら知らせる（Vim の `report` と同じ）
const REPORT: usize = 2;

/// 押されたキー
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// 文字のキー（Shift を反映済み。`G` など）
    Char(char),
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F2,
}

/// 修飾キー。アプリのショートカット（Cmd / Ctrl と文字）はキーとしては渡さず、
/// [`Event::Copy`] などの出来事にして渡す
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Modifier {
    #[default]
    None,
    /// 文字のキーの Shift は [`Key::Char`] に反映済みなので、文字でないキーにだけ付ける
    Shift,
    /// Ctrl（`Ctrl-d` なら [`Key::Char`] は `'d'`）
    Control,
}

/// キー入力 1 回
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInput {
    pub key: Key,
    pub modifier: Modifier,
    /// 単調に増える時刻（`jk` で抜けるときの待ち時間に使う）
    pub at: Millis,
}

impl KeyInput {
    /// 修飾なしのキー
    #[must_use]
    pub const fn plain(key: Key, at: Millis) -> Self {
        Self {
            key,
            modifier: Modifier::None,
            at,
        }
    }
}

/// キーの流儀
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Keymap {
    /// Vim のキー
    Vim,
    /// 表計算ソフトと同じ（矢印で動き、打った文字で書き始める）
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub keymap: Keymap,
    /// セルを書いている途中から抜ける 2 文字（`jk` など。Vim のキーのときだけ）
    pub escape_sequences: Vec<EscapeSequence>,
    /// 2 文字目を待つ時間（ミリ秒）
    pub escape_timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keymap: Keymap::Vim,
            escape_sequences: vec![EscapeSequence::new('j', 'k'), EscapeSequence::new('k', 'j')],
            escape_timeout_ms: 200,
        }
    }
}

/// セルの入力欄の今の中身（書いている途中だけ意味がある）
#[derive(Debug, Clone, Copy, Default)]
pub struct Draft<'a> {
    pub text: &'a str,
    /// カーソルの位置（`text` の中のバイトオフセット）
    pub caret: usize,
}

/// 表の今の様子
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub sheet: &'a Sheet,
    /// 索引を作ったテキスト
    pub text: &'a str,
    /// 見せる行（絞り込みの条件に合う行と、固定した見出しの行）。カーソルの動き・選択・編集は、
    /// 隠れた行を飛ばす。カーソルのある行は、ここになくても見せる（[`Grid::displayed`]）
    pub shown: &'a Shown,
    /// 1 画面に見える行の数（`Ctrl-d` や `PageDown` で使う）
    pub page_rows: usize,
    /// 見出しとして扱う先頭の行の数（並べ替えで動かさない）
    pub header_rows: usize,
    pub access: Access,
    pub draft: Draft<'a>,
}

/// 表に起きたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    Key(KeyInput),
    /// セルを押した（`extend` は Shift を押しながら）
    Pressed {
        pos: CellPos,
        extend: bool,
    },
    /// セルを押したまま、別のセルの上へ動かした
    Dragged(CellPos),
    DoubleClicked(CellPos),
    /// 行番号を押した
    RowPressed {
        row: usize,
        extend: bool,
    },
    /// 行番号を押したまま、別の行の上へ動かした
    RowDragged(usize),
    /// 列の見出しを押した
    ColumnPressed {
        column: usize,
        extend: bool,
    },
    /// セルの入力欄からフォーカスが外れた
    EditorBlurred,
    /// アプリのショートカットやメニューから
    Copy,
    Cut,
    /// クリップボードの文字列を貼る
    Paste(&'a str),
    SelectAll,
    Do(Action),
    /// テキストが変わった（索引は作り直してある）。`offset` は変わり始めた位置で、
    /// 自分が頼んでいない変化（元に戻すなど）なら、そのセルへ付いていく
    TextChanged {
        offset: usize,
    },
    /// 表の外（検索など）で位置が決まった。そのオフセットのセルへ動く
    Located {
        offset: usize,
    },
    /// 表表示にした。エディタのカーソルがあるセルから始める
    Opened {
        offset: usize,
    },
    /// 絞り込みの条件が変わった（[`View::shown`] が変わった）。カーソルが隠れたら、近くの見える行へ動く
    Filtered,
}

/// メニューやコマンドパレットから選ぶ操作。選んでいる範囲（なければカーソルのセル）に当てる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    InsertRowAbove,
    InsertRowBelow,
    DeleteRows,
    InsertColumnLeft,
    InsertColumnRight,
    DeleteColumns,
    /// カーソルの列の値で行を並べ替える。行を選んでいればその行だけ、そうでなければ見出しを除くすべての行
    Sort(Sort),
}

/// 画面に頼むこと。並んだ順に当てる。[`Command::Replace`] は 1 回の返事に多くても 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// テキストを置き換える。当てたら索引を作り直して [`Event::TextChanged`] を渡す
    Replace(Replacement),
    /// カーソルのセルに入力欄を開く（`text` が最初の中身）
    OpenEditor {
        text: String,
        caret: Caret,
    },
    CloseEditor,
    /// システムのクリップボードに置く
    Copy(String),
    Undo,
    Redo,
    Find(FindRequest),
    /// Vim のコマンドライン（`:`）を開く
    OpenCommandLine,
    Notify(Notice),
}

/// 入力欄を開いたときのカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Caret {
    Start,
    End,
    /// 中身をすべて選ぶ（打つと置き換わる）
    SelectAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FindRequest {
    /// 検索バーを開く
    Open,
    Next,
    Previous,
}

/// ステータスバーに出す知らせ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// 読み取り専用のタブを編集しようとした
    ReadOnly,
    /// クォートが閉じていないので、表としては編集できない
    UnclosedQuote,
    RowsYanked(usize),
    FewerRows(usize),
    MoreRows(usize),
}

impl Notice {
    /// エラーか（色を変えて出す）
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(self, Self::ReadOnly | Self::UnclosedQuote)
    }
}

impl Notice {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(self) -> Message {
        match self {
            Self::ReadOnly => Message::new("Cannot edit: the tab is read-only"),
            Self::UnclosedQuote => {
                Message::new("Cannot edit in the table: unclosed \" (fix it in the text view)")
            }
            Self::RowsYanked(count) => crate::message!("{} rows yanked", count),
            Self::FewerRows(count) => crate::message!("{} fewer rows", count),
            Self::MoreRows(count) => crate::message!("{} more rows", count),
        }
    }
}

/// 英語の文
impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// [`Grid::handle`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaction {
    /// 受け取った。依頼を順に当てる（空のこともある）
    Handled(Vec<Command>),
    /// 受け取らない。キーをそのまま渡す（入力欄への文字入力・アプリのショートカット）
    PassThrough,
}

impl Reaction {
    /// 依頼の並び（[`Reaction::PassThrough`] なら空）
    #[must_use]
    pub fn commands(&self) -> &[Command] {
        match self {
            Self::Handled(commands) => commands,
            Self::PassThrough => &[],
        }
    }
}

/// 選んでいる範囲の形
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// セルの矩形
    Cells,
    /// 行ごと
    Rows,
    /// 列ごと
    Columns,
    /// 表のすべて
    All,
}

/// 選んでいる範囲
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub rect: Rect,
    pub shape: Shape,
}

/// モードとモードごとの状態。選択の起点や `jk` の待ちを、そのモードのときにだけ持つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// セルの間を動く
    Normal,
    /// 範囲を選んでいる。`anchor` が起点で、カーソルが動く側の端
    Visual { anchor: CellPos, shape: Shape },
    /// カーソルのセルを入力欄で書いている。`pending_escape` は `jk` の 1 文字目を打った直後の、その文字と時刻
    Editing {
        pending_escape: Option<(char, Millis)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Operator {
    Delete,
    Yank,
    Change,
}

impl Operator {
    const fn key(self) -> char {
        match self {
            Self::Delete => 'd',
            Self::Yank => 'y',
            Self::Change => 'c',
        }
    }

    const fn from_key(ch: char) -> Option<Self> {
        match ch {
            'd' => Some(Self::Delete),
            'y' => Some(Self::Yank),
            'c' => Some(Self::Change),
            _ => None,
        }
    }
}

/// 次のキーの意味を変える前置き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Prefix {
    /// `g`
    G,
}

/// 入力途中のキー（`2d3` `dg` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Pending {
    count: Option<usize>,
    /// オペレータと、その前に入力した回数
    operator: Option<(Operator, Option<usize>)>,
    prefix: Option<Prefix>,
}

/// ヤンク・削除したもの。行は生の文字列で持ち、入れ直してもクォートの付け方が変わらないようにする
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Register {
    #[default]
    Empty,
    /// セルの値（行ごと）
    Cells(Vec<Vec<String>>),
    /// 行（生の文字列）
    Rows(Vec<String>),
}

/// 頼んだ置き換えが当たったあとにすること
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// カーソルを置く
    Cursor(CellPos),
    /// カーソルを置く。絞り込みで隠れている行なら、近くの見える行に置く（行を消したあと）
    Near(CellPos),
    /// カーソルを置いて、そのセルを書き始める
    Edit(CellPos),
}

/// 動き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// 次のセル（行の終わりでは次の行の先頭へ）
    NextCell,
    PreviousCell,
    RowStart,
    /// その行の最後のセル
    RowEnd,
    /// `gg`（回数があればその行）
    FirstRow,
    /// `G`（回数があればその行）
    LastRow,
    PageDown,
    PageUp,
    HalfPageDown,
    HalfPageUp,
}

impl Motion {
    const fn from_char(ch: char) -> Option<Self> {
        match ch {
            'h' => Some(Self::Left),
            'j' => Some(Self::Down),
            'k' => Some(Self::Up),
            'l' => Some(Self::Right),
            'w' => Some(Self::NextCell),
            'b' => Some(Self::PreviousCell),
            '0' | '^' => Some(Self::RowStart),
            '$' => Some(Self::RowEnd),
            'G' => Some(Self::LastRow),
            _ => None,
        }
    }
}

/// 入力欄を閉じたあとの行き先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Stay,
    Down,
    Right,
    Left,
}

/// 入れる場所（`p` と `P`、`o` と `O`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Before,
    After,
}

/// 表表示の状態機械
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grid {
    settings: Settings,
    cursor: CellPos,
    mode: Mode,
    pending: Pending,
    register: Register,
    /// 頼んだ置き換えが当たるのを待っている間だけ `Some`
    after: Option<After>,
}

impl Default for Grid {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl Grid {
    /// 左上のセルから始める
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            cursor: CellPos::default(),
            mode: Mode::Normal,
            pending: Pending::default(),
            register: Register::Empty,
            after: None,
        }
    }

    /// 設定を変える（設定ファイルを読み直した・Vim を ON / OFF にした）
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
        self.pending = Pending::default();
    }

    #[must_use]
    pub fn cursor(&self) -> CellPos {
        self.cursor
    }

    /// ステータスバーに出すモード（Vim と同じ名前で見せる）
    #[must_use]
    pub fn mode(&self) -> ModeKind {
        match self.mode {
            Mode::Normal => ModeKind::Normal,
            Mode::Editing { .. } => ModeKind::Insert,
            Mode::Visual { shape, .. } => match shape {
                Shape::Cells | Shape::All => ModeKind::Visual,
                Shape::Rows => ModeKind::VisualLine,
                Shape::Columns => ModeKind::VisualBlock,
            },
        }
    }

    /// カーソルのセルを入力欄で書いているか
    #[must_use]
    pub fn is_editing(&self) -> bool {
        matches!(self.mode, Mode::Editing { .. })
    }

    /// 選んでいる範囲（選んでいなければ `None`）
    #[must_use]
    pub fn selection(&self, sheet: &Sheet) -> Option<Selection> {
        let Mode::Visual { anchor, shape } = self.mode else {
            return None;
        };
        let last = sheet.last();
        let cursor = sheet.clamp(self.cursor);
        let anchor = sheet.clamp(anchor);
        let rect = match shape {
            Shape::Cells => Rect::new(anchor, cursor),
            Shape::Rows => Rect::new(
                CellPos::new(anchor.row, 0),
                CellPos::new(cursor.row, last.column),
            ),
            Shape::Columns => Rect::new(
                CellPos::new(0, anchor.column),
                CellPos::new(last.row, cursor.column),
            ),
            Shape::All => Rect::new(CellPos::default(), last),
        };
        Some(Selection { rect, shape })
    }

    /// 画面に並べる行: 見せる行（[`View::shown`]）に、カーソルと選択の起点の行を足したもの。
    ///
    /// カーソルのある行は、絞り込みの条件に合わなくても見せる。書き換えて条件から外れた行や、
    /// 足したばかりの行・検索や元に戻すで動いた先の行が、手元から消えないようにするため
    /// （カーソルが離れると隠れる）
    #[must_use]
    pub fn displayed(&self, shown: &Shown) -> Shown {
        shown.with(self.kept_rows())
    }

    /// 条件に合わなくても見せる行（カーソルと選択の起点）
    fn kept_rows(&self) -> impl Iterator<Item = usize> + use<> {
        let anchor = match self.mode {
            Mode::Visual { anchor, .. } => Some(anchor.row),
            Mode::Normal | Mode::Editing { .. } => None,
        };
        iter::once(self.cursor.row).chain(anchor)
    }

    /// ステータスバーに出す入力途中のキー（例: `2d`）
    #[must_use]
    pub fn pending_keys(&self) -> String {
        let mut keys = String::new();
        if let Some((operator, count)) = self.pending.operator {
            keys.extend(count.map(|count| count.to_string()));
            keys.push(operator.key());
        }
        keys.extend(self.pending.count.map(|count| count.to_string()));
        if self.pending.prefix == Some(Prefix::G) {
            keys.push('g');
        }
        keys
    }

    /// 起きたことを受け取って状態を進め、画面への依頼を返す
    pub fn handle(&mut self, event: Event<'_>, view: &View<'_>) -> Reaction {
        // 表が縮んでいたら、カーソルと選択の起点を表の中に戻す
        self.cursor = view.sheet.clamp(self.cursor);
        if let Mode::Visual { anchor, .. } = &mut self.mode {
            *anchor = view.sheet.clamp(*anchor);
        }
        let mut step = Step {
            grid: self,
            view,
            out: Vec::new(),
        };
        let handled = match event {
            Event::Key(input) => step.key(input),
            other => {
                step.event(other);
                true
            }
        };
        if handled {
            Reaction::Handled(step.out)
        } else {
            Reaction::PassThrough
        }
    }
}

/// 回数どうしを掛ける（`2d3d` は 6 行）
fn total(before: Option<usize>, count: Option<usize>) -> Option<usize> {
    match (before, count) {
        (None, None) => None,
        (before, count) => Some(
            before
                .unwrap_or(1)
                .saturating_mul(count.unwrap_or(1))
                .min(MAX_COUNT),
        ),
    }
}

/// 1 回の [`Grid::handle`] の作業場
struct Step<'a, 'v> {
    grid: &'a mut Grid,
    view: &'a View<'v>,
    out: Vec<Command>,
}

impl Step<'_, '_> {
    fn sheet(&self) -> &Sheet {
        self.view.sheet
    }

    fn shown(&self) -> &Shown {
        self.view.shown
    }

    /// `rows` の中の、見えている行（昇順）。操作は見えている行にだけ当てる
    fn visible(&self, rows: Range<usize>) -> Vec<usize> {
        let mut visible = self.shown().within(rows.clone());
        for row in self.grid.kept_rows().filter(|row| rows.contains(row)) {
            if let Err(at) = visible.binary_search(&row) {
                visible.insert(at, row);
            }
        }
        visible
    }

    /// `row` から、見えている行を `steps` 行だけ下・上へ
    fn below(&self, row: usize, steps: usize) -> usize {
        self.shown().below(row, steps)
    }

    fn above(&self, row: usize, steps: usize) -> usize {
        self.shown().above(row, steps)
    }

    fn vim(&self) -> bool {
        self.grid.settings.keymap == Keymap::Vim
    }

    fn editing(&self) -> bool {
        self.grid.is_editing()
    }

    /// この返事で置き換えを頼んだか（頼んだら、もう 1 つは頼めない）
    fn replacing(&self) -> bool {
        self.out
            .iter()
            .any(|command| matches!(command, Command::Replace(_)))
    }

    fn take_count(&mut self) -> Option<usize> {
        self.grid.pending.count.take()
    }

    fn notify(&mut self, notice: Notice) {
        self.out.push(Command::Notify(notice));
    }

    /// 選んでいる範囲。なければカーソルのセル
    fn target(&self) -> Selection {
        self.grid.selection(self.sheet()).unwrap_or(Selection {
            rect: Rect::cell(self.grid.cursor),
            shape: Shape::Cells,
        })
    }

    /// 行ごとの範囲（表の中に収める）
    fn rows(&self, from: usize, to: usize) -> Selection {
        let last = self.sheet().last();
        Selection {
            rect: Rect::new(
                CellPos::new(from.min(last.row), 0),
                CellPos::new(to.min(last.row), last.column),
            ),
            shape: Shape::Rows,
        }
    }

    /// カーソルから右へ `count` 個のセル
    fn cells(&self, count: usize) -> Selection {
        let cursor = self.grid.cursor;
        let right = (cursor.column + count.max(1) - 1).min(self.sheet().last().column);
        Selection {
            rect: Rect::new(cursor, CellPos::new(cursor.row, right)),
            shape: Shape::Cells,
        }
    }

    // MARK: キー

    fn key(&mut self, input: KeyInput) -> bool {
        if self.editing() {
            return self.editing_key(input);
        }
        if self.vim() {
            self.vim_key(input)
        } else {
            self.plain_key(input)
        }
    }

    /// Vim を使わないとき: 打った文字でそのまま書き始める
    fn plain_key(&mut self, input: KeyInput) -> bool {
        match (input.key, input.modifier) {
            (Key::Char(ch), Modifier::None | Modifier::Shift) if !ch.is_control() => {
                self.collapse();
                self.start_editing(Some(ch.to_string()), Caret::End);
                true
            }
            // Ctrl と文字はアプリのショートカットに任せる
            (Key::Char(_), _) => false,
            (key, modifier) => self.special_key(key, modifier, None),
        }
    }

    fn vim_key(&mut self, input: KeyInput) -> bool {
        match (input.key, input.modifier) {
            (Key::Escape, _) | (Key::Char('['), Modifier::Control) => {
                self.escape();
                true
            }
            (Key::Char(ch), Modifier::Control) => self.control(ch),
            (Key::Char(ch), _) => {
                self.vim_char(ch);
                true
            }
            (key, modifier) => {
                // 文字でないキーは、打ちかけのオペレータを取り消してから扱う
                let count = self.take_count();
                self.grid.pending = Pending::default();
                self.special_key(key, modifier, count)
            }
        }
    }

    /// Ctrl と文字。使わないものはアプリのショートカットに任せる
    fn control(&mut self, ch: char) -> bool {
        let motion = match ch {
            'd' => Some(Motion::HalfPageDown),
            'u' => Some(Motion::HalfPageUp),
            'f' => Some(Motion::PageDown),
            'b' => Some(Motion::PageUp),
            _ => None,
        };
        let count = self.take_count();
        self.grid.pending = Pending::default();
        match (motion, ch) {
            (Some(motion), _) => self.move_by(motion, count),
            (None, 'r') => self
                .out
                .extend(iter::repeat_n(Command::Redo, count.unwrap_or(1))),
            (None, 'v') => self.toggle_visual(Shape::Cells),
            (None, _) => return false,
        }
        true
    }

    /// 文字でないキー（矢印・Tab・Enter など）。どちらの流儀でも同じ
    fn special_key(&mut self, key: Key, modifier: Modifier, count: Option<usize>) -> bool {
        let shift = modifier == Modifier::Shift;
        let motion = match key {
            Key::Left => Motion::Left,
            Key::Right => Motion::Right,
            Key::Up => Motion::Up,
            Key::Down => Motion::Down,
            Key::Home => Motion::RowStart,
            Key::End => Motion::RowEnd,
            Key::PageUp => Motion::PageUp,
            Key::PageDown => Motion::PageDown,
            Key::Tab if shift => Motion::PreviousCell,
            Key::Tab => Motion::NextCell,
            Key::Enter | Key::F2 => {
                self.collapse();
                self.start_editing(None, Caret::End);
                return true;
            }
            Key::Delete | Key::Backspace => {
                self.clear_target();
                return true;
            }
            Key::Escape => {
                self.escape();
                return true;
            }
            Key::Char(_) => return false,
        };
        if shift && key != Key::Tab {
            // Shift と矢印: 範囲を選ぶ
            if self.grid.mode == Mode::Normal {
                self.grid.mode = Mode::Visual {
                    anchor: self.grid.cursor,
                    shape: Shape::Cells,
                };
            }
        } else if !self.vim() {
            // 表計算ソフトと同じく、動いたら選択を外す
            self.collapse();
        }
        self.move_by(motion, count);
        true
    }

    fn vim_char(&mut self, ch: char) {
        if let Some(digit) = ch.to_digit(10)
            && (digit != 0 || self.grid.pending.count.is_some())
        {
            let digit = usize::try_from(digit).unwrap_or(0);
            let count = self.grid.pending.count.unwrap_or(0) * 10 + digit;
            self.grid.pending.count = Some(count.min(MAX_COUNT));
            return;
        }
        let pending = self.grid.pending;
        if pending.prefix == Some(Prefix::G) {
            self.g_key(ch, pending);
            return;
        }
        if ch == 'g' {
            self.grid.pending.prefix = Some(Prefix::G);
            return;
        }
        if let Some((operator, before)) = pending.operator {
            self.operator_key(operator, before, ch);
            return;
        }
        if let Some(motion) = Motion::from_char(ch) {
            let count = self.take_count();
            self.move_by(motion, count);
            return;
        }
        let count = self.take_count();
        match self.grid.mode {
            Mode::Normal => self.normal_char(ch, count),
            Mode::Visual { anchor, shape } => self.visual_char(ch, anchor, shape),
            Mode::Editing { .. } => {}
        }
    }

    /// `g` のあとのキー。`gg` だけを使う
    fn g_key(&mut self, ch: char, pending: Pending) {
        let count = total(
            pending.operator.and_then(|(_, before)| before),
            pending.count,
        );
        self.grid.pending = Pending::default();
        if ch != 'g' {
            return;
        }
        match pending.operator {
            Some((operator, _)) => {
                let top = self.shown().first().unwrap_or(0);
                let first = count.map_or(top, |count| count.saturating_sub(1));
                let span = self.rows(first, self.grid.cursor.row);
                self.operate(operator, span);
            }
            None => self.move_by(Motion::FirstRow, count),
        }
    }

    /// オペレータ（`d` `y` `c`）のあとのキー
    fn operator_key(&mut self, operator: Operator, before: Option<usize>, ch: char) {
        let count = total(before, self.grid.pending.count);
        self.grid.pending = Pending::default();
        let cursor = self.grid.cursor;
        let last = self.sheet().last();
        let times = count.unwrap_or(1);
        let span = match ch {
            // `cc` はセルを書き直す（行は消さない）
            'c' if operator == Operator::Change => self.cells(1),
            _ if ch == operator.key() => self.rows(cursor.row, self.below(cursor.row, times - 1)),
            'l' | 'w' | 'e' => self.cells(times),
            '$' => self.cells(last.column + 1),
            'j' => self.rows(cursor.row, self.below(cursor.row, times)),
            'k' => self.rows(self.above(cursor.row, times), cursor.row),
            'G' => {
                let bottom = self.shown().last().unwrap_or(last.row);
                self.rows(cursor.row, count.map_or(bottom, |count| count - 1))
            }
            _ => return,
        };
        self.operate(operator, span);
    }

    fn normal_char(&mut self, ch: char, count: Option<usize>) {
        let cursor = self.grid.cursor;
        match ch {
            'i' | 'I' => self.start_editing(None, Caret::Start),
            'a' | 'A' => self.start_editing(None, Caret::End),
            's' | 'S' | 'C' => self.operate(Operator::Change, self.cells(1)),
            'x' => self.operate(Operator::Delete, self.cells(count.unwrap_or(1))),
            'D' => self.operate(Operator::Delete, self.cells(self.sheet().last().column + 1)),
            'Y' => {
                let span = self.rows(cursor.row, self.below(cursor.row, count.unwrap_or(1) - 1));
                self.operate(Operator::Yank, span);
            }
            'p' => self.paste(Place::After, count),
            'P' => self.paste(Place::Before, count),
            'o' => self.open_row(Place::After, count),
            'O' => self.open_row(Place::Before, count),
            'u' => self
                .out
                .extend(iter::repeat_n(Command::Undo, count.unwrap_or(1))),
            'v' => self.toggle_visual(Shape::Cells),
            'V' => self.toggle_visual(Shape::Rows),
            _ => {
                if let Some(operator) = Operator::from_key(ch) {
                    self.grid.pending.operator = Some((operator, count));
                } else {
                    self.shared_char(ch);
                }
            }
        }
    }

    fn visual_char(&mut self, ch: char, anchor: CellPos, shape: Shape) {
        let span = self.target();
        match ch {
            // 起点とカーソルを入れ替える
            'o' | 'O' => {
                self.grid.mode = Mode::Visual {
                    anchor: self.grid.cursor,
                    shape,
                };
                self.grid.cursor = anchor;
            }
            'v' => self.toggle_visual(Shape::Cells),
            'V' => self.toggle_visual(Shape::Rows),
            'y' => self.operate(Operator::Yank, span),
            'd' | 'x' | 'X' | 'D' => self.operate(Operator::Delete, span),
            'c' | 's' | 'C' | 'S' => self.operate(Operator::Change, span),
            'p' | 'P' => self.paste_over(span),
            _ => self.shared_char(ch),
        }
    }

    /// Normal でも Visual でも同じ意味のキー（検索とコマンドライン）
    fn shared_char(&mut self, ch: char) {
        let command = match ch {
            '/' | '?' => Command::Find(FindRequest::Open),
            'n' => Command::Find(FindRequest::Next),
            'N' => Command::Find(FindRequest::Previous),
            ':' => Command::OpenCommandLine,
            _ => return,
        };
        self.collapse();
        self.out.push(command);
    }

    /// `v` `V`: その形で選び始める。もうその形なら選択をやめる
    fn toggle_visual(&mut self, shape: Shape) {
        self.grid.mode = match self.grid.mode {
            Mode::Visual { shape: current, .. } if current == shape => Mode::Normal,
            Mode::Visual { anchor, .. } => Mode::Visual { anchor, shape },
            Mode::Normal | Mode::Editing { .. } => Mode::Visual {
                anchor: self.grid.cursor,
                shape,
            },
        };
    }

    /// Esc: 打ちかけのキーを捨て、選択を外す
    fn escape(&mut self) {
        self.grid.pending = Pending::default();
        self.collapse();
    }

    /// 選択を外す（カーソルはそのまま）
    fn collapse(&mut self) {
        if matches!(self.grid.mode, Mode::Visual { .. }) {
            self.grid.mode = Mode::Normal;
        }
    }

    // MARK: 動き

    fn move_by(&mut self, motion: Motion, count: Option<usize>) {
        self.grid.cursor = self.destination(motion, count);
    }

    fn destination(&self, motion: Motion, count: Option<usize>) -> CellPos {
        let sheet = self.sheet();
        let shown = self.shown();
        let cursor = self.grid.cursor;
        let CellPos { row, column } = cursor;
        let last = sheet.last();
        let times = count.unwrap_or(1);
        let page = self.view.page_rows.saturating_sub(1).max(1);
        let half = (self.view.page_rows / 2).max(1);
        // 上下は、見えている行を数える（隠れた行を飛ばす）
        let down = |rows: usize| CellPos::new(shown.below(row, rows.saturating_mul(times)), column);
        let up = |rows: usize| CellPos::new(shown.above(row, rows.saturating_mul(times)), column);
        match motion {
            Motion::Left => CellPos::new(row, column.saturating_sub(times)),
            Motion::Right => CellPos::new(row, (column + times).min(last.column)),
            Motion::Up => up(1),
            Motion::Down => down(1),
            Motion::NextCell => (0..times).fold(cursor, |pos, _| {
                let next = shown.below(pos.row, 1);
                if pos.column < last.column {
                    CellPos::new(pos.row, pos.column + 1)
                } else if next != pos.row {
                    CellPos::new(next, 0)
                } else {
                    pos
                }
            }),
            Motion::PreviousCell => (0..times).fold(cursor, |pos, _| {
                let previous = shown.above(pos.row, 1);
                if pos.column > 0 {
                    CellPos::new(pos.row, pos.column - 1)
                } else if previous != pos.row {
                    CellPos::new(previous, last.column)
                } else {
                    pos
                }
            }),
            Motion::RowStart => CellPos::new(row, 0),
            Motion::RowEnd => CellPos::new(row, sheet.row_len(row).saturating_sub(1)),
            // 行の番号を指したら、隠れた行でもそこへ行く（カーソルのある行は見せる）
            Motion::FirstRow => {
                let top = shown.first().unwrap_or(0);
                CellPos::new(count.map_or(top, |count| count - 1).min(last.row), column)
            }
            Motion::LastRow => {
                let bottom = shown.last().unwrap_or(last.row);
                CellPos::new(
                    count.map_or(bottom, |count| count - 1).min(last.row),
                    column,
                )
            }
            Motion::PageDown => down(page),
            Motion::PageUp => up(page),
            Motion::HalfPageDown => down(half),
            Motion::HalfPageUp => up(half),
        }
    }

    // MARK: セルを書く

    /// 編集できるか。できなければ理由を知らせる
    fn editable(&mut self) -> bool {
        let notice = if self.view.access == Access::ReadOnly {
            Notice::ReadOnly
        } else if self.sheet().quotes() == Quotes::Unclosed {
            Notice::UnclosedQuote
        } else {
            return true;
        };
        self.notify(notice);
        false
    }

    /// カーソルのセルに入力欄を開く。`text` が `None` なら今の値から始める
    fn start_editing(&mut self, text: Option<String>, caret: Caret) {
        if !self.editable() {
            return;
        }
        let text = text.unwrap_or_else(|| {
            self.sheet()
                .value(self.view.text, self.grid.cursor)
                .into_owned()
        });
        self.grid.pending = Pending::default();
        self.grid.mode = Mode::Editing {
            pending_escape: None,
        };
        self.out.push(Command::OpenEditor { text, caret });
    }

    fn editing_key(&mut self, input: KeyInput) -> bool {
        let draft = self.view.draft.text;
        let vim = self.vim();
        match (input.key, input.modifier) {
            (Key::Enter, Modifier::None) => self.commit(draft, Next::Down),
            (Key::Tab, Modifier::None) => self.commit(draft, Next::Right),
            (Key::Tab, Modifier::Shift) => self.commit(draft, Next::Left),
            (Key::Escape, _) | (Key::Char('['), Modifier::Control) if vim => {
                self.commit(draft, Next::Stay);
            }
            // 表計算ソフトと同じく、Esc は書いたものを捨てる
            (Key::Escape, _) => {
                self.grid.mode = Mode::Normal;
                self.out.push(Command::CloseEditor);
            }
            (Key::Char(ch), Modifier::None) if vim => return self.escape_sequence(ch, input.at),
            // そのほかは入力欄に任せる（Shift と Enter は改行を入れる）
            _ => {
                if let Mode::Editing { pending_escape } = &mut self.grid.mode {
                    *pending_escape = None;
                }
                return false;
            }
        }
        true
    }

    /// `jk` などで抜ける。2 文字目なら、入力欄に入った 1 文字目を取り除いて確定する
    fn escape_sequence(&mut self, ch: char, at: Millis) -> bool {
        let settings = &self.grid.settings;
        let Mode::Editing { pending_escape } = self.grid.mode else {
            return false;
        };
        let completed = pending_escape.filter(|(first, since)| {
            at.0.saturating_sub(since.0) <= settings.escape_timeout_ms
                && settings
                    .escape_sequences
                    .iter()
                    .any(|sequence| sequence.first() == *first && sequence.second() == ch)
        });
        let starts = settings
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch);
        if let Some((first, _)) = completed {
            let Draft { text, caret } = self.view.draft;
            let head = text.get(..caret).and_then(|head| head.strip_suffix(first));
            if let Some(head) = head {
                let value = format!("{head}{}", text.get(caret..).unwrap_or_default());
                self.commit(&value, Next::Stay);
                return true;
            }
        }
        self.grid.mode = Mode::Editing {
            pending_escape: starts.then_some((ch, at)),
        };
        false
    }

    /// 入力欄を閉じて、書いた値をセルに入れる。Vim のキーでは、Enter・Tab で動いた先も続けて書く
    /// （Insert モードが Esc まで続くのと同じ）
    fn commit(&mut self, value: &str, next: Next) {
        let pos = self.grid.cursor;
        let moved = match next {
            Next::Stay => None,
            Next::Down => Some(self.destination(Motion::Down, None)),
            Next::Right => Some(self.destination(Motion::NextCell, None)),
            Next::Left => Some(self.destination(Motion::PreviousCell, None)),
        }
        .filter(|target| *target != pos);
        self.grid.mode = Mode::Normal;
        self.out.push(Command::CloseEditor);
        // 書いている間に読み取り専用にされたら、書いたものは入れない
        if !self.editable() {
            return;
        }
        let after = match moved {
            Some(target) if self.vim() => After::Edit(target),
            Some(target) => After::Cursor(target),
            None => After::Cursor(pos),
        };
        let replacement = edit::set_cell(self.sheet(), self.view.text, pos, value);
        self.replace(replacement, after);
    }

    /// 書いている途中なら、書いた値をセルに入れて閉じる
    fn finish_editing(&mut self) {
        if self.editing() {
            self.commit(self.view.draft.text, Next::Stay);
        }
    }

    // MARK: 置き換え

    /// テキストの置き換えを頼み、当たったあとにすることを覚えておく。変わらないなら、すぐにする
    fn replace(&mut self, replacement: Option<Replacement>, after: After) {
        match replacement {
            Some(replacement) if !self.replacing() => {
                self.grid.after = Some(after);
                self.out.push(Command::Replace(replacement));
            }
            _ => self.settle(after),
        }
    }

    fn settle(&mut self, after: After) {
        match after {
            After::Cursor(pos) => self.grid.cursor = self.sheet().clamp(pos),
            After::Near(pos) => {
                let pos = self.sheet().clamp(pos);
                let row = self.shown().nearest(pos.row).unwrap_or(pos.row);
                self.grid.cursor = CellPos::new(row, pos.column);
            }
            After::Edit(pos) => {
                self.grid.cursor = self.sheet().clamp(pos);
                self.start_editing(None, Caret::SelectAll);
            }
        }
    }

    /// カーソルを動かす。この返事で置き換えを頼んでいたら、当たったあとにもそこへ置く
    fn move_to(&mut self, pos: CellPos) {
        self.grid.cursor = pos;
        if self.replacing() {
            self.grid.after = Some(After::Cursor(pos));
        }
    }

    fn text_changed(&mut self, offset: usize) {
        if let Some(after) = self.grid.after.take() {
            self.settle(after);
        } else {
            // 自分が頼んでいない変化（元に戻す・置換・AI の書き換え）
            if self.editing() {
                self.out.push(Command::CloseEditor);
            }
            self.located(offset);
        }
    }

    fn located(&mut self, offset: usize) {
        self.grid.pending = Pending::default();
        self.grid.mode = Mode::Normal;
        self.grid.cursor = self.sheet().locate(offset);
    }

    // MARK: 操作

    /// 範囲をレジスタに入れる。入れた行の数を返す（行ごとでなければ 0）
    fn store(&mut self, span: Selection) -> usize {
        let (sheet, text) = (self.view.sheet, self.view.text);
        let rows = self.visible(span.rect.rows());
        self.grid.register = match span.shape {
            Shape::Rows => Register::Rows(edit::row_lines(sheet, text, &rows)),
            Shape::Cells | Shape::Columns | Shape::All => {
                Register::Cells(edit::values(sheet, text, &rows, &span.rect.columns()))
            }
        };
        match &self.grid.register {
            Register::Rows(lines) => lines.len(),
            Register::Cells(_) | Register::Empty => 0,
        }
    }

    fn operate(&mut self, operator: Operator, span: Selection) {
        let Selection { rect, shape } = span;
        let cursor = self.grid.cursor;
        if operator == Operator::Yank {
            let rows = self.store(span);
            if rows > REPORT {
                self.notify(Notice::RowsYanked(rows));
            }
            self.grid.mode = Mode::Normal;
            self.grid.cursor = match shape {
                Shape::Rows => CellPos::new(rect.top(), cursor.column),
                Shape::Columns => CellPos::new(cursor.row, rect.left()),
                Shape::Cells => rect.top_left(),
                Shape::All => cursor,
            };
            return;
        }
        if !self.editable() {
            return;
        }
        let rows = self.store(span);
        self.grid.mode = Mode::Normal;
        let (sheet, text) = (self.view.sheet, self.view.text);
        let targets = self.visible(rect.rows());
        let cleared = || edit::clear(sheet, text, &targets, &rect.columns());
        match (operator, shape) {
            // セル 1 つを書き直すときは、テキストに触らずに空の入力欄を開く（確定が 1 回の変更になる）
            (Operator::Change, _) if rect.area() == 1 => {
                self.grid.cursor = rect.top_left();
                self.start_editing(Some(String::new()), Caret::End);
            }
            (Operator::Change, _) => {
                self.replace(cleared(), After::Edit(rect.top_left()));
            }
            (_, Shape::Rows) => {
                if rows > REPORT {
                    self.notify(Notice::FewerRows(rows));
                }
                let after = After::Near(CellPos::new(rect.top(), cursor.column));
                self.replace(edit::delete_rows(sheet, text, &targets), after);
            }
            (_, Shape::Columns) => {
                let after = After::Cursor(CellPos::new(cursor.row, rect.left()));
                self.replace(edit::delete_columns(sheet, text, &rect.columns()), after);
            }
            (_, Shape::Cells | Shape::All) => {
                self.replace(cleared(), After::Cursor(rect.top_left()));
            }
        }
    }

    /// Delete・Backspace: 選んでいるセルを空にする（レジスタには入れない）
    fn clear_target(&mut self) {
        if !self.editable() {
            return;
        }
        let rect = self.target().rect;
        self.grid.mode = Mode::Normal;
        let rows = self.visible(rect.rows());
        let replacement = edit::clear(self.sheet(), self.view.text, &rows, &rect.columns());
        // 範囲の左上へ（続けて貼ると、同じ場所に戻る）
        self.replace(replacement, After::Cursor(rect.top_left()));
    }

    /// `p` `P`: 行なら上か下に入れ、セルならカーソルを左上にして上書きする
    fn paste(&mut self, place: Place, count: Option<usize>) {
        if !self.editable() {
            return;
        }
        let cursor = self.grid.cursor;
        let (sheet, text) = (self.view.sheet, self.view.text);
        match self.grid.register.clone() {
            Register::Empty => {}
            Register::Rows(lines) => {
                let at = match place {
                    Place::Before => cursor.row,
                    Place::After => cursor.row + 1,
                };
                let times = count.unwrap_or(1);
                let lines: Vec<String> = iter::repeat_n(lines, times).flatten().collect();
                if lines.len() > REPORT {
                    self.notify(Notice::MoreRows(lines.len()));
                }
                let after = After::Cursor(CellPos::new(at, cursor.column));
                self.replace(edit::insert_rows(sheet, text, at, &lines), after);
            }
            Register::Cells(values) => {
                self.replace(self.written(cursor, &values), After::Cursor(cursor));
            }
        }
    }

    /// 選んでいる範囲の左上から上書きする
    fn paste_over(&mut self, span: Selection) {
        if !self.editable() {
            return;
        }
        let values = match &self.grid.register {
            Register::Empty => return,
            Register::Cells(values) => values.clone(),
            Register::Rows(lines) => edit::line_values(lines, self.sheet().delimiter()),
        };
        self.put(&values, span.rect);
    }

    /// 値を範囲の左上から書く。値が 1 つで範囲が広ければ、範囲をその値で埋める
    fn put(&mut self, values: &[Vec<String>], rect: Rect) {
        let (sheet, text) = (self.view.sheet, self.view.text);
        let single = match values {
            [row] => match row.as_slice() {
                [value] => Some(value),
                _ => None,
            },
            _ => None,
        };
        let replacement = match single {
            Some(value) if rect.area() > 1 => {
                let rows = self.visible(rect.rows());
                edit::fill(sheet, text, &rows, &rect.columns(), value)
            }
            _ => self.written(rect.top_left(), values),
        };
        self.grid.mode = Mode::Normal;
        self.replace(replacement, After::Cursor(rect.top_left()));
    }

    /// `at` を左上にして値を並べて書く。見えている行にだけ書き、足りない分は末尾に行を足す
    fn written(&self, at: CellPos, values: &[Vec<String>]) -> Option<Replacement> {
        let (sheet, text) = (self.view.sheet, self.view.text);
        let mut rows = self.visible(at.row..sheet.row_count());
        rows.truncate(values.len());
        edit::write_rows(sheet, text, &rows, at.column, values)
    }

    /// `o` `O`: 空の行を入れて、その先頭のセルを書き始める
    fn open_row(&mut self, place: Place, count: Option<usize>) {
        if !self.editable() {
            return;
        }
        let at = match place {
            Place::Before => self.grid.cursor.row,
            Place::After => self.grid.cursor.row + 1,
        };
        let lines = vec![edit::blank_row(self.sheet()); count.unwrap_or(1)];
        let replacement = edit::insert_rows(self.sheet(), self.view.text, at, &lines);
        self.replace(replacement, After::Edit(CellPos::new(at, 0)));
    }

    fn act(&mut self, action: Action) {
        self.finish_editing();
        // 入力欄の中身を書き込むところなら、そちらを先に済ませる（置き換えは 1 回に 1 つ）
        if self.replacing() || !self.editable() {
            return;
        }
        let selection = self.grid.selection(self.sheet());
        let rect = self.target().rect;
        let cursor = self.grid.cursor;
        let (sheet, text) = (self.view.sheet, self.view.text);
        self.grid.mode = Mode::Normal;
        self.grid.pending = Pending::default();
        let row = |at: usize| {
            let lines = [edit::blank_row(sheet)];
            (
                edit::insert_rows(sheet, text, at, &lines),
                CellPos::new(at, cursor.column),
            )
        };
        let column = |at: usize| {
            (
                edit::insert_column(sheet, text, at),
                CellPos::new(cursor.row, at),
            )
        };
        let (replacement, pos) = match action {
            Action::InsertRowAbove => row(rect.top()),
            Action::InsertRowBelow => row(rect.bottom() + 1),
            Action::DeleteRows => {
                let rows = self.visible(rect.rows());
                let after = After::Near(CellPos::new(rect.top(), cursor.column));
                self.replace(edit::delete_rows(sheet, text, &rows), after);
                return;
            }
            Action::InsertColumnLeft => column(rect.left()),
            Action::InsertColumnRight => column(rect.right() + 1),
            Action::DeleteColumns => (
                edit::delete_columns(sheet, text, &rect.columns()),
                CellPos::new(cursor.row, rect.left()),
            ),
            Action::Sort(sort) => {
                let rows = match selection {
                    Some(Selection {
                        rect,
                        shape: Shape::Rows,
                    }) => rect.rows(),
                    _ => self.view.header_rows..sheet.row_count(),
                };
                (
                    edit::sort_rows(sheet, text, rows, cursor.column, sort),
                    cursor,
                )
            }
        };
        self.replace(replacement, After::Cursor(pos));
    }

    // MARK: マウス・クリップボード

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Key(_) => {}
            Event::Pressed { pos, extend } => self.pressed(pos, extend),
            Event::Dragged(pos) => self.dragged(pos),
            Event::DoubleClicked(pos) => self.double_clicked(pos),
            Event::RowPressed { row, extend } => {
                let pos = CellPos::new(row, self.grid.cursor.column);
                self.header_pressed(pos, Shape::Rows, extend);
            }
            Event::RowDragged(row) => {
                if let Mode::Visual {
                    shape: Shape::Rows, ..
                } = self.grid.mode
                {
                    self.grid.cursor.row = row.min(self.sheet().last().row);
                }
            }
            Event::ColumnPressed { column, extend } => {
                let pos = CellPos::new(self.grid.cursor.row, column);
                self.header_pressed(pos, Shape::Columns, extend);
            }
            Event::EditorBlurred => self.finish_editing(),
            Event::Copy => self.copy(),
            Event::Cut => self.cut(),
            Event::Paste(text) => self.paste_clipboard(text),
            Event::SelectAll => {
                if !self.editing() {
                    self.grid.pending = Pending::default();
                    self.grid.mode = Mode::Visual {
                        anchor: self.grid.cursor,
                        shape: Shape::All,
                    };
                }
            }
            Event::Do(action) => self.act(action),
            Event::TextChanged { offset } => self.text_changed(offset),
            Event::Located { offset } => {
                if !self.editing() {
                    self.located(offset);
                }
            }
            Event::Opened { offset } => {
                self.grid.after = None;
                self.located(offset);
            }
            Event::Filtered => self.filtered(),
        }
    }

    /// 絞り込みの条件が変わった: カーソルが隠れたら、近くの見える行へ動く
    fn filtered(&mut self) {
        if self.editing() {
            return;
        }
        self.grid.pending = Pending::default();
        self.collapse();
        let cursor = self.grid.cursor;
        if let Some(row) = self.shown().nearest(cursor.row) {
            self.grid.cursor = CellPos::new(row, cursor.column);
        }
    }

    fn pressed(&mut self, pos: CellPos, extend: bool) {
        let pos = self.sheet().clamp(pos);
        // 書いているセルの中（入力欄）を押した
        if self.editing() && pos == self.grid.cursor {
            return;
        }
        self.finish_editing();
        self.grid.pending = Pending::default();
        self.grid.mode = match (extend, self.grid.mode) {
            (false, _) => Mode::Normal,
            (
                true,
                Mode::Visual {
                    anchor,
                    shape: Shape::Cells,
                },
            ) => Mode::Visual {
                anchor,
                shape: Shape::Cells,
            },
            (true, _) => Mode::Visual {
                anchor: self.grid.cursor,
                shape: Shape::Cells,
            },
        };
        self.move_to(pos);
    }

    fn dragged(&mut self, pos: CellPos) {
        let pos = self.sheet().clamp(pos);
        match self.grid.mode {
            Mode::Normal if pos != self.grid.cursor => {
                self.grid.mode = Mode::Visual {
                    anchor: self.grid.cursor,
                    shape: Shape::Cells,
                };
                self.grid.cursor = pos;
            }
            Mode::Visual {
                shape: Shape::Cells,
                ..
            } => self.grid.cursor = pos,
            _ => {}
        }
    }

    fn double_clicked(&mut self, pos: CellPos) {
        let pos = self.sheet().clamp(pos);
        if self.editing() && pos == self.grid.cursor {
            return;
        }
        self.finish_editing();
        self.grid.pending = Pending::default();
        self.grid.mode = Mode::Normal;
        self.grid.cursor = pos;
        if self.replacing() {
            self.grid.after = Some(After::Edit(pos));
        } else {
            self.start_editing(None, Caret::End);
        }
    }

    /// 行番号・列の見出しを押した: その行・列を選ぶ（Shift を押しながらなら、今の位置からそこまで）
    fn header_pressed(&mut self, pos: CellPos, shape: Shape, extend: bool) {
        let pos = self.sheet().clamp(pos);
        self.finish_editing();
        self.grid.pending = Pending::default();
        let anchor = match self.grid.mode {
            Mode::Visual {
                anchor,
                shape: current,
            } if extend && current == shape => anchor,
            _ if extend => self.grid.cursor,
            _ => pos,
        };
        self.grid.mode = Mode::Visual { anchor, shape };
        self.grid.cursor = pos;
        // 入力欄の中身を書き込むところなら、当たったあとはカーソルだけを置く（選択はそのまま残る）
        if self.replacing() {
            self.grid.after = Some(After::Cursor(pos));
        }
    }

    fn copy(&mut self) {
        if self.editing() {
            return;
        }
        let rect = self.target().rect;
        let rows = self.visible(rect.rows());
        let values = edit::values(self.sheet(), self.view.text, &rows, &rect.columns());
        self.out.push(Command::Copy(edit::to_clipboard(&values)));
    }

    fn cut(&mut self) {
        if self.editing() || !self.editable() {
            return;
        }
        self.copy();
        self.clear_target();
    }

    fn paste_clipboard(&mut self, text: &str) {
        if self.editing() || !self.editable() {
            return;
        }
        let values = edit::from_clipboard(text);
        self.put(&values, self.target().rect);
    }
}

// ファイルの末尾に置く（対訳表のテストは、`mod tests` より後ろを読まない）
#[cfg(test)]
mod tests;
