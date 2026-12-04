//! コマンドパレットに並べる操作。
//!
//! メニューバーのない Linux のデスクトップでも困らないよう、すべての操作をここから呼べるようにする。
//! 項目は「名前・日本語の名前・探すための語・すること」のデータで、選ばれたものを Workspace が実行する。
//! 名前は Zed にならって `分類: すること`（`editor: toggle soft wrap`）の小文字の英語にし、主に出す。
//! 日本語の名前は右に添えて出し、日本語でも探せるようにする。
//! Action を項目に直接付けないのは、パレットから送るとタブの中（検索バーなど）まで届かないから。

use std::path::PathBuf;

use gpui_kit::Action;
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::encoding::{FileMode, LineEnding, TextEncoding};
use zz_core::transform::text_transform::TextTransform;
use zz_core::vim::{Toggle, VimOption};

use zz_core::app::tabs::DocumentId;

use crate::diff_view::{ToggleDiffLayout, ToggleDiffScope};
use crate::document_view::{
    DeleteColumns, DeleteRows, FileAction, FilterByCell, HideFilter, InsertColumnLeft,
    InsertColumnRight, InsertRowAbove, InsertRowBelow, SelectNextOccurrence, ShowAi, ShowFilter,
    ShowFind, ShowReplace, ToggleTable, sort_items,
};
use crate::workspace::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CopyPath, NewTab, NextTab, OpenFile, OpenSettings,
    PreviousTab, RevealInFileManager, Save, SaveAs, SelectTheme, ToggleFileFinder, TogglePin,
    ToggleVim,
};

/// パレットで選ばれたときにすること
pub enum Run {
    /// 選んでいるタブにフォーカスを戻してから送る
    Action(Box<dyn Action>),
    /// 選んでいるタブの付帯情報に渡す
    Document(DocumentEvent),
    /// 選んでいるタブの選択範囲に生成・変換をかける
    Transform(TextTransform),
    /// 選んでいるタブを比べて差分ビューアを開く
    Compare(Compare),
    /// 選んでいるタブのファイルに触れる操作（アクセス権・開き直し）
    File(FileAction),
    /// このファイルをタブで開く（最近使ったファイル）
    Open(PathBuf),
}

/// 選んでいるタブと比べるもの（変更前として左 / 上に出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    /// 保存されているファイル
    Saved,
    Clipboard,
    /// 選んだファイル
    File,
    /// ほかのタブ
    Tab(DocumentId),
}

pub struct Entry {
    /// 日本語の名前（名前に添えて出す。探すときにも一致させる）
    pub label: String,
    /// 主に出す名前（`分類: すること`）
    pub english: String,
    /// 名前に出てこないが、探すときに一致させる語
    pub keywords: Vec<&'static str>,
    pub run: Run,
}

impl Entry {
    /// 探すときに一致させる語（日本語の名前を含む）
    pub fn search_terms(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(self.label.clone()).chain(self.keywords.iter().map(ToString::to_string))
    }
}

fn entry(label: impl Into<String>, english: impl Into<String>, run: Run) -> Entry {
    Entry {
        label: label.into(),
        english: english.into(),
        keywords: Vec::new(),
        run,
    }
}

fn action(label: &str, english: &str, action: impl Action) -> Entry {
    entry(label, english, Run::Action(Box::new(action)))
}

fn document(label: impl Into<String>, english: impl Into<String>, event: DocumentEvent) -> Entry {
    entry(label, english, Run::Document(event))
}

impl Entry {
    fn with_keywords(mut self, keywords: &[&'static str]) -> Self {
        self.keywords = keywords.to_vec();
        self
    }
}

/// パレットに並べる操作（並べる順）。`others` は比べる相手にできるほかのタブ（ID と名前）
/// `recent` は最近使ったファイル（新しい順）
pub fn entries(others: &[(DocumentId, String)], recent: &[PathBuf]) -> Vec<Entry> {
    let mut entries = vec![
        action("新しいタブ", "workspace: new tab", NewTab).with_keywords(&["scratch"]),
        action("ファイルを開く", "workspace: open file", OpenFile),
        action("ファイルを検索", "file finder: toggle", ToggleFileFinder)
            .with_keywords(&["find file open recent"]),
        action("テーマを選ぶ", "theme selector: toggle", SelectTheme)
            .with_keywords(&["color scheme"]),
        action("設定ファイルを開く", "zz: open settings", OpenSettings)
            .with_keywords(&["config preferences"]),
        action("保存", "workspace: save", Save).with_keywords(&["write"]),
        action("名前を付けて保存", "workspace: save as", SaveAs),
        action("タブを閉じる", "tab: close", CloseTab),
        action("ほかのタブを閉じる", "tab: close others", CloseOtherTabs),
        action(
            "右のタブを閉じる",
            "tab: close to the right",
            CloseTabsToRight,
        ),
        action("次のタブ", "tab: next", NextTab),
        action("前のタブ", "tab: previous", PreviousTab),
        action("タブのピン留めを切り替え", "tab: toggle pin", TogglePin),
        action("パスをコピー", "file: copy path", CopyPath),
        action(
            "ファイルマネージャ（Finder）で表示",
            "file: reveal in file manager",
            RevealInFileManager,
        )
        .with_keywords(&["finder"]),
        action("検索", "search: find", ShowFind).with_keywords(&["search"]),
        action("置換", "search: replace", ShowReplace),
        action(
            "次の同じ語を選ぶ",
            "editor: select next occurrence",
            SelectNextOccurrence,
        )
        .with_keywords(&["multi cursor"]),
        action("AI に頼む", "ai: ask", ShowAi).with_keywords(&["claude"]),
        action("Vim を切り替え", "vim: toggle", ToggleVim),
        document(
            "折り返しを切り替え",
            "editor: toggle soft wrap",
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
        ),
        document(
            "行番号を切り替え",
            "editor: toggle line numbers",
            DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Flip),
        ),
        document(
            "不可視文字を切り替え",
            "editor: toggle invisibles",
            DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
        )
        .with_keywords(&["whitespace list"]),
        document(
            "読み取り専用を切り替え",
            "editor: toggle read only",
            DocumentEvent::ToggleReadOnly,
        )
        .with_keywords(&["lock"]),
    ];
    entries.extend(table_entries());
    entries.extend(recent.iter().map(|path| {
        let shown = crate::paths::abbreviate_home(path);
        entry(
            format!("最近使ったファイル: {shown}"),
            format!("recent: {shown}"),
            Run::Open(path.clone()),
        )
    }));
    entries.extend(compare_entries(others));
    entries.extend(TextTransform::ALL.map(|transform| {
        let (verb, category) = match transform {
            TextTransform::Generate(_) => ("生成", "generate"),
            TextTransform::Convert(_) => ("変換", "convert"),
        };
        entry(
            format!("{verb}: {}", transform.title()),
            format!("{}: {}", category, transform.english_title().to_lowercase()),
            Run::Transform(transform),
        )
        .with_keywords(&["generate convert transform"])
    }));
    entries.extend(file_entries());
    entries
}

/// CSV / TSV の表表示
fn table_entries() -> Vec<Entry> {
    let keywords = &["csv tsv table grid"];
    let mut entries = vec![
        action(
            "表 / 色分けしたテキストを切り替え（CSV / TSV）",
            "table: toggle",
            ToggleTable,
        )
        .with_keywords(&["csv tsv grid spreadsheet"]),
        action(
            "表: 上に行を挿入",
            "table: insert row above",
            InsertRowAbove,
        )
        .with_keywords(keywords),
        action(
            "表: 下に行を挿入",
            "table: insert row below",
            InsertRowBelow,
        )
        .with_keywords(keywords),
        action("表: 行を削除", "table: delete rows", DeleteRows).with_keywords(keywords),
        action(
            "表: 左に列を挿入",
            "table: insert column left",
            InsertColumnLeft,
        )
        .with_keywords(keywords),
        action(
            "表: 右に列を挿入",
            "table: insert column right",
            InsertColumnRight,
        )
        .with_keywords(keywords),
        action("表: 列を削除", "table: delete columns", DeleteColumns).with_keywords(keywords),
        action("表: 絞り込み", "table: filter rows", ShowFilter).with_keywords(keywords),
        action(
            "表: このセルの値で絞り込み",
            "table: filter by cell value",
            FilterByCell,
        )
        .with_keywords(keywords),
        action("表: 絞り込みを解除", "table: clear filter", HideFilter).with_keywords(keywords),
    ];
    entries.extend(
        sort_items()
            .into_iter()
            .flatten()
            .map(|(label, english, action)| {
                entry(
                    format!("表: この列で並べ替え（{label}）"),
                    format!("table: sort {}", english.to_lowercase()),
                    Run::Action(action),
                )
                .with_keywords(&["csv tsv table grid sort order"])
            }),
    );
    entries
}

/// 比較と差分ビューア
fn compare_entries(others: &[(DocumentId, String)]) -> Vec<Entry> {
    let compare = |label: String, english: String, with| {
        entry(label, english, Run::Compare(with)).with_keywords(&["diff"])
    };
    let mut entries = Vec::new();
    entries.extend([
        compare(
            "比較: 保存されているファイル".into(),
            "diff: compare with saved".into(),
            Compare::Saved,
        ),
        compare(
            "比較: クリップボード".into(),
            "diff: compare with clipboard".into(),
            Compare::Clipboard,
        ),
        compare(
            "比較: ファイルを選ぶ".into(),
            "diff: compare with file".into(),
            Compare::File,
        ),
    ]);
    entries.extend(others.iter().map(|(id, title)| {
        compare(
            format!("比較: タブ「{title}」"),
            format!("diff: compare with tab \"{title}\""),
            Compare::Tab(*id),
        )
    }));
    entries.extend([
        action(
            "差分: 上下 / 左右を切り替え",
            "diff: toggle split / unified",
            ToggleDiffLayout,
        ),
        action(
            "差分: 変更箇所だけ / 全行を切り替え",
            "diff: toggle changes only / all lines",
            ToggleDiffScope,
        ),
    ]);
    entries
}

/// 文字コード・アクセス権・改行コード・言語
fn file_entries() -> Vec<Entry> {
    let mut entries: Vec<Entry> = TextEncoding::ALL
        .map(|encoding| {
            let name = encoding.display_name();
            document(
                format!("保存する文字コード: {name}"),
                format!("encoding: save as {name}"),
                DocumentEvent::SetEncoding(encoding),
            )
            .with_keywords(&["charset"])
        })
        .into();
    entries.extend(TextEncoding::ALL.map(|encoding| {
        let name = encoding.display_name();
        entry(
            format!("文字コードを指定して開き直す: {name}"),
            format!("encoding: reopen as {name}"),
            Run::File(FileAction::Reopen(encoding)),
        )
        .with_keywords(&["charset"])
    }));
    entries.push(
        entry(
            "実行できるかを切り替え",
            "permissions: toggle executable",
            Run::File(FileAction::ToggleExecutable),
        )
        .with_keywords(&["chmod permission mode"]),
    );
    entries.extend(FileMode::PRESETS.map(|mode| {
        entry(
            format!("アクセス権: {}  {}", mode.octal(), mode.symbolic()),
            format!("permissions: set {}", mode.octal()),
            Run::File(FileAction::SetMode(mode)),
        )
        .with_keywords(&["chmod mode"])
    }));
    entries.extend(LineEnding::ALL.map(|line_ending| {
        let name = line_ending.display_name();
        document(
            format!("保存する改行コード: {name}"),
            format!("line ending: save as {name}"),
            DocumentEvent::SetLineEnding(line_ending),
        )
        .with_keywords(&["eol newline"])
    }));
    entries.extend(LanguageChoice::all().into_iter().map(|choice| {
        let name = choice.label();
        document(
            format!("言語: {name}"),
            format!("language: {name}"),
            DocumentEvent::Choose(choice),
        )
        .with_keywords(&["syntax mode"])
    }));
    entries
}
