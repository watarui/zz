//! 外から来た入力で落ちないことの `proptest`。
//!
//! 結果の正しさは各モジュールのテストが見る。ここで見るのは「どんな入力でも panic しない」ことだけ
//! （利用者が書いた設定・テーマ・言語の定義、開いたファイルの中身は、どれも壊れていることがある）。
//!
//! でたらめな文字列だけでは入口で弾かれて奥まで届かないので、本物のひな形（設定・組み込みの言語の定義）と
//! 固定長のレコードの定義の例の、値を入れ替えたものも作る。`ExCommand::parse` は `vim` の中のテスト（`vim/ex.rs`）にある。

use proptest::prelude::*;

use crate::app::field_edit::{FieldEdit, FieldEditEvent};
use crate::app::guide::json_line_guide;
use crate::app::records::{FieldMasking, check, line_bytes, readout, save_concerns};
use crate::config::TEMPLATE;
use crate::encoding::{
    CodeWidths, LineEnding, OriginalBytes, SaveLineEndings, TextEncoding, decode, decode_as,
    encode_with, original_bytes,
};
use crate::json_outline::JsonOutline;
use crate::jsonc;
use crate::records::{FieldFormat, RecordKind};
use crate::sheet::{CellPos, Delimiter, Sheet};
use crate::syntax::LanguageDefinition;
use crate::syntax::lines::LineScanner;
use crate::syntax::registry::BUILTIN;
use crate::text::StringText;
use crate::user_text::UserText;

/// 固定長のレコードの言語の定義（作り話）。値を入れ替えやすいよう、1 行に 1 つのキーで書く
const RECORDS_DEFINITION: &str = r#"
name = "Sample Records"
[records]
width = 40
unit = "byte"
encoding = "Shift_JIS"
line_ending = "CRLF"
[[records.kind]]
name = "Header"
[[records.kind.when]]
at = 1
len = 2
is = ["01"]
[[records.kind.fields]]
name = "Kind"
at = 1
len = 2
values = { "01" = "Header" }
[[records.kind.fields]]
name = "Amount"
at = 7
len = 12
align = "right"
pad = "0"
format = "decimal2"
"#;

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

    /// 固定長のレコードの定義の値を入れ替えても落ちない。読めたら、その形でどんな行を読んでも落ちない
    #[test]
    fn records_never_panic_on_odd_values(
        values in proptest::collection::vec((any::<usize>(), toml_value()), 1..4),
        text in tricky_text(40),
        offset in any::<usize>(),
    ) {
        let definition = replace_values(RECORDS_DEFINITION, &values);
        let Ok(definition) = LanguageDefinition::parse(&definition) else {
            return Ok(());
        };
        let Some(layout) = definition.records() else {
            return Ok(());
        };
        let whole = StringText::new(text.as_str());
        for marked in &check(layout, &whole).marks {
            let _ = line_bytes(marked, &whole);
        }
        for masking in [FieldMasking::Masked, FieldMasking::Unmasked] {
            let _ = readout(layout, &whole, offset, masking);
            let _ = readout(layout, &whole, offset % (text.len() + 2), masking);
        }
        for encoding in TextEncoding::ALL {
            for line_ending in [None, Some(LineEnding::Lf), Some(LineEnding::Crlf)] {
                if let Some(concerns) = save_concerns(layout, &whole, encoding, line_ending) {
                    let _ = concerns.first_line();
                }
            }
        }
        for line in text.split('\n') {
            let _ = layout.scan(line, ());
            if let Ok(columns) = layout.columns(line) {
                let _ = columns.fields();
                let _ = columns.field_at(offset % (line.len() + 2));
                for field in layout.kinds().iter().flat_map(RecordKind::fields) {
                    let _ = columns.fill(field, &text);
                    let _ = columns.fill(field, line);
                }
            }
            for format in FieldFormat::ALL {
                let _ = format.read(line);
            }
        }
        // 項目の入力欄: どの位置で開いても、開けたらどの値を測って確定しても落ちない（符号の表は、この行から作れない
        // ので空の表。表のある道は `app::field_edit` のテストが見る）
        let codes = CodeWidths::default();
        let cursors = (0..=text.len() + 1).chain([offset]);
        for cursor in cursors {
            let mut edit = FieldEdit::default();
            let _ = edit.handle(FieldEditEvent::Open { cursor }, Some(layout), &whole, &codes);
            if edit.open().is_none() {
                continue;
            }
            for value in text.split('\n').chain([text.as_str()]) {
                let _ = edit.room(layout, value, &codes);
                let _ = edit
                    .clone()
                    .handle(FieldEditEvent::Submitted(UserText::new(value)), Some(layout), &whole, &codes);
            }
        }
    }

    #[test]
    fn decoding_never_panics(bytes in any::<Vec<u8>>()) {
        let _ = decode(&bytes);
        for encoding in TextEncoding::ALL {
            let _ = decode_as(&bytes, encoding);
        }
    }

    /// 読んだときの符号の記録・保存の計画・計画どおりの書き出しは、どんなバイト列・どんなテキストでも落ちない
    /// （記録とテキストが食い違っていても）
    #[test]
    fn keeping_original_bytes_never_panics(
        bytes in proptest::collection::vec(
            prop_oneof![
                proptest::sample::select(vec![
                    0x87, 0x90, 0x9A, 0xED, 0x95, 0xEE, 0xE0, 0xFA, 0x5B, 0xF0, 0x40, 0x8F, 0xAD,
                    0xA1, 0xB0, 0xA9, 0xFC, 0xFB, 0x81, 0x82, 0xA0, b'\r', b'\n', b'a',
                ]),
                any::<u8>(),
            ],
            0..60,
        ),
        text in tricky_text(40),
        ending in 0usize..3,
    ) {
        let line_endings = [
            SaveLineEndings::Uniform(LineEnding::ALL[ending]),
            SaveLineEndings::PerLine(vec![LineEnding::ALL[ending]]),
        ];
        for encoding in TextEncoding::ALL {
            let _ = OriginalBytes::judge(&bytes, &text, encoding);
            let Ok(file) = decode_as(bytes.as_slice(), encoding) else {
                continue;
            };
            let joined = format!("{}{text}", file.text.as_str());
            for text in [file.text.as_str(), joined.as_str(), text.as_str()] {
                for save_as in TextEncoding::ALL {
                    let plan = original_bytes::for_save(text, save_as, file.original_bytes.as_ref());
                    for line_endings in &line_endings {
                        // 書いたバイト列から次の記録を作る（製品の保存と同じ順）
                        if let Ok(written) = encode_with(text, save_as, line_endings, &plan) {
                            let _ = original_bytes::after_save(&written, text, save_as, &plan);
                        }
                    }
                }
            }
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
