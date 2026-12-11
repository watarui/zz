//! 固定長のレコードのテスト。例のレイアウトはどれも作り話。

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use proptest::prelude::*;

use super::*;
use crate::encoding::{
    CodeWidths, EncodeError, LineEnding, SaveLineEndings, TextEncoding, decode_as, encode,
};
use crate::text::StringText;

const SJIS: ColumnUnit = ColumnUnit::Byte(TextEncoding::ShiftJis);

fn span(at: usize, len: usize) -> ColumnSpan {
    ColumnSpan::new(at, len).unwrap()
}

/// 左に寄せて半角空白で埋める、値も読み方もない項目
fn field(name: &str, at: usize, len: usize) -> FieldSpec {
    FieldSpec {
        name: name.to_string(),
        span: span(at, len),
        align: FieldAlign::Left,
        pad: ' ',
        values: BTreeMap::new(),
        format: None,
        masked: false,
    }
}

fn when(at: usize, len: usize, is: &[&str]) -> ConditionSpec {
    ConditionSpec {
        span: span(at, len),
        is: is.iter().map(ToString::to_string).collect(),
    }
}

fn kind(name: &str, when: Vec<ConditionSpec>, fields: Vec<FieldSpec>) -> KindSpec {
    KindSpec {
        name: name.to_string(),
        when,
        fields,
    }
}

fn layout(
    width: usize,
    unit: ColumnUnit,
    kinds: Vec<KindSpec>,
) -> Result<RecordLayout, RecordLayoutError> {
    RecordLayout::new(LayoutSpec {
        width: NonZeroUsize::new(width).unwrap(),
        unit,
        line_ending: Some(LineEnding::Crlf),
        kinds,
    })
}

/// 作り話のレイアウト: 幅は 40 で、桁は Shift_JIS のバイトで数える。頭の 2 桁で見出しの行と明細の行に分かれる
fn sample() -> RecordLayout {
    layout(
        40,
        SJIS,
        vec![
            kind(
                "Header",
                vec![when(1, 2, &["01"])],
                vec![
                    FieldSpec {
                        values: BTreeMap::from([
                            ("01".to_string(), "Header".to_string()),
                            ("02".to_string(), "Detail".to_string()),
                        ]),
                        ..field("Kind", 1, 2)
                    },
                    FieldSpec {
                        format: Some(FieldFormat::Mmdd),
                        ..field("Date", 3, 4)
                    },
                    field("Title", 7, 34),
                ],
            ),
            kind(
                "Detail",
                vec![when(1, 2, &["02"])],
                vec![
                    field("Kind", 1, 2),
                    field("Code", 3, 16),
                    FieldSpec {
                        align: FieldAlign::Right,
                        pad: '0',
                        format: Some(FieldFormat::Decimal2),
                        ..field("Amount", 19, 12)
                    },
                    field("Name", 31, 10),
                ],
            ),
        ],
    )
    .unwrap()
}

/// 明細の行（40 バイト）。名前の項目（31 桁目から）は「見本ｱｲ」と空白 4 つ
const DETAIL: &str = "02ABCD123456789012000000012345見本ｱｲ    ";

fn sjis(text: &str) -> Vec<u8> {
    encode(
        text,
        TextEncoding::ShiftJis,
        &SaveLineEndings::Uniform(LineEnding::Lf),
    )
    .unwrap()
    .into_owned()
}

/// 行を Shift_JIS にしたときの、文字の始まりの桁（0 から数える。行の長さも入れる）。1 文字ずつでなく、
/// 頭からその文字の前までを符号化して数える（実装と違う求め方の手本）
fn char_starts(line: &str) -> Vec<(usize, usize)> {
    line.char_indices()
        .map(|(offset, _)| (offset, sjis(&line[..offset]).len()))
        .collect()
}

fn field_named<'a>(kind: &'a RecordKind, name: &str) -> &'a RecordField {
    kind.fields()
        .iter()
        .find(|field| field.name() == name)
        .unwrap()
}

#[test]
fn a_span_counts_columns_from_one_and_cannot_be_empty() {
    let span = ColumnSpan::new(31, 10).unwrap();
    assert_eq!((span.at(), span.len(), span.last()), (31, 10, 40));
    assert_eq!(ColumnSpan::new(0, 1), None);
    assert_eq!(ColumnSpan::new(1, 0), None);
    assert_eq!(ColumnSpan::new(usize::MAX, 2), None);
    assert!(ColumnSpan::new(usize::MAX, 1).is_some());
}

/// 読み方は、書いた名前で引く。ASCII の大文字小文字は問わない（ほかの綴りは書き間違い）
#[test]
fn formats_are_read_by_their_written_names() {
    for format in FieldFormat::ALL {
        assert_eq!(FieldFormat::parse(format.name()), Some(format));
        assert_eq!(
            FieldFormat::parse(&format.name().to_ascii_lowercase()),
            Some(format)
        );
        assert_eq!(
            FieldFormat::parse(&format.name().to_ascii_uppercase()),
            Some(format)
        );
    }
    assert_eq!(FieldFormat::parse("yyMMdd"), Some(FieldFormat::Yymmdd));
    assert_eq!(FieldFormat::parse("decimal"), None);
    assert_eq!(FieldFormat::parse("MM-DD"), None);
    assert_eq!(FieldFormat::parse(" MMDD"), None);
}

/// 幅は 1 文字ずつ符号化して数える: 半角カナは Shift_JIS で 1 バイト、UTF-8 で 3 バイト。書けない字は誤り
#[test]
fn widths_are_counted_by_encoding_each_char() {
    let bytes = |encoding| layout(1, ColumnUnit::Byte(encoding), vec![]).unwrap();
    assert_eq!(bytes(TextEncoding::ShiftJis).measure("ｱｲｳ"), Ok(3));
    assert_eq!(bytes(TextEncoding::Utf8).measure("ｱｲｳ"), Ok(9));
    assert_eq!(bytes(TextEncoding::EucJp).measure("ｱ"), Ok(2));
    assert_eq!(bytes(TextEncoding::ShiftJis).measure("見本a"), Ok(5));
    assert_eq!(bytes(TextEncoding::Utf16Le).measure("a😀"), Ok(6));
    assert_eq!(bytes(TextEncoding::ShiftJis).measure(""), Ok(0));
    assert_eq!(
        bytes(TextEncoding::ShiftJis).measure("a😀"),
        Err(EncodeError::Unrepresentable {
            character: '😀',
            offset: 1,
            encoding: TextEncoding::ShiftJis,
        })
    );
    let chars = layout(1, ColumnUnit::Char(None), vec![]).unwrap();
    assert_eq!(chars.measure("見本ｱ😀"), Ok(4));
    let checked = layout(1, ColumnUnit::Char(Some(TextEncoding::ShiftJis)), vec![]).unwrap();
    assert_eq!(checked.measure("見本ｱ"), Ok(3));
    assert!(checked.measure("見😀").is_err());
    assert_eq!(sample().measure(DETAIL), Ok(40));
    assert_eq!(sample().columns(DETAIL).unwrap().width(), 40);
}

#[test]
fn classify_picks_the_first_kind_whose_conditions_all_match() {
    let layout = layout(
        6,
        SJIS,
        vec![
            kind(
                "First",
                vec![when(1, 2, &["01"]), when(5, 1, &["X"])],
                vec![],
            ),
            kind("Second", vec![when(1, 2, &["01", "02"])], vec![]),
            kind("Any", vec![], vec![]),
        ],
    )
    .unwrap();
    let classify = |line| {
        layout
            .columns(line)
            .unwrap()
            .classify()
            .map(RecordKind::name)
    };
    assert_eq!(classify("01abX "), Some("First"));
    // 2 つ目の条件が合わない
    assert_eq!(classify("01abY "), Some("Second"));
    assert_eq!(classify("02abX "), Some("Second"));
    assert_eq!(classify("03abX "), Some("Any"));
    assert_eq!(classify(""), Some("Any"));
    let sample = sample();
    let classify = |line| {
        sample
            .columns(line)
            .unwrap()
            .classify()
            .map(RecordKind::name)
    };
    assert_eq!(classify(DETAIL), Some("Detail"));
    assert_eq!(classify("01"), Some("Header"));
    assert_eq!(classify("03"), None);
    assert_eq!(classify(""), None);
}

/// 行が短くて条件の桁に届かない行・字が条件の端をまたぐ行は、その種類に合わない（またいだ字のバイトが
/// 値と同じでも）
#[test]
fn a_kind_does_not_match_a_short_line_or_a_char_across_the_edge() {
    let layout = layout(
        6,
        SJIS,
        vec![
            kind("Tail", vec![when(4, 2, &["ab"])], vec![]),
            kind("At", vec![when(2, 1, &["@"])], vec![]),
        ],
    )
    .unwrap();
    let classify = |line| {
        layout
            .columns(line)
            .unwrap()
            .classify()
            .map(RecordKind::name)
    };
    assert_eq!(classify("000ab0"), Some("Tail"));
    assert_eq!(classify("000a"), None);
    // 「見」が 3〜4 桁目、「ab」が 5〜6 桁目。条件の始まり（4 桁目）が字の途中
    assert_eq!(classify("00見ab"), None);
    // 条件の終わり（5 桁目）が字の途中
    assert_eq!(classify("000a見"), None);
    assert_eq!(classify("a@xxxx"), Some("At"));
    // 全角空白は Shift_JIS で 81 40。2 バイト目は「@」と同じバイトだが、字の途中なので合わない
    assert_eq!(classify("　xxxx"), None);
}

/// 条件はファイルのバイトで比べる。たとえば Shift_JIS では「¥」も「\」も 5C なので、どちらも同じ値に合う
#[test]
fn conditions_compare_the_encoded_bytes() {
    let bytes = layout(
        2,
        SJIS,
        vec![kind("Mark", vec![when(1, 1, &["\\"])], vec![])],
    )
    .unwrap();
    for line in ["\\a", "¥a"] {
        assert_eq!(
            bytes
                .columns(line)
                .unwrap()
                .classify()
                .map(RecordKind::name),
            Some("Mark"),
            "{line}"
        );
    }
    // 文字で数えるなら、書いた字のまま比べる
    let chars = layout(
        3,
        ColumnUnit::Char(None),
        vec![kind("Mark", vec![when(1, 2, &["見本"])], vec![])],
    )
    .unwrap();
    let classify = |line| {
        chars
            .columns(line)
            .unwrap()
            .classify()
            .map(RecordKind::name)
    };
    assert_eq!(classify("見本a"), Some("Mark"));
    assert_eq!(classify("見a本"), None);
}

#[test]
fn field_at_gives_the_field_in_columns_and_offsets() {
    let layout = sample();
    let columns = layout.columns(DETAIL).unwrap();
    let at = |offset| {
        let found = columns.field_at(offset).unwrap();
        let name = match found.area {
            RecordArea::Field(field) => field.name(),
            RecordArea::Unnamed => "",
        };
        (
            found.kind.name(),
            name,
            found.columns.at(),
            found.columns.last(),
            found.offsets,
        )
    };
    assert_eq!(at(0), ("Detail", "Kind", 1, 2, 0..2));
    assert_eq!(at(1), ("Detail", "Kind", 1, 2, 0..2));
    assert_eq!(at(2), ("Detail", "Code", 3, 18, 2..18));
    assert_eq!(at(29), ("Detail", "Amount", 19, 30, 18..30));
    // 「見本ｱｲ」は UTF-8 で 3 バイトずつ、Shift_JIS で 2・2・1・1 バイト
    assert_eq!(at(30), ("Detail", "Name", 31, 40, 30..46));
    // 字の途中のオフセットは、その字の位置
    assert_eq!(at(34), ("Detail", "Name", 31, 40, 30..46));
    assert_eq!(at(45), ("Detail", "Name", 31, 40, 30..46));
    // 行末（Insert のカーソル）は行の終わりの次の桁。項目の外
    assert_eq!(at(46), ("Detail", "", 41, 41, 46..46));
    assert_eq!(at(99), ("Detail", "", 41, 41, 46..46));
    // 種類の分からない行
    assert_eq!(layout.columns("03").unwrap().field_at(0), None);
}

/// 項目のない桁は名前のない所。範囲は前の項目の終わりから次の項目の始まりまで（後ろに項目がなければ `width` まで）
#[test]
fn columns_without_a_field_are_unnamed_up_to_the_next_field() {
    let layout = layout(
        10,
        SJIS,
        vec![kind(
            "Any",
            vec![],
            vec![field("B", 8, 2), field("A", 3, 2)],
        )],
    )
    .unwrap();
    // 項目は桁の順に並べて持つ
    let names: Vec<&str> = layout.kinds()[0]
        .fields()
        .iter()
        .map(RecordField::name)
        .collect();
    assert_eq!(names, ["A", "B"]);
    let columns = layout.columns("0123456789").unwrap();
    let at = |offset| {
        let found = columns.field_at(offset).unwrap();
        let is_field = matches!(found.area, RecordArea::Field(_));
        (
            is_field,
            found.columns.at(),
            found.columns.len(),
            found.offsets,
        )
    };
    assert_eq!(at(0), (false, 1, 2, 0..2));
    assert_eq!(at(2), (true, 3, 2, 2..4));
    assert_eq!(at(5), (false, 5, 3, 4..7));
    assert_eq!(at(8), (true, 8, 2, 7..9));
    assert_eq!(at(9), (false, 10, 1, 9..10));
    let short = layout.columns("012345").unwrap();
    let found = short.field_at(5).unwrap();
    assert_eq!((found.columns.at(), found.offsets), (5, 4..6));
    let tail = self::layout(10, SJIS, vec![kind("Any", vec![], vec![field("A", 1, 2)])]).unwrap();
    let columns = tail.columns("0123456789").unwrap();
    let at = |offset| {
        let found = columns.field_at(offset).unwrap();
        (
            found.area,
            found.columns.at(),
            found.columns.last(),
            found.offsets,
        )
    };
    assert_eq!(at(5), (RecordArea::Unnamed, 3, 10, 2..10));
    // 行末（行の終わりの次の桁）は、その手前の名前のない所に入れず、1 桁だけの所
    assert_eq!(at(10), (RecordArea::Unnamed, 11, 11, 10..10));
    // `width` より長い行は、`width` の先も行の終わりまで名前のない所
    let long = tail.columns("0123456789ab").unwrap();
    let found = long.field_at(11).unwrap();
    assert_eq!((found.columns.at(), found.columns.last()), (3, 12));
}

/// 項目の値: `values` がなければ中身、あれば意味つきか知らない値。行が短くて届かない・字が端をまたぐなら読めない
#[test]
fn value_reads_the_text_and_its_meaning() {
    let layout = sample();
    let (header, detail) = (&layout.kinds()[0], &layout.kinds()[1]);
    let line = "011207見本の題                          ";
    let columns = layout.columns(line).unwrap();
    assert_eq!(
        columns.value(field_named(header, "Kind")),
        FieldValue::Known {
            text: "01",
            meaning: "Header"
        }
    );
    assert_eq!(
        columns.value(field_named(header, "Date")),
        FieldValue::Plain("1207")
    );
    assert_eq!(
        columns.value(field_named(header, "Title")),
        FieldValue::Plain("見本の題                          ")
    );
    let columns = layout.columns(DETAIL).unwrap();
    assert_eq!(
        columns.value(field_named(detail, "Name")),
        FieldValue::Plain("見本ｱｲ    ")
    );
    // 値は、行の種類によらず項目の桁から読む（明細の行の頭の 2 桁は、見出しの種類の項目では「Detail」）
    assert_eq!(
        columns.value(field_named(header, "Kind")),
        FieldValue::Known {
            text: "02",
            meaning: "Detail"
        }
    );
    let coded = self::layout(
        4,
        SJIS,
        vec![kind(
            "Any",
            vec![],
            vec![FieldSpec {
                values: BTreeMap::from([("01".to_string(), "One".to_string())]),
                ..field("Code", 1, 2)
            }],
        )],
    )
    .unwrap();
    let code = &coded.kinds()[0].fields()[0];
    assert_eq!(
        coded.columns("03ab").unwrap().value(code),
        FieldValue::Unknown("03")
    );
    // 空白だけの値も、`values` になければ知らない値
    assert_eq!(
        coded.columns("  ab").unwrap().value(code),
        FieldValue::Unknown("  ")
    );
    // 行が項目の終わりに届かない（ちょうど届けば読める）
    let short = layout.columns("02ABC").unwrap();
    assert_eq!(
        short.value(field_named(detail, "Code")),
        FieldValue::Incomplete
    );
    assert_eq!(
        short.value(field_named(detail, "Name")),
        FieldValue::Incomplete
    );
    assert_eq!(
        layout
            .columns("011207")
            .unwrap()
            .value(field_named(header, "Date")),
        FieldValue::Plain("1207")
    );
    assert_eq!(
        coded.columns("0").unwrap().value(code),
        FieldValue::Incomplete
    );
    // 「見」が 30〜31 桁目: 金額（19〜30 桁目）の終わりと、名前（31 桁目から）の始まりをまたぐ
    let across = layout
        .columns("02ABCD12345678901200000001234見ｱｲｳｴｵｶｷｸｹ")
        .unwrap();
    for name in ["Amount", "Name"] {
        assert_eq!(
            across.value(field_named(detail, name)),
            FieldValue::Incomplete,
            "{name}"
        );
    }
}

/// `values` は、行の種類の条件と同じ比べ方で引く: バイトで数えるなら符号化したバイト列（文字コードが Shift_JIS なら「¥」も
/// 「\」も 5C なので同じ値）、文字で数えるなら書いた字のまま。同じバイト列になるキーが 2 つあれば、キーの昇順で先のもの
#[test]
fn values_are_looked_up_like_the_conditions() {
    let marked = |unit, values: &[(&str, &str)]| {
        self::layout(
            2,
            unit,
            vec![kind(
                "Any",
                vec![],
                vec![FieldSpec {
                    values: values
                        .iter()
                        .map(|(value, meaning)| (value.to_string(), meaning.to_string()))
                        .collect(),
                    ..field("Mark", 1, 1)
                }],
            )],
        )
        .unwrap()
    };
    // 意味（知らない値なら `?`）
    let value = |layout: &RecordLayout, line: &str| {
        let columns = layout.columns(line).unwrap();
        match columns.value(&layout.kinds()[0].fields()[0]) {
            FieldValue::Known { meaning, .. } => meaning.to_string(),
            FieldValue::Unknown(_) => "?".to_string(),
            other => format!("{other:?}"),
        }
    };
    let yen = [("¥", "Yen")];
    let bytes = marked(SJIS, &yen);
    assert_eq!(value(&bytes, "¥a"), "Yen");
    assert_eq!(value(&bytes, "\\a"), "Yen");
    let chars = marked(ColumnUnit::Char(Some(TextEncoding::ShiftJis)), &yen);
    assert_eq!(value(&chars, "¥a"), "Yen");
    assert_eq!(value(&chars, "\\a"), "?");
    // 「\」は「¥」より先（キーの昇順）
    let both = [("¥", "Yen"), ("\\", "Backslash")];
    let bytes = marked(SJIS, &both);
    assert_eq!(value(&bytes, "¥a"), "Backslash");
    assert_eq!(value(&bytes, "\\a"), "Backslash");
    let chars = marked(ColumnUnit::Char(None), &both);
    assert_eq!(value(&chars, "¥a"), "Yen");
    assert_eq!(value(&chars, "\\a"), "Backslash");
    // 2 バイトの字の値も、符号化したバイト列で引く
    let wide = self::layout(
        2,
        SJIS,
        vec![kind(
            "Any",
            vec![],
            vec![FieldSpec {
                values: BTreeMap::from([("見".to_string(), "See".to_string())]),
                ..field("Wide", 1, 2)
            }],
        )],
    )
    .unwrap();
    assert_eq!(
        wide.columns("見")
            .unwrap()
            .value(&wide.kinds()[0].fields()[0]),
        FieldValue::Known {
            text: "見",
            meaning: "See"
        }
    );
}

/// 行の項目は、種類の項目を桁の順に、番号・範囲・値つきで並べる（名前のない所は入れない）。行が短くて届かない
/// 項目も、空の範囲で入れる
#[test]
fn fields_lists_the_fields_of_the_kind_in_column_order() {
    let layout = sample();
    let listed = |line: &'static str| {
        layout
            .columns(line)
            .unwrap()
            .fields()
            .into_iter()
            .map(|on_line| {
                (
                    on_line.index,
                    on_line.field.name(),
                    on_line.offsets,
                    on_line.value,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(DETAIL),
        [
            (0, "Kind", 0..2, FieldValue::Plain("02")),
            (1, "Code", 2..18, FieldValue::Plain("ABCD123456789012")),
            (2, "Amount", 18..30, FieldValue::Plain("000000012345")),
            (3, "Name", 30..46, FieldValue::Plain("見本ｱｲ    ")),
        ]
    );
    assert_eq!(
        listed("02ABC"),
        [
            (0, "Kind", 0..2, FieldValue::Plain("02")),
            (1, "Code", 2..5, FieldValue::Incomplete),
            (2, "Amount", 5..5, FieldValue::Incomplete),
            (3, "Name", 5..5, FieldValue::Incomplete),
        ]
    );
    // 端をまたぐ字（「見」が 30〜31 桁目）は、始まりの桁のある項目（金額）の範囲に入る
    assert_eq!(
        listed("02ABCD12345678901200000001234見ｱｲｳｴｵｶｷｸｹ")[2..],
        [
            (2, "Amount", 18..32, FieldValue::Incomplete),
            (3, "Name", 32..59, FieldValue::Incomplete),
        ]
    );
    // 種類の分からない行には項目がない
    assert_eq!(listed("03"), []);
    assert_eq!(listed(""), []);
    // 名前のない所を挟んでも、番号は種類の中の項目の順
    let gaps = self::layout(
        10,
        SJIS,
        vec![kind(
            "Any",
            vec![],
            vec![field("B", 8, 2), field("A", 3, 2)],
        )],
    )
    .unwrap();
    let names: Vec<(usize, &str, std::ops::Range<usize>)> = gaps
        .columns("0123456789")
        .unwrap()
        .fields()
        .into_iter()
        .map(|on_line| (on_line.index, on_line.field.name(), on_line.offsets))
        .collect();
    assert_eq!(names, [(0, "A", 2..4), (1, "B", 7..9)]);
}

/// 字の桁は 1 から数える。字の途中のオフセットはその字の桁、行末とその先は行の終わりの次の桁
#[test]
fn column_of_counts_from_one() {
    let layout = sample();
    let columns = layout.columns(DETAIL).unwrap();
    // 「見本ｱｲ」は UTF-8 で 3 バイトずつ、Shift_JIS で 2・2・1・1 バイト
    let at: Vec<usize> = [0, 2, 30, 33, 34, 36, 39, 42, 45, 46, 99]
        .into_iter()
        .map(|offset| columns.column_of(offset))
        .collect();
    assert_eq!(at, [1, 3, 31, 33, 33, 35, 36, 37, 40, 41, 41]);
    assert_eq!(layout.columns("").unwrap().column_of(0), 1);
}

/// 当てたあとの行
fn applied(line: &str, replacement: &FieldReplacement) -> String {
    let mut line = line.to_string();
    line.replace_range(replacement.range.clone(), replacement.text.as_str());
    line
}

#[test]
fn fill_pads_after_a_left_aligned_value() {
    let layout = sample();
    let columns = layout.columns(DETAIL).unwrap();
    let detail = &layout.kinds()[1];
    let replacement = columns.fill(field_named(detail, "Name"), "ｶﾅ").unwrap();
    assert_eq!(replacement.range, 30..46);
    assert_eq!(replacement.text, "ｶﾅ        ");
    assert_eq!(
        applied(DETAIL, &replacement),
        "02ABCD123456789012000000012345ｶﾅ        "
    );
    // 2 バイトの字で項目がちょうど埋まる
    let full = columns
        .fill(field_named(detail, "Name"), "見本見本見")
        .unwrap();
    assert_eq!(full.text, "見本見本見");
    assert_eq!(layout.measure(&applied(DETAIL, &full)), Ok(40));
    // 項目と同じ長さの値は埋めない
    let kind = columns.fill(field_named(detail, "Kind"), "02").unwrap();
    assert_eq!((kind.range, kind.text.as_str()), (0..2, "02"));
}

#[test]
fn fill_pads_before_a_right_aligned_value() {
    let layout = sample();
    let columns = layout.columns(DETAIL).unwrap();
    let replacement = columns
        .fill(field_named(&layout.kinds()[1], "Amount"), "987")
        .unwrap();
    assert_eq!(
        (replacement.range.clone(), replacement.text.as_str()),
        (18..30, "000000000987")
    );
    assert_eq!(
        applied(DETAIL, &replacement),
        "02ABCD123456789012000000000987見本ｱｲ    "
    );
    let empty = columns
        .fill(field_named(&layout.kinds()[1], "Amount"), "")
        .unwrap();
    assert_eq!(empty.text, "000000000000");
}

#[test]
fn fill_reports_why_it_cannot_fill() {
    let layout = sample();
    let detail = &layout.kinds()[1];
    let columns = layout.columns(DETAIL).unwrap();
    let fill = |name, value| columns.fill(field_named(detail, name), value);
    assert_eq!(fill("Name", "a\nb"), Err(FillError::LineBreak));
    assert_eq!(fill("Name", "a\r"), Err(FillError::LineBreak));
    assert_eq!(
        fill("Name", "a😀"),
        Err(FillError::Unencodable(EncodeError::Unrepresentable {
            character: '😀',
            offset: 1,
            encoding: TextEncoding::ShiftJis,
        }))
    );
    assert_eq!(
        fill("Name", "見本見本見本"),
        Err(FillError::TooLong { len: 10, width: 12 })
    );
    let short = layout.columns("02ABC").unwrap();
    assert_eq!(
        short.fill(field_named(detail, "Name"), "a"),
        Err(FillError::LineTooShort { width: 5 })
    );
    // 「見」が 30〜31 桁目: 金額（19〜30 桁目）の終わりと、名前（31 桁目から）の始まりをまたぐ
    let across = "02ABCD12345678901200000001234見ｱｲｳｴｵｶｷｸｹ";
    let columns = layout.columns(across).unwrap();
    assert_eq!(columns.width(), 40);
    for name in ["Amount", "Name"] {
        assert_eq!(
            columns.fill(field_named(detail, name), "1"),
            Err(FillError::CharAcrossEdge),
            "{name}"
        );
    }
    // 全角空白（Shift_JIS で 2 バイト）で埋める 5 バイトの項目
    let wide = self::layout(
        5,
        SJIS,
        vec![kind(
            "Any",
            vec![],
            vec![FieldSpec {
                pad: '　',
                ..field("Wide", 1, 5)
            }],
        )],
    )
    .unwrap();
    let columns = wide.columns("abcde").unwrap();
    let field = &wide.kinds()[0].fields()[0];
    assert_eq!(
        columns.fill(field, "ab"),
        Err(FillError::PadDoesNotFit {
            rest: 3,
            pad_width: 2
        })
    );
    assert_eq!(columns.fill(field, "a").unwrap().text, "a　　");
}

/// 埋める字を除くのは、左寄せなら後ろだけ、右寄せなら前だけ。全部が埋める字なら空
#[test]
fn unpadded_trims_only_the_padded_side() {
    let layout = sample();
    let detail = &layout.kinds()[1];
    let name = field_named(detail, "Name");
    assert_eq!(name.unpadded("見本ｱｲ    "), "見本ｱｲ");
    assert_eq!(name.unpadded("  見 本  "), "  見 本", "前と間の空白は残す");
    assert_eq!(name.unpadded("          "), "");
    assert_eq!(
        name.unpadded("見本0"),
        "見本0",
        "ほかの項目の埋める字は除かない"
    );
    let amount = field_named(detail, "Amount");
    assert_eq!(amount.unpadded("000000012345"), "12345");
    assert_eq!(
        amount.unpadded("000000120300"),
        "120300",
        "後ろと間の 0 は残す"
    );
    assert_eq!(amount.unpadded("000000000000"), "");
    assert_eq!(amount.unpadded("1 "), "1 ");
    assert_eq!(amount.unpadded(""), "");
    // 全角空白（Shift_JIS で 2 バイト）で埋める項目。半角空白は埋める字でない
    let wide = self::layout(
        10,
        SJIS,
        vec![kind(
            "Any",
            vec![],
            vec![
                FieldSpec {
                    pad: '　',
                    ..field("Left", 1, 5)
                },
                FieldSpec {
                    pad: '　',
                    align: FieldAlign::Right,
                    ..field("Right", 6, 5)
                },
            ],
        )],
    )
    .unwrap();
    let fields = wide.kinds()[0].fields();
    let (left, right) = (&fields[0], &fields[1]);
    assert_eq!(left.unpadded("a　　"), "a");
    assert_eq!(left.unpadded("　a 　"), "　a ");
    assert_eq!(right.unpadded("　　a"), "a");
    assert_eq!(right.unpadded("　 a　"), " a　");
}

#[test]
fn check_lists_lines_of_the_wrong_length_or_with_unencodable_chars() {
    let layout = sample();
    let header = "011207見本の題                          ";
    assert_eq!(layout.measure(header), Ok(40));
    let text = format!("{header}\nshort\n\n{DETAIL}\n02😀\n");
    assert_eq!(
        layout.check(&StringText::new(text)),
        [
            RecordProblem::WrongLength { line: 1, length: 5 },
            RecordProblem::WrongLength { line: 2, length: 0 },
            RecordProblem::Unencodable {
                line: 4,
                error: EncodeError::Unrepresentable {
                    character: '😀',
                    offset: 2,
                    encoding: TextEncoding::ShiftJis,
                },
            },
        ]
    );
    // 最後の改行のあとの空の行はレコードに数えない。改行で終わらなければ、最後の行もレコード
    assert_eq!(layout.check(&StringText::new(format!("{DETAIL}\n"))), []);
    assert_eq!(
        layout.check(&StringText::new(format!("{DETAIL}\nshort"))),
        [RecordProblem::WrongLength { line: 1, length: 5 }]
    );
    assert_eq!(layout.check(&StringText::new("")), []);
    assert_eq!(
        layout.check(&StringText::new("\n")),
        [RecordProblem::WrongLength { line: 0, length: 0 }]
    );
    assert_eq!(RecordProblem::WrongLength { line: 3, length: 0 }.line(), 3);
}

/// 作り話の外字のある明細の行（名前の項目の 1 字目が外字 `F040` = U+E000）。バイト列から読んで、その行と、
/// ファイルごとの符号の表を返す
fn with_user_defined_char() -> (String, CodeWidths) {
    let mut body = sjis("02ABCD123456789012000000012345");
    body.extend_from_slice(&[0xF0, 0x40]);
    body.extend_from_slice(&sjis("本ｱｲ    "));
    assert_eq!(body.len(), 40);
    let file = decode_as(&body[..], TextEncoding::ShiftJis).unwrap();
    let codes = file.original_bytes.as_ref().unwrap().code_widths();
    (file.text.as_str().to_string(), codes)
}

/// 外字（標準の書き方では Shift_JIS に書けない字）のある行も、ファイルごとの符号の表があれば桁が数えられる
/// （表にある字は、そのファイルの符号のバイト数で数える）。表がなければ、今までどおり「書けない字」
#[test]
fn a_line_with_a_user_defined_char_is_measured_with_the_file_codes() {
    let layout = sample();
    let (line, codes) = with_user_defined_char();
    assert_eq!(
        codes
            .width_of('\u{E000}', TextEncoding::ShiftJis)
            .map(NonZeroUsize::get),
        Some(2)
    );
    assert_eq!(layout.measure_with(&line, &codes), Ok(40));
    assert_eq!(
        layout.measure(&line),
        Err(EncodeError::Unrepresentable {
            character: '\u{E000}',
            offset: 30,
            encoding: TextEncoding::ShiftJis,
        }),
        "表がなければ、桁を数えられない"
    );
    // 桁の対応表もでき、行の種類と項目が引ける（名前の項目は 31 桁目から 10 桁 = 外字から行末まで）
    let columns = layout.columns_with(&line, &codes).unwrap();
    assert_eq!(columns.width(), 40);
    let kind = columns.classify().unwrap();
    assert_eq!(kind.name(), "Detail");
    assert_eq!(
        columns.value(field_named(kind, "Name")),
        FieldValue::Plain("\u{E000}本ｱｲ    ")
    );
    assert_eq!(columns.column_of(line.find('本').unwrap()), 33);
    // テキスト全体の確かめでも、合わない行にならない
    let text = StringText::new(format!("{line}\n"));
    assert_eq!(layout.check_with(&text, &codes), []);
    assert_eq!(
        layout.check(&text),
        [RecordProblem::Unencodable {
            line: 0,
            error: EncodeError::Unrepresentable {
                character: '\u{E000}',
                offset: 30,
                encoding: TextEncoding::ShiftJis,
            },
        }]
    );
    // 表にある字でも、長さが合わなければ合わない行（桁を数えられるから分かる）
    assert_eq!(
        layout.check_with(&StringText::new(format!("{line}\u{E000}\n")), &codes),
        [RecordProblem::WrongLength {
            line: 0,
            length: 42
        }]
    );
}

/// ファイルの符号で書く字のうしろの桁も、条件と値が合う（符号そのものは持たず、桁をそろえる詰め物で比べるので、
/// うしろの桁がずれない）
#[test]
fn the_columns_after_a_file_code_are_compared_by_their_own_bytes() {
    let mut body = sjis("01");
    body.extend_from_slice(&[0xF0, 0x40]);
    body.extend_from_slice(&sjis("本"));
    let file = decode_as(&body[..], TextEncoding::ShiftJis).unwrap();
    let codes = file.original_bytes.as_ref().unwrap().code_widths();
    let line = file.text.as_str();
    assert_eq!(line, "01\u{E000}本");
    let layout = layout(
        6,
        SJIS,
        vec![kind(
            "After",
            vec![when(5, 2, &["本"])],
            vec![FieldSpec {
                values: BTreeMap::from([("本".to_string(), "Book".to_string())]),
                ..field("Tail", 5, 2)
            }],
        )],
    )
    .unwrap();
    let columns = layout.columns_with(line, &codes).unwrap();
    let kind = columns.classify().expect("5 桁目からの条件が合う");
    assert_eq!(kind.name(), "After");
    assert_eq!(
        columns.value(field_named(kind, "Tail")),
        FieldValue::Known {
            text: "本",
            meaning: "Book"
        }
    );
}

/// EUC-JP の補助漢字は 3 バイト（表にある字は、そのファイルの符号のバイト数で数える。標準の書き方では書けない字で、
/// 標準で書けるものは 2 バイトに縮むので、表で数えるかで桁が変わる）
#[test]
fn a_supplementary_kanji_in_the_file_codes_counts_as_three_bytes() {
    let body = [0x8F, 0xB0, 0xA1, b'a', b'b'];
    let file = decode_as(&body[..], TextEncoding::EucJp).unwrap();
    let line = file.text.as_str();
    let codes = file.original_bytes.as_ref().unwrap().code_widths();
    let character = line.chars().next().unwrap();
    assert_eq!(
        crate::encoding::encode_char(character, TextEncoding::EucJp),
        None,
        "標準の書き方では書けない補助漢字"
    );
    assert_eq!(
        codes
            .width_of(character, TextEncoding::EucJp)
            .map(NonZeroUsize::get),
        Some(3)
    );
    // ほかの文字コードで書くときは、この表は使わない
    assert_eq!(codes.width_of(character, TextEncoding::ShiftJis), None);
    let euc_jp = layout(5, ColumnUnit::Byte(TextEncoding::EucJp), vec![]).unwrap();
    assert_eq!(euc_jp.measure_with(line, &codes), Ok(5));
    assert!(euc_jp.measure(line).is_err());
    let shift_jis = layout(5, SJIS, vec![]).unwrap();
    assert!(
        shift_jis.measure_with(line, &codes).is_err(),
        "定義が Shift_JIS なら、EUC-JP の表は使わない"
    );
}

#[test]
fn a_layout_keeps_what_was_written() {
    let layout = sample();
    assert_eq!(layout.width(), 40);
    assert_eq!(layout.unit(), SJIS);
    assert_eq!(layout.encoding(), Some(TextEncoding::ShiftJis));
    assert_eq!(layout.line_ending(), Some(LineEnding::Crlf));
    let header = &layout.kinds()[0];
    assert_eq!(header.name(), "Header");
    assert_eq!(header.conditions()[0].span(), span(1, 2));
    let kind = field_named(header, "Kind");
    assert_eq!(kind.values().get("02").map(String::as_str), Some("Detail"));
    let amount = field_named(&layout.kinds()[1], "Amount");
    assert_eq!(
        (amount.span(), amount.align(), amount.pad(), amount.format()),
        (
            span(19, 12),
            FieldAlign::Right,
            '0',
            Some(FieldFormat::Decimal2)
        )
    );
    // 種類のないレイアウトも作れる（長さの確かめだけに使う）
    assert_eq!(self::layout(3, SJIS, vec![]).unwrap().kinds(), []);
}

/// 読むときに 1 度だけ確かめる。誤りは、定義に書いた順の番号で場所を指す
#[test]
fn a_layout_is_checked_once_when_it_is_made() {
    let error = |kinds| layout(10, SJIS, kinds).unwrap_err();
    assert_eq!(
        error(vec![
            kind("A", vec![], vec![]),
            kind("B", vec![when(1, 2, &["01"]), when(9, 3, &["abc"])], vec![]),
        ]),
        RecordLayoutError::ConditionOutsideWidth {
            kind: 1,
            condition: 1
        }
    );
    assert_eq!(
        error(vec![kind("A", vec![when(1, 2, &[])], vec![])]),
        RecordLayoutError::NoConditionValues {
            kind: 0,
            condition: 0
        }
    );
    assert_eq!(
        error(vec![kind("A", vec![when(1, 2, &["01", "😀"])], vec![])]),
        RecordLayoutError::ConditionValueUnencodable {
            kind: 0,
            condition: 0,
            value: 1,
            error: EncodeError::Unrepresentable {
                character: '😀',
                offset: 0,
                encoding: TextEncoding::ShiftJis,
            },
        }
    );
    // 「見」は Shift_JIS で 2 バイトなので合う。「ｱ」は 1 バイトで合わない
    assert_eq!(
        error(vec![kind("A", vec![when(1, 2, &["見", "ｱ"])], vec![])]),
        RecordLayoutError::ConditionValueLength {
            kind: 0,
            condition: 0,
            value: 1,
            len: 2
        }
    );
    assert_eq!(
        error(vec![kind(
            "A",
            vec![],
            vec![field("X", 1, 2), field("Y", 5, 7)]
        )]),
        RecordLayoutError::FieldOutsideWidth { kind: 0, field: 1 }
    );
    assert_eq!(
        error(vec![kind(
            "A",
            vec![],
            vec![FieldSpec {
                pad: '😀',
                ..field("X", 1, 2)
            }]
        )]),
        RecordLayoutError::PadUnencodable {
            kind: 0,
            field: 0,
            error: EncodeError::Unrepresentable {
                character: '😀',
                offset: 0,
                encoding: TextEncoding::ShiftJis,
            },
        }
    );
}

/// 項目の誤りも、定義に書いた順の番号で場所を指す
#[test]
fn fields_are_checked_once_when_a_layout_is_made() {
    let error = |kinds| layout(10, SJIS, kinds).unwrap_err();
    let with_values = |values: &[(&str, &str)]| FieldSpec {
        values: values
            .iter()
            .map(|(value, meaning)| (value.to_string(), meaning.to_string()))
            .collect(),
        ..field("X", 1, 2)
    };
    assert_eq!(
        error(vec![kind("A", vec![], vec![with_values(&[("😀", "x")])])]),
        RecordLayoutError::FieldValueUnencodable {
            kind: 0,
            field: 0,
            value: "😀".to_string(),
            error: EncodeError::Unrepresentable {
                character: '😀',
                offset: 0,
                encoding: TextEncoding::ShiftJis,
            },
        }
    );
    assert_eq!(
        error(vec![kind(
            "A",
            vec![],
            vec![with_values(&[("01", "x"), ("1", "y")])]
        )]),
        RecordLayoutError::FieldValueLength {
            kind: 0,
            field: 0,
            value: "1".to_string(),
            len: 2
        }
    );
    // 重なりは、あとに書いた項目と先に書いた項目の番号で指す
    assert_eq!(
        error(vec![kind(
            "A",
            vec![],
            vec![field("X", 3, 3), field("Y", 9, 1), field("Z", 1, 3)]
        )]),
        RecordLayoutError::FieldsOverlap {
            kind: 0,
            field: 2,
            other: 0
        }
    );
    // 隣り合うだけなら重ならない
    assert!(
        layout(
            10,
            SJIS,
            vec![kind("A", vec![], vec![field("X", 1, 3), field("Y", 4, 7)])]
        )
        .is_ok()
    );
    // 文字で数えるなら、長さは文字の数
    assert!(
        layout(
            2,
            ColumnUnit::Char(None),
            vec![kind("A", vec![when(1, 2, &["見本"])], vec![])]
        )
        .is_ok()
    );
}

/// 行に入れる字: ASCII と、半角カナ（`Shift_JIS` で 1 バイト）と、全角（2 バイト）
fn piece() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => "[0-9A-Z ]",
        2 => "[ｦ-ﾟ]",
        2 => "[ぁ-ん見本漢字　¥]",
    ]
}

fn line(max: usize) -> impl Strategy<Value = String> {
    proptest::collection::vec(piece(), 0..max).prop_map(|pieces| pieces.concat())
}

/// まれに Shift_JIS・EUC-JP で書けない字を混ぜた行
fn line_with_unencodable(max: usize) -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        20 => piece(),
        1 => prop::sample::select(vec!["😀", "€", "\u{1F600}x"]).prop_map(str::to_string),
    ];
    proptest::collection::vec(piece, 0..max).prop_map(|pieces| pieces.concat())
}

/// 重ならない項目の並び（すき間を空けて桁の順に置く）と、それが収まる幅
fn fields_and_width() -> impl Strategy<Value = (Vec<FieldSpec>, usize)> {
    (
        proptest::collection::vec((0usize..3, 1usize..5), 0..5),
        0usize..3,
    )
        .prop_map(|(places, extra)| {
            let mut at = 1;
            let mut fields = Vec::new();
            for (index, (gap, len)) in places.into_iter().enumerate() {
                at += gap;
                fields.push(field(&format!("F{index}"), at, len));
                at += len;
            }
            (fields, at - 1 + extra.max(1))
        })
}

/// 条件の値に使う字（行にもよく出る字）
fn condition_piece() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["0", "1", "ｱ", "見", "　"])
}

/// 条件: 始まりの桁と、同じ長さ（バイトで数える）の値の並び
fn condition() -> impl Strategy<Value = (usize, Vec<String>)> {
    (
        1usize..9,
        proptest::collection::vec(proptest::collection::vec(condition_piece(), 1..3), 1..4),
    )
        .prop_map(|(at, values)| {
            let values: Vec<String> = values.into_iter().map(|pieces| pieces.concat()).collect();
            let len = sjis(&values[0]).len();
            let values = values
                .into_iter()
                .filter(|value| sjis(value).len() == len)
                .collect();
            (at, values)
        })
}

/// 条件をバイト列で素直に比べる手本: 行を符号化し、条件の桁の両端が字の境目にあって、その桁のバイト列が
/// 値を符号化したもののどれかに等しい
fn classify_by_bytes(kinds: &[Vec<(usize, Vec<String>)>], line: &str) -> Option<usize> {
    let bytes = sjis(line);
    let mut bounds: BTreeSet<usize> = char_starts(line).into_iter().map(|(_, at)| at).collect();
    bounds.insert(bytes.len());
    kinds.iter().position(|conditions| {
        conditions.iter().all(|(at, values)| {
            let start = at - 1;
            let end = start + sjis(&values[0]).len();
            bounds.contains(&start)
                && bounds.contains(&end)
                && values
                    .iter()
                    .any(|value| bytes.get(start..end) == Some(sjis(value).as_slice()))
        })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// バイトで数えた行の長さは、その行を符号化したバイト数（BOM は数えない）。書けない字の誤りも同じ
    #[test]
    fn measuring_in_bytes_counts_the_encoded_bytes(line in line_with_unencodable(24)) {
        for encoding in TextEncoding::ALL {
            let layout = layout(1, ColumnUnit::Byte(encoding), vec![]).unwrap();
            let encoded = encode(&line, encoding, &SaveLineEndings::Uniform(LineEnding::Lf))
                .map(|bytes| bytes.len() - encoding.byte_order_mark().len());
            prop_assert_eq!(layout.measure(&line), encoded.clone());
            prop_assert_eq!(layout.columns(&line).map(|columns| columns.width()), encoded);
        }
    }

    /// 置き換えられたら、当てたあとの行の長さは変わらず、項目の外の桁は 1 バイトも変わらず、項目の中は
    /// 「値 + 埋め」（右寄せなら「埋め + 値」）。置き換えられないわけは、バイト列で数えた手本と同じ
    #[test]
    fn filling_keeps_the_length_and_every_column_outside_the_field(
        (width, at, len) in (1usize..30)
            .prop_flat_map(|width| (Just(width), 1..=width))
            .prop_flat_map(|(width, at)| (Just(width), Just(at), 1..=width - at + 1)),
        align in prop_oneof![Just(FieldAlign::Left), Just(FieldAlign::Right)],
        pad in prop::sample::select(vec![' ', '0', '　', 'ｰ']),
        line in line(30),
        value in line(4),
    ) {
        let layout = layout(width, SJIS, vec![kind("Any", vec![], vec![FieldSpec { align, pad, ..field("F", at, len) }])]).unwrap();
        let field = &layout.kinds()[0].fields()[0];
        let columns = layout.columns(&line).unwrap();
        let before = sjis(&line);
        let (start, end) = (at - 1, at - 1 + len);
        let mut bounds: BTreeSet<usize> = char_starts(&line).into_iter().map(|(_, at)| at).collect();
        bounds.insert(before.len());
        let value_len = sjis(&value).len();
        let pad_width = sjis(&pad.to_string()).len();
        let expected = if value_len > len {
            Some(FillError::TooLong { len, width: value_len })
        } else if before.len() < end {
            Some(FillError::LineTooShort { width: before.len() })
        } else if !bounds.contains(&start) || !bounds.contains(&end) {
            Some(FillError::CharAcrossEdge)
        } else if !(len - value_len).is_multiple_of(pad_width) {
            Some(FillError::PadDoesNotFit { rest: len - value_len, pad_width })
        } else {
            None
        };
        let filled = columns.fill(field, &value);
        prop_assert_eq!(filled.clone().err(), expected);
        if let Ok(replacement) = filled {
            let after = applied(&line, &replacement);
            prop_assert_eq!(layout.measure(&after), layout.measure(&line));
            let after = sjis(&after);
            prop_assert_eq!(&after[..start], &before[..start]);
            prop_assert_eq!(&after[end..], &before[end..]);
            let pads = pad.to_string().repeat((len - value_len) / pad_width);
            let inside = match align {
                FieldAlign::Left => format!("{value}{pads}"),
                FieldAlign::Right => format!("{pads}{value}"),
            };
            prop_assert_eq!(&after[start..end], &sjis(&inside)[..]);
        }
    }

    /// `unpadded` は `fill` の逆: 行から読めた値から埋める字を除いて `fill` に渡すと、同じ範囲が元の値に戻る
    /// （何も直さずに確定しても、本文は変わらない）。逆向きは、どんな値も `fill` で埋めてから除くと、値から除いた
    /// ものと同じ（値の側の端にある埋める字は、`fill` の埋めと見分けられないので残らない）。除くのは 1 度で足りる
    #[test]
    fn unpadded_undoes_fill(
        (width, at, len) in (1usize..30)
            .prop_flat_map(|width| (Just(width), 1..=width))
            .prop_flat_map(|(width, at)| (Just(width), Just(at), 1..=width - at + 1)),
        align in prop_oneof![Just(FieldAlign::Left), Just(FieldAlign::Right)],
        pad in prop::sample::select(vec![' ', '0', '　', 'ｰ']),
        line in line(30),
        value in line(4),
    ) {
        let layout = layout(width, SJIS, vec![kind("Any", vec![], vec![FieldSpec { align, pad, ..field("F", at, len) }])]).unwrap();
        let field = &layout.kinds()[0].fields()[0];
        let columns = layout.columns(&line).unwrap();
        let unpadded = field.unpadded(&value);
        prop_assert_eq!(field.unpadded(unpadded), unpadded);
        match align {
            FieldAlign::Left => prop_assert!(value.starts_with(unpadded)),
            FieldAlign::Right => prop_assert!(value.ends_with(unpadded)),
        }
        if let FieldValue::Plain(text) = columns.value(field) {
            let replacement = columns.fill(field, field.unpadded(text));
            prop_assert_eq!(replacement.map(|replacement| applied(&line, &replacement)), Ok(line.clone()));
        } else {
            prop_assert_eq!(columns.value(field), FieldValue::Incomplete);
        }
        if let Ok(replacement) = columns.fill(field, &value) {
            prop_assert_eq!(field.unpadded(&replacement.text), unpadded);
        }
    }

    /// 行の種類は、条件をバイト列で素直に比べる手本と同じ
    #[test]
    fn classify_agrees_with_comparing_the_bytes(
        kinds in proptest::collection::vec(proptest::collection::vec(condition(), 0..3), 1..4),
        line in proptest::collection::vec(
            prop_oneof![3 => condition_piece(), 1 => prop::sample::select(vec!["2", "ｲ", "本"])],
            0..10,
        ).prop_map(|pieces| pieces.concat()),
    ) {
        let specs = kinds
            .iter()
            .enumerate()
            .map(|(index, conditions)| KindSpec {
                name: format!("K{index}"),
                when: conditions
                    .iter()
                    .map(|(at, values)| ConditionSpec {
                        span: span(*at, sjis(&values[0]).len()),
                        is: values.clone(),
                    })
                    .collect(),
                fields: Vec::new(),
            })
            .collect();
        let layout = layout(20, SJIS, specs).unwrap();
        let classified = layout.columns(&line).unwrap().classify().map(|kind| kind.name().to_string());
        prop_assert_eq!(classified, classify_by_bytes(&kinds, &line).map(|index| format!("K{index}")));
    }

    /// どの位置の項目も、項目の範囲と食い違わない: その位置の字を含み、項目の中なら項目の桁、外なら項目と
    /// 重ならない名前のない所。違う位置の範囲は、同じか重ならない
    #[test]
    fn field_at_agrees_with_the_field_spans(
        (fields, width) in fields_and_width(),
        line in line(16),
    ) {
        let layout = layout(width, SJIS, vec![kind("Any", vec![], fields)]).unwrap();
        let fields = layout.kinds()[0].fields();
        let columns = layout.columns(&line).unwrap();
        let starts = char_starts(&line);
        let line_width = sjis(&line).len();
        // 始まりの桁が `column` より前でない最初の字のオフセット
        let offset_from = |column: usize| {
            starts.iter().find(|(_, at)| *at >= column).map_or(line.len(), |(offset, _)| *offset)
        };
        let mut spans = Vec::new();
        for (offset, column) in starts.iter().copied().chain([(line.len(), line_width)]) {
            let found = columns.field_at(offset).unwrap();
            let range = found.columns.at() - 1..found.columns.last();
            prop_assert!(range.contains(&column), "{:?} {}", range, column);
            if offset < line.len() {
                prop_assert!(found.offsets.contains(&offset));
            }
            prop_assert_eq!(found.offsets.clone(), offset_from(range.start)..offset_from(range.end));
            match found.area {
                RecordArea::Field(field) => prop_assert_eq!(field.span(), found.columns),
                RecordArea::Unnamed => {
                    for field in fields {
                        let other = field.span().at() - 1..field.span().last();
                        prop_assert!(other.end <= range.start || range.end <= other.start);
                    }
                    prop_assert!(
                        range.start == 0
                            || range.start == line_width
                            || fields.iter().any(|field| field.span().last() == range.start)
                    );
                    prop_assert!(
                        range.end >= width || fields.iter().any(|field| field.span().at() - 1 == range.end)
                    );
                }
            }
            spans.push(range);
        }
        for one in &spans {
            for other in &spans {
                prop_assert!(one == other || one.end <= other.start || other.end <= one.start);
            }
        }
    }

    /// 行の項目は、種類の項目を桁の順に全部並べたもの。範囲は昇順で重ならず、文字の境目にあり、空でなければその頭の
    /// 位置の項目（`field_at`）と同じ項目・同じ範囲。値は、項目の両端が字の境目で行の中ならその範囲の中身
    /// （バイト列で数えた手本と同じ）、そうでなければ読めない
    #[test]
    fn fields_agree_with_field_at_and_the_bytes(
        (fields, width) in fields_and_width(),
        line in line(16),
    ) {
        let layout = layout(width, SJIS, vec![kind("Any", vec![], fields)]).unwrap();
        let kind_fields = layout.kinds()[0].fields();
        let columns = layout.columns(&line).unwrap();
        let listed = columns.fields();
        let mut bounds: BTreeSet<usize> = char_starts(&line).into_iter().map(|(_, at)| at).collect();
        bounds.insert(sjis(&line).len());
        prop_assert_eq!(listed.len(), kind_fields.len());
        let mut end = 0;
        for (index, on_line) in listed.iter().enumerate() {
            prop_assert_eq!(on_line.index, index);
            prop_assert!(std::ptr::eq(on_line.field, &raw const kind_fields[index]));
            let offsets = on_line.offsets.clone();
            prop_assert!(end <= offsets.start && offsets.start <= offsets.end && offsets.end <= line.len(), "{:?}", offsets);
            prop_assert!(line.is_char_boundary(offsets.start) && line.is_char_boundary(offsets.end));
            end = offsets.end;
            if !offsets.is_empty() {
                let found = columns.field_at(offsets.start).unwrap();
                prop_assert_eq!(found.area, RecordArea::Field(on_line.field));
                prop_assert_eq!(found.offsets, offsets.clone());
            }
            let span = on_line.field.span();
            let readable = bounds.contains(&(span.at() - 1)) && bounds.contains(&span.last());
            let expected = if readable { FieldValue::Plain(&line[offsets]) } else { FieldValue::Incomplete };
            prop_assert_eq!(on_line.value, expected);
            prop_assert_eq!(columns.value(on_line.field), expected);
        }
    }

    /// 形の合わない行は、長さが `width` と違う行と、書けない字のある行のちょうど全部（最後の改行のあとの空の行は除く）
    #[test]
    fn check_lists_exactly_the_lines_that_do_not_fit(
        lines in proptest::collection::vec(line_with_unencodable(8), 0..6),
        final_newline in any::<bool>(),
        width in 1usize..12,
    ) {
        let mut text = lines.join("\n");
        if final_newline {
            text.push('\n');
        }
        let layout = layout(width, SJIS, vec![]).unwrap();
        let mut records: Vec<&str> = text.split('\n').collect();
        if records.last() == Some(&"") {
            records.pop();
        }
        let expected: Vec<RecordProblem> = records
            .iter()
            .enumerate()
            .filter_map(|(line, record)| {
                match encode(record, TextEncoding::ShiftJis, &SaveLineEndings::Uniform(LineEnding::Lf)) {
                    Ok(bytes) if bytes.len() == width => None,
                    Ok(bytes) => Some(RecordProblem::WrongLength { line, length: bytes.len() }),
                    Err(error) => Some(RecordProblem::Unencodable { line, error }),
                }
            })
            .collect();
        prop_assert_eq!(layout.check(&StringText::new(text.clone())), expected);
    }

    /// どんな行・位置・値でも落ちない（total）
    #[test]
    fn reading_any_line_never_panics(
        line in "\\PC{0,12}|[\r\n\t 0-9ｱ見😀\u{FEFF}]{0,12}",
        value in "\\PC{0,4}|[\r\n 0ｱ見😀]{0,4}",
        offsets in proptest::collection::vec(any::<usize>(), 4),
        text in "[\r\n 0-9ｱ見😀]{0,40}",
    ) {
        let layouts = [
            sample(),
            layout(4, ColumnUnit::Char(None), vec![kind("Any", vec![when(1, 1, &["0"])], vec![field("A", 2, 2)])]).unwrap(),
            layout(4, ColumnUnit::Byte(TextEncoding::Utf16Le), vec![kind("Any", vec![], vec![field("A", 1, 3)])]).unwrap(),
        ];
        for layout in &layouts {
            let _ = layout.measure(&line);
            let _ = layout.check(&StringText::new(text.clone()));
            if let Ok(columns) = layout.columns(&line) {
                let _ = columns.classify();
                let _ = columns.fields();
                for offset in offsets.iter().map(|offset| offset % (line.len() + 3)).chain(offsets.iter().copied()) {
                    let _ = columns.field_at(offset);
                    let _ = columns.column_of(offset);
                }
                for kind in layout.kinds() {
                    for field in kind.fields() {
                        let _ = columns.fill(field, &value);
                        let _ = columns.value(field);
                    }
                }
            }
        }
    }
}
