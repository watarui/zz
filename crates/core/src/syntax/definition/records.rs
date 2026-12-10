//! 言語の定義の `[records]`（固定長のレコード）を読む。
//!
//! TOML の形を読んで定義に書いたままの形（[`LayoutSpec`]）にし、[`RecordLayout::new`] で確かめる。どちらの誤りも、
//! キーの場所（`records.kind[1].fields[3].pad` の形。番号は 0 から数える）つきの [`LanguageDefinitionError`] で返す。
//!
//! 項目の `sensitive = true` は、その項目を伏せて描く印（[`crate::records::RecordField::is_masked`]）。伏せる項目が
//! あるのに、定義のいちばん上が `sensitive = true`（機微なファイル。定義の側で読む）でなければ、定義の誤りとして断る
//! （画面では伏せていても、ファイルが機微でなければ中身が手元に残る。伏せたつもりで残る形を作らない）。
//!
//! 今は読まないキー（項目の `parts`）は、ほかの知らないキーと同じく断る（効かないのに受け付けると、守られていると
//! 思わせるため）。
//!
//! 名前で選ぶ値（`encoding`・`line_ending`・`format`）は、ASCII の大文字小文字を問わない（`shift_jis`・`crlf`・
//! `mmdd` も読む）。`-` と `_` は読み替えない（`Shift-JIS` は書き間違い）。

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use toml::{Table, Value};

use super::{LanguageDefinitionError, Sensitivity, invalid};
use crate::encoding::{EncodeError, LineEnding, TextEncoding};
use crate::records::{
    ColumnSpan, ColumnUnit, ConditionSpec, FieldAlign, FieldFormat, FieldSpec, KindSpec,
    LayoutSpec, RecordLayout, RecordLayoutError,
};

/// `[records]` に書けるキー
const LAYOUT_KEYS: &[&str] = &["width", "unit", "encoding", "line_ending", "kind"];
/// `[[records.kind]]` に書けるキー
const KIND_KEYS: &[&str] = &["name", "when", "fields"];
/// `when` の条件に書けるキー
const CONDITION_KEYS: &[&str] = &["at", "len", "is"];
/// `fields` の項目に書けるキー
const FIELD_KEYS: &[&str] = &[
    "name",
    "at",
    "len",
    "align",
    "pad",
    "values",
    "format",
    "sensitive",
];

/// `[records]` を読む。`sensitivity` は定義のいちばん上の `sensitive`（伏せる項目があるなら、機微でなければ誤り）
pub(super) fn layout(
    value: &Value,
    sensitivity: Sensitivity,
) -> Result<RecordLayout, LanguageDefinitionError> {
    let key = "records";
    let table = value.as_table().ok_or_else(|| invalid(key))?;
    known_keys(table, LAYOUT_KEYS, key)?;
    let width = positive(table, key, "width")?;
    let encoding = match table.get("encoding") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(|name| {
                    TextEncoding::ALL
                        .into_iter()
                        .find(|encoding| encoding.display_name().eq_ignore_ascii_case(name))
                })
                .ok_or_else(|| invalid("records.encoding"))?,
        ),
    };
    let unit = match table.get("unit").map(Value::as_str) {
        None | Some(Some("byte")) => ColumnUnit::Byte(
            encoding
                .ok_or_else(|| LanguageDefinitionError::MissingKey("records.encoding".into()))?,
        ),
        Some(Some("char")) => ColumnUnit::Char(encoding),
        Some(_) => return Err(invalid("records.unit")),
    };
    let line_ending = match table.get("line_ending") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(|name| {
                    LineEnding::ALL
                        .into_iter()
                        .find(|ending| ending.display_name().eq_ignore_ascii_case(name))
                })
                .ok_or_else(|| invalid("records.line_ending"))?,
        ),
    };
    let kinds = items(table, key, "kind", kind)?;
    let first_masked = first_masked_field(&kinds);
    let layout = RecordLayout::new(LayoutSpec {
        width,
        unit,
        line_ending,
        kinds,
    })
    .map_err(|error| located(error, width.get()))?;
    match (first_masked, sensitivity) {
        (Some(key), Sensitivity::Ordinary) => {
            Err(LanguageDefinitionError::MaskedFieldNeedsSensitive { key })
        }
        _ => Ok(layout),
    }
}

/// 最初に書いた、伏せる項目の `sensitive` の場所（`records.kind[1].fields[0].sensitive`。種類も項目も書いた順）
fn first_masked_field(kinds: &[KindSpec]) -> Option<String> {
    kinds.iter().enumerate().find_map(|(kind, spec)| {
        let field = spec.fields.iter().position(|field| field.masked)?;
        Some(format!("records.kind[{kind}].fields[{field}].sensitive"))
    })
}

/// 行の種類（`[[records.kind]]` の 1 つ。`key` はその場所）
fn kind(value: &Value, key: &str) -> Result<KindSpec, LanguageDefinitionError> {
    let table = value.as_table().ok_or_else(|| invalid(key))?;
    known_keys(table, KIND_KEYS, key)?;
    Ok(KindSpec {
        name: name(table, key)?,
        when: items(table, key, "when", condition)?,
        fields: items(table, key, "fields", field)?,
    })
}

/// 条件（`when` の 1 つ）
fn condition(value: &Value, key: &str) -> Result<ConditionSpec, LanguageDefinitionError> {
    let table = value.as_table().ok_or_else(|| invalid(key))?;
    known_keys(table, CONDITION_KEYS, key)?;
    let span = span(table, key)?;
    let is_key = format!("{key}.is");
    let is = table
        .get("is")
        .ok_or_else(|| LanguageDefinitionError::MissingKey(is_key.clone()))?
        .as_array()
        .ok_or_else(|| invalid(&is_key))?
        .iter()
        .enumerate()
        .map(|(index, value)| text_in_line(value, &format!("{is_key}[{index}]")))
        .collect::<Result<_, _>>()?;
    Ok(ConditionSpec { span, is })
}

/// 項目（`fields` の 1 つ）
fn field(value: &Value, key: &str) -> Result<FieldSpec, LanguageDefinitionError> {
    let table = value.as_table().ok_or_else(|| invalid(key))?;
    known_keys(table, FIELD_KEYS, key)?;
    let name = name(table, key)?;
    let span = span(table, key)?;
    let align = match table.get("align").map(Value::as_str) {
        None | Some(Some("left")) => FieldAlign::Left,
        Some(Some("right")) => FieldAlign::Right,
        Some(_) => return Err(invalid(&format!("{key}.align"))),
    };
    let pad = match table.get("pad") {
        None => ' ',
        Some(value) => {
            let pad_key = format!("{key}.pad");
            let text = text_in_line(value, &pad_key)?;
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(pad), None) => pad,
                _ => return Err(invalid(&pad_key)),
            }
        }
    };
    let values = match table.get("values") {
        None => BTreeMap::new(),
        Some(value) => value
            .as_table()
            .ok_or_else(|| invalid(&format!("{key}.values")))?
            .iter()
            .map(|(text, meaning)| {
                let value_key = format!("{key}.values.{text}");
                let meaning = meaning.as_str().ok_or_else(|| invalid(&value_key))?;
                if text.contains(['\n', '\r']) {
                    return Err(invalid(&value_key));
                }
                Ok((text.clone(), meaning.to_string()))
            })
            .collect::<Result<_, _>>()?,
    };
    let format = match table.get("format") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(FieldFormat::parse)
                .ok_or_else(|| invalid(&format!("{key}.format")))?,
        ),
    };
    let masked = match table.get("sensitive").map(Value::as_bool) {
        None | Some(Some(false)) => false,
        Some(Some(true)) => true,
        Some(None) => return Err(invalid(&format!("{key}.sensitive"))),
    };
    Ok(FieldSpec {
        name,
        span,
        align,
        pad,
        values,
        format,
        masked,
    })
}

/// 知らないキーがあれば、場所つきで断る
fn known_keys(table: &Table, keys: &[&str], key: &str) -> Result<(), LanguageDefinitionError> {
    match table.keys().find(|name| !keys.contains(&name.as_str())) {
        Some(unknown) => Err(LanguageDefinitionError::UnknownKey(format!(
            "{key}.{unknown}"
        ))),
        None => Ok(()),
    }
}

/// 表の配列（`kind` `when` `fields`）。書いていなければ空
fn items<T>(
    table: &Table,
    key: &str,
    name: &str,
    read: fn(&Value, &str) -> Result<T, LanguageDefinitionError>,
) -> Result<Vec<T>, LanguageDefinitionError> {
    let key = format!("{key}.{name}");
    let Some(value) = table.get(name) else {
        return Ok(Vec::new());
    };
    value
        .as_array()
        .ok_or_else(|| invalid(&key))?
        .iter()
        .enumerate()
        .map(|(index, item)| read(item, &format!("{key}[{index}]")))
        .collect()
}

/// 名前（なくてはならない。前後の空白を除き、空なら書き間違い）
fn name(table: &Table, key: &str) -> Result<String, LanguageDefinitionError> {
    let key = format!("{key}.name");
    match table.get("name").map(Value::as_str) {
        None => Err(LanguageDefinitionError::MissingKey(key)),
        Some(Some(name)) if !name.trim().is_empty() => Ok(name.trim().to_string()),
        Some(_) => Err(invalid(&key)),
    }
}

/// 1 以上の整数（なくてはならない）
fn positive(table: &Table, key: &str, name: &str) -> Result<NonZeroUsize, LanguageDefinitionError> {
    let key = format!("{key}.{name}");
    table
        .get(name)
        .ok_or_else(|| LanguageDefinitionError::MissingKey(key.clone()))?
        .as_integer()
        .and_then(|number| usize::try_from(number).ok())
        .and_then(NonZeroUsize::new)
        .ok_or_else(|| invalid(&key))
}

/// 桁（`at` と `len`。どちらもなくてはならない）
fn span(table: &Table, key: &str) -> Result<ColumnSpan, LanguageDefinitionError> {
    let at = positive(table, key, "at")?;
    let len = positive(table, key, "len")?;
    ColumnSpan::new(at.get(), len.get()).ok_or_else(|| invalid(&format!("{key}.len")))
}

/// 行の中に入る文字列（改行を含むものは、どの行とも合わず、行に入れられないので書き間違い）
fn text_in_line(value: &Value, key: &str) -> Result<String, LanguageDefinitionError> {
    match value.as_str() {
        Some(text) if !text.contains(['\n', '\r']) => Ok(text.to_string()),
        _ => Err(invalid(key)),
    }
}

/// レイアウトの誤りに、キーの場所を付ける
fn located(error: RecordLayoutError, width: usize) -> LanguageDefinitionError {
    let kind = |kind: usize| format!("records.kind[{kind}]");
    let unencodable = |key: String, error: EncodeError| match error {
        EncodeError::Unrepresentable {
            character,
            encoding,
            ..
        } => LanguageDefinitionError::Unencodable {
            key,
            character,
            encoding,
        },
    };
    match error {
        RecordLayoutError::ConditionOutsideWidth {
            kind: index,
            condition,
        } => LanguageDefinitionError::OutsideWidth {
            key: format!("{}.when[{condition}]", kind(index)),
            width,
        },
        RecordLayoutError::NoConditionValues {
            kind: index,
            condition,
        } => invalid(&format!("{}.when[{condition}].is", kind(index))),
        RecordLayoutError::ConditionValueUnencodable {
            kind: index,
            condition,
            value,
            error,
        } => unencodable(
            format!("{}.when[{condition}].is[{value}]", kind(index)),
            error,
        ),
        RecordLayoutError::ConditionValueLength {
            kind: index,
            condition,
            value,
            len,
        } => LanguageDefinitionError::WrongLength {
            key: format!("{}.when[{condition}].is[{value}]", kind(index)),
            len,
        },
        RecordLayoutError::FieldOutsideWidth { kind: index, field } => {
            LanguageDefinitionError::OutsideWidth {
                key: format!("{}.fields[{field}]", kind(index)),
                width,
            }
        }
        RecordLayoutError::PadUnencodable {
            kind: index,
            field,
            error,
        } => unencodable(format!("{}.fields[{field}].pad", kind(index)), error),
        RecordLayoutError::FieldValueUnencodable {
            kind: index,
            field,
            value,
            error,
        } => unencodable(
            format!("{}.fields[{field}].values.{value}", kind(index)),
            error,
        ),
        RecordLayoutError::FieldValueLength {
            kind: index,
            field,
            value,
            len,
        } => LanguageDefinitionError::WrongLength {
            key: format!("{}.fields[{field}].values.{value}", kind(index)),
            len,
        },
        RecordLayoutError::FieldsOverlap {
            kind: index,
            field,
            other,
        } => LanguageDefinitionError::Overlap {
            key: format!("{}.fields[{field}]", kind(index)),
            other: format!("{}.fields[{other}]", kind(index)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Engine, LanguageDefinition};
    use super::*;
    use crate::records::{RecordField, RecordKind};

    /// 作り話の定義（幅は 40 で、桁は Shift_JIS のバイト）。項目は桁の順でなく書いてある
    const SAMPLE: &str = r#"
name = "Sample Records"
file_patterns = ["SAMPLE*.TXT"]

[records]
width = 40
unit = "byte"
encoding = "Shift_JIS"
line_ending = "CRLF"

[[records.kind]]
name = "Header"
when = [{ at = 1, len = 2, is = ["01"] }]
fields = [
  { name = "Kind", at = 1, len = 2, values = { "01" = "Header", "02" = "Detail" } },
  { name = "Title", at = 7, len = 34, align = "left" },
  { name = "Date", at = 3, len = 4, format = "MMDD" },
]

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Amount", at = 19, len = 12, align = "right", pad = "0", format = "decimal2" },
  { name = "Name", at = 31, len = 10, pad = "　" },
]
"#;

    fn error(text: &str) -> LanguageDefinitionError {
        LanguageDefinition::parse(text).unwrap_err()
    }

    /// 頭の決まった部分（幅は 10 で、文字コードは `Shift_JIS`）のあとに `rest` を続けた定義の誤り
    fn records_error(rest: &str) -> LanguageDefinitionError {
        error(&format!(
            "name = \"A\"\n[records]\nwidth = 10\nencoding = \"Shift_JIS\"\n{rest}"
        ))
    }

    fn invalid(key: &str) -> LanguageDefinitionError {
        LanguageDefinitionError::Invalid(key.to_string())
    }

    #[test]
    fn reads_a_records_definition() {
        let definition = LanguageDefinition::parse(SAMPLE).unwrap();
        let layout = definition.records().unwrap();
        assert!(matches!(definition.engine(), Engine::Records(_)));
        assert!(definition.rules().is_none());
        assert_eq!(definition.delimiter(), None);
        assert_eq!(layout.width(), 40);
        assert_eq!(layout.unit(), ColumnUnit::Byte(TextEncoding::ShiftJis));
        assert_eq!(layout.line_ending(), Some(LineEnding::Crlf));
        let names: Vec<&str> = layout.kinds().iter().map(RecordKind::name).collect();
        assert_eq!(names, ["Header", "Detail"]);
        let header: Vec<(&str, usize, usize)> = layout.kinds()[0]
            .fields()
            .iter()
            .map(|field| (field.name(), field.span().at(), field.span().len()))
            .collect();
        assert_eq!(header, [("Kind", 1, 2), ("Date", 3, 4), ("Title", 7, 34)]);
        let kind = &layout.kinds()[0].fields()[0];
        assert_eq!(kind.values().get("01").map(String::as_str), Some("Header"));
        assert_eq!(
            layout.kinds()[0].fields()[1].format(),
            Some(FieldFormat::Mmdd)
        );
        let amount = &layout.kinds()[1].fields()[1];
        assert_eq!(
            (amount.name(), amount.align(), amount.pad(), amount.format()),
            (
                "Amount",
                FieldAlign::Right,
                '0',
                Some(FieldFormat::Decimal2)
            )
        );
        let name = &layout.kinds()[1].fields()[2];
        assert_eq!((name.align(), name.pad()), (FieldAlign::Left, '　'));
        assert_eq!(layout.kinds()[1].fields()[0].pad(), ' ');
        // 読んだ形で行を読める
        let columns = layout.columns("02").unwrap();
        assert_eq!(columns.classify().map(RecordKind::name), Some("Detail"));
    }

    /// 行の種類のない定義（長さの確かめだけ）・文字で数える定義（文字コードは省ける）・改行を書かない定義も読める
    #[test]
    fn reads_records_without_kinds_or_encoding() {
        let lengths = LanguageDefinition::parse(
            "name = \"A\"\n[records]\nwidth = 8\nencoding = \"EUC-JP\"\n",
        )
        .unwrap();
        let layout = lengths.records().unwrap();
        assert_eq!(
            (layout.unit(), layout.line_ending(), layout.kinds().len()),
            (ColumnUnit::Byte(TextEncoding::EucJp), None, 0)
        );
        let chars = LanguageDefinition::parse(
            "name = \"A\"\n[records]\nwidth = 3\nunit = \"char\"\n[[records.kind]]\nname = \"Any\"\n",
        )
        .unwrap();
        let layout = chars.records().unwrap();
        assert_eq!(layout.unit(), ColumnUnit::Char(None));
        // 条件のない種類は、どの行にも合う
        assert_eq!(
            layout
                .columns("見本")
                .unwrap()
                .classify()
                .map(RecordKind::name),
            Some("Any")
        );
        let encoded = LanguageDefinition::parse(
            "name = \"A\"\n[records]\nwidth = 3\nunit = \"char\"\nencoding = \"UTF-16 LE\"\nline_ending = \"LF\"\n",
        )
        .unwrap();
        let layout = encoded.records().unwrap();
        assert_eq!(
            (layout.unit(), layout.line_ending()),
            (
                ColumnUnit::Char(Some(TextEncoding::Utf16Le)),
                Some(LineEnding::Lf)
            )
        );
    }

    /// 名前で選ぶ値（`encoding`・`line_ending`・`format`）は、ASCII の大文字小文字を問わない
    #[test]
    fn names_are_read_regardless_of_ascii_case() {
        let definition = LanguageDefinition::parse(
            "name = \"A\"\n[records]\nwidth = 4\nencoding = \"shift_jis\"\nline_ending = \"crlf\"\n\
             [[records.kind]]\nname = \"Any\"\n\
             fields = [{ name = \"Date\", at = 1, len = 4, format = \"mmdd\" }]\n",
        )
        .unwrap();
        let layout = definition.records().unwrap();
        assert_eq!(
            (layout.unit(), layout.line_ending()),
            (
                ColumnUnit::Byte(TextEncoding::ShiftJis),
                Some(LineEnding::Crlf)
            )
        );
        assert_eq!(
            layout.kinds()[0].fields()[0].format(),
            Some(FieldFormat::Mmdd)
        );
        // どの文字コード・改行も、小文字でも大文字でも読める
        for encoding in TextEncoding::ALL {
            for name in [
                encoding.display_name().to_ascii_lowercase(),
                encoding.display_name().to_ascii_uppercase(),
            ] {
                let definition = LanguageDefinition::parse(&format!(
                    "name = \"A\"\n[records]\nwidth = 4\nencoding = \"{name}\"\n"
                ))
                .unwrap();
                assert_eq!(
                    definition.records().unwrap().encoding(),
                    Some(encoding),
                    "{name}"
                );
            }
        }
        for ending in LineEnding::ALL {
            let name = ending.display_name().to_ascii_lowercase();
            let definition = LanguageDefinition::parse(&format!(
                "name = \"A\"\n[records]\nwidth = 4\nencoding = \"UTF-8\"\nline_ending = \"{name}\"\n"
            ))
            .unwrap();
            assert_eq!(
                definition.records().unwrap().line_ending(),
                Some(ending),
                "{name}"
            );
        }
    }

    /// 知らないキーは場所つきで断る。今は読まないキー（項目の `parts`）も同じ。いちばん上の `sensitive` は読める
    #[test]
    fn unknown_keys_are_reported_with_their_location() {
        let unknown = |key: &str| LanguageDefinitionError::UnknownKey(key.to_string());
        assert!(
            LanguageDefinition::parse(&format!("sensitive = true\n{SAMPLE}"))
                .unwrap()
                .records()
                .is_some()
        );
        assert_eq!(records_error("pad = \" \"\n"), unknown("records.pad"));
        assert_eq!(
            records_error("[[records.kind]]\nname = \"A\"\ncolor = \"red\"\n"),
            unknown("records.kind[0].color")
        );
        assert_eq!(
            records_error(
                "[[records.kind]]\nname = \"A\"\n[[records.kind]]\nname = \"B\"\nwhen = [{ at = 1, len = 1, is = [\"a\"], not = [\"b\"] }]\n"
            ),
            unknown("records.kind[1].when[0].not")
        );
        assert_eq!(
            records_error(
                "[[records.kind]]\nname = \"A\"\nfields = [{ name = \"X\", at = 1, len = 2, parts = [] }]\n"
            ),
            unknown("records.kind[0].fields[0].parts")
        );
    }

    /// 項目の `sensitive` は真偽値だけを読む（無ければ伏せない）。伏せる項目が 1 つでもあれば、レイアウトが答える
    #[test]
    fn a_field_can_be_sensitive() {
        let masked = |written: &str| {
            LanguageDefinition::parse(&format!(
                "name = \"A\"\nsensitive = true\n[records]\nwidth = 10\nencoding = \"Shift_JIS\"\n\
                 [[records.kind]]\nname = \"Any\"\n\
                 fields = [{{ name = \"X\", at = 1, len = 2 }}, {{ name = \"Y\", at = 3, len = 2{written} }}]\n"
            ))
            .map(|definition| {
                let layout = definition.records().unwrap();
                let fields: Vec<bool> = layout.kinds()[0]
                    .fields()
                    .iter()
                    .map(RecordField::is_masked)
                    .collect();
                (fields, layout.has_masked_field())
            })
        };
        assert_eq!(masked(", sensitive = true"), Ok((vec![false, true], true)));
        assert_eq!(
            masked(", sensitive = false"),
            Ok((vec![false, false], false))
        );
        assert_eq!(masked(""), Ok((vec![false, false], false)));
        for wrong in ["\"yes\"", "1", "[]"] {
            assert_eq!(
                masked(&format!(", sensitive = {wrong}")),
                Err(invalid("records.kind[0].fields[1].sensitive")),
                "{wrong}"
            );
        }
        // 種類も項目もない定義には、伏せる項目がない
        let lengths =
            LanguageDefinition::parse("name = \"A\"\n[records]\nwidth = 8\nunit = \"char\"\n")
                .unwrap();
        assert!(!lengths.records().unwrap().has_masked_field());
    }

    #[test]
    fn missing_keys_are_reported_with_their_location() {
        let missing = |key: &str| LanguageDefinitionError::MissingKey(key.to_string());
        assert_eq!(
            error("name = \"A\"\n[records]\nencoding = \"Shift_JIS\"\n"),
            missing("records.width")
        );
        // バイトで数える（既定）なら、文字コードがなくてはならない
        assert_eq!(
            error("name = \"A\"\n[records]\nwidth = 10\n"),
            missing("records.encoding")
        );
        assert_eq!(
            error("name = \"A\"\n[records]\nwidth = 10\nunit = \"byte\"\n"),
            missing("records.encoding")
        );
        assert_eq!(
            records_error("[[records.kind]]\nwhen = []\n"),
            missing("records.kind[0].name")
        );
        assert_eq!(
            records_error("[[records.kind]]\nname = \"A\"\nwhen = [{ at = 1, len = 1 }]\n"),
            missing("records.kind[0].when[0].is")
        );
        assert_eq!(
            records_error("[[records.kind]]\nname = \"A\"\nfields = [{ name = \"X\", len = 1 }]\n"),
            missing("records.kind[0].fields[0].at")
        );
        assert_eq!(
            records_error("[[records.kind]]\nname = \"A\"\nfields = [{ at = 1, len = 1 }]\n"),
            missing("records.kind[0].fields[0].name")
        );
    }

    #[test]
    fn invalid_values_are_reported_with_their_location() {
        for width in ["0", "-1", "\"10\"", "1.5"] {
            assert_eq!(
                error(&format!(
                    "name = \"A\"\n[records]\nwidth = {width}\nencoding = \"Shift_JIS\"\n"
                )),
                invalid("records.width"),
                "{width}"
            );
        }
        assert_eq!(error("name = \"A\"\nrecords = 1\n"), invalid("records"));
        assert_eq!(records_error("unit = \"bit\"\n"), invalid("records.unit"));
        for encoding in ["SJIS", "Shift-JIS", "UTF8", "Shift_JIS "] {
            assert_eq!(
                error(&format!(
                    "name = \"A\"\n[records]\nwidth = 10\nencoding = \"{encoding}\"\n"
                )),
                invalid("records.encoding"),
                "{encoding}"
            );
        }
        for line_ending in ["CR LF", "CR-LF", "\\r\\n"] {
            assert_eq!(
                records_error(&format!("line_ending = \"{line_ending}\"\n")),
                invalid("records.line_ending"),
                "{line_ending}"
            );
        }
        assert_eq!(
            records_error("kind = { name = \"A\" }\n"),
            invalid("records.kind")
        );
        assert_eq!(
            records_error("[[records.kind]]\nname = \" \"\n"),
            invalid("records.kind[0].name")
        );
        let field = |written: &str| {
            records_error(&format!(
                "[[records.kind]]\nname = \"A\"\nfields = [{{ name = \"X\", {written} }}]\n"
            ))
        };
        assert_eq!(
            field("at = 0, len = 1"),
            invalid("records.kind[0].fields[0].at")
        );
        assert_eq!(
            field("at = 1, len = 0"),
            invalid("records.kind[0].fields[0].len")
        );
        // TOML の整数のいちばん大きい桁と長さでも、桁は数えられる（`width` の外に出るだけ）
        assert_eq!(
            field("at = 9223372036854775807, len = 9223372036854775807"),
            LanguageDefinitionError::OutsideWidth {
                key: "records.kind[0].fields[0]".to_string(),
                width: 10
            }
        );
        assert_eq!(
            field("at = 1, len = 1, align = \"center\""),
            invalid("records.kind[0].fields[0].align")
        );
        for pad in ["\"\"", "\"ab\"", "\"\\n\"", "0"] {
            assert_eq!(
                field(&format!("at = 1, len = 1, pad = {pad}")),
                invalid("records.kind[0].fields[0].pad"),
                "{pad}"
            );
        }
        assert_eq!(
            field("at = 1, len = 1, format = \"MMYY\""),
            invalid("records.kind[0].fields[0].format")
        );
        assert_eq!(
            field("at = 1, len = 1, values = [\"a\"]"),
            invalid("records.kind[0].fields[0].values")
        );
        assert_eq!(
            field("at = 1, len = 1, values = { a = 1 }"),
            invalid("records.kind[0].fields[0].values.a")
        );
        assert_eq!(
            field("at = 1, len = 1, values = { \"\\n\" = \"x\" }"),
            invalid("records.kind[0].fields[0].values.\n")
        );
        let condition = |written: &str| {
            records_error(&format!(
                "[[records.kind]]\nname = \"A\"\nwhen = [{{ at = 1, len = 1, {written} }}]\n"
            ))
        };
        assert_eq!(condition("is = []"), invalid("records.kind[0].when[0].is"));
        assert_eq!(
            condition("is = \"a\""),
            invalid("records.kind[0].when[0].is")
        );
        assert_eq!(
            condition("is = [\"a\", \"\\r\"]"),
            invalid("records.kind[0].when[0].is[1]")
        );
    }

    /// 桁と長さの決まりの誤りも、場所つきで返す
    #[test]
    fn layout_mistakes_are_reported_with_their_location() {
        let kinds = |rest: &str| records_error(&format!("[[records.kind]]\nname = \"A\"\n{rest}"));
        assert_eq!(
            kinds(
                "fields = [{ name = \"X\", at = 1, len = 2 }, { name = \"Y\", at = 9, len = 3 }]\n"
            ),
            LanguageDefinitionError::OutsideWidth {
                key: "records.kind[0].fields[1]".to_string(),
                width: 10
            }
        );
        assert_eq!(
            kinds("when = [{ at = 10, len = 2, is = [\"ab\"] }]\n"),
            LanguageDefinitionError::OutsideWidth {
                key: "records.kind[0].when[0]".to_string(),
                width: 10
            }
        );
        assert_eq!(
            kinds(
                "fields = [{ name = \"X\", at = 1, len = 4 }, { name = \"Y\", at = 6, len = 2 }, { name = \"Z\", at = 4, len = 2 }]\n"
            ),
            LanguageDefinitionError::Overlap {
                key: "records.kind[0].fields[2]".to_string(),
                other: "records.kind[0].fields[0]".to_string()
            }
        );
        assert_eq!(
            kinds("when = [{ at = 1, len = 2, is = [\"01\", \"1\"] }]\n"),
            LanguageDefinitionError::WrongLength {
                key: "records.kind[0].when[0].is[1]".to_string(),
                len: 2
            }
        );
        assert_eq!(
            kinds(
                "fields = [{ name = \"X\", at = 1, len = 2, values = { \"01\" = \"a\", \"見\" = \"b\", \"ｱ\" = \"c\" } }]\n"
            ),
            LanguageDefinitionError::WrongLength {
                key: "records.kind[0].fields[0].values.ｱ".to_string(),
                len: 2
            }
        );
        let unencodable = |key: &str| LanguageDefinitionError::Unencodable {
            key: key.to_string(),
            character: '😀',
            encoding: TextEncoding::ShiftJis,
        };
        assert_eq!(
            kinds("when = [{ at = 1, len = 4, is = [\"😀\"] }]\n"),
            unencodable("records.kind[0].when[0].is[0]")
        );
        assert_eq!(
            kinds("fields = [{ name = \"X\", at = 1, len = 2, pad = \"😀\" }]\n"),
            unencodable("records.kind[0].fields[0].pad")
        );
        assert_eq!(
            kinds("fields = [{ name = \"X\", at = 1, len = 2, values = { \"😀\" = \"a\" } }]\n"),
            unencodable("records.kind[0].fields[0].values.😀")
        );
        // 文字で数えても、文字コードを書いてあれば書けない字を確かめる
        assert_eq!(
            error(
                "name = \"A\"\n[records]\nwidth = 2\nunit = \"char\"\nencoding = \"Shift_JIS\"\n[[records.kind]]\nname = \"A\"\nwhen = [{ at = 1, len = 1, is = [\"😀\"] }]\n"
            ),
            unencodable("records.kind[0].when[0].is[0]")
        );
    }

    #[test]
    fn records_is_one_of_the_engines() {
        assert_eq!(
            error(&format!("{SAMPLE}\n[[rules]]\nmatch = 'a'\nscope = 'x'\n")),
            LanguageDefinitionError::SeveralEngines
        );
        assert_eq!(
            error(&SAMPLE.replace("[records]", "grammar = \"json\"\n[records]")),
            LanguageDefinitionError::SeveralEngines
        );
    }

    /// 誤りの種類（ログの値）は決まった語だけで、書いたキーの名前や値を含まない。利用者に見せる文は英語で、場所を含む
    #[test]
    fn the_kinds_and_messages_of_layout_mistakes() {
        let mistakes = [
            records_error("[[records.kind]]\nfields = []\n"),
            records_error(
                "[[records.kind]]\nname = \"A\"\nfields = [{ name = \"secret\", at = 9, len = 3 }]\n",
            ),
            records_error(
                "[[records.kind]]\nname = \"A\"\nfields = [{ name = \"X\", at = 1, len = 2 }, { name = \"Y\", at = 2, len = 2 }]\n",
            ),
            records_error(
                "[[records.kind]]\nname = \"A\"\nwhen = [{ at = 1, len = 2, is = [\"secret\"] }]\n",
            ),
            records_error(
                "[[records.kind]]\nname = \"A\"\nwhen = [{ at = 1, len = 2, is = [\"😀\"] }]\n",
            ),
        ];
        assert_eq!(
            mistakes.clone().map(|error| error.kind()),
            [
                "missing_key",
                "outside_width",
                "overlap",
                "wrong_length",
                "unencodable"
            ]
        );
        assert_eq!(
            mistakes.map(|error| error.to_string()),
            [
                "\"records.kind[0].name\" is missing",
                "\"records.kind[0].fields[0]\" goes past the width (10)",
                "\"records.kind[0].fields[1]\" overlaps \"records.kind[0].fields[0]\"",
                "\"records.kind[0].when[0].is[0]\" must be 2 long, the same as \"len\"",
                "\"records.kind[0].when[0].is[0]\" has \"😀\", which cannot be written in Shift_JIS",
            ]
        );
    }
}
