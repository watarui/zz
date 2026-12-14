//! 外から来た入力で落ちないことの `proptest`。
//!
//! 結果の正しさは各モジュールのテストが見る。ここで見るのは「どんな入力でも panic しない」ことだけ
//! （利用者が書いた設定・テーマ・言語の定義、開いたファイルの中身は、どれも壊れていることがある）。
//!
//! でたらめな文字列だけでは入口で弾かれて奥まで届かないので、本物のひな形（設定・組み込みの言語の定義）の、値を
//! 入れ替えたものも作る。`ExCommand::parse` は `vim` の中のテスト（`vim/ex.rs`）にある。

use proptest::prelude::*;

use crate::app::guide::json_line_guide;
use crate::config::TEMPLATE;
use crate::encoding::{TextEncoding, decode, decode_as};
use crate::json_outline::JsonOutline;
use crate::jsonc;
use crate::sheet::{CellPos, Delimiter, Sheet};
use crate::syntax::LanguageDefinition;
use crate::syntax::registry::BUILTIN;

/// 区切りや引用符など、解析の分かれ目になる文字に寄せた文字列
fn tricky_text(max: usize) -> impl Strategy<Value = String> {
    let pieces = prop_oneof![
        Just(",".to_string()),
        Just("\t".to_string()),
        Just("\"".to_string()),
        Just("'".to_string()),
        Just("\n".to_string()),
        Just("\r\n".to_string()),
        Just("\r".to_string()),
        Just("\\".to_string()),
        Just("/*".to_string()),
        Just("*/".to_string()),
        Just("//".to_string()),
        Just("#".to_string()),
        Just("[".to_string()),
        Just("]".to_string()),
        Just("{".to_string()),
        Just("}".to_string()),
        Just("=".to_string()),
        Just(" ".to_string()),
        Just("é".to_string()),
        Just("表".to_string()),
        Just("\u{feff}".to_string()),
        "[a-z0-9]{1,3}",
        any::<char>().prop_map(String::from),
    ];
    proptest::collection::vec(pieces, 0..max).prop_map(|pieces| pieces.concat())
}

/// TOML の値として入れてみるもの（型の違い・範囲の外・壊れた正規表現など）
fn toml_value() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("true".to_string()),
        Just("0".to_string()),
        Just("-1".to_string()),
        Just("99999999999999999999".to_string()),
        Just("1.5e308".to_string()),
        Just("nan".to_string()),
        Just("\"\"".to_string()),
        Just("\"#zz\"".to_string()),
        Just("\"(\"".to_string()),
        Just("'[a-'".to_string()),
        Just("[]".to_string()),
        Just("[1, \"a\"]".to_string()),
        Just("{ a = 1 }".to_string()),
        Just("[[".to_string()),
        "\"[ -~]{0,8}\"",
        tricky_text(6).prop_map(|text| format!("{text:?}")),
    ]
}

/// `key = value` の行の値を、`values` の順に入れ替える（足りなければ元のまま）
fn replace_values(template: &str, values: &[(usize, String)]) -> String {
    let mut lines: Vec<String> = template.lines().map(str::to_string).collect();
    let assignments: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with('#') && line.contains(" = "))
        .map(|(index, _)| index)
        .collect();
    if assignments.is_empty() {
        return template.to_string();
    }
    for (pick, value) in values {
        let index = assignments[pick % assignments.len()];
        if let Some((key, _)) = lines[index].split_once(" = ") {
            lines[index] = format!("{key} = {value}");
        }
    }
    lines.join("\n")
}

proptest! {
    #[test]
    fn sheet_parse_never_panics_and_cells_slice_the_text(text in tricky_text(80), tab in any::<bool>()) {
        let delimiter = if tab { Delimiter::Tab } else { Delimiter::Comma };
        let sheet = Sheet::parse(&text, delimiter);
        for row in 0..sheet.row_count() {
            for column in 0..sheet.row_cell_count(row) {
                let pos = CellPos::new(row, column);
                if let Some(range) = sheet.cell_range(pos) {
                    prop_assert!(text.get(range).is_some(), "{pos:?} is not on char boundaries");
                }
                let _ = sheet.value(&text, pos);
            }
        }
        let _ = sheet.locate(text.len());
    }

    #[test]
    fn jsonc_never_panics(text in tricky_text(80)) {
        let _ = jsonc::to_json(&text);
    }

    #[test]
    fn json_outline_never_panics(text in tricky_text(80), offset in 0..100_usize) {
        let outline = JsonOutline::scan(&text);
        let _ = outline.path_at(offset);
        let _ = json_line_guide(&text, offset);
    }

    #[test]
    fn config_parse_never_panics_on_any_text(text in tricky_text(80)) {
        let _ = crate::config::parse(&text);
    }

    #[test]
    fn config_parse_never_panics_on_odd_values(
        values in proptest::collection::vec((any::<usize>(), toml_value()), 1..6),
    ) {
        let text = replace_values(TEMPLATE, &values);
        let _ = crate::config::parse(&text);
    }

    #[test]
    fn syntax_parse_never_panics_on_any_text(text in tricky_text(80)) {
        let _ = LanguageDefinition::parse(&text);
    }

    #[test]
    fn syntax_parse_never_panics_on_odd_values(
        builtin in 0..BUILTIN.len(),
        values in proptest::collection::vec((any::<usize>(), toml_value()), 1..4),
    ) {
        let text = replace_values(BUILTIN[builtin], &values);
        let _ = LanguageDefinition::parse(&text);
    }

    #[test]
    fn decoding_never_panics(bytes in any::<Vec<u8>>()) {
        let _ = decode(&bytes);
        for encoding in TextEncoding::ALL {
            let _ = decode_as(&bytes, encoding);
        }
    }

    #[test]
    fn decoding_never_panics_on_marks_and_line_endings(text in tricky_text(60), bom in 0usize..4) {
        let mut bytes: Vec<u8> = match bom {
            0 => Vec::new(),
            1 => vec![0xef, 0xbb, 0xbf],
            2 => vec![0xff, 0xfe],
            _ => vec![0xfe, 0xff],
        };
        bytes.extend_from_slice(text.as_bytes());
        let _ = decode(&bytes);
    }
}
