//! 固定長のレコードの言語のタブで画面に出すもの: カーソルの位置の項目の案内（[`readout`]）と、テキスト全体の
//! 確かめのまとめ（[`check`]。帯の長さの印とステータスバーの数）。
//!
//! 状態機械は置かない（関数と値だけ）。確かめは、打ち終えて [`CHECK_DELAY`] 待ってから Shell が裏で走らせる。新しい
//! 確かめを始めるときに前の仕事を捨てるので、古い結果が届かないよう世代を持つ必要はない。
//!
//! 案内は画面の文にする前の形（[`RecordReadout`]）で返し、文にするのは Shell（言語で変える）。項目の名前・値・
//! 意味は定義ファイルの中身か本文なので、どれもログに出さない（数だけ出す）。
//!
//! 伏せる項目（定義の `sensitive = true`）のある定義で、タブが項目を伏せている（[`FieldMasking::Masked`]）間は、
//! 伏せる項目の値を案内に入れない（[`ReadoutValue::Masked`]）。値を文字列に写す前に分ける。

use std::ops::Range;
use std::time::Duration;

use crate::encoding::{CodeWidths, EncodeError, TextEncoding};
use crate::layout::LONG_LINE_BYTES;
use crate::records::{
    ColumnSpan, FieldFormat, FieldReading, FieldValue, FormatOutcome, RecordArea, RecordField,
    RecordLayout, RecordProblem, record_lines,
};
use crate::syntax::record_fields::MASKABLE_LINE_BYTES;
use crate::text::TextSource;

/// 打ち終えてから、テキスト全体の確かめを始めるまでの待ち
pub const CHECK_DELAY: Duration = Duration::from_millis(300);

/// 帯に出す印の上限（数は全部数える）
pub const MAX_LENGTH_MARKS: usize = 1000;

/// 項目の伏せ字（タブごと。既定は伏せる。セッションには書かない）。伏せる項目のない定義では、どちらでも同じ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldMasking {
    /// 伏せる項目を伏せて描き、案内にも値を出さない
    #[default]
    Masked,
    /// 伏せる項目も見せる
    Unmasked,
}

/// カーソルの位置の、項目の案内（画面の文にするのは Shell）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordReadout {
    /// レコードでない所（最後の改行のあとの空の行・空のテキスト）
    Outside,
    /// 行が [`LONG_LINE_BYTES`] を超える（対応表を作らない）。項目を伏せているときは、伏せて描く行の境
    /// （[`MASKABLE_LINE_BYTES`]）を超える行も
    TooLong,
    /// その文字コードで書けない字があって、桁を数えられない（ファイルの符号の表にある字は書ける字なので、
    /// ここには来ない）。項目を伏せているときは、書けない字を出さない（`None`。行が丸ごと伏せてあるので、
    /// その字も伏せる）
    Unencodable {
        character: Option<char>,
        encoding: TextEncoding,
    },
    Line(LineReadout),
}

/// レコードの行の上の案内
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineReadout {
    /// カーソルの字の桁（1 から。行末とその先は、行の長さ + 1）
    pub column: usize,
    /// この行の長さ（レイアウトの数え方で）
    pub length: usize,
    /// レコードの長さ（定義の `width`）
    pub width: usize,
    pub place: ReadoutPlace,
}

/// カーソルが、行のどこにいるか
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadoutPlace {
    /// 行の種類が分からない
    UnknownKind,
    /// `width` より先（行が `width` 以上のときの行末と、はみ出した所）
    PastEnd { kind: String },
    /// 名前のない所（定義に書いていない桁）
    Unnamed { kind: String, columns: ColumnSpan },
    /// 項目の中
    Field {
        kind: String,
        name: String,
        columns: ColumnSpan,
        value: ReadoutValue,
    },
}

/// 案内に出す、項目の値
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadoutValue {
    /// 出さない（`values` も `format` もない・行が短いか字が端をまたいで読めない・`format` の値が空）
    None,
    /// `values` にある値と、その意味
    Known { text: String, meaning: String },
    /// `values` にない値
    Unknown { text: String },
    /// `format` で読めた値と、読める形
    Read { text: String, reading: FieldReading },
    /// `format` に合わない値
    Invalid { text: String, format: FieldFormat },
    /// 伏せる項目を伏せている（値・意味・読める形を出さない）
    Masked,
}

/// `cursor`（テキストの中の UTF-8 のオフセット。テキストの終わりより先なら終わり）の、項目の案内。
///
/// 行の長さは `LONG_LINE_BYTES` を超えていないかを先に行の頭どうしの差で見て、超えていれば行を読まない。
/// 行が `width` 以上で、カーソルがその先（ちょうどの行の行末も）にいれば「`width` より先」、行が短ければ、行末の
/// カーソルは次に打つ字が入る項目を指す。
///
/// 伏せる項目のある定義で `masking` が伏せるなら、伏せる項目の値は [`ReadoutValue::Masked`]、書けない字は出さず、
/// 行の長さの境は本文を丸ごと伏せて描く境（[`MASKABLE_LINE_BYTES`]）にする（本文は覆っているのに、案内にだけ項目の
/// 名前と値が出る、をなくす）。
///
/// ファイルの符号の表は使わない（標準の書き方で数える。表で数えるには [`readout_with`]）
#[must_use]
pub fn readout(
    layout: &RecordLayout,
    text: &impl TextSource,
    cursor: usize,
    masking: FieldMasking,
) -> RecordReadout {
    shown(layout, text, cursor, masking, None)
}

/// `cursor` の項目の案内（[`readout`] と同じ）。ファイルの符号の表 `codes` にある字は、そのファイルの符号の
/// バイト数で数えるので、外字・補助漢字のある行も桁が数えられる（[`RecordReadout::Unencodable`] にならない）
#[must_use]
pub fn readout_with(
    layout: &RecordLayout,
    text: &impl TextSource,
    cursor: usize,
    masking: FieldMasking,
    codes: &CodeWidths,
) -> RecordReadout {
    shown(layout, text, cursor, masking, Some(codes))
}

fn shown(
    layout: &RecordLayout,
    text: &impl TextSource,
    cursor: usize,
    masking: FieldMasking,
    codes: Option<&CodeWidths>,
) -> RecordReadout {
    let masks = masking == FieldMasking::Masked && layout.has_masked_field();
    let cursor = cursor.min(text.len());
    let line = text.line_of(cursor);
    if line >= record_lines(text) {
        return RecordReadout::Outside;
    }
    let start = text.line_start(line);
    let end = if line + 1 < text.line_count() {
        // 次の行の頭の前は改行
        text.line_start(line + 1).saturating_sub(1)
    } else {
        text.len()
    };
    let limit = if masks {
        MASKABLE_LINE_BYTES
    } else {
        LONG_LINE_BYTES
    };
    if end.saturating_sub(start) > limit {
        return RecordReadout::TooLong;
    }
    let content = text.line(line);
    let columns = match layout.columns_in(&content, codes) {
        Ok(columns) => columns,
        Err(EncodeError::Unrepresentable {
            character,
            encoding,
            ..
        }) => {
            return RecordReadout::Unencodable {
                character: (!masks).then_some(character),
                encoding,
            };
        }
    };
    let offset = cursor - start;
    let column = columns.column_of(offset);
    let place = match columns.field_at(offset) {
        None => ReadoutPlace::UnknownKind,
        Some(at) if column > layout.width() => ReadoutPlace::PastEnd {
            kind: at.kind.name().to_string(),
        },
        Some(at) => match at.area {
            RecordArea::Unnamed => ReadoutPlace::Unnamed {
                kind: at.kind.name().to_string(),
                columns: at.columns,
            },
            RecordArea::Field(field) => ReadoutPlace::Field {
                kind: at.kind.name().to_string(),
                name: field.name().to_string(),
                columns: at.columns,
                // 伏せるなら、値を文字列に写さない
                value: if masks && field.is_masked() {
                    ReadoutValue::Masked
                } else {
                    readout_value(field, columns.value(field))
                },
            },
        },
    };
    RecordReadout::Line(LineReadout {
        column,
        length: columns.width(),
        width: layout.width(),
        place,
    })
}

/// 項目の値を、案内に出す形にする。`values` と `format` の両方があれば `values` が勝つ（意味の決まった値のほうが強い）
fn readout_value(field: &RecordField, value: FieldValue<'_>) -> ReadoutValue {
    match value {
        FieldValue::Incomplete => ReadoutValue::None,
        FieldValue::Known { text, meaning } => ReadoutValue::Known {
            text: text.to_string(),
            meaning: meaning.to_string(),
        },
        FieldValue::Unknown(text) => ReadoutValue::Unknown {
            text: text.to_string(),
        },
        FieldValue::Plain(text) => match field.format() {
            None => ReadoutValue::None,
            Some(format) => match format.read(text) {
                FormatOutcome::Blank => ReadoutValue::None,
                FormatOutcome::Invalid => ReadoutValue::Invalid {
                    text: text.to_string(),
                    format,
                },
                FormatOutcome::Read(reading) => ReadoutValue::Read {
                    text: text.to_string(),
                    reading,
                },
            },
        },
    }
}

/// テキスト全体の確かめの結果
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LengthCheck {
    /// 形の合わない行を、続いた行でまとめた範囲（行の番号。昇順で、隣り合わない。[`MAX_LENGTH_MARKS`] 個まで）
    pub marks: Vec<Range<usize>>,
    /// 長さが `width` と違う行の数（上限を超えても全部数える）
    pub wrong_length: usize,
    /// その文字コードで書けない字のある行の数（同じく全部）
    pub unencodable: usize,
}

impl LengthCheck {
    /// 形の合わない行の数
    #[must_use]
    pub const fn problems(&self) -> usize {
        self.wrong_length + self.unencodable
    }
}

/// テキスト全体の形の合わない行（[`RecordLayout::check`]）を、帯の印とステータスバーの数にまとめる。
///
/// 続いた行は 1 つの範囲にする。範囲が [`MAX_LENGTH_MARKS`] 個になったら、それより後ろの新しい範囲は作らない
/// （最後の範囲に続く行は、その範囲を延ばす）。数はどの行も数える。
///
/// ファイルの符号の表は使わない（標準の書き方で数える。表で数えるには [`check_with`]）
#[must_use]
pub fn check(layout: &RecordLayout, text: &impl TextSource) -> LengthCheck {
    counted(layout.check(text))
}

/// テキスト全体の形の合わない行（[`check`] と同じ）。ファイルの符号の表 `codes` にある字は、そのファイルの符号の
/// バイト数で数え、「書けない字のある行」に数えない（外字・補助漢字のある行も、長さが合っていれば印を付けない）
#[must_use]
pub fn check_with(
    layout: &RecordLayout,
    text: &impl TextSource,
    codes: &CodeWidths,
) -> LengthCheck {
    counted(layout.check_with(text, codes))
}

fn counted(problems: Vec<RecordProblem>) -> LengthCheck {
    let mut result = LengthCheck::default();
    for problem in problems {
        match problem {
            RecordProblem::WrongLength { .. } => result.wrong_length += 1,
            RecordProblem::Unencodable { .. } => result.unencodable += 1,
        }
        let line = problem.line();
        let room = result.marks.len() < MAX_LENGTH_MARKS;
        match result.marks.last_mut() {
            Some(last) if last.end == line => last.end = line + 1,
            _ if room => result.marks.push(line..line + 1),
            _ => {}
        }
    }
    result
}

/// 行の範囲を、今のテキストのバイトの範囲にする（最初の行の頭から、続く行の頭まで。最後の行なら終わりまで）。
///
/// 変更箇所の印（[`crate::app::change_marks::ChangeMark::bytes`]）の足した・変えた行と同じ決め方。行が空でも改行の
/// 1 バイトが入り、最後の改行のあとの空の行はレコードでないので、[`check`] の範囲なら空にならない
#[must_use]
pub fn line_bytes(lines: &Range<usize>, text: &impl TextSource) -> Range<usize> {
    let at = |line: usize| {
        if line < text.line_count() {
            text.line_start(line)
        } else {
            text.len()
        }
    };
    at(lines.start)..at(lines.end)
}

/// 保存の前の確かめ（形に合わないまま書こうとしていないか）
mod save;

pub use save::{SaveConcerns, save_concerns, save_concerns_with};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::encoding::{decode_as, encode_char};
    use crate::syntax::LanguageDefinition;
    use crate::text::StringText;

    /// 作り話のレイアウト: 幅は 20 で、桁は Shift_JIS のバイトで数える。見出しの行（01）と明細の行（02）。明細の 4 桁目と
    /// 13–14 桁目は名前のない所
    const DEFINITION: &str = r#"
name = "Sample Records"

[records]
width = 20
encoding = "Shift_JIS"

[[records.kind]]
name = "Header"
when = [{ at = 1, len = 2, is = ["01"] }]
fields = [
  { name = "Kind", at = 1, len = 2, values = { "01" = "Header" }, format = "decimal2" },
  { name = "Date", at = 3, len = 4, format = "MMDD" },
  { name = "Title", at = 7, len = 14 },
]

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Type", at = 3, len = 1, values = { "A" = "Add", "C" = "Change" } },
  { name = "Amount", at = 5, len = 8, align = "right", pad = "0", format = "decimal2" },
  { name = "Name", at = 15, len = 6 },
]
"#;

    const HEADER: &str = "011207Sample title  ";
    /// 名前の項目（15 桁目から）は「見本」と空白 2 つ
    const DETAIL: &str = "02A 00012345  見本  ";

    fn layout() -> RecordLayout {
        LanguageDefinition::parse(DEFINITION)
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }

    fn span(at: usize, len: usize) -> ColumnSpan {
        ColumnSpan::new(at, len).unwrap()
    }

    /// `text` の `cursor` の案内（伏せる項目のない形なので、伏せていても同じ）
    fn read(text: &str, cursor: usize) -> RecordReadout {
        readout(
            &layout(),
            &StringText::new(text),
            cursor,
            FieldMasking::Masked,
        )
    }

    /// 1 行目が `line` のテキストで、`column` 桁目（1 から）の字の頭にカーソルを置いたときの、行の上の案内
    fn at_column(line: &str, column: usize) -> LineReadout {
        let offset = line
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([line.len()])
            .find(|&offset| layout().measure(&line[..offset]) == Ok(column - 1))
            .unwrap();
        match read(&format!("{line}\n"), offset) {
            RecordReadout::Line(readout) => Some(readout),
            _ => None,
        }
        .unwrap()
    }

    fn field(kind: &str, name: &str, columns: ColumnSpan, value: ReadoutValue) -> ReadoutPlace {
        ReadoutPlace::Field {
            kind: kind.to_string(),
            name: name.to_string(),
            columns,
            value,
        }
    }

    #[test]
    fn the_samples_fit_the_layout() {
        let layout = layout();
        assert_eq!(layout.measure(HEADER), Ok(20));
        assert_eq!(layout.measure(DETAIL), Ok(20));
    }

    #[test]
    fn a_field_gives_its_kind_name_columns_and_value() {
        let readout = at_column(DETAIL, 3);
        assert_eq!((readout.column, readout.length, readout.width), (3, 20, 20));
        assert_eq!(
            readout.place,
            field(
                "Detail",
                "Type",
                span(3, 1),
                ReadoutValue::Known {
                    text: "A".to_string(),
                    meaning: "Add".to_string(),
                }
            )
        );
        // 項目のどの桁でも同じ項目
        for column in 5..=12 {
            let readout = at_column(DETAIL, column);
            assert_eq!(readout.column, column);
            assert_eq!(
                readout.place,
                field(
                    "Detail",
                    "Amount",
                    span(5, 8),
                    ReadoutValue::Read {
                        text: "00012345".to_string(),
                        reading: FieldReading::Decimal("123.45".to_string()),
                    }
                ),
                "{column}"
            );
        }
        // 全角の字の桁（15・17 桁目）。値も読み方もない項目は、値を出さない
        assert_eq!(
            at_column(DETAIL, 17).place,
            field("Detail", "Name", span(15, 6), ReadoutValue::None)
        );
    }

    #[test]
    fn values_and_formats_become_readout_values() {
        let place = |line: &str, column| at_column(line, column).place;
        let detail = |kind_type: &str, amount: &str| format!("02{kind_type} {amount}  見本  ");
        // `values` にない値
        assert_eq!(
            place(&detail("X", "00012345"), 3),
            field(
                "Detail",
                "Type",
                span(3, 1),
                ReadoutValue::Unknown {
                    text: "X".to_string(),
                }
            )
        );
        // `format` に合わない値・空の値
        assert_eq!(
            place(&detail("C", "0001234x"), 5),
            field(
                "Detail",
                "Amount",
                span(5, 8),
                ReadoutValue::Invalid {
                    text: "0001234x".to_string(),
                    format: FieldFormat::Decimal2,
                }
            )
        );
        assert_eq!(
            place(&detail("C", "        "), 5),
            field("Detail", "Amount", span(5, 8), ReadoutValue::None)
        );
        assert_eq!(
            place("011307Sample title  ", 3),
            field(
                "Header",
                "Date",
                span(3, 4),
                ReadoutValue::Invalid {
                    text: "1307".to_string(),
                    format: FieldFormat::Mmdd,
                }
            )
        );
        assert_eq!(
            place(HEADER, 4),
            field(
                "Header",
                "Date",
                span(3, 4),
                ReadoutValue::Read {
                    text: "1207".to_string(),
                    reading: FieldReading::MonthDay { month: 12, day: 7 },
                }
            )
        );
        // `values` と `format` の両方があれば `values` が勝つ
        assert_eq!(
            place(HEADER, 1),
            field(
                "Header",
                "Kind",
                span(1, 2),
                ReadoutValue::Known {
                    text: "01".to_string(),
                    meaning: "Header".to_string(),
                }
            )
        );
    }

    #[test]
    fn unnamed_columns_and_past_the_end() {
        assert_eq!(
            at_column(DETAIL, 4).place,
            ReadoutPlace::Unnamed {
                kind: "Detail".to_string(),
                columns: span(4, 1),
            }
        );
        assert_eq!(
            at_column(DETAIL, 14).place,
            ReadoutPlace::Unnamed {
                kind: "Detail".to_string(),
                columns: span(13, 2),
            }
        );
        // ちょうどの長さの行の行末は、項目でなく「width より先」
        let end = at_column(DETAIL, 21);
        assert_eq!((end.column, end.length), (21, 20));
        assert_eq!(
            end.place,
            ReadoutPlace::PastEnd {
                kind: "Detail".to_string(),
            }
        );
        // はみ出した行: width までは項目、その先と行末は「width より先」
        let long = format!("{DETAIL}++");
        assert_eq!(at_column(&long, 20).length, 22);
        assert!(matches!(
            at_column(&long, 20).place,
            ReadoutPlace::Field { .. }
        ));
        for column in [21, 22, 23] {
            assert_eq!(
                at_column(&long, column).place,
                ReadoutPlace::PastEnd {
                    kind: "Detail".to_string(),
                },
                "{column}"
            );
        }
    }

    /// 短い行の行末のカーソルは、次に打つ字が入る項目を指す（値は読めないので出さない）
    #[test]
    fn the_end_of_a_short_line_is_the_field_typed_next() {
        let short = "02A 0001";
        let end = at_column(short, 9);
        assert_eq!((end.column, end.length, end.width), (9, 8, 20));
        assert_eq!(
            end.place,
            field("Detail", "Amount", span(5, 8), ReadoutValue::None)
        );
        let after_amount = at_column("02A 00012345", 13);
        assert_eq!(
            after_amount.place,
            ReadoutPlace::Unnamed {
                kind: "Detail".to_string(),
                columns: span(13, 2),
            }
        );
    }

    #[test]
    fn lines_that_are_not_records_or_cannot_be_read() {
        // 最後の改行のあとの空の行と、空のテキストはレコードでない
        let text = format!("{DETAIL}\n");
        assert_eq!(read(&text, text.len()), RecordReadout::Outside);
        assert_eq!(read(&text, text.len() + 5), RecordReadout::Outside);
        assert_eq!(read("", 0), RecordReadout::Outside);
        // 改行で終わらない最後の行と、途中の空の行はレコード
        assert!(matches!(read(DETAIL, DETAIL.len()), RecordReadout::Line(_)));
        assert_eq!(
            read(&format!("\n{DETAIL}"), 0),
            RecordReadout::Line(LineReadout {
                column: 1,
                length: 0,
                width: 20,
                place: ReadoutPlace::UnknownKind,
            })
        );
        // 種類が分からない行も、桁と長さは出す
        assert_eq!(
            at_column("99Unknown kind", 3),
            LineReadout {
                column: 3,
                length: 14,
                width: 20,
                place: ReadoutPlace::UnknownKind,
            }
        );
        // 書けない字
        assert_eq!(
            read(&format!("{DETAIL}\n02😀\n"), DETAIL.len() + 1),
            RecordReadout::Unencodable {
                character: Some('😀'),
                encoding: TextEncoding::ShiftJis,
            }
        );
        // 長すぎる行（ちょうど上限の行は読む）
        let longest = "0".repeat(LONG_LINE_BYTES);
        let text = format!("{DETAIL}\n{longest}\n{DETAIL}");
        assert!(matches!(
            read(&text, DETAIL.len() + 1),
            RecordReadout::Line(_)
        ));
        let text = format!("{DETAIL}\n{longest}0\n{DETAIL}");
        assert_eq!(read(&text, DETAIL.len() + 1), RecordReadout::TooLong);
        assert_eq!(read(&format!("{longest}0"), 0), RecordReadout::TooLong);
        // 隣の行は読める
        assert!(matches!(read(&text, 0), RecordReadout::Line(_)));
        assert!(matches!(read(&text, text.len()), RecordReadout::Line(_)));
    }

    /// 作り話の外字（`F040` = U+E000）のある明細の行（名前の項目の 1 字目）と、そのファイルごとの符号の表
    fn with_user_defined_char() -> (String, CodeWidths) {
        let mut body = b"02A 00012345  ".to_vec();
        body.extend_from_slice(&[0xF0, 0x40]);
        body.extend_from_slice(
            encode_char('本', TextEncoding::ShiftJis)
                .unwrap()
                .as_bytes(),
        );
        body.extend_from_slice(b"  ");
        let file = decode_as(&body[..], TextEncoding::ShiftJis).unwrap();
        let codes = file.original_bytes.as_ref().unwrap().code_widths();
        (file.text.as_str().to_string(), codes)
    }

    /// 外字のある行も、ファイルごとの符号の表を通せば桁が数えられる: 案内には項目が出て、帯の印も付かない
    /// （表を通さなければ、今までどおり「書けない字」）
    #[test]
    fn the_readout_and_the_marks_count_the_file_codes() {
        let (line, codes) = with_user_defined_char();
        let layout = layout();
        let text = StringText::new(format!("{line}\n"));
        // カーソルは外字の上（15 桁目 = 名前の項目の頭）
        let cursor = line.find('\u{E000}').unwrap();
        assert_eq!(
            readout(&layout, &text, cursor, FieldMasking::Masked),
            RecordReadout::Unencodable {
                character: Some('\u{E000}'),
                encoding: TextEncoding::ShiftJis,
            }
        );
        assert_eq!(
            readout_with(&layout, &text, cursor, FieldMasking::Masked, &codes),
            RecordReadout::Line(LineReadout {
                column: 15,
                length: 20,
                width: 20,
                place: field("Detail", "Name", span(15, 6), ReadoutValue::None),
            })
        );
        assert_eq!(check(&layout, &text).unencodable, 1);
        assert_eq!(check_with(&layout, &text, &codes), LengthCheck::default());
    }

    #[test]
    fn record_lines_skip_only_the_empty_line_after_the_last_newline() {
        let count = |text: &str| record_lines(&StringText::new(text));
        assert_eq!(count(""), 0);
        assert_eq!(count("\n"), 1);
        assert_eq!(count("a"), 1);
        assert_eq!(count("a\n"), 1);
        assert_eq!(count("a\n\n"), 2);
        assert_eq!(count("a\nb"), 2);
    }

    #[test]
    fn check_groups_following_lines_and_counts_every_problem() {
        let layout = layout();
        let text = format!("{DETAIL}\nshort\n\n{DETAIL}\n02😀\n{HEADER}\nx\n");
        let checked = check(&layout, &StringText::new(text.as_str()));
        assert_eq!(
            checked,
            LengthCheck {
                marks: vec![1..3, 4..5, 6..7],
                wrong_length: 3,
                unencodable: 1,
            }
        );
        assert_eq!(checked.problems(), 4);
        assert_eq!(
            check(&layout, &StringText::new(format!("{DETAIL}\n{HEADER}\n"))),
            LengthCheck::default()
        );
        assert_eq!(check(&layout, &StringText::new("")).problems(), 0);
    }

    /// 印は上限の数まで。数は上限を超えても全部数え、上限の範囲に続く行はその範囲を延ばす
    #[test]
    fn marks_stop_at_the_limit_but_counts_do_not() {
        let layout = layout();
        let mut text = format!("{DETAIL}\nx\n").repeat(MAX_LENGTH_MARKS + 1);
        text.push_str("x\nx\n");
        let checked = check(&layout, &StringText::new(text));
        assert_eq!(checked.marks.len(), MAX_LENGTH_MARKS);
        let last = 2 * MAX_LENGTH_MARKS - 1;
        assert_eq!(checked.marks.last(), Some(&(last..last + 1)));
        assert_eq!(checked.wrong_length, MAX_LENGTH_MARKS + 3);
        // 最後の印に続く行
        let mut text = format!("{DETAIL}\nx\n").repeat(MAX_LENGTH_MARKS);
        text.push_str("x\nx\n");
        let checked = check(&layout, &StringText::new(text));
        let last = 2 * MAX_LENGTH_MARKS - 1;
        assert_eq!(checked.marks.last(), Some(&(last..last + 3)));
        assert_eq!(checked.problems(), MAX_LENGTH_MARKS + 2);
    }

    #[test]
    fn line_bytes_run_from_the_first_line_to_the_next_line_start() {
        let text = StringText::new("ab\n\ncd\nef");
        assert_eq!(line_bytes(&(0..1), &text), 0..3);
        assert_eq!(line_bytes(&(1..2), &text), 3..4, "空の行は改行の 1 バイト");
        assert_eq!(line_bytes(&(1..3), &text), 3..7);
        assert_eq!(line_bytes(&(3..4), &text), 7..9, "最後の行は終わりまで");
        assert_eq!(line_bytes(&(2..9), &text), 4..9);
    }

    // MARK: 伏せる項目

    /// 偽の秘密の字（伏せる項目の値に入れる）
    const CANARY: &str = "ZZMASKED7";

    /// 作り話のレイアウト: 幅は 24。会員の行（05）の 5–16 桁目が伏せる項目で、`format` があるので、見せれば値を出す
    const MASKED_DEFINITION: &str = r#"
name = "Sample Members"
sensitive = true

[records]
width = 24
encoding = "Shift_JIS"

[[records.kind]]
name = "Member"
when = [{ at = 1, len = 2, is = ["05"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 2, values = { "AB" = "Plain" } },
  { name = "Secret", at = 5, len = 12, format = "decimal2", sensitive = true },
  { name = "Note", at = 17, len = 8 },
]
"#;

    /// 秘密の項目にカナリアを入れた会員の行
    fn member() -> String {
        format!("05AB{CANARY}   note    ")
    }

    fn masked_layout() -> RecordLayout {
        LanguageDefinition::parse(MASKED_DEFINITION)
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }

    fn read_masked(text: &str, cursor: usize, masking: FieldMasking) -> RecordReadout {
        readout(&masked_layout(), &StringText::new(text), cursor, masking)
    }

    /// 伏せているとき、どのカーソルでも案内にカナリアが出ない（伏せる項目は `Masked`）。伏せていない項目の値は出す。
    /// 見せると、伏せる項目の値も出る（見張りが落ちうる）
    #[test]
    fn the_readout_hides_a_masked_value() {
        let line = member();
        assert_eq!(masked_layout().measure(&line), Ok(24));
        let text = format!("{line}\n{line}");
        for cursor in 0..=text.len() + 1 {
            let shown = format!("{:?}", read_masked(&text, cursor, FieldMasking::Masked));
            assert!(!shown.contains(CANARY), "{cursor}: {shown}");
        }
        let place = |masking| match read_masked(&line, 4, masking) {
            RecordReadout::Line(line) => Some(line.place),
            _ => None,
        };
        assert_eq!(
            place(FieldMasking::Masked),
            Some(field("Member", "Secret", span(5, 12), ReadoutValue::Masked))
        );
        assert_eq!(
            place(FieldMasking::Unmasked),
            Some(field(
                "Member",
                "Secret",
                span(5, 12),
                ReadoutValue::Invalid {
                    text: format!("{CANARY}   "),
                    format: FieldFormat::Decimal2,
                }
            ))
        );
        // 伏せない項目の値は、伏せていても出す
        assert!(matches!(
            read_masked(&line, 2, FieldMasking::Masked),
            RecordReadout::Line(LineReadout {
                place: ReadoutPlace::Field {
                    value: ReadoutValue::Known { .. },
                    ..
                },
                ..
            })
        ));
        // 書けない字は、伏せているときは出さない
        let unencodable = format!("05AB😀{CANARY}");
        assert_eq!(
            read_masked(&unencodable, 0, FieldMasking::Masked),
            RecordReadout::Unencodable {
                character: None,
                encoding: TextEncoding::ShiftJis,
            }
        );
        assert_eq!(
            read_masked(&unencodable, 0, FieldMasking::Unmasked),
            RecordReadout::Unencodable {
                character: Some('😀'),
                encoding: TextEncoding::ShiftJis,
            }
        );
    }

    /// 伏せているとき、本文を丸ごと伏せて描く境（`MASKABLE_LINE_BYTES`）を超える行は読まない。見せているとき・伏せる
    /// 項目のない形では、今までの境（`LONG_LINE_BYTES`）まで読む
    #[test]
    fn a_line_longer_than_the_maskable_limit_is_too_long_while_masked() {
        let at_the_limit = format!("{}{}", member(), "x".repeat(MASKABLE_LINE_BYTES - 24));
        assert_eq!(at_the_limit.len(), MASKABLE_LINE_BYTES);
        assert!(matches!(
            read_masked(&at_the_limit, 4, FieldMasking::Masked),
            RecordReadout::Line(_)
        ));
        let past = format!("{at_the_limit}x");
        assert_eq!(
            read_masked(&past, 4, FieldMasking::Masked),
            RecordReadout::TooLong
        );
        assert!(matches!(
            read_masked(&past, 4, FieldMasking::Unmasked),
            RecordReadout::Line(_)
        ));
        assert!(matches!(read(&past, 4), RecordReadout::Line(_)));
    }

    /// 行は ASCII・半角カナ・漢字・書けない字から
    fn line(max: usize) -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                Just("0"),
                Just("2"),
                Just(" "),
                Just("ｱ"),
                Just("見"),
                Just("😀")
            ],
            0..max,
        )
        .prop_map(|pieces| pieces.concat())
    }

    proptest! {
        /// 印の範囲は昇順で隣り合わず、範囲の行の集まりは `RecordLayout::check` の行と同じ。数も同じ
        #[test]
        fn marks_cover_exactly_the_lines_that_do_not_fit(
            lines in proptest::collection::vec(line(6), 0..12),
            final_newline in any::<bool>(),
            width in 1usize..6,
        ) {
            let mut text = lines.join("\n");
            if final_newline {
                text.push('\n');
            }
            let text = StringText::new(text);
            // 確かめは行の長さしか見ないので、項目のない形で
            let definition =
                format!("name = \"Bare\"\n[records]\nwidth = {width}\nencoding = \"Shift_JIS\"\n");
            let definition = LanguageDefinition::parse(&definition).unwrap();
            let layout = definition.records().unwrap();
            let problems = layout.check(&text);
            let checked = check(layout, &text);
            for pair in checked.marks.windows(2) {
                prop_assert!(pair[0].end < pair[1].start, "{:?}", checked.marks);
            }
            let marked: Vec<usize> = checked.marks.iter().flat_map(Clone::clone).collect();
            let lines: Vec<usize> = problems.iter().map(RecordProblem::line).collect();
            prop_assert_eq!(marked, lines);
            prop_assert_eq!(checked.problems(), problems.len());
            for mark in &checked.marks {
                let bytes = line_bytes(mark, &text);
                prop_assert!(bytes.start < bytes.end && bytes.end <= text.len(), "{:?} {:?}", mark, bytes);
                prop_assert_eq!(bytes.start, text.line_start(mark.start));
            }
        }

        /// 伏せる項目にカナリアのある行（前と後ろは勝手な字。種類の分からない行・書けない字・長すぎる行も）で、
        /// 伏せているなら、どのカーソルでも案内にカナリアも書けない字も出ない
        #[test]
        fn the_readout_never_shows_a_masked_value(
            head in prop_oneof![Just("05AB"), Just("05"), Just("99AB"), Just("")],
            before in line(4),
            after in line(12),
            long in any::<bool>(),
            cursor in any::<usize>(),
        ) {
            let padding = if long { "x".repeat(MASKABLE_LINE_BYTES) } else { String::new() };
            let text = format!("{head}{before}{CANARY}{after}\n{head}{CANARY}{padding}\n");
            let text = StringText::new(text);
            let shown = readout(
                &masked_layout(),
                &text,
                cursor % (text.len() + 2),
                FieldMasking::Masked,
            );
            let debug = format!("{shown:?}");
            prop_assert!(!debug.contains(CANARY), "{}", debug);
            prop_assert!(!debug.contains('😀'), "{}", debug);
        }
    }
}
