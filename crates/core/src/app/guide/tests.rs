use proptest::prelude::*;

use super::*;
use crate::syntax::{LanguageDefinition, Languages};

fn language(name: &str) -> Language {
    Languages::builtin().by_name(name).unwrap()
}

fn records() -> Language {
    let mut languages = Languages::builtin();
    languages.add(
        LanguageDefinition::parse(
            "name = \"Sample Records\"\nextensions = [\"rec\"]\n[records]\nwidth = 8\nencoding = \"Shift_JIS\"\n",
        )
        .unwrap(),
    );
    languages.by_name("Sample Records").unwrap()
}

fn on() -> WindowConfig {
    WindowConfig::default()
}

fn off() -> WindowConfig {
    WindowConfig {
        guide_bar: false,
        ..WindowConfig::default()
    }
}

fn kind(language: &Language, extension: Option<&str>) -> Option<GuideKind> {
    GuideKind::of(language, extension, GuideBodyKind::Text, on())
}

// 出す種類（形式ごと）

#[test]
fn fixed_width_records_show_the_records_guide() {
    assert_eq!(kind(&records(), Some("rec")), Some(GuideKind::Records));
}

#[test]
fn csv_shows_the_table_guide() {
    assert_eq!(
        kind(&language("CSV"), Some("csv")),
        Some(GuideKind::Table(Delimiter::Comma))
    );
}

#[test]
fn tsv_shows_the_table_guide() {
    assert_eq!(
        kind(&language("TSV"), Some("tsv")),
        Some(GuideKind::Table(Delimiter::Tab))
    );
}

#[test]
fn json_shows_the_json_guide() {
    assert_eq!(kind(&language("JSON"), Some("json")), Some(GuideKind::Json));
}

#[test]
fn jsonc_and_json5_show_the_json_guide() {
    assert_eq!(
        kind(&language("JSON"), Some("jsonc")),
        Some(GuideKind::Json)
    );
    assert_eq!(
        kind(&language("JSON"), Some("json5")),
        Some(GuideKind::Json)
    );
}

#[test]
fn an_untitled_json_tab_shows_the_json_guide() {
    assert_eq!(kind(&language("JSON"), None), Some(GuideKind::Json));
}

#[test]
fn jsonl_shows_the_json_lines_guide() {
    assert_eq!(
        kind(&language("JSON"), Some("jsonl")),
        Some(GuideKind::JsonLines)
    );
}

#[test]
fn ndjson_shows_the_json_lines_guide() {
    assert_eq!(
        kind(&language("JSON"), Some("ndjson")),
        Some(GuideKind::JsonLines)
    );
}

#[test]
fn json_lines_extensions_ignore_case() {
    assert_eq!(
        kind(&language("JSON"), Some("JSONL")),
        Some(GuideKind::JsonLines)
    );
}

#[test]
fn a_json_lines_extension_in_another_language_shows_nothing() {
    assert_eq!(kind(&language("Plain Text"), Some("jsonl")), None);
}

#[test]
fn markdown_shows_nothing() {
    assert_eq!(kind(&language("Markdown"), Some("md")), None);
}

#[test]
fn plain_text_shows_nothing() {
    assert_eq!(kind(&Language::default(), Some("txt")), None);
}

#[test]
fn source_code_shows_nothing() {
    assert_eq!(kind(&language("Rust"), Some("rs")), None);
}

#[test]
fn a_user_language_with_the_json_grammar_shows_the_json_guide() {
    let mut languages = Languages::builtin();
    languages.add(
        LanguageDefinition::parse(
            "name = \"Lockfile\"\nextensions = [\"lock\"]\ngrammar = \"json\"\n",
        )
        .unwrap(),
    );
    let lockfile = languages.by_name("Lockfile").unwrap();
    assert_eq!(kind(&lockfile, Some("lock")), Some(GuideKind::Json));
}

// 設定を切ったとき

#[test]
fn turning_the_setting_off_hides_the_table_guide() {
    let csv = language("CSV");
    assert_eq!(
        GuideKind::of(&csv, Some("csv"), GuideBodyKind::Text, off()),
        None
    );
}

#[test]
fn turning_the_setting_off_hides_the_json_guide() {
    let json = language("JSON");
    assert_eq!(
        GuideKind::of(&json, Some("json"), GuideBodyKind::Text, off()),
        None
    );
    assert_eq!(
        GuideKind::of(&json, Some("jsonl"), GuideBodyKind::Text, off()),
        None
    );
}

#[test]
fn turning_the_setting_off_keeps_the_records_guide() {
    assert_eq!(
        GuideKind::of(&records(), Some("rec"), GuideBodyKind::Text, off()),
        Some(GuideKind::Records)
    );
}

// 本文の種類ごと

/// テキストでない本文では、どの形式にも出さない
fn shows_nothing_in(body: GuideBodyKind) {
    for (language, extension) in [
        (records(), "rec"),
        (language("CSV"), "csv"),
        (language("JSON"), "json"),
        (language("JSON"), "jsonl"),
    ] {
        assert_eq!(
            GuideKind::of(&language, Some(extension), body, on()),
            None,
            "{extension}"
        );
    }
}

#[test]
fn nothing_shows_in_a_diff_listing() {
    shows_nothing_in(GuideBodyKind::DiffListing);
}

#[test]
fn nothing_shows_in_the_table_view() {
    shows_nothing_in(GuideBodyKind::Table);
}

#[test]
fn nothing_shows_in_the_preview() {
    shows_nothing_in(GuideBodyKind::Preview);
}

// CSV / TSV の案内

fn guide(text: &str, cursor: usize, header_row: Option<usize>) -> Option<TableGuide> {
    table_guide(
        &Sheet::parse(text, Delimiter::Comma),
        text,
        cursor,
        header_row,
    )
}

/// `text` の中の `needle` の頭
fn at(text: &str, needle: &str) -> usize {
    text.find(needle).unwrap()
}

#[test]
fn the_column_name_comes_from_the_header_row() {
    let text = "name,amount,date\nAlice,10,2026\n";
    let shown = guide(text, at(text, "10"), Some(0)).unwrap();
    assert_eq!(shown.column, 1);
    assert_eq!(shown.cells, 3);
    assert_eq!(shown.name(), Some("amount"));
    assert!(!shown.cell_count_differs());
}

#[test]
fn without_a_header_row_there_is_no_name() {
    let text = "name,amount\nAlice,10\n";
    let shown = guide(text, at(text, "10"), None).unwrap();
    assert_eq!(
        shown,
        TableGuide {
            column: 1,
            cells: 2,
            header: TableGuideHeader::Absent,
        }
    );
    assert_eq!(shown.name(), None);
}

#[test]
fn without_a_header_row_a_short_row_is_not_flagged() {
    let text = "a,b,c\n1,2\n";
    let shown = guide(text, at(text, "2"), None).unwrap();
    assert_eq!(shown.cells, 2);
    assert!(!shown.cell_count_differs());
}

#[test]
fn a_row_with_fewer_cells_than_the_header_is_flagged() {
    let text = "a,b,c\n1,2\n";
    let shown = guide(text, at(text, "2"), Some(0)).unwrap();
    assert_eq!((shown.column, shown.cells), (1, 2));
    assert_eq!(shown.name(), Some("b"));
    assert!(shown.cell_count_differs());
}

#[test]
fn a_cell_past_the_header_has_no_name() {
    let text = "a,b\n1,2,3\n";
    let shown = guide(text, at(text, "3"), Some(0)).unwrap();
    assert_eq!((shown.column, shown.cells), (2, 3));
    assert_eq!(shown.name(), None);
    assert!(shown.cell_count_differs());
}

#[test]
fn a_continued_line_inside_quotes_is_in_its_cell() {
    let text = "name,note\nA,\"line1\nline2\"\n";
    let shown = guide(text, at(text, "line2"), Some(0)).unwrap();
    assert_eq!((shown.column, shown.cells), (1, 2));
    assert_eq!(shown.name(), Some("note"));
}

#[test]
fn a_newline_in_the_header_cell_becomes_a_space() {
    let text = "\"first\nname\",x\nA,B\n";
    let shown = guide(text, at(text, "A,"), Some(0)).unwrap();
    assert_eq!(shown.name(), Some("first name"));
}

#[test]
fn an_empty_header_cell_has_no_name() {
    let text = ",x\n1,2\n";
    let shown = guide(text, at(text, "1"), Some(0)).unwrap();
    assert_eq!(
        shown.header,
        TableGuideHeader::Present {
            name: None,
            cells: 2,
        }
    );
}

#[test]
fn a_blank_header_cell_has_no_name() {
    let text = "  ,x\n1,2\n";
    assert_eq!(guide(text, at(text, "1"), Some(0)).unwrap().name(), None);
}

#[test]
fn the_header_row_itself_shows_its_own_name() {
    let text = "a,b\n1,2\n";
    let shown = guide(text, at(text, "b"), Some(0)).unwrap();
    assert_eq!((shown.column, shown.name()), (1, Some("b")));
}

#[test]
fn a_header_row_in_the_middle_names_the_columns() {
    let text = "note\nid,label\n1,one\n";
    let shown = guide(text, at(text, "one"), Some(1)).unwrap();
    assert_eq!(shown.name(), Some("label"));
}

#[test]
fn a_header_row_outside_the_text_is_no_header() {
    let text = "a,b\n1,2\n";
    let shown = guide(text, at(text, "2"), Some(5)).unwrap();
    assert_eq!(shown.header, TableGuideHeader::Absent);
}

#[test]
fn the_empty_line_after_the_last_newline_is_not_a_row() {
    let text = "a,b\n1,2\n";
    assert_eq!(guide(text, text.len(), Some(0)), None);
    assert_eq!(guide(text, text.len() + 3, Some(0)), None);
}

#[test]
fn the_end_of_a_text_without_a_last_newline_is_in_the_last_cell() {
    let text = "a,b\n1,2";
    let shown = guide(text, text.len(), Some(0)).unwrap();
    assert_eq!((shown.column, shown.name()), (1, Some("b")));
    assert_eq!(guide(text, text.len() + 3, Some(0)), Some(shown));
}

#[test]
fn an_empty_text_is_one_empty_cell() {
    assert_eq!(
        guide("", 0, Some(0)),
        Some(TableGuide {
            column: 0,
            cells: 1,
            header: TableGuideHeader::Present {
                name: None,
                cells: 1,
            },
        })
    );
}

#[test]
fn a_tsv_cell_is_found_by_tabs() {
    let text = "id\tlabel\n1\tone\n";
    let shown = table_guide(
        &Sheet::parse(text, Delimiter::Tab),
        text,
        at(text, "one"),
        Some(0),
    )
    .unwrap();
    assert_eq!((shown.column, shown.name()), (1, Some("label")));
}

// JSON の案内

fn key(name: &str) -> JsonStep {
    JsonStep::Key(name.to_string())
}

#[test]
fn the_json_guide_is_the_path_to_the_cursor() {
    let text = r#"{"servers": [{"name": "a"}]}"#;
    assert_eq!(
        json_guide(&JsonOutline::scan(text), at(text, "\"a\"")),
        JsonGuide {
            steps: vec![key("servers"), JsonStep::Index(0), key("name")],
            skipped: 0,
        }
    );
}

#[test]
fn the_json_guide_outside_the_root_is_empty() {
    let text = "{\"a\": 1}\n";
    assert_eq!(
        json_guide(&JsonOutline::scan(text), text.len()),
        JsonGuide::default()
    );
}

#[test]
fn a_path_of_six_steps_is_shown_whole() {
    let text = r#"{"a": {"b": {"c": {"d": {"e": {"f": 1}}}}}}"#;
    let shown = json_guide(&JsonOutline::scan(text), at(text, "1"));
    assert_eq!(shown.skipped, 0);
    assert_eq!(
        shown.steps,
        ["a", "b", "c", "d", "e", "f"].map(key).to_vec()
    );
}

#[test]
fn a_path_over_six_steps_keeps_the_last_six() {
    let text = r#"{"a": {"b": {"c": {"d": {"e": {"f": {"g": [1]}}}}}}}"#;
    let shown = json_guide(&JsonOutline::scan(text), at(text, "1"));
    assert_eq!(shown.skipped, 2);
    assert_eq!(
        shown.steps,
        [
            key("c"),
            key("d"),
            key("e"),
            key("f"),
            key("g"),
            JsonStep::Index(0)
        ]
    );
}

#[test]
fn a_json_line_is_read_alone() {
    let line = r#"{"user": {"id": 7}}"#;
    assert_eq!(
        json_line_guide(line, at(line, "7")).steps,
        [key("user"), key("id")]
    );
}

#[test]
fn a_json_line_past_its_end_is_empty() {
    let line = r#"{"a": 1}"#;
    assert_eq!(json_line_guide(line, line.len() + 4), JsonGuide::default());
}

#[test]
fn a_json_line_over_the_long_line_limit_is_empty() {
    let line = format!(r#"{{"a": "{}"}}"#, "x".repeat(LONG_LINE_BYTES));
    assert_eq!(json_line_guide(&line, 3), JsonGuide::default());
    let line = format!(r#"{{"a": "{}"}}"#, "x".repeat(LONG_LINE_BYTES - 10));
    assert_eq!(json_line_guide(&line, 3).steps, [key("a")]);
}

proptest! {
    /// どのオフセットでも答えを返し、列はその行のセルの中にある。見出しなしのタブでは名前も注意もない
    #[test]
    fn every_cursor_has_a_cell_in_its_row(
        text in "[ab,\"\n]{0,24}",
        cursor in 0..30_usize,
        header_row in prop::option::of(0..4_usize),
    ) {
        let sheet = Sheet::parse(&text, Delimiter::Comma);
        if let Some(shown) = table_guide(&sheet, &text, cursor, header_row) {
            prop_assert!(shown.column < shown.cells);
            if header_row.is_none() {
                prop_assert_eq!(shown.name(), None);
                prop_assert!(!shown.cell_count_differs());
            }
            prop_assert!(shown.name().is_none_or(|name| !name.contains('\n')));
        } else {
            prop_assert!(sheet.ends_with_newline() && cursor >= text.len());
        }
    }
}
