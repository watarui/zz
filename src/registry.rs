//! コマンドの表（レジストリ）。キーの割り当て（[`crate::shortcuts`]）・コマンドパレットの項目
//! （[`crate::palette_entries`]）・macOS のメニューバー（[`crate::menu_bar`]）・右クリックメニュー（タブは
//! `workspace::tab_bar`、本文は `document_view::body_menu`、表のセルは `document_view::table`）は、この表から作る。
//!
//! コマンド 1 つを 1 行に書く: 識別子（Core の [`CommandId`]。最近使った順に並べるときや、キーの台帳に出すときの
//! 名前で、文字列の ID `分類.すること` を持つ）・送る Action・既定のキー（OS ごとの違いを含む）・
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
//! その順を `shortcuts` のテストが見張る（同じ文脈の同じキーを 2 つのコマンドに割り当てると、テストが落ちる）。
//!
//! パレットは一覧（[`PaletteGroup`]）ごとに、メニューバーと右クリックメニューはまとまり（[`MenuGroup`]・
//! [`TabMenuGroup`]・[`BodyMenuGroup`]・[`TableMenuGroup`]）ごとに、表の行の順に並べる。一覧・まとまりどうしの
//! 順と、メニューの骨組み（区切り・入れ子のメニュー）は、それぞれのメニューを作る所が決める。
//!
//! # 入れないもの
//!
//! - Vim のキー: Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）
//! - Ex コマンドの一覧（`:w` など）: Core の `vim::ex_catalog`。Vim の状態機械が解釈するもので、Action を送らない
//! - パレットの値で増える項目（列ごとの並べ替え・ほかのタブと比べる・文字コード・アクセス権・改行コード・言語）:
//!   値の一覧から作る（`palette`）
//! - メニューバーの最近使ったファイル（`OpenRecent { path }`）: ファイルごとに値を持つ Action なので `menu_bar` で作る
//! - 表のセルの右クリックメニューの「この列で並べ替え」の中身: パレットと同じく値の一覧から作る（`document_view::table`）
//! - 変更箇所の印の右クリックメニュー（`OpenDiffHere`・`RevertChangeHere`）: 押した印の行を値に持つ Action なので、
//!   押すたびに作る（`document_view::change_marks`）
//! - ステータスバーのメニュー（アクセス権・言語・改行コード・文字コード・git）: 項目は値の一覧（選んだ値を
//!   付帯情報に渡す）と、リポジトリの様子の見出しで、決まった Action の行にならない。画面（`document_view`）の側で作る
//!
//! # 受け口と使用回数
//!
//! 表の Action（上流のコンポーネントが受けるものを除く）の受け口は、`on_action` でなく [`OnCommand::on_command`] で
//! 付ける。受け口が走るたびに、Action の型から表の行を引いて、そのコマンドの使用回数を 1 回数える
//! （キー・メニュー・パレット・`<Leader>` のどれから送っても、走る受け口は 1 つ）。付け忘れは `actions` のテストが
//! 見張る。

use std::any::TypeId;
use std::collections::HashMap;
use std::sync::OnceLock;

use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::base::input::{
    Backspace, Copy, Cut, Delete, DeleteToEndOfLine, MoveDown, MoveLeft, MoveRight, MoveUp, Paste,
    Redo, SelectAll, Undo,
};
use gpui_kit::{Action, App, Global, InteractiveElement, OsAction, Window};

use crate::actions::RevertChange;
use crate::actions::{
    COMMAND_LINE_CONTEXT, CancelCommandLine, ClearFilter, CloseFind, CloseOtherTabs, CloseSort,
    CloseTab, CloseTabsToRight, CompactJson, CompareWithClipboard, CompareWithFile,
    CompareWithHead, CompareWithSaved, CopyAsMarkdown, CopyPath, CycleTabStyle, DeleteColumns,
    DeleteRows, FILTER_CONTEXT, FIND_BAR_CONTEXT, FilterByCellValue, FindNext, FindPrevious,
    FitColumnWidths, FocusNextFindField, FocusPreviousFindField, FormatJson, FreezeColumns,
    GoToFile, InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, NewTab,
    NextDiffChange, NextTab, NoHeaderRow, OpenAppMenu, OpenFile, OpenFilter, OpenFind, OpenLog,
    OpenReplace, OpenSettings, OpenSort, OpenSyntaxFolder, OpenThemesFolder, PREVIEW_CONTEXT,
    PreviousDiffChange, PreviousTab, Quit, ReloadFile, ReopenClosedTab, ResetColumnWidths,
    RevealInFileManager, RunSetup, SORT_CONTEXT, Save, SaveAs, SaveOverwriting, SelectLastTab,
    SelectNextOccurrence, SelectTab1, SelectTab2, SelectTab3, SelectTab4, SelectTab5, SelectTab6,
    SelectTab7, SelectTab8, SelectTheme, ShowKeys, ShowUsage, TABLE_CONTEXT, ToggleCommandPalette,
    ToggleDiffLayout, ToggleDiffScope, ToggleFieldMasking, ToggleHighlight, ToggleInvisibles,
    ToggleKeyGuide, ToggleLineNumbers, TogglePin, TogglePreview, ToggleReadOnly,
    ToggleSearchEverywhere, ToggleSoftWrap, ToggleTable, ToggleVim, UnfreezeColumns,
    UseSelectionForFind, UseThisRowAsHeader,
};
use crate::actions::{CancelRecordFieldEdit, EditRecordField};

use zz_core::app::document::DocumentEvent;
use zz_core::app::tabs::TabId;
use zz_core::app::usage::{Counting, UsageCommand};
use zz_core::command::CommandId;
use zz_core::config::AppConfig;
use zz_core::vim::keymap::{Leader, LeaderCommand};
use zz_core::vim::{self, VimOption};

// 表を短く書くため、キーの書き方と、タブの右クリックメニューでの見せ方の名前をそのまま使う
use KeyNotation::{Exact, Linux, MacOs, PerOs, Primary, PrimaryOrSuper, ViewToggle};
use TabMenuState::{CheckedWhenPinned, DisabledWhenPinned, DisabledWithoutPath, Plain};

/// キーの書き方（OS に依らない）。その OS のキーにするのは `shortcuts`。
///
/// ショートカットは macOS では Cmd、Linux では Ctrl を基本にする（[`KeyNotation::Primary`]）。Linux で Cmd キーを
/// Ctrl 系に割り当て直して使う環境のため、Super でも受け（[`KeyNotation::PrimaryOrSuper`]）、コピー / ペースト / カットは
/// `Ctrl-Insert` / `Shift-Insert` / `Shift-Delete` でも受ける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyNotation {
    /// どの OS でもこのキー
    Exact(&'static str),
    /// macOS では Cmd、Linux では Ctrl を付ける
    Primary(&'static str),
    /// [`KeyNotation::Primary`] に加えて、Linux では Super（Cmd キー）でも受ける
    /// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）
    PrimaryOrSuper(&'static str),
    /// 表示の切り替えに使う修飾キー（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）を付ける
    ViewToggle(&'static str),
    /// macOS と Linux で違うキー
    PerOs {
        macos: &'static str,
        linux: &'static str,
    },
    /// macOS だけで受けるキー
    MacOs(&'static str),
    /// Linux だけで受けるキー
    Linux(&'static str),
}

/// 既定のキー 1 つ
pub struct DefaultKey {
    /// 割り当てる文脈（`None` は文脈なし）。この順に割り当てる
    pub contexts: &'static [Option<&'static str>],
    pub keys: KeyNotation,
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
    /// 文書のタブで効く操作（保存・ファイルの場所・検索・表示の切り替え）
    Document,
    /// 文書のタブの表表示（CSV / TSV）
    Table,
    /// 選んでいる文書を比べて差分のタブを開く
    Compare,
    /// 差分のタブで効く操作（見せ方の切り替え）
    Diff,
    /// 変更の間を動く。文書のタブでも差分のタブでも効く
    Changes,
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
    Tab(TabId),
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
/// まとまりをどのメニューにどの順で並べるか（区切り・入れ子のメニュー・最近使ったファイル）は `menu_bar` が決め、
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
    /// View: パレット・ファイルの検索・テーマを選ぶ一覧
    ViewPickers,
    /// View: 表示の切り替え
    ViewToggles,
    /// View: 差分のタブ・変更の間を動く（変更の間を動くのは文書のタブでも効く）
    ViewDiff,
    /// Tab: タブを移る・ピン留め
    TabMove,
    /// Tab: ほかのタブを閉じる
    TabClose,
    /// Tab: タブのファイル
    TabFile,
    /// Help: キーガイド・キーの一覧
    Help,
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
    /// ファイルを持たないタブ（無題のタブ・差分）では選べない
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
/// まとまりの順と区切りは `document_view::body_menu` が決め、まとまりの中は表の行の順に並べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyMenuGroup {
    /// 取り消し・やり直し
    Undo,
    /// カット・コピー・貼り付け・すべて選ぶ
    Clipboard,
    /// 検索・置換
    Find,
    /// コマンドパレット
    Palette,
}

/// 本文の右クリックメニューの項目を、タブに合わせてどう見せるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyMenuState {
    /// いつも選べる
    Plain,
    /// 読み取り専用のタブでは選べない（テキストを変える）
    DisabledWhenReadOnly,
}

/// 本文の右クリックメニューの項目 1 つ
pub struct BodyMenuPlace {
    pub group: BodyMenuGroup,
    /// 英語の決まった文（今の言語に訳して出す）
    pub label: &'static str,
    pub state: BodyMenuState,
}

/// 表のセル（行番号・列の名前を含む）の右クリックメニューの項目を置くまとまり。
/// まとまりの順と区切り（と、列ごとの並べ替えの入れ子のメニュー）は `document_view::table` が決め、まとまりの中は
/// 表の行の順に並べる。区切りの間で表の行の順と違う並びにする所は、まとまりを分けて続けて並べる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableMenuGroup {
    /// カット・コピー（このあとに [`TableMenuGroup::CopyAs`] と [`TableMenuGroup::Paste`] が区切りなしで続く）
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
    /// セルの値で絞り込む（このあとに [`TableMenuGroup::Filter`] が区切りなしで続く）
    FilterByCell,
    /// 絞り込みを開く・やめる
    Filter,
    /// この行を見出しの行にする（このあとに [`TableMenuGroup::NoHeaderRow`] が区切りなしで続く）
    HeaderRow,
    /// 見出しの行をなくす
    NoHeaderRow,
    /// カーソルの列までを固定する（このあとに [`TableMenuGroup::UnfreezeColumns`] が区切りなしで続く）
    FreezeColumns,
    /// 列の固定をやめる
    UnfreezeColumns,
    /// 表の見せ方
    View,
    /// コマンドパレット
    Palette,
}

/// 表のセルの右クリックメニューの項目を、表の今の様子に合わせてどう見せるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableMenuState {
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
    /// 列を固定していなければ選べない（もうそうなっている）
    DisabledWithoutFrozenColumns,
}

/// 表のセルの右クリックメニューの項目 1 つ
pub struct TableMenuPlace {
    pub group: TableMenuGroup,
    /// 英語の決まった文（今の言語に訳して出す）
    pub label: &'static str,
    pub state: TableMenuState,
}

/// ファイルマネージャで見せる操作の、タブの右クリックメニューでの名前
/// （メニューバーは macOS だけなので `Reveal in Finder` で書く）
pub const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    zz_core::text!("Reveal in Finder")
} else {
    zz_core::text!("Reveal in File Manager")
};

/// コマンド 1 つ（表の 1 行）
pub struct CommandRow {
    /// コマンドの識別子。どの識別子も表にちょうど 1 回出る
    pub id: CommandId,
    /// 実行するときに送る Action
    pub action: Box<dyn Action>,
    /// 既定のキー（割り当てる順）
    pub keys: Vec<DefaultKey>,
    /// コマンドパレットの項目（パレットに並べないものは `None`）
    pub palette: Option<PaletteItem>,
    /// メニューバーの項目（メニューに置かないものは `None`）
    pub menu: Option<MenuPlace>,
    /// タブの右クリックメニューの項目（置かないものは `None`）
    pub tab_menu: Option<TabMenuPlace>,
    /// 本文の右クリックメニューの項目（置かないものは `None`）
    pub body_menu: Option<BodyMenuPlace>,
    /// 表のセルの右クリックメニューの項目（置かないものは `None`）
    pub table_menu: Option<TableMenuPlace>,
    /// パレットにもメニューにも出さないコマンドの、キーの台帳での名前（英語の `zz_core::text!`）
    pub about: Option<&'static str>,
}

/// コマンドを作る（キーなどは続けて足す）
fn command(id: CommandId, action: impl Action) -> CommandRow {
    CommandRow {
        id,
        action: Box::new(action),
        keys: Vec::new(),
        palette: None,
        menu: None,
        tab_menu: None,
        body_menu: None,
        table_menu: None,
        about: None,
    }
}

impl CommandRow {
    /// コマンドの名前（英語の `zz_core::text!`）: パレットの名前、なければメニューバー・タブの右クリックメニューの名前、
    /// どれにもなければ台帳での名前（`about`）。キーの台帳と `<Leader>` のキーガイドに出す
    pub fn name(&self) -> Option<&'static str> {
        self.palette
            .as_ref()
            .map(|item| item.label)
            .or_else(|| self.menu.as_ref().map(|place| place.label))
            .or_else(|| self.tab_menu.as_ref().map(|place| place.label))
            .or(self.about)
    }

    /// 行の Action の受け口が上流のコンポーネントにあるか（Action の名前空間が zz の [`crate::actions::NAMESPACE`]
    /// でない: 元に戻す・コピー・すべて選ぶ・一覧の上下・入力欄の Emacs 風のキー）。走ったかが zz に見えないので、
    /// 使用回数は数えない（[`usage_commands`]）。宣言した Action の見張り（`actions` のテスト）も、同じ名前空間で
    /// zz の Action を見分ける
    pub fn handled_upstream(&self) -> bool {
        !self.action.name().starts_with(crate::actions::NAMESPACE)
    }

    /// 既定のキーを割り当てる文脈（重ねずに、出てきた順。`None` は文脈なし）。キーのないコマンドは文脈なし。
    /// 設定（`[keys.shortcuts]`）で割り当て直したキーは、ここに割り当てる
    pub fn contexts(&self) -> Vec<Option<&'static str>> {
        let mut contexts = Vec::new();
        for &context in self.keys.iter().flat_map(|binding| binding.contexts) {
            if !contexts.contains(&context) {
                contexts.push(context);
            }
        }
        if contexts.is_empty() {
            contexts.push(None);
        }
        contexts
    }

    /// 文脈なしで受けるキーを足す
    fn key(self, keys: KeyNotation) -> Self {
        self.key_in(GLOBAL, keys)
    }

    /// `contexts` で受けるキーを足す
    fn key_in(self, contexts: &'static [Option<&'static str>], keys: KeyNotation) -> Self {
        self.bind(contexts, keys, Basis::Common)
    }

    /// `contexts` で受けるキーを、zz が決めた理由（英語の `zz_core::text!`）とともに足す（文脈なしなら [`GLOBAL`]）
    fn key_in_because(
        self,
        contexts: &'static [Option<&'static str>],
        keys: KeyNotation,
        reason: &'static str,
    ) -> Self {
        self.bind(contexts, keys, Basis::Chosen(reason))
    }

    fn bind(
        mut self,
        contexts: &'static [Option<&'static str>],
        keys: KeyNotation,
        basis: Basis,
    ) -> Self {
        self.keys.push(DefaultKey {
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
    fn body_menu(
        mut self,
        group: BodyMenuGroup,
        label: &'static str,
        state: BodyMenuState,
    ) -> Self {
        self.body_menu = Some(BodyMenuPlace {
            group,
            label,
            state,
        });
        self
    }

    /// 表のセルの右クリックメニューの `group` に `label` で置き、表の様子に合わせて `state` のように見せる
    fn table_menu(
        mut self,
        group: TableMenuGroup,
        label: &'static str,
        state: TableMenuState,
    ) -> Self {
        self.table_menu = Some(TableMenuPlace {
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

const FIND_BAR: &[Option<&str>] = &[Some(FIND_BAR_CONTEXT)];
const COMMAND_LINE: &[Option<&str>] = &[Some(COMMAND_LINE_CONTEXT)];
const TABLE: &[Option<&str>] = &[Some(TABLE_CONTEXT)];
const PREVIEW: &[Option<&str>] = &[Some(PREVIEW_CONTEXT)];
const FILTER: &[Option<&str>] = &[Some(FILTER_CONTEXT)];
const SORT: &[Option<&str>] = &[Some(SORT_CONTEXT)];
/// 固定長のレコードの項目の入力欄（`RECORD_FIELD_CONTEXT` の中の入力欄。入力欄が字下げを戻すのに割り当てる
/// `Ctrl-[` より先に受ける）
const RECORD_FIELD: &[Option<&str>] = &[Some("RecordFieldEdit > Input")];

/// 表の操作をパレットで探すときに一致させる語
const TABLE_KEYWORDS: &[&str] = &["csv tsv table grid"];

/// `id` のコマンドが送る Action（表にないコマンドはない。`<Leader>` のあとのキーで送る）
pub fn action(id: CommandId) -> Option<Box<dyn Action>> {
    commands()
        .into_iter()
        .find(|command| command.id == id)
        .map(|command| command.action)
}

/// `id` のコマンドの名前（[`CommandRow::name`]。名前のないコマンドは ID。表から引くのは初めの 1 回だけ）
pub fn name_of(id: CommandId) -> &'static str {
    static NAMES: OnceLock<HashMap<CommandId, &'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            commands()
                .iter()
                .filter_map(|command| Some((command.id, command.name()?)))
                .collect()
        })
        .get(&id)
        .copied()
        .unwrap_or(id.as_str())
}

/// アプリのコマンドの受け口を付ける口（`on_action` の代わり。[`OnCommand::on_command`]）
pub trait OnCommand: InteractiveElement {
    /// コマンドの表の Action `A` の受け口 `listener` を付ける。受け口が走るたびに、`A` のコマンドの使用回数を
    /// 1 回数えてから `listener` を呼ぶ（表にない Action と、上流のコンポーネントが受ける行は数えない）
    #[must_use]
    fn on_command<A: Action>(self, listener: impl Fn(&A, &mut Window, &mut App) + 'static) -> Self {
        self.on_action(move |action: &A, window: &mut Window, cx: &mut App| {
            count_command(TypeId::of::<A>(), cx);
            listener(action, window, cx);
        })
    }
}

impl<E: InteractiveElement> OnCommand for E {}

/// Action の型からコマンドを引く表（アプリに 1 つの GPUI のグローバル。初めて数えるときに、コマンドの表から作る。
/// 上流のコンポーネントが受ける行は入れない）
struct CommandsByAction(HashMap<TypeId, CommandId>);

impl Global for CommandsByAction {}

impl Default for CommandsByAction {
    fn default() -> Self {
        Self(
            commands()
                .iter()
                .filter(|command| !command.handled_upstream())
                .map(|command| (command.action.as_any().type_id(), command.id))
                .collect(),
        )
    }
}

/// 型が `action` の Action のコマンドの使用回数を 1 回数える（受け口が走るたびに呼ぶ。表にない Action は数えない）
fn count_command(action: TypeId, cx: &mut App) {
    let id = cx
        .default_global::<CommandsByAction>()
        .0
        .get(&action)
        .copied();
    if let Some(id) = id {
        crate::usage::tally(cx).count_command(id);
    }
}

/// 使用回数の表（Core の `app::usage::markdown`）に渡すアプリのコマンド（表の行の順）。名前は [`CommandRow::name`]、
/// 受け口が上流のコンポーネントにある行（[`CommandRow::handled_upstream`]）は数えない
pub fn usage_commands() -> Vec<UsageCommand> {
    commands()
        .iter()
        .map(|command| UsageCommand {
            id: command.id,
            label: command.name(),
            counting: if command.handled_upstream() {
                Counting::NotCounted
            } else {
                Counting::Counted
            },
        })
        .collect()
}

/// 設定の `<Leader>`（`vim.leader` と `[keys.leader]`）を、Vim と表に渡す形にする（キーガイドに出す名前を付ける）
pub fn leader(config: &AppConfig) -> Leader {
    Leader {
        key: config.vim.leader,
        commands: config
            .keys
            .leader_commands()
            .map(|(key, command)| LeaderCommand {
                key,
                command,
                label: name_of(command),
            })
            .collect(),
    }
}

/// 文脈の、キーの台帳での呼び名（英語の `zz_core::text!`）。文脈なしを含めば `None`（どこでも）。
/// 表で使う文脈の組は、どれもここに名前がある（テストで見張る）
pub fn scope_name(contexts: &[Option<&str>]) -> Option<&'static str> {
    let names: [(&[Option<&str>], &'static str); 10] = [
        (INPUT_ONLY, zz_core::text!("Text fields")),
        (LISTS, zz_core::text!("Lists")),
        (FIND_FIELDS, zz_core::text!("Find Bar fields")),
        (FIND_BAR, zz_core::text!("Find Bar")),
        (COMMAND_LINE, zz_core::text!("Vim command line")),
        (TABLE, zz_core::text!("Table view")),
        (PREVIEW, zz_core::text!("Markdown preview")),
        (FILTER, zz_core::text!("Filter Bar")),
        (SORT, zz_core::text!("Sort Bar")),
        (RECORD_FIELD, zz_core::text!("Record field input")),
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
/// Markdown のプレビューで受ける、選んだ文字のコピーとすべてを選ぶのキー
const PREVIEW_TAKES_SELECTION_KEYS: &str = zz_core::text!(
    "The preview has no focused text field, so the editor's own shortcuts would not work there"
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
    "Up and down in lists. Inside a list this wins over Ctrl-P (go to file) on Linux"
);
/// 入力欄のやり直す（Linux の Ctrl-Shift-Z。macOS の Cmd-Shift-Z はエディタも割り当てる）
const TEXT_FIELD_REDO: &str = zz_core::text!(
    "On Linux the editor binds only Ctrl-Y to redo in text fields. Ctrl-Shift-Z redoes there too, as it does in the text"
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
pub fn commands() -> Vec<CommandRow> {
    vec![
        // MARK: アプリとタブ
        command(CommandId::Quit, Quit)
            .key(PrimaryOrSuper("q"))
            .menu(MenuGroup::AppQuit, zz_core::text!("Quit zz")),
        command(CommandId::NewTab, NewTab)
            .key(PrimaryOrSuper("t"))
            .palette(
                PaletteGroup::Workspace,
                "workspace: new tab",
                zz_core::text!("New Tab"),
                &["untitled"],
            )
            .menu(MenuGroup::FileOpen, zz_core::text!("New Tab")),
        command(CommandId::OpenFile, OpenFile)
            .key(PrimaryOrSuper("o"))
            .palette(
                PaletteGroup::Workspace,
                "workspace: open file",
                zz_core::text!("Open File"),
                &[],
            )
            .menu(MenuGroup::FileOpen, zz_core::text!("Open…")),
        command(CommandId::ToggleCommandPalette, ToggleCommandPalette)
            .key(PrimaryOrSuper("shift-p"))
            .menu(MenuGroup::ViewPickers, zz_core::text!("Command Palette"))
            .body_menu(
                BodyMenuGroup::Palette,
                zz_core::text!("Command Palette…"),
                BodyMenuState::Plain,
            )
            .table_menu(
                TableMenuGroup::Palette,
                zz_core::text!("Command Palette…"),
                TableMenuState::Plain,
            ),
        command(CommandId::GoToFile, GoToFile)
            .key(PrimaryOrSuper("p"))
            .palette(
                PaletteGroup::Workspace,
                "palette: go to file",
                zz_core::text!("Go to File"),
                &["find file open recent"],
            )
            .menu(MenuGroup::ViewPickers, zz_core::text!("Go to File…")),
        // 既定のショートカットは付けない（開くのは Shift 2 回と `<Leader><Space>`。`[keys.shortcuts]` で付けられる）
        command(CommandId::ToggleSearchEverywhere, ToggleSearchEverywhere).palette(
            PaletteGroup::Workspace,
            "palette: search everywhere",
            zz_core::text!("Search Everywhere"),
            &["all files commands anything"],
        ),
        command(CommandId::SelectTheme, SelectTheme)
            .palette(
                PaletteGroup::Workspace,
                "palette: select theme",
                zz_core::text!("Select Theme"),
                &["color scheme"],
            )
            .menu(MenuGroup::ViewPickers, zz_core::text!("Select Theme…")),
        // キーもメニューも付けない（初めての起動で自動で出る。聞き直すときだけ、パレットから）
        command(CommandId::RunSetup, RunSetup).palette(
            PaletteGroup::Workspace,
            "zz: setup",
            zz_core::text!("Setup"),
            &["welcome first run language keys vim theme initial"],
        ),
        command(CommandId::OpenSettings, OpenSettings)
            .key(PrimaryOrSuper(","))
            .palette(
                PaletteGroup::Workspace,
                "zz: open settings",
                zz_core::text!("Open Settings File"),
                &["config preferences"],
            )
            .menu(MenuGroup::AppSettings, zz_core::text!("Settings…")),
        command(CommandId::OpenLog, OpenLog).palette(
            PaletteGroup::Workspace,
            "zz: open log",
            zz_core::text!("Open Log"),
            &["debug performance report telemetry"],
        ),
        // 受けるのはタブの画面（本文か表にフォーカスがあるときだけ開く）
        command(CommandId::ToggleKeyGuide, ToggleKeyGuide)
            .key(Exact("f1"))
            .menu(MenuGroup::Help, zz_core::text!("Key Guide")),
        // 受けるのはウインドウ（Linux だけ。macOS は OS のメニューバーがあり、ボタンもない）。
        // F10 は Linux のアプリでメニューを開くキー
        command(CommandId::OpenAppMenu, OpenAppMenu)
            .key(Linux("f10"))
            .about(zz_core::text!("Open Menu")),
        command(CommandId::ShowKeys, ShowKeys)
            .palette(
                PaletteGroup::Workspace,
                "zz: show keys",
                zz_core::text!("Keys"),
                &["keybindings shortcuts keymap vim cheat sheet help"],
            )
            .menu(MenuGroup::Help, zz_core::text!("Keys")),
        // 1 か月使ったあとに、使っていない機能を見つける。入口はパレットだけ（キー・メニュー・`<Leader>` は付けない）
        command(CommandId::ShowUsage, ShowUsage).palette(
            PaletteGroup::Workspace,
            "zz: show usage",
            zz_core::text!("Usage"),
            &["counts statistics unused commands keys"],
        ),
        // 打った入力を、流し直せる場面としてファイルに残す（不具合の報告に添える）。入口はパレットだけ
        command(CommandId::RecordScene, crate::actions::RecordScene).palette(
            PaletteGroup::Workspace,
            "zz: record a scene",
            zz_core::text!("Record a Scene"),
            &["record input keys replay reproduce bug report macro"],
        ),
        command(CommandId::StopRecording, crate::actions::StopRecording).palette(
            PaletteGroup::Workspace,
            "zz: stop recording",
            zz_core::text!("Stop Recording"),
            &["record scene end finish save"],
        ),
        // 端末から zz を開く `zz` コマンドを入れる（macOS。Linux はパッケージが入れている）。入口はパレットだけ
        command(
            CommandId::InstallShellCommand,
            crate::actions::InstallShellCommand,
        )
        .palette(
            PaletteGroup::Workspace,
            "zz: install shell command",
            zz_core::text!("Install Shell Command"),
            &["cli path terminal"],
        ),
        command(CommandId::OpenThemesFolder, OpenThemesFolder)
            .palette(
                PaletteGroup::Workspace,
                "zz: open themes folder",
                zz_core::text!("Open Themes Folder"),
                &["color scheme plugin jsonc"],
            )
            .menu(MenuGroup::AppSettings, zz_core::text!("Open Themes Folder")),
        command(CommandId::OpenSyntaxFolder, OpenSyntaxFolder)
            .palette(
                PaletteGroup::Workspace,
                "zz: open syntax folder",
                zz_core::text!("Open Syntax Folder"),
                &["language highlight plugin toml"],
            )
            .menu(MenuGroup::AppSettings, zz_core::text!("Open Syntax Folder")),
        command(CommandId::CloseTab, CloseTab)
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
        command(CommandId::CloseOtherTabs, CloseOtherTabs)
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
        command(CommandId::CloseTabsToRight, CloseTabsToRight)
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
        command(CommandId::ReopenClosedTab, ReopenClosedTab)
            .key(PrimaryOrSuper("shift-t"))
            .palette(
                PaletteGroup::Workspace,
                "tab: reopen closed",
                zz_core::text!("Reopen Closed Tab"),
                &[],
            )
            .menu(MenuGroup::FileClose, zz_core::text!("Reopen Closed Tab"))
            .tab_menu(
                TabMenuGroup::Close,
                zz_core::text!("Reopen Closed Tab"),
                Plain,
            ),
        command(CommandId::NextTab, NextTab)
            .key(PrimaryOrSuper("shift-]"))
            .key(Exact("ctrl-tab"))
            .palette(
                PaletteGroup::Workspace,
                "tab: next",
                zz_core::text!("Next Tab"),
                &[],
            )
            .menu(MenuGroup::TabMove, zz_core::text!("Next Tab")),
        command(CommandId::PreviousTab, PreviousTab)
            .key(PrimaryOrSuper("shift-["))
            .key(Exact("ctrl-shift-tab"))
            .palette(
                PaletteGroup::Workspace,
                "tab: previous",
                zz_core::text!("Previous Tab"),
                &[],
            )
            .menu(MenuGroup::TabMove, zz_core::text!("Previous Tab")),
        command(CommandId::SelectTab1, SelectTab1)
            .key(PrimaryOrSuper("1"))
            .about(zz_core::text!("Select Tab 1")),
        command(CommandId::SelectTab2, SelectTab2)
            .key(PrimaryOrSuper("2"))
            .about(zz_core::text!("Select Tab 2")),
        command(CommandId::SelectTab3, SelectTab3)
            .key(PrimaryOrSuper("3"))
            .about(zz_core::text!("Select Tab 3")),
        command(CommandId::SelectTab4, SelectTab4)
            .key(PrimaryOrSuper("4"))
            .about(zz_core::text!("Select Tab 4")),
        command(CommandId::SelectTab5, SelectTab5)
            .key(PrimaryOrSuper("5"))
            .about(zz_core::text!("Select Tab 5")),
        command(CommandId::SelectTab6, SelectTab6)
            .key(PrimaryOrSuper("6"))
            .about(zz_core::text!("Select Tab 6")),
        command(CommandId::SelectTab7, SelectTab7)
            .key(PrimaryOrSuper("7"))
            .about(zz_core::text!("Select Tab 7")),
        command(CommandId::SelectTab8, SelectTab8)
            .key(PrimaryOrSuper("8"))
            .about(zz_core::text!("Select Tab 8")),
        command(CommandId::SelectLastTab, SelectLastTab)
            .key(PrimaryOrSuper("9"))
            .about(zz_core::text!("Select Last Tab")),
        // ピン留めは VS Code の Cmd-K Shift-Enter のような 2 打鍵にしない（zz のショートカットはどれも 1 打鍵で、
        // 前置きのキーを作ると、そのキーだけのときに次のキーを待って遅れる）
        command(CommandId::TogglePin, TogglePin)
            .key_in_because(
                GLOBAL,
                PrimaryOrSuper("alt-p"),
                zz_core::text!(
                    "Not two strokes like VS Code's Cmd-K Shift-Enter: every zz shortcut is one stroke, so no key waits for a next one"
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
        command(CommandId::CycleTabStyle, CycleTabStyle).palette(
            PaletteGroup::Workspace,
            "tab bar: cycle style",
            zz_core::text!("Cycle Tab Bar Style"),
            &["full flexible minimal shorten names width"],
        ),
        command(CommandId::ToggleVim, ToggleVim)
            .key(ViewToggle("v"))
            .palette(
                PaletteGroup::Workspace,
                "vim: toggle",
                zz_core::text!("Toggle Vim"),
                &[],
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Vim")),
        // MARK: ファイル
        command(CommandId::Save, Save)
            .key(PrimaryOrSuper("s"))
            .palette(
                PaletteGroup::Document,
                "file: save",
                zz_core::text!("Save"),
                &["write"],
            )
            .menu(MenuGroup::FileSave, zz_core::text!("Save")),
        command(CommandId::SaveAs, SaveAs)
            .key(PrimaryOrSuper("shift-s"))
            .palette(
                PaletteGroup::Document,
                "file: save as",
                zz_core::text!("Save As"),
                &[],
            )
            .menu(MenuGroup::FileSave, zz_core::text!("Save As…")),
        // 保存の前に、ほかで書き換えられていて止めたときの抜け道（Vim の `:w!` `:e!` を、Vim を使わなくても）。
        // 名前は、止めたときの知らせ（Core の `DocumentNotice::ChangedOnDisk`）と合わせる
        command(CommandId::SaveOverwriting, SaveOverwriting).palette(
            PaletteGroup::Document,
            "file: save overwriting",
            zz_core::text!("Save (Overwrite Other Changes)"),
            &["write force changed on disk w!"],
        ),
        command(CommandId::ReloadFile, ReloadFile).palette(
            PaletteGroup::Document,
            "file: reload",
            zz_core::text!("Reload File"),
            &["revert discard changes disk e!"],
        ),
        command(CommandId::CopyPath, CopyPath)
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
        command(CommandId::RevealInFileManager, RevealInFileManager)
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
        command(CommandId::OpenFind, OpenFind)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("f"))
            .palette(
                PaletteGroup::Document,
                "find: open",
                zz_core::text!("Find"),
                &["search"],
            )
            .menu(MenuGroup::EditFind, zz_core::text!("Find"))
            .body_menu(
                BodyMenuGroup::Find,
                zz_core::text!("Find"),
                BodyMenuState::Plain,
            ),
        // 置換は検索の別名: 検索と同じバーを開いて、検索の欄にフォーカスする（macOS は Cmd-Option-F、Linux は Ctrl-H）
        command(CommandId::OpenReplace, OpenReplace)
            .key_in(
                GLOBAL_AND_INPUT,
                PerOs {
                    macos: "cmd-alt-f",
                    linux: "ctrl-h",
                },
            )
            .palette(
                PaletteGroup::Document,
                "find: replace",
                zz_core::text!("Replace"),
                &[],
            )
            .menu(MenuGroup::EditFind, zz_core::text!("Replace"))
            .body_menu(
                BodyMenuGroup::Find,
                zz_core::text!("Replace"),
                BodyMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::FindNext, FindNext)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("g"))
            .about(zz_core::text!("Find Next")),
        command(CommandId::FindPrevious, FindPrevious)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("shift-g"))
            .about(zz_core::text!("Find Previous")),
        command(CommandId::UseSelectionForFind, UseSelectionForFind)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("e"))
            .about(zz_core::text!("Use Selection for Find")),
        // 検索・置換バーの入力欄で、検索の欄と置換の欄の間をめぐる（欄は 2 つなので、Shift-Tab と同じくもう一方の欄へ）
        command(CommandId::FocusNextFindField, FocusNextFindField)
            .key_in(FIND_FIELDS, Exact("tab"))
            .about(zz_core::text!("Next Field of the Find Bar")),
        command(CommandId::FocusPreviousFindField, FocusPreviousFindField)
            .key_in(FIND_FIELDS, Exact("shift-tab"))
            .about(zz_core::text!("Previous Field of the Find Bar")),
        command(CommandId::CloseFind, CloseFind)
            .key_in(FIND_BAR, Exact("escape"))
            .about(zz_core::text!("Close the Find Bar")),
        // MARK: 編集（エディタコンポーネントの Action）
        // 表表示（CSV / TSV）では、セルを書いているとき以外はエディタコンポーネントにフォーカスがないので、
        // エディタコンポーネントのショートカットが効かない。メニューバーのない環境でも使えるよう表でも受ける
        command(CommandId::Undo, Undo)
            .key_in_because(TABLE, Primary("z"), TABLE_TAKES_EDIT_KEYS)
            .palette(
                PaletteGroup::Document,
                "edit: undo",
                zz_core::text!("Undo"),
                &["history"],
            )
            .menu_os(MenuGroup::EditUndo, zz_core::text!("Undo"), OsAction::Undo)
            .body_menu(
                BodyMenuGroup::Undo,
                zz_core::text!("Undo"),
                BodyMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::Redo, Redo)
            .key_in_because(TABLE, Primary("shift-z"), TABLE_TAKES_EDIT_KEYS)
            .key_in_because(INPUT_ONLY, Primary("shift-z"), TEXT_FIELD_REDO)
            .palette(
                PaletteGroup::Document,
                "edit: redo",
                zz_core::text!("Redo"),
                &["history"],
            )
            .menu_os(MenuGroup::EditUndo, zz_core::text!("Redo"), OsAction::Redo)
            .body_menu(
                BodyMenuGroup::Undo,
                zz_core::text!("Redo"),
                BodyMenuState::DisabledWhenReadOnly,
            ),
        // コピー・貼り付け・カット。macOS の Cmd-C / X / V も、エディタコンポーネントは自分の文脈（`Input`）に
        // しか割り当てないので文脈なしにも割り当てる（Vim は Cmd 付きのキーを取らない。Linux の Ctrl-C などは
        // Vim のキーなので割り当てない）。macOS のメニューバーは文脈なしの最初のキーを出すので、Cmd を先にする。
        // Ctrl-Insert などは、エディタにフォーカスがないとき（Vim の Normal・Visual など）にも届くよう文脈なしにも
        command(CommandId::Cut, Cut)
            .key_in_because(GLOBAL, MacOs("cmd-x"), CMD_CLIPBOARD_EVERYWHERE)
            .key_in_because(GLOBAL_AND_INPUT, Exact("shift-delete"), INSERT_KEY_CLIPBOARD)
            .key_in_because(TABLE, Primary("x"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Cut"),
                OsAction::Cut,
            )
            .body_menu(
                BodyMenuGroup::Clipboard,
                zz_core::text!("Cut"),
                BodyMenuState::DisabledWhenReadOnly,
            )
            .table_menu(
                TableMenuGroup::Copy,
                zz_core::text!("Cut"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::Copy, Copy)
            .key_in_because(GLOBAL, MacOs("cmd-c"), CMD_CLIPBOARD_EVERYWHERE)
            .key_in_because(GLOBAL_AND_INPUT, Exact("ctrl-insert"), INSERT_KEY_CLIPBOARD)
            .key_in_because(TABLE, Primary("c"), TABLE_TAKES_EDIT_KEYS)
            .key_in_because(PREVIEW, Primary("c"), PREVIEW_TAKES_SELECTION_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Copy"),
                OsAction::Copy,
            )
            .body_menu(
                BodyMenuGroup::Clipboard,
                zz_core::text!("Copy"),
                BodyMenuState::Plain,
            )
            .table_menu(
                TableMenuGroup::Copy,
                zz_core::text!("Copy"),
                TableMenuState::Plain,
            ),
        command(CommandId::Paste, Paste)
            .key_in_because(GLOBAL, MacOs("cmd-v"), CMD_CLIPBOARD_EVERYWHERE)
            .key_in_because(GLOBAL_AND_INPUT, Exact("shift-insert"), INSERT_KEY_CLIPBOARD)
            .key_in_because(TABLE, Primary("v"), TABLE_TAKES_EDIT_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Paste"),
                OsAction::Paste,
            )
            .body_menu(
                BodyMenuGroup::Clipboard,
                zz_core::text!("Paste"),
                BodyMenuState::DisabledWhenReadOnly,
            )
            .table_menu(
                TableMenuGroup::Paste,
                zz_core::text!("Paste"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::SelectAll, SelectAll)
            .key_in_because(TABLE, Primary("a"), TABLE_TAKES_EDIT_KEYS)
            .key_in_because(PREVIEW, Primary("a"), PREVIEW_TAKES_SELECTION_KEYS)
            .menu_os(
                MenuGroup::EditClipboard,
                zz_core::text!("Select All"),
                OsAction::SelectAll,
            )
            .body_menu(
                BodyMenuGroup::Clipboard,
                zz_core::text!("Select All"),
                BodyMenuState::Plain,
            ),
        command(CommandId::SelectNextOccurrence, SelectNextOccurrence)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("d"))
            .palette(
                PaletteGroup::Document,
                "edit: select next occurrence",
                zz_core::text!("Select Next Occurrence"),
                &["multi cursor"],
            )
            .menu(
                MenuGroup::EditClipboard,
                zz_core::text!("Select Next Occurrence"),
            ),
        // JSON の整形（パレットからだけ呼ぶ。タブの言語によらず、テキストの全体を置き直す）
        command(CommandId::FormatJson, FormatJson).palette(
            PaletteGroup::Document,
            "edit: format json",
            zz_core::text!("Format JSON"),
            &["pretty print indent beautify jsonl jsonc"],
        ),
        command(CommandId::CompactJson, CompactJson).palette(
            PaletteGroup::Document,
            "edit: compact json",
            zz_core::text!("Compact JSON"),
            &["minify one line jsonl jsonc"],
        ),
        // 変更箇所の印の変更を戻す（パレットからだけ呼ぶ。カーソルの行の変更を、比べる相手の中身に戻す）
        command(CommandId::RevertChange, RevertChange).palette(
            PaletteGroup::Document,
            "edit: revert this change",
            zz_core::text!("Revert This Change"),
            &["undo discard restore hunk git checkout reset"],
        ),
        // 固定長のレコードの項目の入力欄（パレットと `<Leader>e` から開く。キーは付けない）。取りやめは入力欄の中の
        // Escape（Vim のコマンドラインと同じ形）
        command(CommandId::EditRecordField, EditRecordField).palette(
            PaletteGroup::Document,
            "records: edit field",
            zz_core::text!("Edit Record Field"),
            &["fixed width column value"],
        ),
        command(CommandId::CancelRecordFieldEdit, CancelRecordFieldEdit)
            .key_in(RECORD_FIELD, Exact("escape"))
            .key_in(RECORD_FIELD, Exact("ctrl-["))
            .about(zz_core::text!("Close the Record Field Input")),
        // MARK: 表示の切り替え（パレットからは、Action ではなくタブの付帯情報に渡す）
        command(CommandId::ToggleSoftWrap, ToggleSoftWrap)
            .key(ViewToggle("w"))
            .palette_runs(
                PaletteGroup::Document,
                "edit: toggle soft wrap",
                zz_core::text!("Toggle Soft Wrap"),
                &[],
                PaletteRun::Document(DocumentEvent::SetOption(VimOption::Wrap, vim::Toggle::Flip)),
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Soft Wrap")),
        command(CommandId::ToggleLineNumbers, ToggleLineNumbers)
            .key(ViewToggle("l"))
            .palette_runs(
                PaletteGroup::Document,
                "edit: toggle line numbers",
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
        command(CommandId::ToggleInvisibles, ToggleInvisibles)
            .key(ViewToggle("i"))
            .palette_runs(
                PaletteGroup::Document,
                "edit: toggle invisibles",
                zz_core::text!("Toggle Invisibles"),
                &["whitespace list"],
                PaletteRun::Document(DocumentEvent::SetOption(
                    VimOption::Invisibles,
                    vim::Toggle::Flip,
                )),
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Invisibles")),
        command(CommandId::ToggleHighlight, ToggleHighlight)
            .palette_runs(
                PaletteGroup::Document,
                "edit: toggle syntax highlighting",
                zz_core::text!("Toggle Syntax Highlighting"),
                &["color"],
                PaletteRun::Document(DocumentEvent::SetOption(
                    VimOption::Highlight,
                    vim::Toggle::Flip,
                )),
            )
            .menu(
                MenuGroup::ViewToggles,
                zz_core::text!("Toggle Syntax Highlighting"),
            ),
        command(CommandId::ToggleFieldMasking, ToggleFieldMasking)
            .palette_runs(
                PaletteGroup::Document,
                "edit: toggle field masking",
                zz_core::text!("Toggle Field Masking"),
                &["mask sensitive hide show records"],
                PaletteRun::Document(DocumentEvent::SetOption(VimOption::Mask, vim::Toggle::Flip)),
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Toggle Field Masking")),
        command(CommandId::ToggleReadOnly, ToggleReadOnly)
            .palette_runs(
                PaletteGroup::Document,
                "edit: toggle read only",
                zz_core::text!("Toggle Read-Only"),
                &["lock"],
                PaletteRun::Document(DocumentEvent::ToggleReadOnly),
            )
            .menu(MenuGroup::FileReadOnly, zz_core::text!("Toggle Read-Only")),
        // MARK: Markdown のプレビュー（Markdown でないタブでは、知らせるだけ）
        command(CommandId::TogglePreview, TogglePreview)
            .key(ViewToggle("m"))
            .palette(
                PaletteGroup::Document,
                "markdown: toggle preview",
                zz_core::text!("Toggle Markdown Preview"),
                &["md render view"],
            )
            .menu(
                MenuGroup::ViewToggles,
                zz_core::text!("Toggle Markdown Preview"),
            ),
        // MARK: 表（CSV / TSV）
        command(CommandId::ToggleTable, ToggleTable)
            .key(ViewToggle("t"))
            .palette(
                PaletteGroup::Table,
                "table: toggle",
                zz_core::text!("Toggle Table View (CSV / TSV)"),
                &["csv tsv grid spreadsheet"],
            )
            .menu(
                MenuGroup::ViewToggles,
                zz_core::text!("Toggle Table View (CSV / TSV)"),
            )
            .table_menu(
                TableMenuGroup::View,
                zz_core::text!("Show as Text View"),
                TableMenuState::Plain,
            ),
        command(CommandId::InsertRowAbove, InsertRowAbove)
            .palette(
                PaletteGroup::Table,
                "table: insert row above",
                zz_core::text!("Table: Insert Row Above"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Rows,
                zz_core::text!("Insert Row Above"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::InsertRowBelow, InsertRowBelow)
            .palette(
                PaletteGroup::Table,
                "table: insert row below",
                zz_core::text!("Table: Insert Row Below"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Rows,
                zz_core::text!("Insert Row Below"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::DeleteRows, DeleteRows)
            .palette(
                PaletteGroup::Table,
                "table: delete rows",
                zz_core::text!("Table: Delete Rows"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Rows,
                zz_core::text!("Delete Rows"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::InsertColumnLeft, InsertColumnLeft)
            .palette(
                PaletteGroup::Table,
                "table: insert column left",
                zz_core::text!("Table: Insert Column Left"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Columns,
                zz_core::text!("Insert Column Left"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::InsertColumnRight, InsertColumnRight)
            .palette(
                PaletteGroup::Table,
                "table: insert column right",
                zz_core::text!("Table: Insert Column Right"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Columns,
                zz_core::text!("Insert Column Right"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::DeleteColumns, DeleteColumns)
            .palette(
                PaletteGroup::Table,
                "table: delete columns",
                zz_core::text!("Table: Delete Columns"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Columns,
                zz_core::text!("Delete Columns"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        // 絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
        command(CommandId::OpenFilter, OpenFilter)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("shift-f"))
            .palette(
                PaletteGroup::Table,
                "table: filter rows",
                zz_core::text!("Table: Filter Rows"),
                TABLE_KEYWORDS,
            )
            .menu(MenuGroup::ViewToggles, zz_core::text!("Filter Bar"))
            .table_menu(
                TableMenuGroup::Filter,
                zz_core::text!("Filter…"),
                TableMenuState::Plain,
            ),
        command(CommandId::FilterByCellValue, FilterByCellValue)
            .palette(
                PaletteGroup::Table,
                "table: filter by cell value",
                zz_core::text!("Table: Filter by Cell Value"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::FilterByCell,
                zz_core::text!("Filter by This Cell's Value"),
                TableMenuState::Plain,
            ),
        command(CommandId::ClearFilter, ClearFilter)
            .key_in(FILTER, Exact("escape"))
            .palette(
                PaletteGroup::Table,
                "table: clear filter",
                zz_core::text!("Table: Clear Filter"),
                TABLE_KEYWORDS,
            )
            .table_menu(
                TableMenuGroup::Filter,
                zz_core::text!("Clear Filter"),
                TableMenuState::DisabledWithoutFilter,
            ),
        // 並べ替えのパネル（列ごとの並べ替えは、パレットでは値で増える項目として並べる）
        command(CommandId::OpenSort, OpenSort)
            .palette(
                PaletteGroup::Table,
                "table: sort",
                zz_core::text!("Table: Sort…"),
                &["csv tsv table grid sort order multiple columns keys"],
            )
            .table_menu(
                TableMenuGroup::Sort,
                zz_core::text!("Sort…"),
                TableMenuState::DisabledWhenReadOnly,
            ),
        command(CommandId::CloseSort, CloseSort)
            .key_in(SORT, Exact("escape"))
            .about(zz_core::text!("Close the Sort Bar")),
        command(CommandId::CopyAsMarkdown, CopyAsMarkdown)
            .palette(
                PaletteGroup::Table,
                "table: copy as markdown",
                zz_core::text!("Table: Copy as Markdown"),
                &["csv tsv table grid clipboard md"],
            )
            .table_menu(
                TableMenuGroup::CopyAs,
                zz_core::text!("Copy as Markdown"),
                TableMenuState::Plain,
            ),
        command(CommandId::UseThisRowAsHeader, UseThisRowAsHeader)
            .palette(
                PaletteGroup::Table,
                "table: use this row as header",
                zz_core::text!("Table: Use This Row as Header"),
                &["csv tsv table grid heading title first row"],
            )
            .table_menu(
                TableMenuGroup::HeaderRow,
                zz_core::text!("Use This Row as Header"),
                TableMenuState::DisabledOnHeaderRow,
            ),
        command(CommandId::NoHeaderRow, NoHeaderRow)
            .palette(
                PaletteGroup::Table,
                "table: no header row",
                zz_core::text!("Table: No Header Row"),
                &["csv tsv table grid heading title headerless"],
            )
            .table_menu(
                TableMenuGroup::NoHeaderRow,
                zz_core::text!("No Header Row"),
                TableMenuState::DisabledWithoutHeaderRow,
            ),
        command(CommandId::FreezeColumns, FreezeColumns)
            .palette(
                PaletteGroup::Table,
                "table: freeze columns up to here",
                zz_core::text!("Table: Freeze Columns up to Here"),
                &["csv tsv table grid pin lock fix left keep scroll"],
            )
            .table_menu(
                TableMenuGroup::FreezeColumns,
                zz_core::text!("Freeze Columns up to Here"),
                TableMenuState::Plain,
            ),
        command(CommandId::UnfreezeColumns, UnfreezeColumns)
            .palette(
                PaletteGroup::Table,
                "table: unfreeze columns",
                zz_core::text!("Table: Unfreeze Columns"),
                &["csv tsv table grid unpin unlock"],
            )
            .table_menu(
                TableMenuGroup::UnfreezeColumns,
                zz_core::text!("Unfreeze Columns"),
                TableMenuState::DisabledWithoutFrozenColumns,
            ),
        command(CommandId::FitColumnWidths, FitColumnWidths).palette(
            PaletteGroup::Table,
            "table: fit column widths",
            zz_core::text!("Table: Fit Column Widths"),
            &["csv tsv table grid autofit auto size resize content"],
        ),
        command(CommandId::ResetColumnWidths, ResetColumnWidths).palette(
            PaletteGroup::Table,
            "table: reset column widths",
            zz_core::text!("Table: Reset Column Widths"),
            &["csv tsv table grid default size resize"],
        ),
        // MARK: 比べる（パレットからは、Action ではなく選んでいるタブを直に比べる。ほかのタブと比べるものは
        // パレットでは値で増える項目として並べる）
        command(CommandId::CompareWithSaved, CompareWithSaved)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with saved",
                zz_core::text!("Compare: Saved File"),
                &["diff"],
                PaletteRun::Compare(Compare::Saved),
            )
            .menu(MenuGroup::FileCompare, zz_core::text!("With Saved File")),
        command(CommandId::CompareWithHead, CompareWithHead)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with head",
                zz_core::text!("Compare: Last Commit (HEAD)"),
                &["diff"],
                PaletteRun::Compare(Compare::Head),
            )
            .menu(
                MenuGroup::FileCompare,
                zz_core::text!("With Last Commit (HEAD)"),
            ),
        command(CommandId::CompareWithClipboard, CompareWithClipboard)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with clipboard",
                zz_core::text!("Compare: Clipboard"),
                &["diff"],
                PaletteRun::Compare(Compare::Clipboard),
            )
            .menu(MenuGroup::FileCompare, zz_core::text!("With Clipboard")),
        command(CommandId::CompareWithFile, CompareWithFile)
            .palette_runs(
                PaletteGroup::Compare,
                "diff: compare with file",
                zz_core::text!("Compare: Choose File"),
                &["diff"],
                PaletteRun::Compare(Compare::File),
            )
            .menu(MenuGroup::FileCompare, zz_core::text!("With File…")),
        // MARK: 差分のタブ
        command(CommandId::ToggleDiffLayout, ToggleDiffLayout)
            .palette(
                PaletteGroup::Diff,
                "diff: toggle split / unified",
                zz_core::text!("Diff: Toggle Unified / Split"),
                &["compare"],
            )
            .menu(MenuGroup::ViewDiff, zz_core::text!("Diff: Unified / Split")),
        command(CommandId::ToggleDiffScope, ToggleDiffScope)
            .palette(
                PaletteGroup::Diff,
                "diff: toggle changes only / all lines",
                zz_core::text!("Diff: Toggle Changes Only / All Lines"),
                &["compare"],
            )
            .menu(
                MenuGroup::ViewDiff,
                zz_core::text!("Diff: Changes Only / All Lines"),
            ),
        command(CommandId::NextDiffChange, NextDiffChange)
            .palette(
                PaletteGroup::Changes,
                "diff: next change",
                zz_core::text!("Next Change"),
                &["compare ]c"],
            )
            .menu(MenuGroup::ViewDiff, zz_core::text!("Next Change")),
        command(CommandId::PreviousDiffChange, PreviousDiffChange)
            .palette(
                PaletteGroup::Changes,
                "diff: previous change",
                zz_core::text!("Previous Change"),
                &["compare [c"],
            )
            .menu(MenuGroup::ViewDiff, zz_core::text!("Previous Change")),
        // MARK: Vim のコマンドライン
        command(CommandId::CancelCommandLine, CancelCommandLine)
            .key_in(COMMAND_LINE, Exact("escape"))
            .key_in(COMMAND_LINE, Exact("ctrl-["))
            .about(zz_core::text!("Close the Vim Command Line")),
        // MARK: 一覧と入力欄のキー
        // 一覧で Ctrl-N / Ctrl-P で上下に選ぶ。Linux の Ctrl-P（ファイルの検索）より後ろに置き、一覧の中ではこちらを効かせる
        command(CommandId::ListSelectDown, SelectDown)
            .key_in_because(LISTS, Exact("ctrl-n"), LIST_UP_DOWN)
            .about(zz_core::text!("Next Item in the List")),
        command(CommandId::ListSelectUp, SelectUp)
            .key_in_because(LISTS, Exact("ctrl-p"), LIST_UP_DOWN)
            .about(zz_core::text!("Previous Item in the List")),
        // macOS の文字入力で使える Emacs 風のキー（エディタコンポーネントが持つ Ctrl-A / Ctrl-E のほか）。
        // Linux の Ctrl は Cmd の代わりのショートカットに使うので割り当てない
        command(CommandId::InputDeleteToEndOfLine, DeleteToEndOfLine)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-k"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Delete to the End of the Line")),
        command(CommandId::InputDelete, Delete)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-d"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Delete the Next Character")),
        command(CommandId::InputBackspace, Backspace)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-h"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Delete the Previous Character")),
        command(CommandId::InputMoveRight, MoveRight)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-f"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Right")),
        command(CommandId::InputMoveLeft, MoveLeft)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-b"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Left")),
        command(CommandId::InputMoveDown, MoveDown)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-n"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Down")),
        command(CommandId::InputMoveUp, MoveUp)
            .key_in_because(INPUT_ONLY, MacOs("ctrl-p"), MACOS_TEXT_FIELD_KEYS)
            .about(zz_core::text!("Move Up")),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// どの識別子（[`CommandId::ALL`]）も表にちょうど 1 回ずつ出る（識別子を足して表に書き忘れる・
    /// 同じ識別子を 2 行に書くと見つかる。ID の形と重なりは Core の `command` が見る）
    #[test]
    fn every_command_id_appears_once() {
        let mut counts: BTreeMap<CommandId, usize> =
            CommandId::ALL.iter().map(|&id| (id, 0)).collect();
        for command in commands() {
            *counts.entry(command.id).or_default() += 1;
        }
        let wrong: Vec<String> = counts
            .into_iter()
            .filter(|&(_, count)| count != 1)
            .map(|(id, count)| format!("{}: {count} 回", id.as_str()))
            .collect();
        assert_eq!(wrong, Vec::<String>::new());
    }

    /// パレット・メニューバー・タブの右クリックメニューに出すものには名前がある。パレットの名前は
    /// `分類: すること` で、分類は ID と同じ（ID の `_` は空白）
    #[test]
    fn every_place_has_a_name_and_palette_names_share_the_id_category() {
        let mut problems = Vec::new();
        for command in commands() {
            if let Some(item) = &command.palette {
                let id = command.id.as_str();
                let category = id.split('.').next().map(|c| c.replace('_', " "));
                let named = item.name.split_once(": ").is_some_and(|(head, rest)| {
                    Some(head.to_string()) == category && !rest.is_empty()
                });
                if !named || item.label.is_empty() {
                    problems.push(format!("パレット: {id} {:?} {:?}", item.name, item.label));
                }
            }
            let menu_labels = [
                command.menu.as_ref().map(|place| place.label),
                command.tab_menu.as_ref().map(|place| place.label),
                command.body_menu.as_ref().map(|place| place.label),
                command.table_menu.as_ref().map(|place| place.label),
            ];
            if menu_labels.contains(&Some("")) {
                problems.push(format!("メニュー: {}", command.id.as_str()));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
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
                        command.id.as_str(),
                        binding.contexts
                    ));
                }
                if let Basis::Chosen(reason) = binding.basis
                    && reason.trim().is_empty()
                {
                    problems.push(format!("理由: {}", command.id.as_str()));
                }
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }

    /// 理由を書いたキーの抜き取り（コメントにあった理由を、台帳に出る形に移したもの）
    #[test]
    fn keys_chosen_by_zz_carry_their_reason() {
        let chosen = |id: CommandId| {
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
        assert_eq!(chosen(CommandId::TogglePin), Some(1));
        // macOS の Cmd-C・Ctrl-Insert・表・プレビュー
        assert_eq!(chosen(CommandId::Copy), Some(4));
        assert_eq!(chosen(CommandId::ListSelectUp), Some(1));
        assert_eq!(chosen(CommandId::InputMoveUp), Some(1));
        assert_eq!(chosen(CommandId::Save), Some(0));
    }

    /// 使用回数で数えないのは、受け口が上流のコンポーネントにある 15 行（編集の 6 つ・一覧の上下・入力欄のキー 7 つ）
    /// だけ。どの行も名前を持って表に渡る
    #[test]
    fn usage_does_not_count_the_rows_handled_upstream() {
        let not_counted: Vec<&str> = usage_commands()
            .iter()
            .filter(|command| command.counting == Counting::NotCounted)
            .map(|command| command.id.as_str())
            .collect();
        assert_eq!(
            not_counted,
            [
                "edit.undo",
                "edit.redo",
                "edit.cut",
                "edit.copy",
                "edit.paste",
                "edit.select_all",
                "list.select_down",
                "list.select_up",
                "input.delete_to_end_of_line",
                "input.delete",
                "input.backspace",
                "input.move_right",
                "input.move_left",
                "input.move_down",
                "input.move_up",
            ]
        );
        let commands = usage_commands();
        assert_eq!(commands.len(), CommandId::ALL.len());
        let unnamed: Vec<&str> = commands
            .iter()
            .filter(|command| command.label.is_none())
            .map(|command| command.id.as_str())
            .collect();
        assert_eq!(unnamed, Vec::<&str>::new());
        let show = commands
            .iter()
            .find(|command| command.id == CommandId::ShowUsage);
        assert_eq!(show.and_then(|command| command.label), Some("Usage"));
    }

    /// 同じ Action を 2 つのコマンドに書かない（Action からコマンドが 1 つに決まる）
    #[test]
    fn each_action_belongs_to_one_command() {
        let mut seen = BTreeMap::new();
        let mut problems = Vec::new();
        for command in commands() {
            let action = command.action.name();
            if let Some(previous) = seen.insert(action, command.id) {
                problems.push(format!(
                    "{action}: {} / {}",
                    previous.as_str(),
                    command.id.as_str()
                ));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }
}
