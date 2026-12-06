//! コマンドの表（レジストリ）。キーの割り当て（[`crate::keymap`]）・コマンドパレットの項目
//! （[`crate::palette`]）・macOS のメニューバー（[`crate::menus`]）・右クリックメニュー（タブは
//! `workspace::tab_bar`、本文は `document_view::context_menu`、表のセルは `document_view::grid`）は、この表から作る。
//!
//! コマンド 1 つを 1 行に書く: 安定した ID（`分類.すること`。設定でキーを差し替えるときや、
//! 最近使った順に並べるときの名前）・送る Action・既定のキー（OS ごとの違いを含む）・
//! パレットの項目（一覧・名前・探すための語）・メニューバーの項目（置くまとまり・名前）・
//! 右クリックメニューの項目（置くまとまり・名前・右クリックした所に合わせた見せ方）。
//! コマンドを足す・キーを変えるときは、この表の行だけを直す（Action の型と受け口は機能のモジュールに書く）。
//!
//! # 表の順に意味がある所
//!
//! キーは表の行の順に、行の中では書いた順に割り当てる。GPUI は同じキーで文脈の深さが同じなら、あとに
//! 割り当てたものを使う（文脈なしは、いちばん深い文脈と同じ深さに数える）。そのため、同じキーを文脈の重なる
//! 別々のコマンドに割り当てるときは、先に効かせたいほうを後ろの行に置く（一覧の上下は、Linux の Ctrl-P の
//! ファイルの検索より後ろ、macOS の Emacs 風のキーより前）。文脈の重なる同じキーは決めたものだけにし、
//! その順を `keymap` のテストが見張る（同じ文脈の同じキーを 2 つのコマンドに割り当てると、テストが落ちる）。
//!
//! パレットは一覧（[`PaletteGroup`]）ごとに、メニューバーと右クリックメニューはまとまり（[`MenuGroup`]・
//! [`TabMenuGroup`]・[`EditorMenuGroup`]・[`CellMenuGroup`]）ごとに、表の行の順に並べる。一覧・まとまりどうしの
//! 順と、メニューの骨組み（区切り・入れ子のメニュー）は、それぞれのメニューを作る所が決める。
//!
//! # 入れないもの
//!
//! - Vim のキー: Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）
//! - Ex コマンドの一覧（`:w` など）: Core の `vim::ex_catalog`。Vim の状態機械が解釈するもので、Action を送らない
//! - パレットの値で増える項目（列ごとの並べ替え・ほかのタブと比べる・文字コード・アクセス権・改行コード・言語）:
//!   値の一覧から作る（`palette`）
//! - メニューバーの最近使ったファイル（`OpenRecent { path }`）: ファイルごとに値を持つ Action なので `menus` で作る
//! - 表のセルの右クリックメニューの「この列で並べ替え」の中身: パレットと同じく値の一覧から作る（`document_view::grid`）
//! - ステータスバーのメニュー（アクセス権・言語・改行コード・文字コード・git）: 項目は値の一覧（選んだ値を
//!   付帯情報に渡す）と、リポジトリの様子の見出しで、決まった Action の行にならない。画面（`document_view`）の側で作る

use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::base::input::{
    Backspace, Copy, Cut, Delete, DeleteToEndOfLine, MoveDown, MoveLeft, MoveRight, MoveUp, Paste,
    Redo, SelectAll, Undo,
};
use gpui_kit::{Action, OsAction};

use crate::actions::{
    AI_BAR_CONTEXT, COMMAND_LINE_CONTEXT, CancelCommandLine, CloseOtherTabs, CloseTab,
    CloseTabsToRight, CompareWithClipboard, CompareWithFile, CompareWithHead, CompareWithSaved,
    CopyAsMarkdown, CopyPath, CycleTabStyle, DeleteColumns, DeleteRows, FILTER_CONTEXT,
    FIND_BAR_CONTEXT, FilterByCell, FindNext, FindPrevious, FitColumnWidths, FocusNextFindField,
    FocusPreviousFindField, HideAi, HideFilter, HideFind, HideSort, InsertColumnLeft,
    InsertColumnRight, InsertRowAbove, InsertRowBelow, NewChat, NewTab, NextDiffChange, NextTab,
    NoHeaderRow, OpenFile, OpenLog, OpenSettings, OpenSyntaxFolder, OpenThemesFolder,
    PreviousDiffChange, PreviousTab, Quit, ReopenClosedTab, ResetColumnWidths, RevealInFileManager,
    SORT_CONTEXT, Save, SaveAs, SelectLastTab, SelectNextOccurrence, SelectTab1, SelectTab2,
    SelectTab3, SelectTab4, SelectTab5, SelectTab6, SelectTab7, SelectTab8, SelectTheme, SendChat,
    ShowAi, ShowFilter, ShowFind, ShowKeys, ShowReplace, ShowSort, StopChat, TABLE_CONTEXT,
    ToggleDiffLayout, ToggleDiffScope, ToggleFileFinder, ToggleInvisibles, ToggleLineNumbers,
    TogglePalette, TogglePin, ToggleReadOnly, ToggleTable, ToggleVim, ToggleWrap, UseRowAsHeader,
    UseSelectionForFind,
};

use zz_core::app::document::DocumentEvent;
use zz_core::app::tabs::DocumentId;
use zz_core::vim::{self, VimOption};

// 表を短く書くため、キーの書き方と、タブの右クリックメニューでの見せ方の名前をそのまま使う
use Keys::{Exact, MacOs, PerOs, Primary, PrimaryOrSuper, Toggle};
use TabMenuState::{CheckedWhenPinned, DisabledWhenPinned, DisabledWithoutPath, Plain};

/// キーの書き方（OS に依らない）。その OS のキーにするのは `keymap`。
///
/// ショートカットは macOS では Cmd、Linux では Ctrl を基本にする（[`Keys::Primary`]）。Linux で Cmd キーを
/// Ctrl 系に割り当て直して使う環境のため、Super でも受け（[`Keys::PrimaryOrSuper`]）、コピー / ペースト / カットは
/// `Ctrl-Insert` / `Shift-Insert` / `Shift-Delete` でも受ける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    /// どの OS でもこのキー
    Exact(&'static str),
    /// macOS では Cmd、Linux では Ctrl を付ける
    Primary(&'static str),
    /// [`Keys::Primary`] に加えて、Linux では Super（Cmd キー）でも受ける
    /// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）
    PrimaryOrSuper(&'static str),
    /// 表示の切り替えに使う修飾キー（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）を付ける
    Toggle(&'static str),
    /// macOS と Linux で違うキー
    PerOs {
        macos: &'static str,
        linux: &'static str,
    },
    /// macOS だけで受けるキー
    MacOs(&'static str),
}

/// 既定のキー 1 つ
pub struct Binding {
    /// 割り当てる文脈（`None` は文脈なし）。この順に割り当てる
    pub contexts: &'static [Option<&'static str>],
    pub keys: Keys,
    /// そのキーにした根拠（キーの台帳に出す）
    pub basis: Basis,
}

/// そのキーにした根拠（キーの台帳に出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// OS やほかのエディタで広く使うキー（理由は書かない）
    Common,
    /// zz が決めたキー。理由（英語の `zz_core::text!`。台帳を出すときに訳す）
    Chosen(&'static str),
}

/// パレットのどの一覧に並べるか（パレットは、選んでいるタブで効く一覧だけを並べる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteGroup {
    /// どのタブでも効く操作（タブ・設定・アプリ）
    Workspace,
    /// 文書のタブで効く操作（保存・ファイルの場所・検索・AI・表示の切り替え）
    Document,
    /// 文書のタブの表表示（CSV / TSV）
    Table,
    /// 選んでいる文書を比べて差分のタブを開く
    Compare,
    /// 差分のタブで効く操作（見せ方の切り替え）
    Diff,
}

/// パレットで選ばれたときにすること
pub enum PaletteRun {
    /// 行の Action を送る
    Action,
    /// 選んでいるタブの付帯情報に渡す
    Document(DocumentEvent),
    /// 選んでいるタブを比べる
    Compare(Compare),
}

/// 選んでいるタブと比べるもの（変更前として左 / 上に出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    /// 保存されているファイル
    Saved,
    /// 最後のコミット（git の HEAD）
    Head,
    Clipboard,
    /// 選んだファイル
    File,
    /// ほかのタブ
    Tab(DocumentId),
}

/// コマンドパレットの項目 1 つ
pub struct PaletteItem {
    pub group: PaletteGroup,
    /// 主に出す名前（`分類: すること` の小文字の英語）
    pub name: &'static str,
    /// 名前に添える英語の決まった文（今の言語に訳して出し、日本語の名前でも探せる）
    pub label: &'static str,
    /// 名前に出てこないが、探すときに一致させる語
    pub keywords: &'static [&'static str],
    pub run: PaletteRun,
}

/// メニューバーの項目を置くまとまり（メニューの中の、区切りで分けた 1 区画）。
/// まとまりをどのメニューにどの順で並べるか（区切り・入れ子のメニュー・最近使ったファイル）は `menus` が決め、
/// まとまりの中は表の行の順に並べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuGroup {
    /// zz: 設定・テーマや言語の定義のフォルダ
    AppSettings,
    /// zz: 終わる
    AppQuit,
    /// File: 新しいタブ・開く（このあとに最近使ったファイルのメニューが続く）
    FileOpen,
    /// File: 保存
    FileSave,
    /// File: Compare の入れ子のメニュー
    FileCompare,
    /// File: 読み取り専用
    FileReadOnly,
    /// File: タブを閉じる・開き直す
    FileClose,
    /// Edit: 取り消し・やり直し
    EditUndo,
    /// Edit: カット・コピー・貼り付け・選択
    EditClipboard,
    /// Edit: 検索・置換
    EditFind,
    /// Edit: AI
    EditAi,
    /// View: パレット・ファイルの検索・テーマを選ぶ一覧
    ViewPickers,
    /// View: 表示の切り替え
    ViewToggles,
    /// View: 差分のタブ
    ViewDiff,
    /// Tab: タブを移る・ピン留め
    TabMove,
    /// Tab: ほかのタブを閉じる
    TabClose,
    /// Tab: タブのファイル
    TabFile,
}

/// メニューバーの項目 1 つ
pub struct MenuPlace {
    pub group: MenuGroup,
    /// 英語の決まった文（今の言語に訳して出す）
    pub label: &'static str,
    /// macOS の標準の編集の操作（文字入力の欄では OS の操作として働く）
    pub os_action: Option<OsAction>,
}

/// タブの右クリックメニューの項目を置くまとまり（区切りで分けた 1 区画）。
/// まとまりの順と区切りは `workspace::tab_bar` が決め、まとまりの中は表の行の順に並べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMenuGroup {
    /// ピン留め
    Pin,
    /// タブを閉じる
    Close,
    /// タブのファイル
    File,
}

/// タブの右クリックメニューの項目を、右クリックしたタブに合わせてどう見せるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabMenuState {
    /// いつも選べる
    Plain,
    /// ピン留めしたタブでは印を付ける
    CheckedWhenPinned,
    /// ピン留めしたタブでは選べない
    DisabledWhenPinned,
    /// ファイルを持たないタブ（スクラッチパッド・差分）では選べない
    DisabledWithoutPath,
}

/// タブの右クリックメニューの項目 1 つ
pub struct TabMenuPlace {
    pub group: TabMenuGroup,
    /// 英語の決まった文（今の言語に訳して出す）
    pub label: &'static str,
    pub state: TabMenuState,
}

/// 本文の右クリックメニューの項目を置くまとまり（区切りで分けた 1 区画）。
/// まとまりの順と区切りは `document_view::context_menu` が決め、まとまりの中は表の行の順に並べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMenuGroup {
    /// 取り消し・やり直し
    Undo,
    /// カット・コピー・貼り付け・すべて選ぶ
    Clipboard,
    /// 検索・置換・AI
    Find,
    /// コマンドパレット
    Palette,
}

/// 本文の右クリックメニューの項目を、タブに合わせてどう見せるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMenuState {
    /// いつも選べる
    Plain,
    /// 読み取り専用のタブでは選べない（テキストを変える）
    DisabledWhenReadOnly,
}

/// 本文の右クリックメニューの項目 1 つ
pub struct EditorMenuPlace {
    pub group: EditorMenuGroup,
    /// 英語の決まった文（今の言語に訳して出す）
    pub label: &'static str,
    pub state: EditorMenuState,
}

/// 表のセル（行番号・列の見出しを含む）の右クリックメニューの項目を置くまとまり。
/// まとまりの順と区切り（と、列ごとの並べ替えの入れ子のメニュー）は `document_view::grid` が決め、まとまりの中は
/// 表の行の順に並べる。区切りの間で表の行の順と違う並びにする所は、まとまりを分けて続けて並べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellMenuGroup {
    /// カット・コピー（このあとに [`CellMenuGroup::CopyAs`] と [`CellMenuGroup::Paste`] が区切りなしで続く）
    Copy,
    /// 形を変えてコピー（Markdown の表として）
    CopyAs,
    /// 貼り付け
    Paste,
    /// 行を足す・消す
    Rows,
    /// 列を足す・消す
    Columns,
    /// 並べ替え（列ごとの並べ替えの入れ子のメニューのあと）
    Sort,
    /// セルの値で絞り込む（このあとに [`CellMenuGroup::Filter`] が区切りなしで続く）
    FilterByCell,
    /// 絞り込みを開く・やめる
    Filter,
    /// 見出しの行
    HeaderRow,
    /// 表の見せ方
    View,
}

/// 表のセルの右クリックメニューの項目を、表の今の様子に合わせてどう見せるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellMenuState {
    /// いつも選べる
    Plain,
    /// 読み取り専用のタブでは選べない（テキストを変える）
    DisabledWhenReadOnly,
    /// 絞り込んでいなければ選べない
    DisabledWithoutFilter,
    /// カーソルの行が見出しの行なら選べない（もうそうなっている）
    DisabledOnHeaderRow,
    /// 見出しの行がなければ選べない（もうそうなっている）
    DisabledWithoutHeaderRow,
}

/// 表のセルの右クリックメニューの項目 1 つ
pub struct CellMenuPlace {
    pub group: CellMenuGroup,
    /// 英語の決まった文（今の言語に訳して出す）
    pub label: &'static str,
    pub state: CellMenuState,
}

/// ファイルマネージャで見せる操作の、タブの右クリックメニューでの名前
/// （メニューバーは macOS だけなので `Reveal in Finder` で書く）
pub const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    zz_core::text!("Reveal in Finder")
} else {
    zz_core::text!("Reveal in File Manager")
};

/// コマンド 1 つ（表の 1 行）
pub struct Command {
    /// 安定した ID（`分類.すること`）。表の中で重ならない
    pub id: &'static str,
    /// 実行するときに送る Action
    pub action: Box<dyn Action>,
    /// 既定のキー（割り当てる順）
    pub keys: Vec<Binding>,
    /// コマンドパレットの項目（パレットに並べないものは `None`）
    pub palette: Option<PaletteItem>,
    /// メニューバーの項目（メニューに置かないものは `None`）
    pub menu: Option<MenuPlace>,
    /// タブの右クリックメニューの項目（置かないものは `None`）
    pub tab_menu: Option<TabMenuPlace>,
    /// 本文の右クリックメニューの項目（置かないものは `None`）
    pub editor_menu: Option<EditorMenuPlace>,
    /// 表のセルの右クリックメニューの項目（置かないものは `None`）
    pub cell_menu: Option<CellMenuPlace>,
    /// パレットにもメニューにも出さないコマンドの、キーの台帳での名前（英語の `zz_core::text!`）
    pub about: Option<&'static str>,
}

/// コマンドを作る（キーなどは続けて足す）
fn command(id: &'static str, action: impl Action) -> Command {
    Command {
        id,
        action: Box::new(action),
        keys: Vec::new(),
        palette: None,
        menu: None,
        tab_menu: None,
        editor_menu: None,
        cell_menu: None,
        about: None,
    }
}

impl Command {
    /// 文脈なしで受けるキーを足す
    fn key(self, keys: Keys) -> Self {
        self.key_in(GLOBAL, keys)
    }

    /// `contexts` で受けるキーを足す
    fn key_in(self, contexts: &'static [Option<&'static str>], keys: Keys) -> Self {
        self.bind(contexts, keys, Basis::Common)
    }

    /// `contexts` で受けるキーを、zz が決めた理由（英語の `zz_core::text!`）とともに足す（文脈なしなら [`GLOBAL`]）
    fn key_in_because(
        self,
        contexts: &'static [Option<&'static str>],
        keys: Keys,
        reason: &'static str,
    ) -> Self {
        self.bind(contexts, keys, Basis::Chosen(reason))
    }

    fn bind(mut self, contexts: &'static [Option<&'static str>], keys: Keys, basis: Basis) -> Self {
        self.keys.push(Binding {
            contexts,
            keys,
            basis,
        });
        self
    }

    /// パレットにもメニューにも出さないコマンドに、キーの台帳での名前（英語の `zz_core::text!`）を付ける
    fn about(mut self, name: &'static str) -> Self {
        self.about = Some(name);
        self
    }

    /// パレットの `group` に並べる（選ばれたら行の Action を送る）
    fn palette(
        self,
        group: PaletteGroup,
        name: &'static str,
        label: &'static str,
        keywords: &'static [&'static str],
    ) -> Self {
        self.palette_runs(group, name, label, keywords, PaletteRun::Action)
    }

    /// パレットの `group` に並べ、選ばれたら行の Action を送る代わりに `run` をする
    fn palette_runs(
        mut self,
        group: PaletteGroup,
        name: &'static str,
        label: &'static str,
        keywords: &'static [&'static str],
        run: PaletteRun,
    ) -> Self {
        self.palette = Some(PaletteItem {
            group,
            name,
            label,
            keywords,
            run,
        });
        self
    }

    /// メニューバーの `group` に `label` で置く
    fn menu(self, group: MenuGroup, label: &'static str) -> Self {
        self.place_in_menu(group, label, None)
    }

    /// メニューバーの `group` に `label` で置き、macOS の標準の編集の操作 `os_action` として働かせる
    fn menu_os(self, group: MenuGroup, label: &'static str, os_action: OsAction) -> Self {
        self.place_in_menu(group, label, Some(os_action))
    }

    fn place_in_menu(
        mut self,
        group: MenuGroup,
        label: &'static str,
        os_action: Option<OsAction>,
    ) -> Self {
        self.menu = Some(MenuPlace {
            group,
            label,
            os_action,
        });
        self
    }

    /// タブの右クリックメニューの `group` に `label` で置き、右クリックしたタブに合わせて `state` のように見せる
    fn tab_menu(mut self, group: TabMenuGroup, label: &'static str, state: TabMenuState) -> Self {
        self.tab_menu = Some(TabMenuPlace {
            group,
            label,
            state,
        });
        self
    }

    /// 本文の右クリックメニューの `group` に `label` で置き、タブに合わせて `state` のように見せる
    fn editor_menu(
        mut self,
        group: EditorMenuGroup,
        label: &'static str,
        state: EditorMenuState,
    ) -> Self {
        self.editor_menu = Some(EditorMenuPlace {
            group,
            label,
            state,
        });
        self
    }

    /// 表のセルの右クリックメニューの `group` に `label` で置き、表の様子に合わせて `state` のように見せる
    fn cell_menu(
        mut self,
        group: CellMenuGroup,
        label: &'static str,
        state: CellMenuState,
    ) -> Self {
        self.cell_menu = Some(CellMenuPlace {
            group,
            label,
            state,
        });
        self
    }
}

// MARK: キーの文脈

/// エディタコンポーネントの文字入力の文脈
const INPUT: Option<&str> = Some("Input");

/// 文脈なし（どこにフォーカスがあっても）
const GLOBAL: &[Option<&str>] = &[None];

/// 文脈なしと、エディタコンポーネントの入力欄の中。入力欄が同じキーを持つとき（検索など）も、こちらを先に受ける
/// （同じ深さならあとに割り当てたものが効く）
const GLOBAL_AND_INPUT: &[Option<&str>] = &[None, INPUT];

/// エディタコンポーネントの入力欄の中だけ
const INPUT_ONLY: &[Option<&str>] = &[INPUT];

/// 一覧（コマンドパレット・ファイルの検索・テーマ・メニュー）。入力欄にフォーカスがあっても届くよう、
/// その中の文脈にも割り当てる
const LISTS: &[Option<&str>] = &[
    Some("Command"),
    Some("Command > Input"),
    Some("List"),
    Some("List > Input"),
    Some("PopupMenu"),
];

/// 検索・置換バーの入力欄（エディタコンポーネントが入力欄に割り当てる Tab と、ウインドウの Tab より先に受ける）
const FIND_FIELDS: &[Option<&str>] = &[Some("FindBar > Input")];

/// チャットを始めたタブの本文（エディタ）。同じタブの中のバーの入力欄（検索・AI・コマンドライン）は含めない
/// （`>` は子孫を表すので、本文のエディタだけが持つ `mode == editor` で見分ける）。文脈の名前は `CHAT_CONTEXT`
const CHAT_TEXT: &[Option<&str>] = &[Some("AiChat > Input && mode == editor")];

const FIND_BAR: &[Option<&str>] = &[Some(FIND_BAR_CONTEXT)];
const AI_BAR: &[Option<&str>] = &[Some(AI_BAR_CONTEXT)];
const COMMAND_LINE: &[Option<&str>] = &[Some(COMMAND_LINE_CONTEXT)];
const TABLE: &[Option<&str>] = &[Some(TABLE_CONTEXT)];
const FILTER: &[Option<&str>] = &[Some(FILTER_CONTEXT)];
const SORT: &[Option<&str>] = &[Some(SORT_CONTEXT)];

/// 表の操作をパレットで探すときに一致させる語
const TABLE_KEYWORDS: &[&str] = &["csv tsv table grid"];

/// 文脈の、キーの台帳での呼び名（英語の `zz_core::text!`）。文脈なしを含めば `None`（どこでも）。
/// 表で使う文脈の組は、どれもここに名前がある（テストで見張る）
pub fn scope_name(contexts: &[Option<&str>]) -> Option<&'static str> {
    let names: [(&[Option<&str>], &'static str); 10] = [
        (INPUT_ONLY, zz_core::text!("Text fields")),
        (LISTS, zz_core::text!("Lists")),
        (FIND_FIELDS, zz_core::text!("Find bar fields")),
        (
            CHAT_TEXT,
            zz_core::text!("Text of a tab opened with New AI Chat"),
        ),
        (FIND_BAR, zz_core::text!("Find bar")),
        (AI_BAR, zz_core::text!("AI bar")),
        (COMMAND_LINE, zz_core::text!("Vim command line")),
        (TABLE, zz_core::text!("Table view")),
        (FILTER, zz_core::text!("Table filter")),
        (SORT, zz_core::text!("Sort panel")),
    ];
    if contexts.contains(&None) {
        return None;
    }
    names
        .iter()
        .find(|(known, _)| *known == contexts)
        .map(|&(_, name)| name)
}

// MARK: zz が決めたキーの理由（キーの台帳に出す）

/// 表表示で受ける編集のキー
const TABLE_TAKES_EDIT_KEYS: &str = zz_core::text!(
    "The table view has no focused text field, so the editor's own shortcuts would not work there"
);
/// macOS の Cmd-X / C / V を文脈なしにも割り当てる
const CMD_CLIPBOARD_EVERYWHERE: &str = zz_core::text!(
    "The editor binds these only inside its text fields. In Vim's Normal mode no field has focus, so they are bound everywhere too"
);
/// Linux の Shift-Delete / Ctrl-Insert / Shift-Insert
const INSERT_KEY_CLIPBOARD: &str = zz_core::text!(
    "On Linux, Ctrl-X / C / V are Vim keys, so the old Insert-key shortcuts take their place"
);
/// 一覧の Ctrl-N / Ctrl-P
const LIST_UP_DOWN: &str = zz_core::text!(
    "Up and down in lists. Inside a list this wins over Ctrl-P (find file) on Linux"
);
/// チャットを始めたタブの Enter
const CHAT_ENTER_SENDS: &str = zz_core::text!(
    "As in chat apps. Shift-Enter breaks the line. With Vim on, only in Insert mode (Enter in Normal mode stays a Vim key)"
);
/// macOS の入力欄の Emacs 風のキー
const MACOS_TEXT_FIELD_KEYS: &str = zz_core::text!(
    "Emacs-style keys of macOS text fields. On Linux, Ctrl is the shortcut modifier, so they are not bound"
);

// MARK: 表

/// コマンドの表（キーを割り当てる順）
#[expect(
    clippy::too_many_lines,
    reason = "表は 1 か所に並べて読む（コマンドごとに 1 行）"
)]
pub fn commands() -> Vec<Command> {
    vec![
        // MARK: アプリとタブ
        command("zz.quit", Quit)
            .key(PrimaryOrSuper("q"))
            .menu(MenuGroup::AppQuit, zz_core::text!("Quit zz")),
        command("workspace.new_tab", NewTab)
            .key(PrimaryOrSuper("t"))
            .palette(
                PaletteGroup::Workspace,
                "workspace: new tab",
                zz_core::text!("New Tab"),
                &["scratch"],
            )
            .menu(MenuGroup::FileOpen, zz_core::text!("New Tab")),
        command("ai.new_chat", NewChat).palette(
            PaletteGroup::Workspace,
            "ai: new chat",
            zz_core::text!("New AI Chat"),
            &["claude"],
        ),
        command("workspace.open_file", OpenFile)
            .key(PrimaryOrSuper("o"))
            .palette(
                PaletteGroup::Workspace,
                "workspace: open file",
                zz_core::text!("Open File"),
                &[],
            )
            .menu(MenuGroup::FileOpen, zz_core::text!("Open…")),
        command("command_palette.toggle", TogglePalette)
            .key(PrimaryOrSuper("shift-p"))
            .menu(MenuGroup::ViewPickers, zz_core::text!("Command Palette"))
            .editor_menu(
                EditorMenuGroup::Palette,
                zz_core::text!("Command Palette…"),
                EditorMenuState::Plain,
            ),
        command("file_finder.toggle", ToggleFileFinder)
            .key(PrimaryOrSuper("p"))
            .palette(
                PaletteGroup::Workspace,
                "file finder: toggle",
                zz_core::text!("Find File"),
                &["find file open recent"],
            )
            .menu(MenuGroup::ViewPickers, zz_core::text!("Find File")),
        command("theme_selector.toggle", SelectTheme)
            .palette(
                PaletteGroup::Workspace,
                "theme selector: toggle",
                zz_core::text!("Select Theme"),
                &["color scheme"],
            )
            .menu(MenuGroup::ViewPickers, zz_core::text!("Select Theme…")),
        command("zz.open_settings", OpenSettings)
            .key(PrimaryOrSuper(","))
            .palette(
                PaletteGroup::Workspace,
                "zz: open settings",
                zz_core::text!("Open Settings File"),
                &["config preferences"],
            )
            .menu(MenuGroup::AppSettings, zz_core::text!("Settings…")),
        command("zz.open_log", OpenLog).palette(
            PaletteGroup::Workspace,
            "zz: open log",
            zz_core::text!("Open Log"),
            &["debug performance report telemetry"],
        ),
        command("zz.show_keys", ShowKeys).palette(
            PaletteGroup::Workspace,
            "zz: show keys",
            zz_core::text!("Show Keys"),
            &["keybindings shortcuts keymap vim cheat sheet help"],
        ),
        command("zz.open_themes_folder", OpenThemesFolder)
            .palette(
                PaletteGroup::Workspace,
                "zz: open themes folder",
                zz_core::text!("Open Themes Folder"),
                &["color scheme plugin jsonc"],
            )
            .menu(MenuGroup::AppSettings, zz_core::text!("Open Themes Folder")),
        command("zz.open_syntax_folder", OpenSyntaxFolder)
            .palette(
                PaletteGroup::Workspace,
                "zz: open syntax folder",
                zz_core::text!("Open Syntax Folder"),
                &["language highlight plugin toml"],
            )
            .menu(MenuGroup::AppSettings, zz_core::text!("Open Syntax Folder")),
        command("tab.close", CloseTab)
            .key(PrimaryOrSuper("w"))
            .palette(
                PaletteGroup::Workspace,
                "tab: close",
                zz_core::text!("Close Tab"),
                &[],
            )
            .menu(MenuGroup::FileClose, zz_core::text!("Close Tab"))
            .tab_menu(
                TabMenuGroup::Close,
                zz_core::text!("Close Tab"),
                DisabledWhenPinned,
            ),
        command("tab.close_others", CloseOtherTabs)
            .palette(
                PaletteGroup::Workspace,
                "tab: close others",
                zz_core::text!("Close Other Tabs"),
                &[],
            )
            .menu(MenuGroup::TabClose, zz_core::text!("Close Other Tabs"))
            .tab_menu(
                TabMenuGroup::Close,
                zz_core::text!("Close Other Tabs"),
                Plain,
            ),
        command("tab.close_to_the_right", CloseTabsToRight)
            .palette(
                PaletteGroup::Workspace,
                "tab: close to the right",
                zz_core::text!("Close Tabs to the Right"),
                &[],
            )
            .menu(
                MenuGroup::TabClose,
                zz_core::text!("Close Tabs to the Right"),
            )
            .tab_menu(
                TabMenuGroup::Close,
                zz_core::text!("Close Tabs to the Right"),
                Plain,
            ),
        command("tab.reopen_closed", ReopenClosedTab)
            .key(PrimaryOrSuper("shift-t"))
            .palette(
                PaletteGroup::Workspace,
                "tab: reopen closed",
                zz_core::text!("Reopen Closed Tab"),
                &[],
            )
            .menu(MenuGroup::FileClose, zz_core::text!("Reopen Closed Tab")),
        command("tab.next", NextTab)
            .key(PrimaryOrSuper("shift-]"))
            .key(Exact("ctrl-tab"))
            .palette(
                PaletteGroup::Workspace,
                "tab: next",
                zz_core::text!("Next Tab"),
                &[],
            )
            .menu(MenuGroup::TabMove, zz_core::text!("Next Tab")),
        command("tab.previous", PreviousTab)
            .key(PrimaryOrSuper("shift-["))
            .key(Exact("ctrl-shift-tab"))
            .palette(
                PaletteGroup::Workspace,
                "tab: previous",
                zz_core::text!("Previous Tab"),
                &[],
            )
            .menu(MenuGroup::TabMove, zz_core::text!("Previous Tab")),
        command("tab.select_1", SelectTab1)
            .key(PrimaryOrSuper("1"))
            .about(zz_core::text!("Select Tab 1")),
        command("tab.select_2", SelectTab2)
            .key(PrimaryOrSuper("2"))
            .about(zz_core::text!("Select Tab 2")),
        command("tab.select_3", SelectTab3)
            .key(PrimaryOrSuper("3"))
            .about(zz_core::text!("Select Tab 3")),
        command("tab.select_4", SelectTab4)
            .key(PrimaryOrSuper("4"))
            .about(zz_core::text!("Select Tab 4")),
        command("tab.select_5", SelectTab5)
            .key(PrimaryOrSuper("5"))
            .about(zz_core::text!("Select Tab 5")),
        command("tab.select_6", SelectTab6)
            .key(PrimaryOrSuper("6"))
            .about(zz_core::text!("Select Tab 6")),
        command("tab.select_7", SelectTab7)
            .key(PrimaryOrSuper("7"))
            .about(zz_core::text!("Select Tab 7")),
        command("tab.select_8", SelectTab8)
            .key(PrimaryOrSuper("8"))
            .about(zz_core::text!("Select Tab 8")),
        command("tab.select_last", SelectLastTab)
            .key(PrimaryOrSuper("9"))
            .about(zz_core::text!("Select Last Tab")),
        // Cmd-K（Linux は Ctrl-K）は AI に使うので、ピン留めは同じ前置きの 2 打鍵にしない
        // （前置きが重なると、Cmd-K だけのときに次のキーを待って遅れる）
        command("tab.toggle_pin", TogglePin)
            .key_in_because(
                GLOBAL,
                PrimaryOrSuper("alt-p"),
                zz_core::text!(
                    "Not a second key after Cmd-K: Cmd-K is for AI, and Cmd-K alone would then wait for the next key"
                ),
            )
            .palette(
                PaletteGroup::Workspace,
                "tab: toggle pin",
                zz_core::text!("Toggle Tab Pin"),
                &[],
            )
            .menu(MenuGroup::TabMove, zz_core::text!("Toggle Pin"))
            .tab_menu(TabMenuGroup::Pin, zz_core::text!("Pin"), CheckedWhenPinned),
        command("tab_bar.cycle_style", CycleTabStyle).palette(
            PaletteGroup::Workspace,
            "tab bar: cycle style",
            zz_core::text!("Cycle Tab Bar Style"),
            &["full flexible minimal shorten names width"],
        ),
        command("vim.toggle", ToggleVim)
            .key(Toggle("v"))
            .palette(
                PaletteGroup::Workspace,
                "vim: toggle",
                zz_core::text!("Toggle Vim"),
                &[],
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Vim")),
        // MARK: ファイル
        command("workspace.save", Save)
            .key(PrimaryOrSuper("s"))
            .palette(
                PaletteGroup::Document,
                "workspace: save",
                zz_core::text!("Save"),
                &["write"],
            )
            .menu(MenuGroup::FileSave, zz_core::text!("Save")),
        command("workspace.save_as", SaveAs)
            .key(PrimaryOrSuper("shift-s"))
            .palette(
                PaletteGroup::Document,
                "workspace: save as",
                zz_core::text!("Save As"),
                &[],
            )
            .menu(MenuGroup::FileSave, zz_core::text!("Save As…")),
        command("file.copy_path", CopyPath)
            .palette(
                PaletteGroup::Document,
                "file: copy path",
                zz_core::text!("Copy Path"),
                &[],
            )
            .menu(MenuGroup::TabFile, zz_core::text!("Copy Path"))
            .tab_menu(
                TabMenuGroup::File,
                zz_core::text!("Copy Path"),
                DisabledWithoutPath,
            ),
        command("file.reveal_in_file_manager", RevealInFileManager)
            .key(PrimaryOrSuper("alt-r"))
            .palette(
                PaletteGroup::Document,
                "file: reveal in file manager",
                zz_core::text!("Reveal in File Manager (Finder)"),
                &["finder"],
            )
            .menu(MenuGroup::TabFile, zz_core::text!("Reveal in Finder"))
            .tab_menu(TabMenuGroup::File, REVEAL_LABEL, DisabledWithoutPath),
        // MARK: 検索（エディタコンポーネントにも検索があるので、入力欄の中でもこちらを先に受ける）
        command("search.find", ShowFind)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("f"))
            .palette(
                PaletteGroup::Document,
                "search: find",
                zz_core::text!("Find"),
                &["search"],
            )
            .menu(MenuGroup::EditFind, zz_core::text!("Find"))
            .editor_menu(
                EditorMenuGroup::Find,
                zz_core::text!("Find"),
                EditorMenuState::Plain,
            ),
        // 置換バー（macOS は Cmd-Option-F、Linux は Ctrl-H）
        command("search.replace", ShowReplace)
            .key_in(
                GLOBAL_AND_INPUT,
                PerOs {
                    macos: "cmd-alt-f",
                    linux: "ctrl-h",
                },
            )
            .palette(
                PaletteGroup::Document,
                "search: replace",
                zz_core::text!("Replace"),
                &[],
            )
            .menu(MenuGroup::EditFind, zz_core::text!("Replace"))
            .editor_menu(
                EditorMenuGroup::Find,
                zz_core::text!("Replace"),
                EditorMenuState::DisabledWhenReadOnly,
            ),
        command("search.find_next", FindNext)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("g"))
            .about(zz_core::text!("Find Next")),
        command("search.find_previous", FindPrevious)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("shift-g"))
            .about(zz_core::text!("Find Previous")),
        command("search.use_selection_for_find", UseSelectionForFind)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("e"))
            .about(zz_core::text!("Use Selection for Find")),
        // 検索・置換バーの入力欄で、検索の欄と置換の欄の間をめぐる（置換の欄がなければ何もしない）
        command("search.focus_next_field", FocusNextFindField)
            .key_in(FIND_FIELDS, Exact("tab"))
            .about(zz_core::text!("Next Field of the Find Bar")),
        command("search.focus_previous_field", FocusPreviousFindField)
            .key_in(FIND_FIELDS, Exact("shift-tab"))
            .about(zz_core::text!("Previous Field of the Find Bar")),
        command("search.close", HideFind)
            .key_in(FIND_BAR, Exact("escape"))
            .about(zz_core::text!("Close the Find Bar")),
        // MARK: 編集（エディタコンポーネントの Action）
        // 表表示（CSV / TSV）では、セルを書いているとき以外はエディタコンポーネントにフォーカスがないので、
        // エディタコンポーネントのショートカットが効かない。メニューバーのない環境でも使えるよう表でも受ける
        command("edit.undo", Undo)
            .key_in_because(TABLE, Primary("z"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(MenuGroup::EditUndo, zz_core::text!("Undo"), OsAction::Undo)
            .editor_menu(
                EditorMenuGroup::Undo,
                zz_core::text!("Undo"),
                EditorMenuState::DisabledWhenReadOnly,
            ),
        command("edit.redo", Redo)
            .key_in_because(TABLE, Primary("shift-z"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(MenuGroup::EditUndo, zz_core::text!("Redo"), OsAction::Redo)
            .editor_menu(
                EditorMenuGroup::Undo,
                zz_core::text!("Redo"),
                EditorMenuState::DisabledWhenReadOnly,
            ),
        // コピー・貼り付け・カット。macOS の Cmd-C / X / V も、エディタコンポーネントは自分の文脈（`Input`）に
        // しか割り当てないので文脈なしにも割り当てる（Vim は Cmd 付きのキーを取らない。Linux の Ctrl-C などは
        // Vim のキーなので割り当てない）。macOS のメニューバーは文脈なしの最初のキーを出すので、Cmd を先にする。
        // Ctrl-Insert などは、エディタにフォーカスがないとき（Vim の Normal・Visual など）にも届くよう文脈なしにも
        command("edit.cut", Cut)
            .key_in_because(GLOBAL, MacOs("cmd-x"), CMD_CLIPBOARD_EVERYWHERE)
            .key_in_because(GLOBAL_AND_INPUT, Exact("shift-delete"), INSERT_KEY_CLIPBOARD)
            .key_in_because(TABLE, Primary("x"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Cut"),
                OsAction::Cut,
            )
            .editor_menu(
                EditorMenuGroup::Clipboard,
                zz_core::text!("Cut"),
                EditorMenuState::DisabledWhenReadOnly,
            )
            .cell_menu(
                CellMenuGroup::Copy,
                zz_core::text!("Cut"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("edit.copy", Copy)
            .key_in_because(GLOBAL, MacOs("cmd-c"), CMD_CLIPBOARD_EVERYWHERE)
            .key_in_because(GLOBAL_AND_INPUT, Exact("ctrl-insert"), INSERT_KEY_CLIPBOARD)
            .key_in_because(TABLE, Primary("c"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Copy"),
                OsAction::Copy,
            )
            .editor_menu(
                EditorMenuGroup::Clipboard,
                zz_core::text!("Copy"),
                EditorMenuState::Plain,
            )
            .cell_menu(
                CellMenuGroup::Copy,
                zz_core::text!("Copy"),
                CellMenuState::Plain,
            ),
        command("edit.paste", Paste)
            .key_in_because(GLOBAL, MacOs("cmd-v"), CMD_CLIPBOARD_EVERYWHERE)
            .key_in_because(GLOBAL_AND_INPUT, Exact("shift-insert"), INSERT_KEY_CLIPBOARD)
            .key_in_because(TABLE, Primary("v"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Paste"),
                OsAction::Paste,
            )
            .editor_menu(
                EditorMenuGroup::Clipboard,
                zz_core::text!("Paste"),
                EditorMenuState::DisabledWhenReadOnly,
            )
            .cell_menu(
                CellMenuGroup::Paste,
                zz_core::text!("Paste"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("edit.select_all", SelectAll)
            .key_in_because(TABLE, Primary("a"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Select All"),
                OsAction::SelectAll,
            )
            .editor_menu(
                EditorMenuGroup::Clipboard,
                zz_core::text!("Select All"),
                EditorMenuState::Plain,
            ),
        command("editor.select_next_occurrence", SelectNextOccurrence)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("d"))
            .palette(
                PaletteGroup::Document,
                "editor: select next occurrence",
                zz_core::text!("Select Next Occurrence"),
                &["multi cursor"],
            )
            .menu(
                MenuGroup::EditClipboard,
                zz_core::text!("Select Next Occurrence"),
            ),
        // MARK: AI
        command("ai.ask", ShowAi)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("k"))
            .palette(
                PaletteGroup::Document,
                "ai: ask",
                zz_core::text!("Ask AI"),
                &["claude"],
            )
            .menu(MenuGroup::EditAi, zz_core::text!("Ask AI"))
            .editor_menu(
                EditorMenuGroup::Find,
                zz_core::text!("Ask AI"),
                EditorMenuState::DisabledWhenReadOnly,
            ),
        command("ai.close", HideAi)
            .key_in(AI_BAR, Exact("escape"))
            .about(zz_core::text!("Close the AI Bar")),
        command("ai.send_chat", SendChat)
            .key_in_because(CHAT_TEXT, Exact("enter"), CHAT_ENTER_SENDS)
            .palette(
                PaletteGroup::Document,
                "ai: send chat",
                zz_core::text!("Send AI Chat"),
                &["claude"],
            ),
        command("ai.stop_chat", StopChat).palette(
            PaletteGroup::Document,
            "ai: stop chat",
            zz_core::text!("Stop AI Chat"),
            &["claude", "cancel"],
        ),
        // MARK: 表示の切り替え（パレットからは、Action ではなくタブの付帯情報に渡す）
        command("editor.toggle_soft_wrap", ToggleWrap)
            .key(Toggle("w"))
            .palette_runs(
                PaletteGroup::Document,
                "editor: toggle soft wrap",
                zz_core::text!("Toggle Soft Wrap"),
                &[],
                PaletteRun::Document(DocumentEvent::SetOption(VimOption::Wrap, vim::Toggle::Flip)),
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Soft Wrap")),
        command("editor.toggle_line_numbers", ToggleLineNumbers)
            .key(Toggle("l"))
            .palette_runs(
                PaletteGroup::Document,
                "editor: toggle line numbers",
                zz_core::text!("Toggle Line Numbers"),
                &[],
                PaletteRun::Document(DocumentEvent::SetOption(
                    VimOption::LineNumbers,
                    vim::Toggle::Flip,
                )),
            )
            .menu(
                MenuGroup::ViewToggles,
                zz_core::text!("Toggle Line Numbers"),
            ),
        command("editor.toggle_invisibles", ToggleInvisibles)
            .key(Toggle("i"))
            .palette_runs(
                PaletteGroup::Document,
                "editor: toggle invisibles",
                zz_core::text!("Toggle Invisibles"),
                &["whitespace list"],
                PaletteRun::Document(DocumentEvent::SetOption(
                    VimOption::Invisibles,
                    vim::Toggle::Flip,
                )),
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Invisibles")),
        command("editor.toggle_read_only", ToggleReadOnly)
            .palette_runs(
                PaletteGroup::Document,
                "editor: toggle read only",
                zz_core::text!("Toggle Read-Only"),
                &["lock"],
                PaletteRun::Document(DocumentEvent::ToggleReadOnly),
            )
            .menu(MenuGroup::FileReadOnly, zz_core::text!("Toggle Read-Only")),
        // MARK: 表（CSV / TSV）
        command("table.toggle", ToggleTable)
            .key(Toggle("t"))
            .palette(
                PaletteGroup::Table,
                "table: toggle",
                zz_core::text!("Toggle Table / Colored Text (CSV / TSV)"),
                &["csv tsv grid spreadsheet"],
            )
            .menu(
                MenuGroup::ViewToggles,
                zz_core::text!("Toggle Table / Colored Text (CSV / TSV)"),
            )
            .cell_menu(
                CellMenuGroup::View,
                zz_core::text!("Show as Colored Text"),
                CellMenuState::Plain,
            ),
        command("table.insert_row_above", InsertRowAbove)
            .palette(
                PaletteGroup::Table,
                "table: insert row above",
                zz_core::text!("Table: Insert Row Above"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Rows,
                zz_core::text!("Insert Row Above"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("table.insert_row_below", InsertRowBelow)
            .palette(
                PaletteGroup::Table,
                "table: insert row below",
                zz_core::text!("Table: Insert Row Below"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Rows,
                zz_core::text!("Insert Row Below"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("table.delete_rows", DeleteRows)
            .palette(
                PaletteGroup::Table,
                "table: delete rows",
                zz_core::text!("Table: Delete Rows"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Rows,
                zz_core::text!("Delete Rows"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("table.insert_column_left", InsertColumnLeft)
            .palette(
                PaletteGroup::Table,
                "table: insert column left",
                zz_core::text!("Table: Insert Column Left"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Columns,
                zz_core::text!("Insert Column Left"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("table.insert_column_right", InsertColumnRight)
            .palette(
                PaletteGroup::Table,
                "table: insert column right",
                zz_core::text!("Table: Insert Column Right"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Columns,
                zz_core::text!("Insert Column Right"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("table.delete_columns", DeleteColumns)
            .palette(
                PaletteGroup::Table,
                "table: delete columns",
                zz_core::text!("Table: Delete Columns"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Columns,
                zz_core::text!("Delete Columns"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        // 絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
        command("table.filter_rows", ShowFilter)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("shift-f"))
            .palette(
                PaletteGroup::Table,
                "table: filter rows",
                zz_core::text!("Table: Filter Rows"),
                TABLE_KEYWORDS,
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Filter Table"))
            .cell_menu(
                CellMenuGroup::Filter,
                zz_core::text!("Filter…"),
                CellMenuState::Plain,
            ),
        command("table.filter_by_cell_value", FilterByCell)
            .palette(
                PaletteGroup::Table,
                "table: filter by cell value",
                zz_core::text!("Table: Filter by Cell Value"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::FilterByCell,
                zz_core::text!("Filter by This Cell's Value"),
                CellMenuState::Plain,
            ),
        command("table.clear_filter", HideFilter)
            .key_in(FILTER, Exact("escape"))
            .palette(
                PaletteGroup::Table,
                "table: clear filter",
                zz_core::text!("Table: Clear Filter"),
                TABLE_KEYWORDS,
            )
            .cell_menu(
                CellMenuGroup::Filter,
                zz_core::text!("Clear Filter"),
                CellMenuState::DisabledWithoutFilter,
            ),
        // 並べ替えのパネル（列ごとの並べ替えは、パレットでは値で増える項目として並べる）
        command("table.sort", ShowSort)
            .palette(
                PaletteGroup::Table,
                "table: sort",
                zz_core::text!("Table: Sort…"),
                &["csv tsv table grid sort order multiple columns keys"],
            )
            .cell_menu(
                CellMenuGroup::Sort,
                zz_core::text!("Sort…"),
                CellMenuState::DisabledWhenReadOnly,
            ),
        command("table.close_sort", HideSort)
            .key_in(SORT, Exact("escape"))
            .about(zz_core::text!("Close the Sort Panel")),
        command("table.copy_as_markdown", CopyAsMarkdown)
            .palette(
                PaletteGroup::Table,
                "table: copy as markdown",
                zz_core::text!("Table: Copy as Markdown"),
                &["csv tsv table grid clipboard md"],
            )
            .cell_menu(
                CellMenuGroup::CopyAs,
                zz_core::text!("Copy as Markdown"),
                CellMenuState::Plain,
            ),
        command("table.use_this_row_as_header", UseRowAsHeader)
            .palette(
                PaletteGroup::Table,
                "table: use this row as header",
                zz_core::text!("Table: Use This Row as Header"),
                &["csv tsv table grid heading title freeze pin first row"],
            )
            .cell_menu(
                CellMenuGroup::HeaderRow,
                zz_core::text!("Use This Row as Header"),
                CellMenuState::DisabledOnHeaderRow,
            ),
        command("table.no_header_row", NoHeaderRow)
            .palette(
                PaletteGroup::Table,
                "table: no header row",
                zz_core::text!("Table: No Header Row"),
                &["csv tsv table grid heading title unfreeze unpin headerless"],
            )
            .cell_menu(
                CellMenuGroup::HeaderRow,
                zz_core::text!("No Header Row"),
                CellMenuState::DisabledWithoutHeaderRow,
            ),
        command("table.fit_column_widths", FitColumnWidths).palette(
            PaletteGroup::Table,
            "table: fit column widths",
            zz_core::text!("Table: Fit Column Widths"),
            &["csv tsv table grid autofit auto size resize content"],
        ),
        command("table.reset_column_widths", ResetColumnWidths).palette(
            PaletteGroup::Table,
            "table: reset column widths",
            zz_core::text!("Table: Reset Column Widths"),
            &["csv tsv table grid default size resize"],
        ),
        // MARK: 比べる（パレットからは、Action ではなく選んでいるタブを直に比べる。ほかのタブと比べるものは
        // パレットでは値で増える項目として並べる）
        command("diff.compare_with_saved", CompareWithSaved)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with saved",
                zz_core::text!("Compare: Saved File"),
                &["diff"],
                PaletteRun::Compare(Compare::Saved),
            )
            .menu(MenuGroup::FileCompare, zz_core::text!("With Saved File")),
        command("git.compare_with_head", CompareWithHead)
            .palette_runs(
                PaletteGroup::Compare,
                "git: compare with HEAD",
                zz_core::text!("Compare: Last Commit (HEAD)"),
                &["diff"],
                PaletteRun::Compare(Compare::Head),
            )
            .menu(
                MenuGroup::FileCompare,
                zz_core::text!("With Last Commit (HEAD)"),
            ),
        command("diff.compare_with_clipboard", CompareWithClipboard)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with clipboard",
                zz_core::text!("Compare: Clipboard"),
                &["diff"],
                PaletteRun::Compare(Compare::Clipboard),
            )
            .menu(MenuGroup::FileCompare, zz_core::text!("With Clipboard")),
        command("diff.compare_with_file", CompareWithFile)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with file",
                zz_core::text!("Compare: Choose File"),
                &["diff"],
                PaletteRun::Compare(Compare::File),
            )
            .menu(MenuGroup::FileCompare, zz_core::text!("With File…")),
        // MARK: 差分のタブ
        command("diff.toggle_layout", ToggleDiffLayout)
            .palette(
                PaletteGroup::Diff,
                "diff: toggle split / unified",
                zz_core::text!("Diff: Toggle Unified / Split"),
                &[],
            )
            .menu(MenuGroup::ViewDiff, zz_core::text!("Diff: Unified / Split")),
        command("diff.toggle_scope", ToggleDiffScope)
            .palette(
                PaletteGroup::Diff,
                "diff: toggle changes only / all lines",
                zz_core::text!("Diff: Toggle Changes Only / All Lines"),
                &[],
            )
            .menu(
                MenuGroup::ViewDiff,
                zz_core::text!("Diff: Changes Only / All Lines"),
            ),
        command("diff.next_change", NextDiffChange)
            .palette(
                PaletteGroup::Diff,
                "diff: next change",
                zz_core::text!("Diff: Next Change"),
                &["]c"],
            )
            .menu(MenuGroup::ViewDiff, zz_core::text!("Diff: Next Change")),
        command("diff.previous_change", PreviousDiffChange)
            .palette(
                PaletteGroup::Diff,
                "diff: previous change",
                zz_core::text!("Diff: Previous Change"),
                &["[c"],
            )
            .menu(MenuGroup::ViewDiff, zz_core::text!("Diff: Previous Change")),
        // MARK: Vim のコマンドライン
        command("command_line.cancel", CancelCommandLine)
            .key_in(COMMAND_LINE, Exact("escape"))
            .key_in(COMMAND_LINE, Exact("ctrl-["))
            .about(zz_core::text!("Close the Vim Command Line")),
        // MARK: 一覧と入力欄のキー
        // 一覧で Ctrl-N / Ctrl-P で上下に選ぶ。Linux の Ctrl-P（ファイルの検索）より後ろに置き、一覧の中ではこちらを効かせる
        command("list.select_down", SelectDown)
            .key_in_because(LISTS, Exact("ctrl-n"), LIST_UP_DOWN)
            .about(zz_core::text!("Next Item in the List")),
        command("list.select_up", SelectUp)
            .key_in_because(LISTS, Exact("ctrl-p"), LIST_UP_DOWN)
            .about(zz_core::text!("Previous Item in the List")),
        // macOS の文字入力で使える Emacs 風のキー（エディタコンポーネントが持つ Ctrl-A / Ctrl-E のほか）。
        // Linux の Ctrl は Cmd の代わりのショートカットに使うので割り当てない
        command("input.delete_to_end_of_line", DeleteToEndOfLine)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-k"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Delete to the End of the Line")),
        command("input.delete", Delete)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-d"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Delete the Next Character")),
        command("input.backspace", Backspace)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-h"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Delete the Previous Character")),
        command("input.move_right", MoveRight)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-f"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Right")),
        command("input.move_left", MoveLeft)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-b"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Left")),
        command("input.move_down", MoveDown)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-n"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Down")),
        command("input.move_up", MoveUp)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-p"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Up")),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    /// `分類.すること`（小文字の英数字と `_`）
    fn is_well_formed(id: &str) -> bool {
        let parts: Vec<&str> = id.split('.').collect();
        parts.len() == 2
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            })
    }

    /// ID は `分類.すること` の形で、表の中で重ならない
    #[test]
    fn ids_are_unique_and_well_formed() {
        let mut seen = BTreeSet::new();
        let mut problems = Vec::new();
        for command in commands() {
            if !is_well_formed(command.id) {
                problems.push(format!("ID の形: {}", command.id));
            }
            if !seen.insert(command.id) {
                problems.push(format!("ID が重なる: {}", command.id));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }

    #[test]
    fn well_formed_ids_are_category_dot_action() {
        assert!(is_well_formed("tab_bar.cycle_style"));
        assert!(is_well_formed("tab.select_1"));
        assert!(!is_well_formed("tab-bar.cycle"));
        assert!(!is_well_formed("tab.bar.cycle"));
        assert!(!is_well_formed("Tab.next"));
        assert!(!is_well_formed(".next"));
    }

    /// パレット・メニューバー・タブの右クリックメニューに出すものには名前がある。パレットの名前は
    /// `分類: すること` で、分類は ID と同じ（ID の `_` は空白）
    #[test]
    fn every_place_has_a_name_and_palette_names_share_the_id_category() {
        let mut problems = Vec::new();
        for command in commands() {
            if let Some(item) = &command.palette {
                let category = command.id.split('.').next().map(|c| c.replace('_', " "));
                let named = item.name.split_once(": ").is_some_and(|(head, rest)| {
                    Some(head.to_string()) == category && !rest.is_empty()
                });
                if !named || item.label.is_empty() {
                    problems.push(format!(
                        "パレット: {} {:?} {:?}",
                        command.id, item.name, item.label
                    ));
                }
            }
            let menu_labels = [
                command.menu.as_ref().map(|place| place.label),
                command.tab_menu.as_ref().map(|place| place.label),
                command.editor_menu.as_ref().map(|place| place.label),
                command.cell_menu.as_ref().map(|place| place.label),
            ];
            if menu_labels.contains(&Some("")) {
                problems.push(format!("メニュー: {}", command.id));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }

    /// チャットを始めたタブの本文の文脈は、タブの画面が付ける文脈の名前から始まる
    #[test]
    fn the_chat_text_context_starts_with_the_chat_context() {
        let prefix = format!("{} > ", crate::actions::CHAT_CONTEXT);
        assert!(
            CHAT_TEXT[0].is_some_and(|context| context.starts_with(&prefix)),
            "{CHAT_TEXT:?}"
        );
    }

    /// キーの台帳に出すもの: 文脈の組にはどれも呼び名があり（文脈なしを含むものは「どこでも」）、zz が決めたキーの
    /// 理由は空でない
    #[test]
    fn every_key_can_be_listed_with_its_scope_and_reason() {
        let mut problems = Vec::new();
        for command in commands() {
            for binding in &command.keys {
                if !binding.contexts.contains(&None) && scope_name(binding.contexts).is_none() {
                    problems.push(format!(
                        "文脈の呼び名: {} {:?}",
                        command.id, binding.contexts
                    ));
                }
                if let Basis::Chosen(reason) = binding.basis
                    && reason.trim().is_empty()
                {
                    problems.push(format!("理由: {}", command.id));
                }
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }

    /// 理由を書いたキーの抜き取り（コメントにあった理由を、台帳に出る形に移したもの）
    #[test]
    fn keys_chosen_by_zz_carry_their_reason() {
        let chosen = |id: &str| {
            commands()
                .iter()
                .find(|command| command.id == id)
                .map(|command| {
                    command
                        .keys
                        .iter()
                        .filter(|binding| matches!(binding.basis, Basis::Chosen(_)))
                        .count()
                })
        };
        assert_eq!(chosen("tab.toggle_pin"), Some(1));
        assert_eq!(chosen("edit.copy"), Some(3));
        assert_eq!(chosen("list.select_up"), Some(1));
        assert_eq!(chosen("input.move_up"), Some(1));
        assert_eq!(chosen("workspace.save"), Some(0));
    }

    /// 同じ Action を 2 つのコマンドに書かない（Action からコマンドが 1 つに決まる）
    #[test]
    fn each_action_belongs_to_one_command() {
        let mut seen = BTreeMap::new();
        let mut problems = Vec::new();
        for command in commands() {
            let action = command.action.name();
            if let Some(previous) = seen.insert(action, command.id) {
                problems.push(format!("{action}: {previous} / {}", command.id));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }
}
