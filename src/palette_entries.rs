//! パレット（すべてを検索・Vim の `:`）に並べる操作。
//!
//! メニューバーのない Linux のデスクトップでも困らないよう、すべての操作をここから呼べるようにする。
//! 項目は「名前・日本語の名前・探すための語・すること」のデータで、パレット（[`crate::palette_view`]）が
//! 選ばれた項目の「すること」（[`Run`]）をイベントで返し、Workspace が実行する。
//! 名前が決まった文の項目は、コマンドの表（[`crate::registry`]）の行から一覧（[`PaletteGroup`]）ごとに作る。
//! 値で増える項目（並べ替え・ほかのタブ・文字コード・アクセス権・改行コード・言語）は、その値の一覧から作る。
//! 名前は Zed にならって `分類: すること`（`edit: toggle soft wrap`）の小文字の英語にし、主に出す。
//! 日本語の名前は右に添えて出し、日本語でも探せるようにする。
//! Action を項目に直接付けないのは、パレットから送るとタブの中（検索バーなど）まで届かないから。

use crate::i18n::{t, tf};
use gpui_kit::Action;
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::command::CommandId;
use zz_core::encoding::{FileMode, LineEnding, TextEncoding};
use zz_core::i18n::{UiLanguage, translate};

use zz_core::app::tabs::TabId;

use crate::document_view::{FileOp, sort_items};
use crate::registry::{self, CommandRow, Compare, PaletteGroup, PaletteRun};

/// パレットで選ばれたときにすること
pub enum Run {
    /// 選んでいるタブにフォーカスを戻してから送る
    Action(Box<dyn Action>),
    /// 選んでいるタブの付帯情報に渡す
    Document(DocumentEvent),
    /// 選んでいるタブを比べて差分ビューアを開く
    Compare(Compare),
    /// 選んでいるタブのファイルに触れる操作（アクセス権・開き直し）
    File(FileOp),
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

pub struct Entry {
    /// コマンド（最近使った順に並べる鍵）。値で増える項目は `None`（最近使ったものとして覚えない）
    pub id: Option<CommandId>,
    /// 今の言語の名前（名前に添えて出す。探すときにも一致させる）
    pub label: String,
    /// 主に出す名前（`分類: すること`）
    pub name: String,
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

    /// あいまい検索で比べる文字列: 主に出す名前・今の言語の名前・探すための語（この順。最初が名前）
    pub fn texts(&self) -> Vec<&str> {
        let mut texts = vec![self.name.as_str(), self.label.as_str()];
        texts.extend(self.keywords.iter().copied());
        texts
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
            let japanese = translate(UiLanguage::Ja, label);
            let keywords = (japanese != label)
                .then_some(japanese)
                .into_iter()
                .collect();
            (label.to_string(), keywords)
        }
        Label::Filled(label) => (label, Vec::new()),
    };
    Entry {
        id: None,
        label,
        name: english.into(),
        keywords,
        run,
    }
}

/// パレットを開いたときに選んでいたタブ。そのタブで効く操作だけを並べる
/// （選んでも何も起きない行を見せない。Zed のパレットも、今の場所で効く操作だけを出す）
#[derive(Debug, Clone, Copy)]
pub enum PaletteGroupScope<'a> {
    /// 文書のタブ。`others` は比べる相手にできるほかの文書のタブ（ID と名前）
    Document { others: &'a [(TabId, String)] },
    /// 差分のタブ
    Diff,
}

/// パレットに並べる操作（並べる順）。どのタブでも効く操作を先に、選んでいるタブの操作をあとに並べる。
/// 名前が決まった文の項目はコマンドの表から（[`registered`]）、値で増える項目（並べ替え・ほかのタブ・
/// 文字コードなど）はその値の一覧から作る
///
/// 最近使ったファイルは並べない（ファイルの検索で探せる）
pub fn entries(scope: PaletteGroupScope<'_>) -> Vec<Entry> {
    let commands = registry::commands();
    let mut entries = registered(&commands, PaletteGroup::Workspace);
    match scope {
        PaletteGroupScope::Document { others } => {
            entries.extend(registered(&commands, PaletteGroup::Document));
            entries.extend(registered(&commands, PaletteGroup::Changes));
            entries.extend(registered(&commands, PaletteGroup::Table));
            entries.extend(sort_entries());
            entries.extend(registered(&commands, PaletteGroup::Compare));
            entries.extend(compare_tab_entries(others));
            entries.extend(file_entries());
        }
        PaletteGroupScope::Diff => {
            entries.extend(registered(&commands, PaletteGroup::Diff));
            entries.extend(registered(&commands, PaletteGroup::Changes));
        }
    }
    entries
}

// MARK: 名前が決まった文の項目（コマンドの表から）

/// コマンドの表のうち、パレットの `group` に並べるもの（表の順）
fn registered(commands: &[CommandRow], group: PaletteGroup) -> Vec<Entry> {
    commands
        .iter()
        .filter_map(|command| {
            let item = command
                .palette
                .as_ref()
                .filter(|item| item.group == group)?;
            let run = match &item.run {
                PaletteRun::Action => Run::Action(command.action.boxed_clone()),
                PaletteRun::Document(event) => Run::Document(event.clone()),
                PaletteRun::Compare(with) => Run::Compare(*with),
            };
            let mut entry = entry(t(item.label), item.name, run).with_keywords(item.keywords);
            entry.id = Some(command.id);
            Some(entry)
        })
        .collect()
}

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
fn compare_tab_entries(others: &[(TabId, String)]) -> impl Iterator<Item = Entry> + '_ {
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
            Run::File(FileOp::Reopen(encoding)),
        )
        .with_keywords(&["charset"])
    }));
    entries.push(
        entry(
            t("Toggle Executable"),
            "permissions: toggle executable",
            Run::File(FileOp::ToggleExecutable),
        )
        .with_keywords(&["chmod permission mode"]),
    );
    entries.extend(FileMode::PRESETS.map(|mode| {
        entry(
            tf!("Permissions: {}  {}", mode.octal(), mode.symbolic()),
            format!("permissions: set {}", mode.octal()),
            Run::File(FileOp::SetMode(mode)),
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
            format!("language: {}", name.to_lowercase()),
            Run::Document(DocumentEvent::Choose(choice)),
        )
        .with_keywords(&["syntax mode"])
    }));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 並んだ項目を、表の行は一覧（[`PaletteGroup`]）の名前に、値で増える項目は `(values)` にして、
    /// 続く同じものを 1 つにまとめる（一覧の中身ではなく、一覧の並びだけを見る）
    fn groups(scope: PaletteGroupScope<'_>) -> Vec<String> {
        let commands = registry::commands();
        let mut groups: Vec<String> = Vec::new();
        for entry in entries(scope) {
            let group = entry
                .id
                .and_then(|id| commands.iter().find(|command| command.id == id))
                .and_then(|command| command.palette.as_ref())
                .map_or_else(
                    || "(values)".to_string(),
                    |item| format!("{:?}", item.group),
                );
            if groups.last() != Some(&group) {
                groups.push(group);
            }
        }
        groups
    }

    /// 選んでいるタブで効く一覧だけを、どのタブでも効く操作を先にして並べる
    #[test]
    fn each_tab_lists_its_own_groups_after_the_workspace() {
        let others = [(TabId::new(1), "memo".to_string())];
        assert_eq!(
            groups(PaletteGroupScope::Document { others: &others }),
            [
                "Workspace",
                "Document",
                "Changes",
                "Table",
                "(values)",
                "Compare",
                "(values)"
            ]
        );
        assert_eq!(
            groups(PaletteGroupScope::Diff),
            ["Workspace", "Diff", "Changes"]
        );
    }

    /// 変更の間を動く項目は、文書のタブにも差分のタブにも 1 回ずつ出る
    #[test]
    fn moving_between_changes_is_listed_once_in_every_tab() {
        let others = [(TabId::new(1), "memo".to_string())];
        for scope in [
            PaletteGroupScope::Document { others: &others },
            PaletteGroupScope::Diff,
        ] {
            let entries = entries(scope);
            for id in [CommandId::NextDiffChange, CommandId::PreviousDiffChange] {
                let listed = entries.iter().filter(|entry| entry.id == Some(id)).count();
                assert_eq!(listed, 1, "{id:?} {scope:?}");
            }
        }
    }

    /// どのタブでも、主に出す名前と今の言語の名前は項目ごとに違う（同じ名前の行が 2 つ並ばない）
    #[test]
    fn names_are_unique_in_every_scope() {
        let others = [(TabId::new(1), "memo".to_string())];
        for scope in [
            PaletteGroupScope::Document { others: &others },
            PaletteGroupScope::Diff,
        ] {
            let entries = entries(scope);
            let english: std::collections::BTreeSet<_> =
                entries.iter().map(|entry| entry.name.as_str()).collect();
            let labels: std::collections::BTreeSet<_> =
                entries.iter().map(|entry| entry.label.as_str()).collect();
            assert_eq!(english.len(), entries.len(), "{scope:?}");
            assert_eq!(labels.len(), entries.len(), "{scope:?}");
        }
    }

    /// どのタブでも、項目の主に出す名前をそのまま打つと、その項目がいちばん上に来る（あいまい検索の並び）
    #[test]
    fn typing_a_whole_name_puts_that_entry_first() {
        use zz_core::app::fuzzy::{FuzzyQuery, rank};
        let others = [(TabId::new(1), "memo".to_string())];
        for scope in [
            PaletteGroupScope::Document { others: &others },
            PaletteGroupScope::Diff,
        ] {
            let entries = entries(scope);
            let texts: Vec<Vec<&str>> = entries.iter().map(Entry::texts).collect();
            let misplaced: Vec<(&str, &str)> = entries
                .iter()
                .filter_map(|entry| {
                    let top = rank(&FuzzyQuery::new(&entry.name), &texts, &[])
                        .first()?
                        .index;
                    let top = entries[top].name.as_str();
                    (top != entry.name).then_some((entry.name.as_str(), top))
                })
                .collect();
            assert_eq!(misplaced, [], "{scope:?}");
        }
    }

    /// 差分・比べるコマンドは、「diff」でも「compare」でも見つかる
    #[test]
    fn diff_commands_are_found_by_diff_and_by_compare() {
        use zz_core::app::fuzzy::{FuzzyQuery, rank};
        let others = [(TabId::new(1), "memo".to_string())];
        for scope in [
            PaletteGroupScope::Document { others: &others },
            PaletteGroupScope::Diff,
        ] {
            let entries = entries(scope);
            let texts: Vec<Vec<&str>> = entries.iter().map(Entry::texts).collect();
            let found = |query: &str| -> std::collections::BTreeSet<&str> {
                rank(&FuzzyQuery::new(query), &texts, &[])
                    .iter()
                    .map(|hit| entries[hit.index].name.as_str())
                    .collect()
            };
            let diff: Vec<&str> = entries
                .iter()
                .map(|entry| entry.name.as_str())
                .filter(|name| name.starts_with("diff:"))
                .collect();
            assert!(!diff.is_empty(), "{scope:?}");
            for query in ["diff", "compare"] {
                let found = found(query);
                let missing: Vec<&&str> =
                    diff.iter().filter(|name| !found.contains(**name)).collect();
                assert_eq!(missing, Vec::<&&str>::new(), "{query} {scope:?}");
            }
        }
    }

    /// コマンドの表でパレットに並べるとしたものは、どれもどこかのタブの一覧に出る
    /// （一覧を足したのに [`entries`] に並べ忘れると見つかる）
    #[test]
    fn every_command_for_the_palette_is_listed() {
        let shown: std::collections::BTreeSet<String> = [
            PaletteGroupScope::Document { others: &[] },
            PaletteGroupScope::Diff,
        ]
        .into_iter()
        .flat_map(entries)
        .map(|entry| entry.name)
        .collect();
        let missing: Vec<&str> = registry::commands()
            .iter()
            .filter_map(|command| command.palette.as_ref())
            .map(|item| item.name)
            .filter(|name| !shown.contains(*name))
            .collect();
        assert_eq!(missing, Vec::<&str>::new());
    }
}
