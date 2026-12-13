//! 表表示（CSV / TSV）の状態機械。
//!
//! sans-IO。起きたこと（[`TableEvent`]: キー・マウス・テキストの変化）と表の今の様子（[`View`]）を受け取り、
//! カーソル・選択・セルを書いている途中かどうかを進めて、画面に頼むこと（[`TableEffect`]）を返す。
//!
//! テキストが正で、表はその見え方にすぎない。セルの編集はテキストの置き換え（[`TableEffect::Replace`]）で頼み、
//! 画面は当たったあとのテキストから索引（[`Sheet`]）を作り直して [`TableEvent::TextChanged`] で知らせる。
//! 置き換えのあとにすること（足した行にカーソルを置く・そのセルを書き始める）は、その知らせを受けてからする
//! （足した行は、当たるまで索引にないため）。並べ替えは計算が重いので、計算を頼み（[`TableEffect::Sort`]）、
//! Shell が画面のスレッドの外で計算した結果（[`TableEvent::Sorted`]）を受けてから置き換えを頼む。自分が頼んでいない変化（元に戻す・置換・ファイルの
//! 読み直し）なら、変わったセルに付いていく。ただし、表で編集する前のテキストに戻ったとき（元に戻した）は、
//! 編集する前にカーソルがあったセルへ戻る（並べ替えを元に戻すと、並べ替える前に選んでいたセル）。
//!
//! キーは 2 通り（[`KeyStyle`]）。Vim では `hjkl` で動き、`i` `a` で書き始め、`dd` `yy` `p` `v` `V` が使える。
//! Vim を使わないときは表計算ソフトと同じで、矢印で動き、打った文字でそのまま書き始める。
//!
//! # 流れ
//!
//! [`Table::handle`] が 1 回分の作業場（`Step`）を作り、起きたことをそれを扱う機能へ振り分ける
//! （`Step::dispatch`）。機能は `Step` に `impl` を足す形で、次のファイルに分けてある。
//!
//! | ファイル | 受け持ち |
//! | --- | --- |
//! | `table.rs` | 公開する型・状態（[`Table`] とモード）・入口（[`Table::handle`]）と振り分け |
//! | `keys.rs` | キーの振り分け。どちらの流儀でも同じキー（矢印・Tab・Enter・Delete・Esc）と、Vim を使わないときの文字 |
//! | `vim_keys.rs` | Vim のキー。テキストの Vim と同じキーの割り当ての表を引き、表の言葉（セル・行）に読み替える。回数・オペレータ（`d` `y` `c`）・`g` を貯める。`g` のあとのキーガイド |
//! | `motion.rs` | カーソルの動き（隠れた行を飛ばす） |
//! | `selection.rs` | 選んでいる範囲（`v` `V`・すべて選ぶ・タブを離れたら外す）と、操作を当てる範囲の作り方 |
//! | `filter.rs` | 絞り込みとの連携（見せる行・隠れた行を飛ばす・条件が変わったとき） |
//! | `editing.rs` | セルの入力欄（開く・確定・取り消し・`jk` で抜ける） |
//! | `sync.rs` | テキストとの同期（置き換えを頼む・当たったあとにすること・外で起きた変化に付いていく） |
//! | `operator.rs` | `d` `y` `c` とレジスタ、Delete でセルを空にする |
//! | `paste.rs` | 値を書き込む貼り付け（`p` `P`・Visual の `p`・クリップボードから） |
//! | `clipboard.rs` | システムのクリップボード（コピー・カット・貼り付け） |
//! | `actions.rs` | 行と列を足す・消す・並べ替える（メニューの [`TableCommand`] と `o` `O`） |
//! | `mouse.rs` | セル・行番号・列の名前を押す・ドラッグする・ダブルクリックする |
//! | `ex.rs` | 表表示の Ex コマンド（`:B11` `:goto B11`。[`TableEx`]）と、表に対する宣言的な操作（[`TableExCommand`]） |

mod actions;
mod clipboard;
mod editing;
mod ex;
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

use crate::command::CommandId;
use crate::config::{EscapeSequence, KeyStyle};
use crate::i18n::Message;
use crate::key::{KeyInput, Millis};
use crate::sheet::edit::{Sort, SortKeys};
use crate::sheet::shown::Shown;
use crate::sheet::sort_query::Sorted;
use crate::sheet::{CellPos, Quotes, Rect, Sheet};
use crate::transform::edit::TextEdit;
use crate::user_text::UserText;
use crate::vim::keymap::{self, Binding, Lead, Leader, PutSide, VimKey};
use crate::vim::{ModeKind, TabRequest, UsePlace};
pub use actions::SortJob;
use actions::Sorting;

use super::document::Access;
pub use ex::{TABLE_EX_COMMANDS, TableEx, TableExCommand, TableExEntry};
use operator::Register;
use sync::{After, Return};
use vim_keys::Pending;
pub use vim_keys::ledger::{
    KeyRow, PlaceMeaning, TABLE_NOTES, TableNote, TableUnboundKey, TableVerdict,
    UNBOUND_KEYS as TABLE_UNBOUND_KEYS, key_rows,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub keymap: KeyStyle,
    /// Vim のキーの割り当て（テキストの Vim と同じ表。表では読み替えて使う）
    pub bindings: &'static [Binding],
    /// `<Leader>` とそのあとのキー（テキストの Vim と同じ。既定は使わない）
    pub leader: Leader,
    /// セルを書いている途中から抜ける 2 文字（`jk` など。Vim のキーのときだけ）
    pub escape_sequences: Vec<EscapeSequence>,
    /// 2 文字目を待つ時間（ミリ秒）
    pub escape_timeout_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keymap: KeyStyle::Vim,
            bindings: keymap::VIM,
            leader: Leader::default(),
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
    /// 隠れた行を飛ばす。カーソルのある行は、ここになくても見せる（[`Table::displayed`]）
    pub shown: &'a Shown,
    /// 1 画面に見える行の数（`Ctrl-D` や `PageDown` で使う）
    pub page_rows: usize,
    /// 見出しの行（0 始まり。並べ替えでは、ここまでの行を動かさない）。`None` は見出しなし
    pub header_row: Option<usize>,
    pub access: Access,
    pub draft: Draft<'a>,
}

/// 表に起きたこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableEvent<'a> {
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
    /// 列の名前を押した
    ColumnPressed {
        column: usize,
        extend: bool,
    },
    /// セルの入力欄からフォーカスが外れた
    CellEditorBlurred,
    /// アプリのショートカットやメニューから
    Copy,
    Cut,
    /// クリップボードの文字列を貼る
    Paste(UserText<&'a str>),
    SelectAll,
    Do(TableCommand),
    /// テキストが変わった（索引は作り直してある）。`offset` は変わり始めた位置で、
    /// 自分が頼んでいない変化（元に戻すなど）なら、そのセルへ付いていく
    /// （表で編集する前のテキストに戻ったときは、編集する前にカーソルがあったセルへ戻る）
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
    /// 並べ替えバーで決めた鍵の並びで、行を並べ替える（並べる行は [`TableCommand::Sort`] と同じ）
    SortByKeys(&'a SortKeys),
    /// 頼んだ並べ替えの計算（[`TableEffect::Sort`]）の結果（[`SortJob::run`] が返したもの）。
    /// 頼んでからテキストが変わっていた・あとから別の並べ替えを頼んでいたら、捨てる
    Sorted {
        generation: u64,
        replacement: Option<TextEdit>,
    },
    /// `:` で打った表のコマンド（`:B11` `:goto B11`）
    Ex(TableEx),
    /// ほかのタブを選んで、このタブを離れた（Ctrl-Tab・タブバー・パレットなど。`gt` `gT` で離れたときも来る）。
    /// Vim のキーなら、`gt` と同じく選択をやめる（カーソルは動かした先のまま）
    TabLeft,
}

/// メニューやコマンドパレットから選ぶ操作。選んでいる範囲（なければカーソルのセル）に当てる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableCommand {
    InsertRowAbove,
    InsertRowBelow,
    DeleteRows,
    InsertColumnLeft,
    InsertColumnRight,
    DeleteColumns,
    /// カーソルの列の値で行を並べ替える。行を選んでいればその行だけ、そうでなければ見出しを除くすべての行
    Sort(Sort),
}

/// 画面に頼むこと。並んだ順に当てる。[`TableEffect::Replace`] は 1 回の返事に多くても 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableEffect {
    /// テキストを置き換える。当てたら索引を作り直して [`TableEvent::TextChanged`] を渡す
    Replace(TextEdit),
    /// 行を並べ替える計算を頼む。鍵の読み取りと並べ替えは重いので、Shell は画面のスレッドの外で [`SortJob::run`] を
    /// 呼び、済んだら [`TableEvent::Sorted`] で返す。計算の間はステータスバーに出す
    Sort(SortJob),
    /// カーソルのセルに入力欄を開く（`text` が最初の中身）
    OpenCellEditor {
        text: UserText,
        caret: Caret,
    },
    CloseCellEditor,
    /// システムのクリップボードに置く
    Copy(UserText),
    Undo,
    Redo,
    Find(FindRequest),
    /// Vim のコマンドライン（`:`）を開く
    OpenCommandLine,
    /// タブの並びへの頼み（`gt` `gT`。テキストの Vim と同じものを、Shell がタブの並びに渡す）
    Tabs(TabRequest),
    Notify(Notice),
    /// 並べ替えバーの鍵の並びで並べ替えた、と知らせる（文にするのは Shell）
    NotifySorted(Sorted),
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー）
    RunApp(CommandId),
}

/// 直前の [`Table::handle`] で走った、キーの割り当ての表の行か、表表示でだけ読む Ex コマンドの一覧の行
/// （[`Table::used`]）。Shell が使用回数に数える。依頼（[`TableEffect`]）には入れない（テキストの Vim の
/// [`crate::vim::VimUse`] と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableUse {
    /// キーの割り当ての表（テキストの Vim と同じ表）の行（前置き・キー）を、その場所で打った。テキストの Vim と
    /// 同じ鍵（[`crate::vim::VimUse::Key`]）で数える
    Key {
        lead: Option<Lead>,
        chord: VimKey,
        place: UsePlace,
    },
    /// 表表示でだけ読む Ex コマンドの一覧（[`TABLE_EX_COMMANDS`]）の行の名前（[`TableEx::name`]）
    TableEx(&'static str),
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
    /// 表の外のセルへ動こうとした（`last` は表の右下のセル）
    NoSuchCell {
        cell: CellPos,
        last: CellPos,
    },
    /// 固定しようとした列の幅の合計が、表の見えている幅より広いので固定しなかった
    FrozenColumnsTooWide,
    /// マクロを記録しようとした（`q`）。表にはキーを打ち直す再生（`.`・マクロ）がない
    NoMacroRecording,
    /// マクロを再生しようとした（`@`）。表にはキーを打ち直す再生がない
    NoMacroPlaying,
}

impl Notice {
    /// エラーか（色を変えて出す）
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(
            self,
            Self::ReadOnly
                | Self::UnclosedQuote
                | Self::NoSuchCell { .. }
                | Self::FrozenColumnsTooWide
                | Self::NoMacroRecording
                | Self::NoMacroPlaying
        )
    }

    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(self) -> Message {
        match self {
            Self::ReadOnly => Message::new("Cannot edit: the tab is read-only"),
            Self::UnclosedQuote => {
                Message::new("Cannot edit in the table: unclosed \" (fix it in the text view)")
            }
            // 行の数の 3 つは、テキストの Vim の `3 lines yanked` などと同じく、対訳表を通さず英語のまま出す
            // （`message!` でなく `Message::with` で作るので、対訳表のテストも訳を求めない）
            Self::RowsYanked(count) => Message::with("{} rows yanked", vec![count.to_string()]),
            Self::FewerRows(count) => Message::with("{} fewer rows", vec![count.to_string()]),
            Self::MoreRows(count) => Message::with("{} more rows", vec![count.to_string()]),
            Self::NoSuchCell { cell, last } => crate::message!(
                "No such cell: {} (the last cell is {})",
                cell.to_a1(),
                last.to_a1()
            ),
            Self::FrozenColumnsTooWide => {
                Message::new("Cannot freeze: the columns up to here are wider than the table")
            }
            Self::NoMacroRecording => Message::new("Macros cannot be recorded in the table"),
            Self::NoMacroPlaying => Message::new("Macros cannot be played in the table"),
        }
    }
}

/// 英語の文
impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// [`Table::handle`] の結果。受け取らなかったキー（入力欄への文字入力・アプリのショートカット）はそのまま渡す
pub type Reaction = crate::key::Reaction<TableEffect>;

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

/// `row` の上か下に入れるときの、入れる位置の行（`p` と `P`、`o` と `O`）
const fn insert_at(side: PutSide, row: usize) -> usize {
    match side {
        PutSide::Before => row,
        PutSide::After => row + 1,
    }
}

/// 表表示の状態機械
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    settings: Settings,
    cursor: CellPos,
    mode: Mode,
    pending: Pending,
    register: Register,
    /// 頼んだ置き換えが当たるのを待っている間だけ `Some`
    after: Option<After>,
    /// 頼んだ置き換えの前のテキストとカーソル。当たったら `returns` に入れる（待っている間だけ `Some`）
    leaving: Option<Return>,
    /// 当たった置き換えの前のテキストとカーソル（新しいものが後ろ）。元に戻したときに戻る先
    returns: Vec<Return>,
    /// 並べ替えの計算を頼んで、結果を待っている間だけ `Some`
    sorting: Option<Sorting>,
    /// 並べ替えの計算を頼んだ回数。頼むたびに上げて世代にする（古い計算の結果を見分ける）
    sorts: u64,
    /// 直前の [`Table::handle`] で走った行（[`Table::used`]）
    used: Option<TableUse>,
}

impl Default for Table {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}

impl Table {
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
            leaving: None,
            returns: Vec::new(),
            sorting: None,
            sorts: 0,
            used: None,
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

    /// 直前の [`Table::handle`] で走った、キーの割り当ての表の行か、表表示でだけ読む Ex コマンドの一覧の行（なければ
    /// `None`。1 回の `handle` で高々 1 つ）。Shell は `handle` のたびに読んで数える。
    ///
    /// キーは、テキストの Vim と同じ表を引いて、表が受け付けた行（読み替えられない行は受け付けずに捨てるので
    /// 入らない）。打った場所で数え、Ctrl と文字のキーは、表を引く Normal の場所で数える（表ではモードによらず同じに
    /// 効く）。前置き（`g` `]` `[`）も入る。入らないもの: 回数・表のための矢印や Tab や Enter などのキー・セルを
    /// 書いている途中のキー・Vim を使わないときのキー・`<Leader>` とそのあとのキー（呼んだアプリのコマンドで数える）。
    /// 表にはキーを打ち直す再生（`.`・マクロ）がないので、入るのはいつも打ったキー
    #[must_use]
    pub fn used(&self) -> Option<TableUse> {
        self.used
    }

    /// 起きたことを受け取って状態を進め、画面への依頼を返す
    pub fn handle(&mut self, event: TableEvent<'_>, view: &View<'_>) -> Reaction {
        self.used = None;
        // 表が縮んでいたら、カーソルと選択の起点を表の中に戻す
        self.cursor = view.sheet.clamp(self.cursor);
        if let Mode::Visual { anchor, .. } = &mut self.mode {
            *anchor = view.sheet.clamp(*anchor);
        }
        let mut step = Step {
            table: self,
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

/// 1 回の [`Table::handle`] の作業場。機能ごとのファイルが `impl` を足す
struct Step<'a, 'v> {
    table: &'a mut Table,
    view: &'a View<'v>,
    out: Vec<TableEffect>,
}

impl Step<'_, '_> {
    /// 起きたことを、それを扱う機能へ振り分ける。受け取らなかったら `false`（キーだけ）
    fn dispatch(&mut self, event: TableEvent<'_>) -> bool {
        match event {
            TableEvent::Key(input) => return self.key(input),
            TableEvent::Pressed { pos, extend } => self.pressed(pos, extend),
            TableEvent::Dragged(pos) => self.dragged(pos),
            TableEvent::DoubleClicked(pos) => self.double_clicked(pos),
            TableEvent::RowPressed { row, extend } => self.row_pressed(row, extend),
            TableEvent::RowDragged(row) => self.row_dragged(row),
            TableEvent::ColumnPressed { column, extend } => self.column_pressed(column, extend),
            TableEvent::CellEditorBlurred => self.finish_editing(),
            TableEvent::Copy => self.copy(),
            TableEvent::Cut => self.cut(),
            TableEvent::Paste(text) => self.paste_clipboard(text.into_inner()),
            TableEvent::SelectAll => self.select_all(),
            TableEvent::Do(action) => self.act(action),
            TableEvent::TextChanged { offset } => self.text_changed(offset),
            TableEvent::Located { offset } => self.located(offset),
            TableEvent::Opened { offset } => self.opened(offset),
            TableEvent::Filtered => self.filtered(),
            TableEvent::SortByKeys(keys) => self.sort_by(keys),
            TableEvent::Sorted {
                generation,
                replacement,
            } => self.sorted(generation, replacement),
            TableEvent::Ex(ex) => self.run_ex(ex),
            TableEvent::TabLeft => self.tab_left(),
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
        self.table.settings.keymap == KeyStyle::Vim
    }

    fn editing(&self) -> bool {
        self.table.is_editing()
    }

    fn notify(&mut self, notice: Notice) {
        self.out.push(TableEffect::Notify(notice));
    }

    /// 割り当ての表の行か、表表示の Ex コマンドの一覧の行を使った（[`Table::used`]）
    fn note_use(&mut self, used: TableUse) {
        self.table.used = Some(used);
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
