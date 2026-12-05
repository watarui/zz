//! コマンドパレットに並べる操作。
//!
//! メニューバーのない Linux のデスクトップでも困らないよう、すべての操作をここから呼べるようにする。
//! 項目は「名前・日本語の名前・探すための語・すること」のデータで、パレット（[`crate::palette_view`]）が
//! 選ばれた項目の「すること」（[`Run`]）をイベントで返し、Workspace が実行する。
//! 名前は Zed にならって `分類: すること`（`editor: toggle soft wrap`）の小文字の英語にし、主に出す。
//! 日本語の名前は右に添えて出し、日本語でも探せるようにする。
//! Action を項目に直接付けないのは、パレットから送るとタブの中（検索バーなど）まで届かないから。

use crate::i18n::{t, tf};
use gpui_kit::Action;
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::encoding::{FileMode, LineEnding, TextEncoding};
use zz_core::i18n::{Language, translate};
use zz_core::vim::{Toggle, VimOption};

use zz_core::app::tabs::DocumentId;

use crate::diff_view::{NextDiffChange, PreviousDiffChange, ToggleDiffLayout, ToggleDiffScope};
use crate::document_view::{
    DeleteColumns, DeleteRows, FileAction, FilterByCell, HideFilter, InsertColumnLeft,
    InsertColumnRight, InsertRowAbove, InsertRowBelow, SelectNextOccurrence, ShowAi, ShowFilter,
    ShowFind, ShowReplace, ToggleTable, sort_items,
};
use crate::workspace::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CopyPath, NewTab, NextTab, OpenFile, OpenLog,
    OpenSettings, OpenSyntaxFolder, OpenThemesFolder, PreviousTab, RevealInFileManager, Save,
    SaveAs, SelectTheme, ToggleFileFinder, TogglePin, ToggleVim,
};

/// パレットで選ばれたときにすること
pub enum Run {
    /// 選んでいるタブにフォーカスを戻してから送る
    Action(Box<dyn Action>),
    /// 選んでいるタブの付帯情報に渡す
    Document(DocumentEvent),
    /// 選んでいるタブを比べて差分ビューアを開く
    Compare(Compare),
    /// 選んでいるタブのファイルに触れる操作（アクセス権・開き直し）
    File(FileAction),
}

/// パレットは選ばれた項目をイベントで返すので、写しを作れるようにする（Action は `boxed_clone` で写す）
impl Clone for Run {
    fn clone(&self) -> Self {
        match self {
            Self::Action(action) => Self::Action(action.boxed_clone()),
            Self::Document(event) => Self::Document(event.clone()),
            Self::Compare(with) => Self::Compare(*with),
            Self::File(action) => Self::File(*action),
        }
    }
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

pub struct Entry {
    /// 今の言語の名前（名前に添えて出す。探すときにも一致させる）
    pub label: String,
    /// 主に出す名前（`分類: すること`）
    pub english: String,
    /// 名前に出てこないが、探すときに一致させる語（英語で使っていても日本語の名前で探せるよう、
    /// 決まった文の名前なら日本語の名前も入れる）
    pub keywords: Vec<&'static str>,
    pub run: Run,
}

impl Entry {
    /// 探すときに一致させる語（日本語の名前を含む）
    pub fn search_terms(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(self.label.clone()).chain(self.keywords.iter().map(ToString::to_string))
    }
}

/// 項目の名前。決まった文（`t("…")`）なら、今の言語にかかわらず日本語の名前でも探せる
enum Label {
    Fixed(&'static str),
    /// 値を差し込んだ文（`tf!`）。今の言語の名前だけで探す
    Filled(String),
}

impl From<&'static str> for Label {
    fn from(label: &'static str) -> Self {
        Self::Fixed(label)
    }
}

impl From<String> for Label {
    fn from(label: String) -> Self {
        Self::Filled(label)
    }
}

fn entry(label: impl Into<Label>, english: impl Into<String>, run: Run) -> Entry {
    let (label, keywords) = match label.into() {
        Label::Fixed(label) => {
            // 英語で使っているときの名前は英語の文そのものなので、対訳表から日本語の名前を引ける
            // （日本語で使っているときは、引いても同じ文が返る）
            let japanese = translate(Language::Ja, label);
            let keywords = (japanese != label)
                .then_some(japanese)
                .into_iter()
                .collect();
            (label.to_string(), keywords)
        }
        Label::Filled(label) => (label, Vec::new()),
    };
    Entry {
        label,
        english: english.into(),
        keywords,
        run,
    }
}

fn action(label: impl Into<Label>, english: &str, action: impl Action) -> Entry {
    entry(label, english, Run::Action(Box::new(action)))
}

fn document(label: impl Into<Label>, english: impl Into<String>, event: DocumentEvent) -> Entry {
    entry(label, english, Run::Document(event))
}

impl Entry {
    fn with_keywords(mut self, keywords: &[&'static str]) -> Self {
        self.keywords.extend_from_slice(keywords);
        self
    }
}

/// パレットを開いたときに選んでいたタブ。そのタブで効く操作だけを並べる
/// （選んでも何も起きない行を見せない。Zed のパレットも、今の場所で効く操作だけを出す）
#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    /// 文書のタブ。`others` は比べる相手にできるほかの文書のタブ（ID と名前）
    Document { others: &'a [(DocumentId, String)] },
    /// 差分のタブ
    Diff,
}

/// パレットに並べる操作（並べる順）。どのタブでも効く操作を先に、選んでいるタブの操作をあとに並べる
///
/// 最近使ったファイルは並べない（ファイルの検索で探せる）
pub fn entries(scope: Scope<'_>) -> Vec<Entry> {
    let mut entries = workspace_entries();
    match scope {
        Scope::Document { others } => {
            entries.extend(document_entries());
            entries.extend(table_entries());
            entries.extend(compare_entries(others));
            entries.extend(file_entries());
        }
        Scope::Diff => entries.extend(diff_entries()),
    }
    entries
}

/// どのタブでも効く操作（タブ・設定・アプリ）
fn workspace_entries() -> Vec<Entry> {
    vec![
        action(t("New Tab"), "workspace: new tab", NewTab).with_keywords(&["scratch"]),
        action(t("Open File"), "workspace: open file", OpenFile),
        action(t("Find File"), "file finder: toggle", ToggleFileFinder)
            .with_keywords(&["find file open recent"]),
        action(t("Select Theme"), "theme selector: toggle", SelectTheme)
            .with_keywords(&["color scheme"]),
        action(t("Open Settings File"), "zz: open settings", OpenSettings)
            .with_keywords(&["config preferences"]),
        action(t("Open Log"), "zz: open log", OpenLog)
            .with_keywords(&["debug performance report telemetry"]),
        action(
            t("Open Themes Folder"),
            "zz: open themes folder",
            OpenThemesFolder,
        )
        .with_keywords(&["color scheme plugin jsonc"]),
        action(
            t("Open Syntax Folder"),
            "zz: open syntax folder",
            OpenSyntaxFolder,
        )
        .with_keywords(&["language highlight plugin toml"]),
        action(t("Close Tab"), "tab: close", CloseTab),
        action(t("Close Other Tabs"), "tab: close others", CloseOtherTabs),
        action(
            t("Close Tabs to the Right"),
            "tab: close to the right",
            CloseTabsToRight,
        ),
        action(t("Next Tab"), "tab: next", NextTab),
        action(t("Previous Tab"), "tab: previous", PreviousTab),
        action(t("Toggle Tab Pin"), "tab: toggle pin", TogglePin),
        action(t("Toggle Vim"), "vim: toggle", ToggleVim),
    ]
}

/// 文書のタブで効く操作（保存・ファイルの場所・検索・AI・表示の切り替え）
fn document_entries() -> Vec<Entry> {
    vec![
        action(t("Save"), "workspace: save", Save).with_keywords(&["write"]),
        action(t("Save As"), "workspace: save as", SaveAs),
        action(t("Copy Path"), "file: copy path", CopyPath),
        action(
            t("Reveal in File Manager (Finder)"),
            "file: reveal in file manager",
            RevealInFileManager,
        )
        .with_keywords(&["finder"]),
        action(t("Find"), "search: find", ShowFind).with_keywords(&["search"]),
        action(t("Replace"), "search: replace", ShowReplace),
        action(
            t("Select Next Occurrence"),
            "editor: select next occurrence",
            SelectNextOccurrence,
        )
        .with_keywords(&["multi cursor"]),
        action(t("Ask AI"), "ai: ask", ShowAi).with_keywords(&["claude"]),
        document(
            t("Toggle Soft Wrap"),
            "editor: toggle soft wrap",
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
        ),
        document(
            t("Toggle Line Numbers"),
            "editor: toggle line numbers",
            DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Flip),
        ),
        document(
            t("Toggle Invisibles"),
            "editor: toggle invisibles",
            DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
        )
        .with_keywords(&["whitespace list"]),
        document(
            t("Toggle Read-Only"),
            "editor: toggle read only",
            DocumentEvent::ToggleReadOnly,
        )
        .with_keywords(&["lock"]),
    ]
}

/// CSV / TSV の表表示
fn table_entries() -> Vec<Entry> {
    let keywords = &["csv tsv table grid"];
    let mut entries = vec![
        action(
            t("Toggle Table / Colored Text (CSV / TSV)"),
            "table: toggle",
            ToggleTable,
        )
        .with_keywords(&["csv tsv grid spreadsheet"]),
        action(
            t("Table: Insert Row Above"),
            "table: insert row above",
            InsertRowAbove,
        )
        .with_keywords(keywords),
        action(
            t("Table: Insert Row Below"),
            "table: insert row below",
            InsertRowBelow,
        )
        .with_keywords(keywords),
        action(t("Table: Delete Rows"), "table: delete rows", DeleteRows).with_keywords(keywords),
        action(
            t("Table: Insert Column Left"),
            "table: insert column left",
            InsertColumnLeft,
        )
        .with_keywords(keywords),
        action(
            t("Table: Insert Column Right"),
            "table: insert column right",
            InsertColumnRight,
        )
        .with_keywords(keywords),
        action(
            t("Table: Delete Columns"),
            "table: delete columns",
            DeleteColumns,
        )
        .with_keywords(keywords),
        action(t("Table: Filter Rows"), "table: filter rows", ShowFilter).with_keywords(keywords),
        action(
            t("Table: Filter by Cell Value"),
            "table: filter by cell value",
            FilterByCell,
        )
        .with_keywords(keywords),
        action(t("Table: Clear Filter"), "table: clear filter", HideFilter).with_keywords(keywords),
    ];
    entries.extend(
        sort_items()
            .into_iter()
            .flatten()
            .map(|(_, english, action)| {
                entry(
                    tf!("Table: Sort by This Column ({})", t(english)),
                    format!("table: sort {}", english.to_lowercase()),
                    Run::Action(action),
                )
                .with_keywords(&["csv tsv table grid sort order"])
            }),
    );
    entries
}

/// 選んでいる文書を比べて差分のタブを開く
fn compare_entries(others: &[(DocumentId, String)]) -> Vec<Entry> {
    let compare = |label: Label, english: String, with| {
        entry(label, english, Run::Compare(with)).with_keywords(&["diff"])
    };
    let mut entries = Vec::new();
    entries.extend([
        compare(
            t("Compare: Saved File").into(),
            "diff: compare with saved".into(),
            Compare::Saved,
        ),
        compare(
            t("Compare: Last Commit (HEAD)").into(),
            "git: compare with HEAD".into(),
            Compare::Head,
        ),
        compare(
            t("Compare: Clipboard").into(),
            "diff: compare with clipboard".into(),
            Compare::Clipboard,
        ),
        compare(
            t("Compare: Choose File").into(),
            "diff: compare with file".into(),
            Compare::File,
        ),
    ]);
    entries.extend(others.iter().map(|(id, title)| {
        compare(
            tf!("Compare: Tab \"{}\"", title).into(),
            format!("diff: compare with tab \"{title}\""),
            Compare::Tab(*id),
        )
    }));
    entries
}

/// 差分のタブで効く操作（見せ方の切り替え）
fn diff_entries() -> Vec<Entry> {
    vec![
        action(
            t("Diff: Toggle Unified / Split"),
            "diff: toggle split / unified",
            ToggleDiffLayout,
        ),
        action(
            t("Diff: Toggle Changes Only / All Lines"),
            "diff: toggle changes only / all lines",
            ToggleDiffScope,
        ),
        action(t("Diff: Next Change"), "diff: next change", NextDiffChange).with_keywords(&["]c"]),
        action(
            t("Diff: Previous Change"),
            "diff: previous change",
            PreviousDiffChange,
        )
        .with_keywords(&["[c"]),
    ]
}

/// 文字コード・アクセス権・改行コード・言語
fn file_entries() -> Vec<Entry> {
    let mut entries: Vec<Entry> = TextEncoding::ALL
        .map(|encoding| {
            let name = encoding.display_name();
            document(
                tf!("Save with Encoding: {}", name),
                format!("encoding: save as {name}"),
                DocumentEvent::SetEncoding(encoding),
            )
            .with_keywords(&["charset"])
        })
        .into();
    entries.extend(TextEncoding::ALL.map(|encoding| {
        let name = encoding.display_name();
        entry(
            tf!("Reopen with Encoding: {}", name),
            format!("encoding: reopen as {name}"),
            Run::File(FileAction::Reopen(encoding)),
        )
        .with_keywords(&["charset"])
    }));
    entries.push(
        entry(
            t("Toggle Executable"),
            "permissions: toggle executable",
            Run::File(FileAction::ToggleExecutable),
        )
        .with_keywords(&["chmod permission mode"]),
    );
    entries.extend(FileMode::PRESETS.map(|mode| {
        entry(
            tf!("Permissions: {}  {}", mode.octal(), mode.symbolic()),
            format!("permissions: set {}", mode.octal()),
            Run::File(FileAction::SetMode(mode)),
        )
        .with_keywords(&["chmod mode"])
    }));
    entries.extend(LineEnding::ALL.map(|line_ending| {
        let name = line_ending.display_name();
        document(
            tf!("Save with Line Ending: {}", name),
            format!("line ending: save as {name}"),
            DocumentEvent::SetLineEnding(line_ending),
        )
        .with_keywords(&["eol newline"])
    }));
    let languages = crate::languages::current();
    entries.extend(LanguageChoice::all(&languages).into_iter().map(|choice| {
        // 英語の名前でも探せるよう、訳すのは日本語の側だけ
        let name = choice.label();
        let shown = crate::languages::label(&choice);
        document(
            tf!("Language: {}", shown),
            format!("language: {name}"),
            DocumentEvent::Choose(choice),
        )
        .with_keywords(&["syntax mode"])
    }));
    entries
}
