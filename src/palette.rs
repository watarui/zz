//! コマンドパレットに並べる操作。
//!
//! メニューバーのない Linux のデスクトップでも困らないよう、すべての操作をここから呼べるようにする。
//! 項目は「名前・日本語の名前・探すための語・すること」のデータで、パレット（[`crate::palette_view`]）が
//! 選ばれた項目の「すること」（[`Run`]）をイベントで返し、Workspace が実行する。
//! 名前が決まった文の項目は、Core の `ex_catalog` と同じく定数の表（[`WORKSPACE`] など）に並べる。
//! 値で増える項目（並べ替え・ほかのタブ・文字コード・アクセス権・改行コード・言語）は、その値の一覧から作る。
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

use crate::actions::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CopyPath, NewTab, NextDiffChange, NextTab,
    OpenFile, OpenLog, OpenSettings, OpenSyntaxFolder, OpenThemesFolder, PreviousDiffChange,
    PreviousTab, ReopenClosedTab, RevealInFileManager, Save, SaveAs, SelectTheme, ToggleDiffLayout,
    ToggleDiffScope, ToggleFileFinder, TogglePin, ToggleVim,
};
use crate::document_view::{
    CopyAsMarkdown, DeleteColumns, DeleteRows, FileAction, FilterByCell, FitColumnWidths,
    HideFilter, InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, NoHeaderRow,
    ResetColumnWidths, SelectNextOccurrence, ShowAi, ShowFilter, ShowFind, ShowReplace, ShowSort,
    ToggleTable, UseRowAsHeader, sort_items,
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

    fn with_keywords(mut self, keywords: &[&'static str]) -> Self {
        self.keywords.extend_from_slice(keywords);
        self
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

/// パレットを開いたときに選んでいたタブ。そのタブで効く操作だけを並べる
/// （選んでも何も起きない行を見せない。Zed のパレットも、今の場所で効く操作だけを出す）
#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    /// 文書のタブ。`others` は比べる相手にできるほかの文書のタブ（ID と名前）
    Document { others: &'a [(DocumentId, String)] },
    /// 差分のタブ
    Diff,
}

/// パレットに並べる操作（並べる順）。どのタブでも効く操作を先に、選んでいるタブの操作をあとに並べる。
/// 名前が決まった文の項目は表（[`WORKSPACE`] など）から、値で増える項目（並べ替え・ほかのタブ・文字コードなど）は
/// その値の一覧から作る
///
/// 最近使ったファイルは並べない（ファイルの検索で探せる）
pub fn entries(scope: Scope<'_>) -> Vec<Entry> {
    let mut entries = fixed(WORKSPACE);
    match scope {
        Scope::Document { others } => {
            entries.extend(fixed(DOCUMENT));
            entries.extend(fixed(TABLE));
            entries.extend(sort_entries());
            entries.extend(fixed(COMPARE));
            entries.extend(compare_tab_entries(others));
            entries.extend(file_entries());
        }
        Scope::Diff => entries.extend(fixed(DIFF)),
    }
    entries
}

// MARK: 名前が決まった文の項目（表）

/// 名前が決まった文の項目（表の 1 行。Core の `ex_catalog` の `ExEntry` と同じく、データで並べる）
struct Item {
    /// 名前（英語の決まった文。今の言語に訳して名前に添えて出し、日本語の名前でも探せる）
    label: &'static str,
    /// 主に出す名前（`分類: すること`）
    english: &'static str,
    /// 名前に出てこないが、探すときに一致させる語
    keywords: &'static [&'static str],
    /// 選ばれたときにすること
    run: Fixed,
}

/// 表の項目のすること。[`Run`] は Action を箱で持つので定数にできない。Action は作る関数で持ち、
/// 一覧を作るときに作る
enum Fixed {
    Action(fn() -> Box<dyn Action>),
    Document(DocumentEvent),
    Compare(Compare),
}

/// 既定の値の Action を箱にする（表に `boxed::<NewTab>` と書く）
fn boxed<A: Action + Default>() -> Box<dyn Action> {
    Box::new(A::default())
}

const fn action(
    label: &'static str,
    english: &'static str,
    keywords: &'static [&'static str],
    action: fn() -> Box<dyn Action>,
) -> Item {
    Item {
        label,
        english,
        keywords,
        run: Fixed::Action(action),
    }
}

const fn document(
    label: &'static str,
    english: &'static str,
    keywords: &'static [&'static str],
    event: DocumentEvent,
) -> Item {
    Item {
        label,
        english,
        keywords,
        run: Fixed::Document(event),
    }
}

const fn compare(label: &'static str, english: &'static str, with: Compare) -> Item {
    Item {
        label,
        english,
        keywords: &["diff"],
        run: Fixed::Compare(with),
    }
}

impl Item {
    fn entry(&self) -> Entry {
        let run = match &self.run {
            Fixed::Action(make) => Run::Action(make()),
            Fixed::Document(event) => Run::Document(event.clone()),
            Fixed::Compare(with) => Run::Compare(*with),
        };
        entry(t(self.label), self.english, run).with_keywords(self.keywords)
    }
}

fn fixed(items: &[Item]) -> Vec<Entry> {
    items.iter().map(Item::entry).collect()
}

/// どのタブでも効く操作（タブ・設定・アプリ）
const WORKSPACE: &[Item] = &[
    action(
        zz_core::text!("New Tab"),
        "workspace: new tab",
        &["scratch"],
        boxed::<NewTab>,
    ),
    action(
        zz_core::text!("New AI Chat"),
        "ai: new chat",
        &["claude"],
        boxed::<crate::actions::NewChat>,
    ),
    action(
        zz_core::text!("Open File"),
        "workspace: open file",
        &[],
        boxed::<OpenFile>,
    ),
    action(
        zz_core::text!("Find File"),
        "file finder: toggle",
        &["find file open recent"],
        boxed::<ToggleFileFinder>,
    ),
    action(
        zz_core::text!("Select Theme"),
        "theme selector: toggle",
        &["color scheme"],
        boxed::<SelectTheme>,
    ),
    action(
        zz_core::text!("Open Settings File"),
        "zz: open settings",
        &["config preferences"],
        boxed::<OpenSettings>,
    ),
    action(
        zz_core::text!("Open Log"),
        "zz: open log",
        &["debug performance report telemetry"],
        boxed::<OpenLog>,
    ),
    action(
        zz_core::text!("Open Themes Folder"),
        "zz: open themes folder",
        &["color scheme plugin jsonc"],
        boxed::<OpenThemesFolder>,
    ),
    action(
        zz_core::text!("Open Syntax Folder"),
        "zz: open syntax folder",
        &["language highlight plugin toml"],
        boxed::<OpenSyntaxFolder>,
    ),
    action(
        zz_core::text!("Close Tab"),
        "tab: close",
        &[],
        boxed::<CloseTab>,
    ),
    action(
        zz_core::text!("Close Other Tabs"),
        "tab: close others",
        &[],
        boxed::<CloseOtherTabs>,
    ),
    action(
        zz_core::text!("Close Tabs to the Right"),
        "tab: close to the right",
        &[],
        boxed::<CloseTabsToRight>,
    ),
    action(
        zz_core::text!("Reopen Closed Tab"),
        "tab: reopen closed",
        &[],
        boxed::<ReopenClosedTab>,
    ),
    action(
        zz_core::text!("Next Tab"),
        "tab: next",
        &[],
        boxed::<NextTab>,
    ),
    action(
        zz_core::text!("Previous Tab"),
        "tab: previous",
        &[],
        boxed::<PreviousTab>,
    ),
    action(
        zz_core::text!("Toggle Tab Pin"),
        "tab: toggle pin",
        &[],
        boxed::<TogglePin>,
    ),
    action(
        zz_core::text!("Cycle Tab Bar Style"),
        "tab bar: cycle style",
        &["full flexible minimal shorten names width"],
        boxed::<crate::actions::CycleTabStyle>,
    ),
    action(
        zz_core::text!("Toggle Vim"),
        "vim: toggle",
        &[],
        boxed::<ToggleVim>,
    ),
];

/// 文書のタブで効く操作（保存・ファイルの場所・検索・AI・表示の切り替え）
const DOCUMENT: &[Item] = &[
    action(
        zz_core::text!("Save"),
        "workspace: save",
        &["write"],
        boxed::<Save>,
    ),
    action(
        zz_core::text!("Save As"),
        "workspace: save as",
        &[],
        boxed::<SaveAs>,
    ),
    action(
        zz_core::text!("Copy Path"),
        "file: copy path",
        &[],
        boxed::<CopyPath>,
    ),
    action(
        zz_core::text!("Reveal in File Manager (Finder)"),
        "file: reveal in file manager",
        &["finder"],
        boxed::<RevealInFileManager>,
    ),
    action(
        zz_core::text!("Find"),
        "search: find",
        &["search"],
        boxed::<ShowFind>,
    ),
    action(
        zz_core::text!("Replace"),
        "search: replace",
        &[],
        boxed::<ShowReplace>,
    ),
    action(
        zz_core::text!("Select Next Occurrence"),
        "editor: select next occurrence",
        &["multi cursor"],
        boxed::<SelectNextOccurrence>,
    ),
    action(
        zz_core::text!("Ask AI"),
        "ai: ask",
        &["claude"],
        boxed::<ShowAi>,
    ),
    action(
        zz_core::text!("Send AI Chat"),
        "ai: send chat",
        &["claude"],
        boxed::<crate::document_view::SendChat>,
    ),
    action(
        zz_core::text!("Stop AI Chat"),
        "ai: stop chat",
        &["claude", "cancel"],
        boxed::<crate::document_view::StopChat>,
    ),
    document(
        zz_core::text!("Toggle Soft Wrap"),
        "editor: toggle soft wrap",
        &[],
        DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
    ),
    document(
        zz_core::text!("Toggle Line Numbers"),
        "editor: toggle line numbers",
        &[],
        DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Flip),
    ),
    document(
        zz_core::text!("Toggle Invisibles"),
        "editor: toggle invisibles",
        &["whitespace list"],
        DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
    ),
    document(
        zz_core::text!("Toggle Read-Only"),
        "editor: toggle read only",
        &["lock"],
        DocumentEvent::ToggleReadOnly,
    ),
];

/// 表の操作で探すときに一致させる語
const TABLE_KEYWORDS: &[&str] = &["csv tsv table grid"];

/// CSV / TSV の表表示（並べ替えは [`sort_entries`]）
const TABLE: &[Item] = &[
    action(
        zz_core::text!("Toggle Table / Colored Text (CSV / TSV)"),
        "table: toggle",
        &["csv tsv grid spreadsheet"],
        boxed::<ToggleTable>,
    ),
    action(
        zz_core::text!("Table: Insert Row Above"),
        "table: insert row above",
        TABLE_KEYWORDS,
        boxed::<InsertRowAbove>,
    ),
    action(
        zz_core::text!("Table: Insert Row Below"),
        "table: insert row below",
        TABLE_KEYWORDS,
        boxed::<InsertRowBelow>,
    ),
    action(
        zz_core::text!("Table: Delete Rows"),
        "table: delete rows",
        TABLE_KEYWORDS,
        boxed::<DeleteRows>,
    ),
    action(
        zz_core::text!("Table: Insert Column Left"),
        "table: insert column left",
        TABLE_KEYWORDS,
        boxed::<InsertColumnLeft>,
    ),
    action(
        zz_core::text!("Table: Insert Column Right"),
        "table: insert column right",
        TABLE_KEYWORDS,
        boxed::<InsertColumnRight>,
    ),
    action(
        zz_core::text!("Table: Delete Columns"),
        "table: delete columns",
        TABLE_KEYWORDS,
        boxed::<DeleteColumns>,
    ),
    action(
        zz_core::text!("Table: Filter Rows"),
        "table: filter rows",
        TABLE_KEYWORDS,
        boxed::<ShowFilter>,
    ),
    action(
        zz_core::text!("Table: Filter by Cell Value"),
        "table: filter by cell value",
        TABLE_KEYWORDS,
        boxed::<FilterByCell>,
    ),
    action(
        zz_core::text!("Table: Clear Filter"),
        "table: clear filter",
        TABLE_KEYWORDS,
        boxed::<HideFilter>,
    ),
    action(
        zz_core::text!("Table: Sort…"),
        "table: sort",
        &["csv tsv table grid sort order multiple columns keys"],
        boxed::<ShowSort>,
    ),
    action(
        zz_core::text!("Table: Copy as Markdown"),
        "table: copy as markdown",
        &["csv tsv table grid clipboard md"],
        boxed::<CopyAsMarkdown>,
    ),
    action(
        zz_core::text!("Table: Use This Row as Header"),
        "table: use this row as header",
        &["csv tsv table grid heading title freeze pin first row"],
        boxed::<UseRowAsHeader>,
    ),
    action(
        zz_core::text!("Table: No Header Row"),
        "table: no header row",
        &["csv tsv table grid heading title unfreeze unpin headerless"],
        boxed::<NoHeaderRow>,
    ),
    action(
        zz_core::text!("Table: Fit Column Widths"),
        "table: fit column widths",
        &["csv tsv table grid autofit auto size resize content"],
        boxed::<FitColumnWidths>,
    ),
    action(
        zz_core::text!("Table: Reset Column Widths"),
        "table: reset column widths",
        &["csv tsv table grid default size resize"],
        boxed::<ResetColumnWidths>,
    ),
];

/// 選んでいる文書を比べて差分のタブを開く（ほかのタブと比べるものは [`compare_tab_entries`]）
const COMPARE: &[Item] = &[
    compare(
        zz_core::text!("Compare: Saved File"),
        "diff: compare with saved",
        Compare::Saved,
    ),
    compare(
        zz_core::text!("Compare: Last Commit (HEAD)"),
        "git: compare with HEAD",
        Compare::Head,
    ),
    compare(
        zz_core::text!("Compare: Clipboard"),
        "diff: compare with clipboard",
        Compare::Clipboard,
    ),
    compare(
        zz_core::text!("Compare: Choose File"),
        "diff: compare with file",
        Compare::File,
    ),
];

/// 差分のタブで効く操作（見せ方の切り替え）
const DIFF: &[Item] = &[
    action(
        zz_core::text!("Diff: Toggle Unified / Split"),
        "diff: toggle split / unified",
        &[],
        boxed::<ToggleDiffLayout>,
    ),
    action(
        zz_core::text!("Diff: Toggle Changes Only / All Lines"),
        "diff: toggle changes only / all lines",
        &[],
        boxed::<ToggleDiffScope>,
    ),
    action(
        zz_core::text!("Diff: Next Change"),
        "diff: next change",
        &["]c"],
        boxed::<NextDiffChange>,
    ),
    action(
        zz_core::text!("Diff: Previous Change"),
        "diff: previous change",
        &["[c"],
        boxed::<PreviousDiffChange>,
    ),
];

// MARK: 値で増える項目

/// 表の並べ替え（表のメニューと同じ一覧から）
fn sort_entries() -> impl Iterator<Item = Entry> {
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
        })
}

/// ほかのタブと比べる
fn compare_tab_entries(others: &[(DocumentId, String)]) -> impl Iterator<Item = Entry> + '_ {
    others.iter().map(|(id, title)| {
        entry(
            tf!("Compare: Tab \"{}\"", title),
            format!("diff: compare with tab \"{title}\""),
            Run::Compare(Compare::Tab(*id)),
        )
        .with_keywords(&["diff"])
    })
}

/// 文字コード・アクセス権・改行コード・言語
fn file_entries() -> Vec<Entry> {
    let mut entries: Vec<Entry> = TextEncoding::ALL
        .map(|encoding| {
            let name = encoding.display_name();
            entry(
                tf!("Save with Encoding: {}", name),
                format!("encoding: save as {name}"),
                Run::Document(DocumentEvent::SetEncoding(encoding)),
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
        entry(
            tf!("Save with Line Ending: {}", name),
            format!("line ending: save as {name}"),
            Run::Document(DocumentEvent::SetLineEnding(line_ending)),
        )
        .with_keywords(&["eol newline"])
    }));
    let languages = crate::languages::current();
    entries.extend(LanguageChoice::all(&languages).into_iter().map(|choice| {
        // 英語の名前でも探せるよう、訳すのは日本語の側だけ
        let name = choice.label();
        let shown = crate::languages::label(&choice);
        entry(
            tf!("Language: {}", shown),
            format!("language: {name}"),
            Run::Document(DocumentEvent::Choose(choice)),
        )
        .with_keywords(&["syntax mode"])
    }));
    entries
}

#[cfg(test)]
mod listing_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// どのタブでも、主に出す名前と今の言語の名前は項目ごとに違う（同じ名前の行が 2 つ並ばない）
    #[test]
    fn names_are_unique_in_every_scope() {
        let others = [(DocumentId::new(1), "memo".to_string())];
        for scope in [Scope::Document { others: &others }, Scope::Diff] {
            let entries = entries(scope);
            let english: std::collections::BTreeSet<_> =
                entries.iter().map(|entry| entry.english.as_str()).collect();
            let labels: std::collections::BTreeSet<_> =
                entries.iter().map(|entry| entry.label.as_str()).collect();
            assert_eq!(english.len(), entries.len(), "{scope:?}");
            assert_eq!(labels.len(), entries.len(), "{scope:?}");
        }
    }

    /// 表の項目は、どのタブの一覧にも表のとおりの順で入る（文書のタブは表のあとに値で増える項目が続く）
    #[test]
    fn fixed_items_come_from_the_tables_in_order() {
        let names =
            |items: &[Item]| -> Vec<&str> { items.iter().map(|item| item.english).collect() };
        let shown = |scope| -> Vec<String> {
            entries(scope)
                .into_iter()
                .map(|entry| entry.english)
                .collect()
        };
        let diff = [names(WORKSPACE), names(DIFF)].concat();
        assert_eq!(shown(Scope::Diff), diff);
        let document = shown(Scope::Document { others: &[] });
        let fixed = [names(WORKSPACE), names(DOCUMENT), names(TABLE)].concat();
        assert_eq!(document[..fixed.len()], fixed);
        assert!(document.iter().any(|name| name == "git: compare with HEAD"));
    }
}
