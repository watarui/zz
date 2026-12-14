//! すべてを検索の並べ方のテスト: 表の形の例と、どんな候補でも成り立つ決まり（proptest）。

use std::collections::{BTreeSet, HashSet};

use proptest::prelude::*;

use super::*;
use crate::app::tabs::TabId;

/// コマンドの項目（比べる文字列は名前だけ）
fn names(names: &[&'static str]) -> Vec<Vec<&'static str>> {
    names.iter().map(|name| vec![*name]).collect()
}

fn tab(name: &'static str) -> FileItem<'static> {
    FileItem {
        origin: FileOrigin::OpenTab,
        texts: vec![name],
    }
}

fn recent_file(name: &'static str) -> FileItem<'static> {
    FileItem {
        origin: FileOrigin::Recent,
        texts: vec![name],
    }
}

/// 並べた行の名前（コマンドは頭に `> `）
fn name(candidates: &Candidates<'_>, row: Row) -> String {
    match row {
        Row::Command(index) => format!("> {}", candidates.commands[index][0]),
        Row::File(index) => candidates.files[index].texts[0].to_string(),
    }
}

/// `text` を打ったときに並ぶ行の名前
fn shown(candidates: &Candidates<'_>, text: &str) -> Vec<String> {
    candidates
        .list(&Query::parse(text))
        .iter()
        .map(|listed| name(candidates, listed.row))
        .collect()
}

/// 入力が空のときに並ぶ行（`段: 名前`）
fn at_rest(candidates: &Candidates<'_>, text: &str) -> Vec<String> {
    candidates
        .list(&Query::parse(text))
        .iter()
        .map(|listed| {
            let section = listed
                .section()
                .map_or_else(|| "(matched)".to_string(), |section| format!("{section:?}"));
            format!("{section}: {}", name(candidates, listed.row))
        })
        .collect()
}

fn rows(listed: &[Listed]) -> Vec<Row> {
    listed.iter().map(|listed| listed.row).collect()
}

/// 先頭の `>` だけが読み分けの印。そのあとの空白は捨てる。`:` は特別扱いしない
#[test]
fn reads_only_a_leading_greater_than() {
    let cases = [
        ("", Query::Mixed(FuzzyQuery::new(""))),
        ("tab", Query::Mixed(FuzzyQuery::new("tab"))),
        (">", Query::Commands(FuzzyQuery::new(""))),
        (">tab", Query::Commands(FuzzyQuery::new("tab"))),
        (">   tab cy", Query::Commands(FuzzyQuery::new("tab cy"))),
        (">>", Query::Commands(FuzzyQuery::new(">"))),
        // 前に空白があれば `>` もふつうの字
        (" >tab", Query::Mixed(FuzzyQuery::new(">tab"))),
        ("a>b", Query::Mixed(FuzzyQuery::new("a>b"))),
        // `:` はふつうの字（Ex コマンドは Normal の `:` から）
        (":", Query::Mixed(FuzzyQuery::new(":"))),
        (":w", Query::Mixed(FuzzyQuery::new(":w"))),
        (":>w", Query::Mixed(FuzzyQuery::new(":>w"))),
    ];
    for (text, expected) in cases {
        assert_eq!(Query::parse(text), expected, "{text:?}");
    }
}

/// 入力が空: 直前に使ったコマンド 3 つ・開いているタブ全部・最近開いたファイル 10 個の段
#[test]
fn empty_input_lists_three_sections() {
    let commands = names(&["c0", "c1", "c2", "c3", "c4"]);
    // 範囲の外（9）と 2 度目（2）は無視する
    let recent = [4, 2, 9, 2, 0, 1];
    let recent_names = [
        "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11",
    ];
    let mut files = vec![tab("a"), tab("b")];
    files.extend(recent_names.iter().map(|name| recent_file(name)));
    // 開いているタブが後ろに来ても、段は開いているタブ
    files.push(tab("c"));
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &recent,
        files: &files,
    };
    let mut expected = vec![
        "RecentCommands: > c4",
        "RecentCommands: > c2",
        "RecentCommands: > c0",
        "OpenTabs: a",
        "OpenTabs: b",
        "OpenTabs: c",
    ];
    let recent_rows: Vec<String> = recent_names[..RECENT_FILES_SHOWN]
        .iter()
        .map(|name| format!("RecentFiles: {name}"))
        .collect();
    expected.extend(recent_rows.iter().map(String::as_str));
    assert_eq!(at_rest(&candidates, ""), expected);
    // 空白だけも空
    assert_eq!(at_rest(&candidates, "  "), expected);
    let listed = candidates.list(&Query::parse(""));
    assert!(listed.iter().all(|listed| listed.positions().is_empty()));
    let used: Vec<bool> = listed.iter().map(Listed::recently_used).collect();
    assert_eq!(used[..4], [true, true, true, false]);
    assert_eq!(used.iter().filter(|used| **used).count(), 3);
}

/// 候補が足りなければ、ある分だけ（段が空でもよい）
#[test]
fn empty_input_with_few_candidates() {
    let commands = names(&["c0"]);
    let files = [recent_file("r0")];
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &[],
        files: &files,
    };
    assert_eq!(at_rest(&candidates, ""), ["RecentFiles: r0"]);
    let nothing = Candidates {
        commands: &[],
        recent_commands: &[0],
        files: &[],
    };
    assert_eq!(at_rest(&nothing, ""), Vec::<String>::new());
}

/// 開いているファイルは、最近開いたファイルの段に二重に出ない（混ぜて探しても 1 回だけ）
#[test]
fn an_open_file_is_not_listed_again_as_a_recent_file() {
    let a = PathBuf::from("/w/a.txt");
    let tabs = [
        OpenTab {
            id: TabId::new(1),
            path: Some(&a),
            title: "a.txt",
        },
        OpenTab {
            id: TabId::new(2),
            path: None,
            title: "untitled",
        },
    ];
    let recent = [
        PathBuf::from("/w/b.txt"),
        a.clone(),
        PathBuf::from("/w/b.txt"),
        PathBuf::from("/x/a.txt"),
    ];
    let found = file_candidates(&tabs, &recent);
    let files: Vec<FileItem<'_>> = found
        .iter()
        .map(|candidate| FileItem {
            origin: FileOrigin::of(&candidate.source),
            texts: vec![candidate.name.as_str()],
        })
        .collect();
    let candidates = Candidates {
        commands: &[],
        recent_commands: &[],
        files: &files,
    };
    assert_eq!(
        at_rest(&candidates, ""),
        [
            "OpenTabs: a.txt",
            "OpenTabs: untitled",
            "RecentFiles: b.txt",
            "RecentFiles: a.txt",
        ]
    );
    // 最近開いたほうの `a.txt` は別のフォルダのもの
    assert_eq!(found[3].path, Some(PathBuf::from("/x/a.txt")));
    assert_eq!(shown(&candidates, "a.txt"), ["a.txt", "a.txt"]);
    assert_eq!(
        rows(&candidates.list(&Query::parse("a.txt"))),
        [Row::File(0), Row::File(3)]
    );
}

/// 混ぜた並びで点数が同じなら: 開いているタブ → 最近開いたファイル → 最近使ったコマンド（新しい順）→
/// そのほかのコマンド（名前の短い順）。段の順は名前の長さより先に効く
#[test]
fn ties_go_open_tabs_recent_files_recent_commands_then_other_commands() {
    // どれも `memo` が頭から続けて一致して満点。名前は段の順と逆に、上ほど長くしてある
    let commands = names(&["memo: b", "memo: a long name", "memo: c", "memo: d-d"]);
    let files = [tab("memo-from-the-open-tab.md"), recent_file("memo.md")];
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &[3, 2],
        files: &files,
    };
    assert_eq!(
        shown(&candidates, "memo"),
        [
            "memo-from-the-open-tab.md",
            "memo.md",
            "> memo: d-d",
            "> memo: c",
            "> memo: b",
            "> memo: a long name",
        ]
    );
}

/// 段の順より点数が先: 点数の高いコマンドは、点数の低い開いているタブより上
#[test]
fn a_higher_score_wins_over_the_section_order() {
    let commands = names(&["memo: clear"]);
    let files = [tab("mimic.md"), recent_file("mc.md")];
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &[],
        files: &files,
    };
    // `mc.md` と `memo: clear` は満点（`c` が続くか語の頭）で、段の順。`mimic.md` は `c` が離れていて低い
    assert_eq!(
        shown(&candidates, "mc"),
        ["mc.md", "> memo: clear", "mimic.md"]
    );
}

/// `>` のあとは、最近使ったものを優先した [`fuzzy::rank`] の並び（ファイルは出ない）。入力が空なら最近使ったものに印
#[test]
fn greater_than_ranks_only_commands_with_recent_ones_first() {
    let commands = names(&[
        "tab: close to the right",
        "workspace: new tab",
        "tab bar: cycle style",
        "tab: close",
        "table: sort",
    ]);
    let recent = [2, 0];
    let files = [tab("tab.md"), recent_file("table.csv")];
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &recent,
        files: &files,
    };
    for text in ["", "tab", "tab cy", "ts", "close"] {
        let palette: Vec<Row> = fuzzy::rank(&FuzzyQuery::new(text), &commands, &recent)
            .into_iter()
            .map(|ranked| Row::Command(ranked.index))
            .collect();
        for typed in [format!(">{text}"), format!("> {text}")] {
            assert_eq!(
                rows(&candidates.list(&Query::parse(&typed))),
                palette,
                "{typed:?}"
            );
        }
    }
    // どれも満点なので、最近使ったもの（新しい順）→ 名前の短い順
    assert_eq!(
        shown(&candidates, ">tab"),
        [
            "> tab bar: cycle style",
            "> tab: close to the right",
            "> tab: close",
            "> table: sort",
            "> workspace: new tab",
        ]
    );
    let used: Vec<bool> = candidates
        .list(&Query::parse(">"))
        .iter()
        .map(Listed::recently_used)
        .collect();
    assert_eq!(used, [true, true, false, false, false]);
    assert!(
        candidates
            .list(&Query::parse(">tab"))
            .iter()
            .all(|listed| !listed.recently_used())
    );
}

/// `:` で始めても、ふつうの字として混ぜて探す（`:` を含むファイルとコマンドが出る）
#[test]
fn a_leading_colon_is_an_ordinary_character() {
    let commands = names(&["file: save", "vim: toggle"]);
    let files = [tab("notes:summary.md"), recent_file("readme.md")];
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &[],
        files: &files,
    };
    assert_eq!(
        shown(&candidates, ":s"),
        ["notes:summary.md", "> file: save"]
    );
    assert_eq!(
        shown(&candidates, ":"),
        ["notes:summary.md", "> file: save", "> vim: toggle"]
    );
}

/// 一致した文字の位置は、その候補の文字列の中の文字の境界にあり、強調する範囲は書記素で切れる
#[test]
fn positions_point_at_characters_of_the_matched_texts() {
    let commands = vec![vec!["editor: toggle soft wrap", "折り返しの切り替え"]];
    let files = [FileItem {
        origin: FileOrigin::Recent,
        texts: vec!["メモ.md", "~/書類/", "recent"],
    }];
    let candidates = Candidates {
        commands: &commands,
        recent_commands: &[],
        files: &files,
    };
    let emphasized = |text: &str| -> Vec<(Row, Vec<String>)> {
        candidates
            .list(&Query::parse(text))
            .iter()
            .map(|listed| {
                let texts = match listed.row {
                    Row::Command(index) => &candidates.commands[index],
                    Row::File(index) => &candidates.files[index].texts,
                };
                let parts = texts
                    .iter()
                    .enumerate()
                    .flat_map(|(nth, text)| {
                        fuzzy::emphasis(listed.positions(), nth, text)
                            .into_iter()
                            .map(|range| text[range].to_string())
                    })
                    .collect();
                (listed.row, parts)
            })
            .collect()
    };
    assert_eq!(
        emphasized("折り"),
        [(Row::Command(0), vec!["折り".to_string()])]
    );
    assert_eq!(
        emphasized("メモ 書類"),
        [(Row::File(0), vec!["メモ".to_string(), "書類".to_string()])]
    );
    assert_eq!(
        candidates.list(&Query::parse("メモ"))[0].positions(),
        [(0, 0), (0, "メ".len())]
    );
}

// MARK: どんな候補でも成り立つ決まり

/// 小さな文字の集まりから作る文字列（一致しやすいよう、文字の種類を絞る。`:` `>` も混ぜる）
fn text() -> impl Strategy<Value = String> {
    "[abcAB :>_折返し]{0,10}"
}

/// 候補 1 つの文字列（1〜3 個。最初が名前）
fn texts() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(text(), 1..4)
}

fn origin() -> impl Strategy<Value = FileOrigin> {
    prop_oneof![Just(FileOrigin::OpenTab), Just(FileOrigin::Recent)]
}

/// 並べる材料の持ち主（`Candidates` はこれを借りる）
#[derive(Debug, Clone)]
struct Owned {
    commands: Vec<Vec<String>>,
    recent: Vec<usize>,
    files: Vec<(FileOrigin, Vec<String>)>,
}

impl Owned {
    fn commands(&self) -> Vec<Vec<&str>> {
        self.commands
            .iter()
            .map(|texts| texts.iter().map(String::as_str).collect())
            .collect()
    }

    fn files(&self) -> Vec<FileItem<'_>> {
        self.files
            .iter()
            .map(|(origin, texts)| FileItem {
                origin: *origin,
                texts: texts.iter().map(String::as_str).collect(),
            })
            .collect()
    }
}

fn owned() -> impl Strategy<Value = Owned> {
    (
        prop::collection::vec(texts(), 0..8),
        prop::collection::vec(0usize..10, 0..6),
        prop::collection::vec((origin(), texts()), 0..16),
    )
        .prop_map(|(commands, recent, files)| Owned {
            commands,
            recent,
            files,
        })
}

/// 候補の文字列（1 本の列で見たもの）
fn texts_of<'a>(candidates: &'a Candidates<'a>, row: Row) -> &'a [&'a str] {
    match row {
        Row::Command(index) => &candidates.commands[index],
        Row::File(index) => &candidates.files[index].texts,
    }
}

/// 点数が同じときの段（最近使ったコマンドかは、渡した番号で見る）
fn section_of(candidates: &Candidates<'_>, row: Row) -> Section {
    match row {
        Row::File(index) => match candidates.files[index].origin {
            FileOrigin::OpenTab => Section::OpenTabs,
            FileOrigin::Recent => Section::RecentFiles,
        },
        Row::Command(index) if candidates.recent_commands.contains(&index) => {
            Section::RecentCommands
        }
        Row::Command(_) => Section::OtherCommands,
    }
}

fn tie_order(section: Section) -> usize {
    TIE_ORDER
        .iter()
        .position(|&known| known == section)
        .unwrap_or(TIE_ORDER.len())
}

proptest! {
    /// 混ぜた並びは、一致する候補（ファイルもコマンドも）をちょうど 1 回ずつ含み、点数の高い順。
    /// 点数と語の順が同じなら段の順（[`TIE_ORDER`]）
    #[test]
    fn mixed_lists_every_match_once_by_score_then_section(owned in owned(), query in text()) {
        let commands = owned.commands();
        let files = owned.files();
        let candidates = Candidates { commands: &commands, recent_commands: &owned.recent, files: &files };
        let fuzzy_query = FuzzyQuery::new(&query);
        prop_assume!(!fuzzy_query.is_empty() && !query.starts_with('>'));
        let listed = candidates.list(&Query::parse(&query));
        let found: Vec<(usize, bool, usize)> = listed
            .iter()
            .filter_map(|listed| {
                let found = fuzzy_query.matches(texts_of(&candidates, listed.row))?;
                Some((found.score, found.ordered, tie_order(section_of(&candidates, listed.row))))
            })
            .collect();
        prop_assert_eq!(found.len(), listed.len());
        for pair in found.windows(2) {
            let ((score, ordered, section), (next_score, next_ordered, next_section)) = (pair[0], pair[1]);
            prop_assert!(score >= next_score);
            if score == next_score {
                prop_assert!(ordered >= next_ordered);
                if ordered == next_ordered {
                    prop_assert!(section <= next_section);
                }
            }
        }
        let listed_rows: HashSet<Row> = rows(&listed).into_iter().collect();
        prop_assert_eq!(listed_rows.len(), listed.len());
        let expected: HashSet<Row> = (0..files.len())
            .map(Row::File)
            .chain((0..commands.len()).map(Row::Command))
            .filter(|&row| fuzzy_query.matches(texts_of(&candidates, row)).is_some())
            .collect();
        prop_assert_eq!(listed_rows, expected);
        prop_assert!(listed.iter().all(|listed| listed.section().is_none()));
    }

    /// 一致した文字の位置は、その候補の文字列の中の文字の境界にあり、強調する範囲は空でなく書記素の境界で切れる
    #[test]
    fn positions_are_on_character_boundaries(owned in owned(), query in text()) {
        let commands = owned.commands();
        let files = owned.files();
        let candidates = Candidates { commands: &commands, recent_commands: &owned.recent, files: &files };
        for listed in candidates.list(&Query::parse(&query)) {
            let texts = texts_of(&candidates, listed.row);
            for &(nth, at) in listed.positions() {
                prop_assert!(texts.get(nth).is_some_and(|text| at < text.len() && text.is_char_boundary(at)));
            }
            for (nth, text) in texts.iter().enumerate() {
                for range in fuzzy::emphasis(listed.positions(), nth, text) {
                    prop_assert!(range.start < range.end);
                    prop_assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
                }
            }
        }
    }

    /// `>` のあとは、最近使ったものを優先した [`fuzzy::rank`] の並びで、ファイルは出ない
    #[test]
    fn greater_than_lists_only_commands(owned in owned(), query in text(), spaces in "[ ]{0,3}") {
        let commands = owned.commands();
        let files = owned.files();
        let candidates = Candidates { commands: &commands, recent_commands: &owned.recent, files: &files };
        let palette: Vec<Row> = fuzzy::rank(&FuzzyQuery::new(&query), &commands, &owned.recent)
            .into_iter()
            .map(|ranked| Row::Command(ranked.index))
            .collect();
        let listed = candidates.list(&Query::parse(&format!(">{spaces}{query}")));
        prop_assert_eq!(rows(&listed), palette);
    }

    /// 入力が空なら 3 つの段: 最近使ったコマンド（重ならず、範囲の中で、3 つまで）・開いているタブ（全部・渡した順）・
    /// 最近開いたファイル（10 個まで・渡した順）。どれも一致の位置を持たず、印は最近使ったコマンドだけ
    #[test]
    fn empty_input_lists_capped_sections_in_order(owned in owned(), spaces in "[ ]{0,3}") {
        let commands = owned.commands();
        let files = owned.files();
        let candidates = Candidates { commands: &commands, recent_commands: &owned.recent, files: &files };
        let listed = candidates.list(&Query::parse(&spaces));
        let mut recent: Vec<usize> = Vec::new();
        for &index in &owned.recent {
            if index < commands.len() && !recent.contains(&index) {
                recent.push(index);
            }
        }
        let all = &files;
        let from = |origin: FileOrigin| (0..all.len()).filter(move |&index| all[index].origin == origin);
        let expected: Vec<(Row, Section)> = recent
            .into_iter()
            .take(RECENT_COMMANDS_SHOWN)
            .map(|index| (Row::Command(index), Section::RecentCommands))
            .chain(from(FileOrigin::OpenTab).map(|index| (Row::File(index), Section::OpenTabs)))
            .chain(
                from(FileOrigin::Recent)
                    .take(RECENT_FILES_SHOWN)
                    .map(|index| (Row::File(index), Section::RecentFiles)),
            )
            .collect();
        let got: Vec<(Row, Option<Section>)> = listed.iter().map(|listed| (listed.row, listed.section())).collect();
        let expected: Vec<(Row, Option<Section>)> = expected.into_iter().map(|(row, section)| (row, Some(section))).collect();
        prop_assert_eq!(got, expected);
        for listed in &listed {
            prop_assert!(listed.positions().is_empty());
            prop_assert_eq!(listed.recently_used(), matches!(listed.row, Row::Command(_)));
        }
    }

    /// `:` で始めても、ふつうの字として混ぜて探す
    #[test]
    fn colon_is_an_ordinary_character(rest in text()) {
        let typed = format!(":{rest}");
        prop_assert_eq!(Query::parse(&typed), Query::Mixed(FuzzyQuery::new(&typed)));
    }

    /// すべてを検索のファイルの候補は、同じファイルを 2 度出さず、開いているファイルを最近開いたファイルとして出さない
    #[test]
    fn file_candidates_never_repeat_an_open_file(
        open in prop::collection::vec(0u8..8, 0..5),
        recent in prop::collection::vec(0u8..12, 0..20),
    ) {
        let path = |n: &u8| PathBuf::from(format!("/d/{n}.txt"));
        let open_paths: Vec<PathBuf> = open.iter().map(path).collect();
        let tabs: Vec<OpenTab<'_>> = open_paths
            .iter()
            .zip(1..)
            .map(|(path, id)| OpenTab { id: TabId::new(id), path: Some(path), title: "" })
            .collect();
        let recent: Vec<PathBuf> = recent.iter().map(path).collect();
        let found = file_candidates(&tabs, &recent);
        let recent_paths: Vec<&PathBuf> = found
            .iter()
            .filter(|candidate| FileOrigin::of(&candidate.source) == FileOrigin::Recent)
            .filter_map(|candidate| candidate.path.as_ref())
            .collect();
        prop_assert!(recent_paths.iter().all(|path| !open_paths.contains(path)));
        let unique: BTreeSet<&PathBuf> = recent_paths.iter().copied().collect();
        prop_assert_eq!(unique.len(), recent_paths.len());
        prop_assert!(found.iter().all(|candidate| !matches!(candidate.source, Source::Directory)));
    }
}
