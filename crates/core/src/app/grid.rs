//! 表表示（CSV / TSV）の状態機械。
//!
//! sans-IO。起きたこと（[`Event`]: キー・マウス・テキストの変化）と表の今の様子（[`View`]）を受け取り、
//! カーソル・選択・セルを書いている途中かどうかを進めて、画面に頼むこと（[`Command`]）を返す。
//!
//! テキストが正で、表はその見え方にすぎない。セルの編集はテキストの置き換え（[`Command::Replace`]）で頼み、
//! 画面は当たったあとのテキストから索引（[`Sheet`]）を作り直して [`Event::TextChanged`] で知らせる。
//! 置き換えのあとにすること（足した行にカーソルを置く・そのセルを書き始める）は、その知らせを受けてからする
//! （足した行は、当たるまで索引にないため）。自分が頼んでいない変化（元に戻す・置換・AI の
//! 書き換え）なら、変わったセルに付いていく。
//!
//! キーは 2 通り（[`Keymap`]）。Vim では `hjkl` で動き、`i` `a` で書き始め、`dd` `yy` `p` `v` `V` が使える。
//! Vim を使わないときは表計算ソフトと同じで、矢印で動き、打った文字でそのまま書き始める。
//!
//! # 流れ
//!
//! [`Grid::handle`] が 1 回分の作業場（`Step`）を作り、起きたことをそれを扱う機能へ振り分ける
//! （`Step::dispatch`）。機能は `Step` に `impl` を足す形で、次のファイルに分けてある。
//!
//! | ファイル | 受け持ち |
//! | --- | --- |
//! | `grid.rs` | 公開する型・状態（[`Grid`] とモード）・入口（[`Grid::handle`]）と振り分け |
//! | `keys.rs` | キーの振り分け。どちらの流儀でも同じキー（矢印・Tab・Enter・Delete・Esc）と、Vim を使わないときの文字 |
//! | `vim_keys.rs` | Vim のキー。回数・オペレータ（`d` `y` `c`）・`g` を貯めて、動きや操作に直す |
//! | `motion.rs` | カーソルの動き（隠れた行を飛ばす） |
//! | `selection.rs` | 選んでいる範囲（`v` `V`・すべて選ぶ）と、操作を当てる範囲の作り方 |
//! | `filter.rs` | 絞り込みとの連携（見せる行・隠れた行を飛ばす・条件が変わったとき） |
//! | `editing.rs` | セルの入力欄（開く・確定・取り消し・`jk` で抜ける） |
//! | `sync.rs` | テキストとの同期（置き換えを頼む・当たったあとにすること・外で起きた変化に付いていく） |
//! | `operator.rs` | `d` `y` `c` とレジスタ、Delete でセルを空にする |
//! | `paste.rs` | 値を書き込む貼り付け（`p` `P`・Visual の `p`・クリップボードから） |
//! | `clipboard.rs` | システムのクリップボード（コピー・カット・貼り付け） |
//! | `actions.rs` | 行と列を足す・消す・並べ替える（メニューの [`Action`] と `o` `O`） |
//! | `mouse.rs` | セル・行番号・列の見出しを押す・ドラッグする・ダブルクリックする |

mod actions;
mod clipboard;
mod editing;
mod filter;
mod keys;
mod motion;
mod mouse;
mod operator;
mod paste;
mod selection;
mod sync;
mod vim_keys;

use std::fmt;

use crate::config::EscapeSequence;
use crate::i18n::{Language, Message};
use crate::sheet::edit::{Sort, SortKeys};
use crate::sheet::shown::Shown;
use crate::sheet::sort::Sorted;
use crate::sheet::{CellPos, Quotes, Rect, Sheet};
use crate::transform::edit::Replacement;
use crate::vim::{Millis, ModeKind};

use super::document::Access;
use operator::Register;
use sync::After;
use vim_keys::Pending;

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
    /// 並べ替えバーで決めた鍵の並びで、行を並べ替える（並べる行は [`Action::Sort`] と同じ）
    SortBy(&'a SortKeys),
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// 読み取り専用のタブを編集しようとした
    ReadOnly,
    /// クォートが閉じていないので、表としては編集できない
    UnclosedQuote,
    RowsYanked(usize),
    FewerRows(usize),
    MoreRows(usize),
    /// 並べ替えバーの鍵の並びで並べ替えた
    Sorted(Sorted),
}

impl Notice {
    /// エラーか（色を変えて出す）
    #[must_use]
    pub const fn is_error(&self) -> bool {
        matches!(self, Self::ReadOnly | Self::UnclosedQuote)
    }

    /// 利用者に見せる、その言語の文（どの言語にするかは Shell が決める）。
    /// 並べ替えの知らせは鍵の数だけ言葉をつなぐので、ひな形 1 つ（`Message`）ではなく、ここで文にする
    #[must_use]
    pub fn render(&self, language: Language) -> String {
        let message = match self {
            Self::ReadOnly => Message::new("Cannot edit: the tab is read-only"),
            Self::UnclosedQuote => {
                Message::new("Cannot edit in the table: unclosed \" (fix it in the text view)")
            }
            Self::RowsYanked(count) => crate::message!("{} rows yanked", count),
            Self::FewerRows(count) => crate::message!("{} fewer rows", count),
            Self::MoreRows(count) => crate::message!("{} more rows", count),
            Self::Sorted(sorted) => return sorted.render(language),
        };
        message.render(language)
    }
}

/// 英語の文
impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(Language::En))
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

/// 入れる場所（`p` と `P`、`o` と `O`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Before,
    After,
}

impl Place {
    /// `row` の上か下に入れるときの、入れる位置の行
    const fn row(self, row: usize) -> usize {
        match self {
            Self::Before => row,
            Self::After => row + 1,
        }
    }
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
            register: Register::default(),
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
        if step.dispatch(event) {
            Reaction::Handled(step.out)
        } else {
            Reaction::PassThrough
        }
    }
}

/// 1 回の [`Grid::handle`] の作業場。機能ごとのファイルが `impl` を足す
struct Step<'a, 'v> {
    grid: &'a mut Grid,
    view: &'a View<'v>,
    out: Vec<Command>,
}

impl Step<'_, '_> {
    /// 起きたことを、それを扱う機能へ振り分ける。受け取らなかったら `false`（キーだけ）
    fn dispatch(&mut self, event: Event<'_>) -> bool {
        match event {
            Event::Key(input) => return self.key(input),
            Event::Pressed { pos, extend } => self.pressed(pos, extend),
            Event::Dragged(pos) => self.dragged(pos),
            Event::DoubleClicked(pos) => self.double_clicked(pos),
            Event::RowPressed { row, extend } => self.row_pressed(row, extend),
            Event::RowDragged(row) => self.row_dragged(row),
            Event::ColumnPressed { column, extend } => self.column_pressed(column, extend),
            Event::EditorBlurred => self.finish_editing(),
            Event::Copy => self.copy(),
            Event::Cut => self.cut(),
            Event::Paste(text) => self.paste_clipboard(text),
            Event::SelectAll => self.select_all(),
            Event::Do(action) => self.act(action),
            Event::TextChanged { offset } => self.text_changed(offset),
            Event::Located { offset } => self.located(offset),
            Event::Opened { offset } => self.opened(offset),
            Event::Filtered => self.filtered(),
            Event::SortBy(keys) => self.sort_by(keys),
        }
        true
    }

    fn sheet(&self) -> &Sheet {
        self.view.sheet
    }

    fn shown(&self) -> &Shown {
        self.view.shown
    }

    fn vim(&self) -> bool {
        self.grid.settings.keymap == Keymap::Vim
    }

    fn editing(&self) -> bool {
        self.grid.is_editing()
    }

    fn notify(&mut self, notice: Notice) {
        self.out.push(Command::Notify(notice));
    }

    /// テキストを書き換えられるか。できなければ理由を知らせる（書き換える操作はどれも最初にこれを見る）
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
}

// ファイルの末尾に置く（対訳表のテストは、`mod tests` より後ろを読まない）
#[cfg(test)]
mod tests;
