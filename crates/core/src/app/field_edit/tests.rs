//! 項目の入力欄のテスト。レイアウトはどれも作り話。

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use proptest::prelude::*;

use super::*;
use crate::encoding::{LineEnding, SaveLineEndings, decode_as, encode};
use crate::records::{ColumnUnit, ConditionSpec, FieldAlign, FieldSpec, KindSpec, LayoutSpec};
use crate::syntax::LanguageDefinition;
use crate::text::StringText;

/// 作り話のレイアウト: 幅は 40 で、桁は Shift_JIS のバイトで数える。明細の 18 桁目は名前のない所
const DEFINITION: &str = r#"
name = "Sample Records"

[records]
width = 40
encoding = "Shift_JIS"
line_ending = "CRLF"

[[records.kind]]
name = "Header"
when = [{ at = 1, len = 2, is = ["01"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Date", at = 3, len = 4, format = "MMDD" },
  { name = "Title", at = 7, len = 34 },
]

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2, values = { "02" = "Detail" } },
  { name = "Code", at = 3, len = 15 },
  { name = "Amount", at = 19, len = 12, align = "right", pad = "0", format = "decimal2" },
  { name = "Name", at = 31, len = 10 },
]
"#;

/// 見出しの行（40 バイト）
const HEADER: &str = "011207Sample title                      ";
/// 明細の行（40 バイト）。金額（19〜30 桁目、UTF-8 で 18..30）は `12345` を 0 で埋めたもの、名前（31 桁目から、
/// UTF-8 で 30..46）は「見本ｱｲ」と空白 4 つ
const DETAIL: &str = "02ABCD12345678901 000000012345見本ｱｲ    ";

fn layout_of(definition: &str) -> RecordLayout {
    LanguageDefinition::parse(definition)
        .unwrap()
        .records()
        .unwrap()
        .clone()
}

fn layout() -> RecordLayout {
    layout_of(DEFINITION)
}

/// 行ごとに改行で終わるテキスト
fn text_of(lines: &[&str]) -> StringText {
    StringText::new(
        lines
            .iter()
            .flat_map(|line| [*line, "\n"])
            .collect::<String>(),
    )
}

/// 見出しと明細の 2 行
fn sample() -> StringText {
    text_of(&[HEADER, DETAIL])
}

/// 明細の行（2 行目）の、行の頭から `offset` バイトの位置
fn on_detail(offset: usize) -> usize {
    HEADER.len() + 1 + offset
}

fn span(at: usize, len: usize) -> ColumnSpan {
    ColumnSpan::new(at, len).unwrap()
}

/// `cursor` で開こうとした入力欄と、返したもの（符号の表のないファイル）
fn start(
    layout: &RecordLayout,
    text: &StringText,
    cursor: usize,
) -> (FieldEdit, Vec<FieldEditEffect>) {
    start_with(layout, text, cursor, &CodeWidths::default())
}

/// `cursor` で開こうとした入力欄と、返したもの（ファイルの符号の表 `codes` で数える）
fn start_with(
    layout: &RecordLayout,
    text: &StringText,
    cursor: usize,
    codes: &CodeWidths,
) -> (FieldEdit, Vec<FieldEditEffect>) {
    let mut edit = FieldEdit::default();
    let effects = edit.handle(FieldEditEvent::Open { cursor }, Some(layout), text, codes);
    (edit, effects)
}

/// 入力欄で `value` を確定する（符号の表のないファイル）
fn enter(
    edit: &mut FieldEdit,
    layout: &RecordLayout,
    text: &StringText,
    value: &str,
) -> Vec<FieldEditEffect> {
    enter_with(edit, layout, text, value, &CodeWidths::default())
}

/// 入力欄で `value` を確定する（ファイルの符号の表 `codes` で数える）
fn enter_with(
    edit: &mut FieldEdit,
    layout: &RecordLayout,
    text: &StringText,
    value: &str,
    codes: &CodeWidths,
) -> Vec<FieldEditEffect> {
    edit.handle(
        FieldEditEvent::Submitted(UserText::new(value)),
        Some(layout),
        text,
        codes,
    )
}

fn opened(value: &str) -> Vec<FieldEditEffect> {
    vec![FieldEditEffect::OpenInput {
        value: value.into(),
    }]
}

fn replaced(range: Range<usize>, text: &str) -> Vec<FieldEditEffect> {
    vec![
        FieldEditEffect::Replace {
            range,
            text: text.into(),
        },
        FieldEditEffect::CloseInput,
    ]
}

fn refused(refusal: EditRefusal) -> Vec<FieldEditEffect> {
    vec![FieldEditEffect::Notify(FieldEditNotice::Refused(refusal))]
}

/// 何もしない
fn nothing() -> Vec<FieldEditEffect> {
    Vec::new()
}

fn closed_by_change() -> Vec<FieldEditEffect> {
    vec![
        FieldEditEffect::CloseInput,
        FieldEditEffect::Notify(FieldEditNotice::ClosedByChange),
    ]
}

/// 置き換えを当てたテキスト
fn applied(text: &StringText, effects: &[FieldEditEffect]) -> String {
    let mut text = text.clone();
    for effect in effects {
        if let FieldEditEffect::Replace {
            range,
            text: replacement,
        } = effect
        {
            text.replace(range.clone(), replacement);
        }
    }
    text.into_string()
}

#[test]
fn the_samples_fit_the_layout() {
    let layout = layout();
    assert_eq!(layout.measure(HEADER), Ok(40));
    assert_eq!(layout.measure(DETAIL), Ok(40));
    assert_eq!(&DETAIL[18..30], "000000012345");
    assert_eq!(&DETAIL[30..46], "見本ｱｲ    ");
}

/// 開くと、今の値から埋める字を除いたものを入力欄に入れる（右寄せなら前の、左寄せなら後ろの埋める字）
#[test]
fn opening_fills_the_input_with_the_value_without_its_padding() {
    let layout = layout();
    let text = sample();
    // 項目のどの桁でも、同じ項目
    for offset in [18, 23, 29] {
        let (edit, effects) = start(&layout, &text, on_detail(offset));
        assert_eq!(effects, opened("12345"), "{offset}");
        let field = edit.open().unwrap();
        assert_eq!(
            (field.kind(), field.name(), field.columns()),
            ("Detail", "Amount", span(19, 12))
        );
    }
    // 字の途中のオフセットは、その字の項目
    let (edit, effects) = start(&layout, &text, on_detail(31));
    assert_eq!(effects, opened("見本ｱｲ"));
    assert_eq!(edit.open().unwrap().columns(), span(31, 10));
    // `values` のある項目・見出しの行
    assert_eq!(start(&layout, &text, on_detail(1)).1, opened("02"));
    let (edit, effects) = start(&layout, &text, 10);
    assert_eq!(effects, opened("Sample title"));
    assert_eq!(edit.open().unwrap().kind(), "Header");
    // 全部が埋める字なら空
    let zero = DETAIL.replace("000000012345", "000000000000");
    assert_eq!(start(&layout, &text_of(&[&zero]), 20).1, opened(""));
    // 改行で終わらない最後の行
    assert_eq!(
        start(&layout, &StringText::new(DETAIL), 20).1,
        opened("12345")
    );
}

/// 確定すると、項目の範囲（行の頭 + 項目の UTF-8 の範囲）だけを、寄せて埋めた値にして閉じる
#[test]
fn submitting_replaces_only_the_field_and_closes() {
    let layout = layout();
    let text = sample();
    let (mut edit, _) = start(&layout, &text, on_detail(20));
    let effects = enter(&mut edit, &layout, &text, "1234599");
    assert_eq!(
        effects,
        replaced(on_detail(18)..on_detail(30), "000001234599")
    );
    assert_eq!(edit.open(), None);
    assert_eq!(
        applied(&text, &effects),
        format!("{HEADER}\n02ABCD12345678901 000001234599見本ｱｲ    \n")
    );
    // 左寄せは後ろを埋める。全角と半角カナが混ざっても長さは同じ
    let (mut edit, _) = start(&layout, &text, on_detail(30));
    let effects = enter(&mut edit, &layout, &text, "ｶﾅ漢字");
    assert_eq!(
        effects,
        replaced(on_detail(30)..on_detail(46), "ｶﾅ漢字    ")
    );
    let after = StringText::new(applied(&text, &effects));
    assert_eq!(layout.measure(&after.line(1)), Ok(40));
    // 空なら全部が埋める字
    let (mut edit, _) = start(&layout, &text, on_detail(20));
    assert_eq!(
        enter(&mut edit, &layout, &text, ""),
        replaced(on_detail(18)..on_detail(30), "000000000000")
    );
}

/// 埋めたものが今の中身と同じなら、本文に触れずに閉じる（元に戻す段も、保存していない変更も増やさない）
#[test]
fn submitting_the_same_value_closes_without_touching_the_text() {
    let layout = layout();
    let text = sample();
    for value in ["12345", "012345", "000000012345"] {
        let (mut edit, _) = start(&layout, &text, on_detail(20));
        assert_eq!(
            enter(&mut edit, &layout, &text, value),
            [FieldEditEffect::CloseInput],
            "{value}"
        );
        assert_eq!(edit.open(), None);
    }
    for value in ["見本ｱｲ", "見本ｱｲ  "] {
        let (mut edit, _) = start(&layout, &text, on_detail(30));
        assert_eq!(
            enter(&mut edit, &layout, &text, value),
            [FieldEditEffect::CloseInput],
            "{value}"
        );
    }
}

/// 項目に入らない値は、確定しても何もせず、入力欄は開いたまま（直せば確定できる）
#[test]
fn a_value_that_does_not_fit_keeps_the_input_open() {
    let layout = layout();
    let text = sample();
    let (mut edit, _) = start(&layout, &text, on_detail(20));
    let before = edit.clone();
    for value in ["1234567890123", "12€", "1\n2", "1\r"] {
        assert_eq!(
            enter(&mut edit, &layout, &text, value),
            nothing(),
            "{value}"
        );
        assert_eq!(edit, before);
    }
    assert_eq!(
        enter(&mut edit, &layout, &text, "123456789012"),
        replaced(on_detail(18)..on_detail(30), "123456789012")
    );
    // 名前（10 バイト）に全角 6 字（12 バイト）は入らない
    let (mut edit, _) = start(&layout, &text, on_detail(30));
    assert_eq!(enter(&mut edit, &layout, &text, "見本見本見本"), nothing());
    assert!(edit.open().is_some());
}

/// 埋める字が全角空白（`Shift_JIS` で 2 バイト）の項目は、残りが奇数バイトだと確定できない
#[test]
fn a_wide_pad_needs_an_even_rest() {
    let layout = layout_of(
        r#"
name = "Wide Pad"
[records]
width = 10
encoding = "Shift_JIS"
[[records.kind]]
name = "Any"
fields = [{ name = "Wide", at = 1, len = 5, pad = "　" }]
"#,
    );
    let text = text_of(&["見本a     "]);
    assert_eq!(layout.measure(&text.line(0)), Ok(10));
    let (mut edit, effects) = start(&layout, &text, 0);
    assert_eq!(effects, opened("見本a"));
    assert_eq!(enter(&mut edit, &layout, &text, "ab"), nothing());
    assert_eq!(
        enter(&mut edit, &layout, &text, "a"),
        replaced(0.."見本a".len(), "a　　")
    );
}

#[test]
fn cancelling_and_changes_close_the_input() {
    let layout = layout();
    let text = sample();
    for (event, expected) in [
        (FieldEditEvent::Cancelled, vec![FieldEditEffect::CloseInput]),
        (
            FieldEditEvent::LayoutChanged,
            vec![FieldEditEffect::CloseInput],
        ),
        (FieldEditEvent::TextChanged, closed_by_change()),
    ] {
        let (mut edit, _) = start(&layout, &text, on_detail(20));
        assert_eq!(
            edit.handle(event, Some(&layout), &text, &CodeWidths::default()),
            expected,
            "{event:?}"
        );
        assert_eq!(edit.open(), None, "{event:?}");
    }
}

/// 開いている間の `Open` は何もしない（開いている項目も替えない）
#[test]
fn opening_again_while_open_does_nothing() {
    let layout = layout();
    let text = sample();
    let (mut edit, _) = start(&layout, &text, on_detail(20));
    let before = edit.clone();
    for layout in [Some(&layout), None] {
        assert_eq!(
            edit.handle(
                FieldEditEvent::Open {
                    cursor: on_detail(30)
                },
                layout,
                &text,
                &CodeWidths::default()
            ),
            nothing()
        );
        assert_eq!(edit, before);
    }
}

/// 閉じている間は、`Open` のほかは何もしない
#[test]
fn a_closed_input_ignores_everything_but_open() {
    let layout = layout();
    let text = sample();
    let mut edit = FieldEdit::default();
    for event in [
        FieldEditEvent::Submitted(UserText::new("1")),
        FieldEditEvent::Cancelled,
        FieldEditEvent::TextChanged,
        FieldEditEvent::LayoutChanged,
    ] {
        assert_eq!(
            edit.handle(event, Some(&layout), &text, &CodeWidths::default()),
            nothing(),
            "{event:?}"
        );
        assert_eq!(edit, FieldEdit::default());
    }
}

#[test]
fn opening_outside_a_records_language_tells_so() {
    let mut edit = FieldEdit::default();
    assert_eq!(
        edit.handle(
            FieldEditEvent::Open { cursor: 0 },
            None,
            &sample(),
            &CodeWidths::default()
        ),
        [FieldEditEffect::Notify(FieldEditNotice::NotRecords)]
    );
    assert_eq!(edit.open(), None);
}

/// 開けない所では開かず、わけを知らせる
#[test]
fn where_the_input_does_not_open() {
    let layout = layout();
    // 開けたときだけ開いている
    let refusal = |lines: &[&str], cursor: usize| {
        let (edit, effects) = start(&layout, &text_of(lines), cursor);
        let opened = matches!(effects.as_slice(), [FieldEditEffect::OpenInput { .. }]);
        assert_eq!(edit.open().is_some(), opened, "{effects:?}");
        effects
    };
    let sample = sample();
    // 最後の改行のあとの空の行・空のテキスト・テキストの外
    assert_eq!(
        start(&layout, &sample, sample.len()).1,
        refused(EditRefusal::NotOnField)
    );
    assert_eq!(
        start(&layout, &StringText::new(""), 0).1,
        refused(EditRefusal::NotOnField)
    );
    assert_eq!(
        start(&layout, &StringText::new(DETAIL), usize::MAX).1,
        refused(EditRefusal::NotOnField),
        "改行で終わらない最後の行の行末は width より先"
    );
    // 名前のない所（18 桁目）・ちょうどの長さの行の行末・width より先
    assert_eq!(refusal(&[DETAIL], 17), refused(EditRefusal::NotOnField));
    assert_eq!(
        refusal(&[DETAIL], DETAIL.len()),
        refused(EditRefusal::NotOnField)
    );
    let long = format!("{DETAIL}++");
    assert_eq!(
        refusal(&[&long], DETAIL.len() + 1),
        refused(EditRefusal::NotOnField)
    );
    // 種類が分からない行
    assert_eq!(
        refusal(&["99Unknown kind"], 3),
        refused(EditRefusal::UnknownKind)
    );
    // 長すぎる行（ちょうど上限の行は開ける）
    let longest = format!("02{}", "0".repeat(LONG_LINE_BYTES - 2));
    assert_eq!(refusal(&[&longest], 20), opened(""));
    assert_eq!(
        refusal(&[&format!("{longest}0")], 20),
        refused(EditRefusal::LineTooLong)
    );
    // 書けない字のある行（項目の外にあっても、桁を数えられない）
    assert_eq!(
        refusal(&[&format!("{DETAIL}😀")], 20),
        refused(EditRefusal::LineUnencodable {
            encoding: TextEncoding::ShiftJis
        })
    );
    // 行が短くて項目の終わりに届かない（行末のカーソルは、次に打つ字が入る項目）
    assert_eq!(refusal(&["02ABC"], 2), refused(EditRefusal::LineTooShort));
    assert_eq!(
        refusal(&["02ABCD12345678901 0000"], 22),
        refused(EditRefusal::LineTooShort)
    );
    // 「見」が 17〜18 桁目: 番号（3〜17 桁目）の終わりをまたぐ
    let across = "02ABCD1234567890見000000012345見本ｱｲ    ";
    assert_eq!(layout.measure(across), Ok(40));
    assert_eq!(refusal(&[across], 2), refused(EditRefusal::CharAcrossEdge));
    assert_eq!(refusal(&[across], 20), opened("12345"));
    // 値にタブ（埋める字でない所）
    let tab = "02ABCD12345678901 000000012345a\tb       ";
    assert_eq!(layout.measure(tab), Ok(40));
    assert_eq!(refusal(&[tab], 30), refused(EditRefusal::ControlCharacter));
}

/// 開いたあとに、知らせなしに行が変わった・定義がなくなったら、確定で閉じて知らせる（違う行を置き換えない）
#[test]
fn submitting_after_an_unnoticed_change_closes() {
    let layout = layout();
    let (mut edit, _) = start(&layout, &sample(), on_detail(20));
    let before = edit.clone();
    let changed: [&[&str]; 5] = [
        // 短くなった・金額の終わりを字がまたぐ・見出しの行になった・行がなくなった・書けない字が入った
        &[HEADER, "02ABC"],
        &[HEADER, "02ABCD12345678901 00000001234見ｱｲｳｴｵｶｷｸｹ"],
        &[HEADER, HEADER],
        &[HEADER],
        &[HEADER, "02😀"],
    ];
    for (index, lines) in changed.into_iter().enumerate() {
        let mut edit = before.clone();
        assert_eq!(
            enter(&mut edit, &layout, &text_of(lines), "1"),
            closed_by_change(),
            "{index}"
        );
        assert_eq!(edit.open(), None);
    }
    assert_eq!(
        edit.handle(
            FieldEditEvent::Submitted(UserText::new("1")),
            None,
            &sample(),
            &CodeWidths::default()
        ),
        closed_by_change()
    );
    // 定義を読み直して項目が替わった
    let renamed = layout_of(&DEFINITION.replace("\"Amount\"", "\"Total\""));
    let mut edit = before;
    assert_eq!(
        enter(&mut edit, &renamed, &sample(), "1"),
        closed_by_change()
    );
}

/// 入力欄の値が入るか: 残りの桁・はみ出す桁・書けない字・埋めが割り切れない・改行
#[test]
fn room_tells_how_the_value_fits() {
    let layout = layout();
    let text = sample();
    let (amount, _) = start(&layout, &text, on_detail(20));
    let room =
        |edit: &FieldEdit, value: &str| edit.room(&layout, value, &CodeWidths::default()).unwrap();
    assert_eq!(room(&amount, "12345"), FieldRoom::Fits { rest: 7 });
    assert_eq!(room(&amount, ""), FieldRoom::Fits { rest: 12 });
    assert_eq!(room(&amount, "123456789012"), FieldRoom::Fits { rest: 0 });
    assert_eq!(
        room(&amount, "1234567890123"),
        FieldRoom::TooLong { over: 1 }
    );
    assert_eq!(
        room(&amount, "1€2"),
        FieldRoom::Unencodable {
            character: '€',
            encoding: TextEncoding::ShiftJis
        }
    );
    assert_eq!(room(&amount, "1\n2"), FieldRoom::LineBreak);
    // 全角は 2 桁、半角カナは 1 桁
    let (name, _) = start(&layout, &text, on_detail(30));
    assert_eq!(room(&name, "見本ｱｲ"), FieldRoom::Fits { rest: 4 });
    assert_eq!(room(&name, "見本見本見"), FieldRoom::Fits { rest: 0 });
    assert_eq!(room(&name, "見本見本見本"), FieldRoom::TooLong { over: 2 });
    // 閉じている・項目が定義に見つからない
    assert_eq!(
        FieldEdit::default().room(&layout, "1", &CodeWidths::default()),
        None
    );
    let renamed = layout_of(&DEFINITION.replace("\"Amount\"", "\"Total\""));
    assert_eq!(amount.room(&renamed, "1", &CodeWidths::default()), None);
}

#[test]
fn room_for_a_wide_pad_and_for_counting_chars() {
    let wide = layout_of(
        r#"
name = "Wide Pad"
[records]
width = 5
encoding = "Shift_JIS"
[[records.kind]]
name = "Any"
fields = [{ name = "Wide", at = 1, len = 5, pad = "　" }]
"#,
    );
    let none = CodeWidths::default();
    let (edit, _) = start(&wide, &text_of(&["a　　"]), 0);
    assert_eq!(
        edit.room(&wide, "ab", &none),
        Some(FieldRoom::PadDoesNotFit {
            rest: 3,
            pad_width: 2
        })
    );
    assert_eq!(
        edit.room(&wide, "a", &none),
        Some(FieldRoom::Fits { rest: 4 })
    );
    // 文字で数える（`unit = "char"`）: 全角も 1 桁。文字コードを書いていれば、書けない字を断る
    let chars = |encoding: &str| {
        layout_of(&format!(
            "name = \"Chars\"\n[records]\nwidth = 4\nunit = \"char\"\n{encoding}\n\
             [[records.kind]]\nname = \"Any\"\nfields = [{{ name = \"All\", at = 1, len = 4 }}]\n"
        ))
    };
    let sjis = chars("encoding = \"Shift_JIS\"");
    let (edit, effects) = start(&sjis, &text_of(&["見本  "]), 0);
    assert_eq!(effects, opened("見本"));
    assert_eq!(
        edit.room(&sjis, "見本見", &none),
        Some(FieldRoom::Fits { rest: 1 })
    );
    assert_eq!(
        edit.room(&sjis, "€", &none),
        Some(FieldRoom::Unencodable {
            character: '€',
            encoding: TextEncoding::ShiftJis
        })
    );
    let any = chars("");
    let (edit, _) = start(&any, &text_of(&["見本  "]), 0);
    assert_eq!(
        edit.room(&any, "€😀", &none),
        Some(FieldRoom::Fits { rest: 2 })
    );
    assert_eq!(
        edit.room(&any, "見本見本見", &none),
        Some(FieldRoom::TooLong { over: 1 })
    );
}

/// 外字 `F040`（`U+E000`）が名前の項目の 1 字目にある明細の行を、`Shift_JIS` のバイト列から読んで、そのテキストと
/// ファイルごとの符号の表を返す（標準の書き方では Shift_JIS に書けない字なので、表がなければ桁を数えられない）
fn with_user_defined_char() -> (StringText, CodeWidths) {
    let sjis = |text: &str| {
        encode(
            text,
            TextEncoding::ShiftJis,
            &SaveLineEndings::Uniform(LineEnding::Lf),
        )
        .unwrap()
        .into_owned()
    };
    let mut body = sjis("02ABCD12345678901 000000012345");
    body.extend_from_slice(&[0xF0, 0x40]);
    body.extend_from_slice(&sjis("本ｱｲ    \n"));
    assert_eq!(body.len(), 41, "40 バイトの行と改行");
    let file = decode_as(&body[..], TextEncoding::ShiftJis).unwrap();
    let codes = file.original_bytes.as_ref().unwrap().code_widths();
    assert_eq!(
        codes
            .width_of('\u{E000}', TextEncoding::ShiftJis)
            .map(NonZeroUsize::get),
        Some(2),
        "外字は、このファイルの符号で 2 バイト"
    );
    (StringText::new(file.text.as_str()), codes)
}

/// 外字のある行でも、ファイルごとの符号の表を渡せば入力欄が開く（表にある字は、そのファイルの符号のバイト数で
/// 数える）。確定しても行の長さは変わらない。表がなければ、今までどおり「行に書けない字がある」と断る
#[test]
fn a_line_with_a_user_defined_char_opens_with_the_file_codes() {
    let layout = layout();
    let (text, codes) = with_user_defined_char();
    assert_eq!(
        text.line(0).to_string(),
        "02ABCD12345678901 000000012345\u{E000}本ｱｲ    "
    );
    // 外字の項目（名前。31 桁目から 10 桁）と、外字の外の項目（金額）のどちらも、表がなければ開けない
    for cursor in [20, 30] {
        assert_eq!(
            start(&layout, &text, cursor).1,
            refused(EditRefusal::LineUnencodable {
                encoding: TextEncoding::ShiftJis
            }),
            "{cursor}: 表がなければ桁を数えられない"
        );
    }
    let (edit, effects) = start_with(&layout, &text, 20, &codes);
    assert_eq!(effects, opened("12345"));
    assert_eq!(edit.open().unwrap().columns(), span(19, 12));
    let (mut edit, effects) = start_with(&layout, &text, 30, &codes);
    assert_eq!(effects, opened("\u{E000}本ｱｲ"));
    let open = edit.open().unwrap();
    assert_eq!(
        (open.kind(), open.name(), open.columns()),
        ("Detail", "Name", span(31, 10))
    );
    // 外字を打って確定できる（外字 2 つ = 4 バイト、残り 6 桁を空白で埋める）
    let effects = enter_with(&mut edit, &layout, &text, "\u{E000}\u{E000}", &codes);
    assert_eq!(effects, replaced(30..46, "\u{E000}\u{E000}      "));
    let after = StringText::new(applied(&text, &effects));
    assert_eq!(
        layout.measure_with(&after.line(0), &codes),
        Ok(40),
        "行の長さは変わらない"
    );
    assert_eq!(edit.open(), None);
}

/// 外字は、ファイルごとの符号の表があれば 2 バイトとして項目に入る。表にない字（`€`）は、表があっても断る
#[test]
fn room_counts_a_user_defined_char_with_the_file_codes() {
    let layout = layout();
    let (text, codes) = with_user_defined_char();
    let (edit, _) = start_with(&layout, &text, 30, &codes);
    // 名前の項目は 10 桁。外字は 2 バイト
    for (value, rest) in [
        ("\u{E000}", 8),
        ("\u{E000}\u{E000}", 6),
        ("\u{E000}本ｱｲ", 4),
    ] {
        assert_eq!(
            edit.room(&layout, value, &codes),
            Some(FieldRoom::Fits { rest }),
            "{value}"
        );
    }
    assert_eq!(
        edit.room(&layout, &"\u{E000}".repeat(6), &codes),
        Some(FieldRoom::TooLong { over: 2 })
    );
    // 表にない字は、表があっても書けない字
    assert_eq!(
        edit.room(&layout, "\u{E000}€", &codes),
        Some(FieldRoom::Unencodable {
            character: '€',
            encoding: TextEncoding::ShiftJis
        })
    );
    // 表がなければ、外字も書けない字
    assert_eq!(
        edit.room(&layout, "\u{E000}", &CodeWidths::default()),
        Some(FieldRoom::Unencodable {
            character: '\u{E000}',
            encoding: TextEncoding::ShiftJis
        })
    );
}

/// 本文に入れる字: 半角・半角カナ・全角・全角空白と、まれに Shift_JIS で書けない字とタブ
fn piece() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        12 => prop::sample::select(vec!["0", "1", " ", "ｱ", "ｰ", "見", "　"]),
        1 => prop::sample::select(vec!["😀", "€", "\t"]),
    ]
}

fn line(max: usize) -> impl Strategy<Value = String> {
    proptest::collection::vec(piece(), 0..max).prop_map(|pieces| pieces.concat())
}

/// 行の並び（最後の改行はあるときとないとき）
fn text() -> impl Strategy<Value = String> {
    (proptest::collection::vec(line(14), 1..5), any::<bool>()).prop_map(|(lines, final_newline)| {
        let mut text = lines.join("\n");
        if final_newline {
            text.push('\n');
        }
        text
    })
}

/// 入力欄の値（まれに改行）
fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => line(7),
        1 => line(3).prop_map(|line| format!("{line}\n")),
    ]
}

/// 重ならない項目の並び（すき間を空けて桁の順に置く。寄せ方と埋める字もいろいろ）
fn fields() -> impl Strategy<Value = Vec<FieldSpec>> {
    proptest::collection::vec(
        (
            0usize..3,
            1usize..6,
            any::<bool>(),
            prop::sample::select(vec![' ', '0', '　', 'ｰ']),
        ),
        0..4,
    )
    .prop_map(|places| {
        let mut at = 1;
        let mut fields = Vec::new();
        for (index, (gap, len, right, pad)) in places.into_iter().enumerate() {
            at += gap;
            fields.push(FieldSpec {
                name: format!("F{index}"),
                span: span(at, len),
                align: if right {
                    FieldAlign::Right
                } else {
                    FieldAlign::Left
                },
                pad,
                values: BTreeMap::new(),
                format: None,
                masked: false,
            });
            at += len;
        }
        fields
    })
}

/// 頭が `0` の行の種類と、ほかのどの行にも合う種類。桁の数え方は 3 つ
fn layouts() -> impl Strategy<Value = RecordLayout> {
    (
        fields(),
        fields(),
        0usize..3,
        prop::sample::select(vec![
            ColumnUnit::Byte(TextEncoding::ShiftJis),
            ColumnUnit::Char(None),
            ColumnUnit::Char(Some(TextEncoding::ShiftJis)),
        ]),
    )
        .prop_map(|(zero, rest, extra, unit)| {
            let end = |fields: &[FieldSpec]| fields.last().map_or(1, |field| field.span.last());
            let width = end(&zero).max(end(&rest)) + extra;
            RecordLayout::new(LayoutSpec {
                width: NonZeroUsize::new(width).unwrap(),
                unit,
                line_ending: None,
                kinds: vec![
                    KindSpec {
                        name: "Zero".to_string(),
                        when: vec![ConditionSpec {
                            span: span(1, 1),
                            is: vec!["0".to_string()],
                        }],
                        fields: zero,
                    },
                    KindSpec {
                        name: "Rest".to_string(),
                        when: Vec::new(),
                        fields: rest,
                    },
                ],
            })
            .unwrap()
        })
}

/// 入力の列の 1 つ
#[derive(Debug, Clone)]
enum Step {
    Open(usize),
    Submit(String),
    Cancel,
    LayoutChanged,
    /// 利用者が本文を書き換えた（Shell は `TextChanged` を渡す）
    Edit {
        at: usize,
        removed: usize,
        inserted: String,
    },
    /// 本文が変わったのに `TextChanged` が届かない（Shell の誤り。それでも行の長さは変えない）
    EditUnnoticed {
        at: usize,
        removed: usize,
        inserted: String,
    },
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let edit = || {
        (
            any::<usize>(),
            0usize..4,
            prop_oneof![3 => line(3), 1 => Just("\n".to_string())],
        )
    };
    proptest::collection::vec(
        prop_oneof![
            4 => any::<usize>().prop_map(Step::Open),
            4 => value().prop_map(Step::Submit),
            1 => Just(Step::Cancel),
            1 => Just(Step::LayoutChanged),
            1 => edit().prop_map(|(at, removed, inserted)| Step::Edit { at, removed, inserted }),
            1 => edit().prop_map(|(at, removed, inserted)| Step::EditUnnoticed { at, removed, inserted }),
        ],
        0..12,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// どんなテキスト・どんな入力の列でも落ちない。返すものの並びは決まった形で、置き換えはテキストの中の 1 つの行の
    /// 中の、字の境目の範囲。当てても、その行の長さは変わらず、ほかの行は 1 バイトも変わらない
    #[test]
    fn any_events_keep_every_line_length(
        layout in layouts(),
        text in text(),
        steps in steps(),
    ) {
        let mut text = StringText::new(text);
        let mut edit = FieldEdit::default();
        let codes = CodeWidths::default();
        for step in steps {
            let was_open = edit.open().is_some();
            let effects = match step {
                Step::Open(cursor) => {
                    let cursor = if cursor % 2 == 0 { cursor % (text.len() + 2) } else { cursor };
                    edit.handle(FieldEditEvent::Open { cursor }, Some(&layout), &text, &codes)
                }
                Step::Submit(value) => edit.handle(FieldEditEvent::Submitted(UserText::new(&value)), Some(&layout), &text, &codes),
                Step::Cancel => edit.handle(FieldEditEvent::Cancelled, Some(&layout), &text, &codes),
                Step::LayoutChanged => edit.handle(FieldEditEvent::LayoutChanged, Some(&layout), &text, &codes),
                Step::Edit { at, removed, inserted } => {
                    let at = at % (text.len() + 1);
                    text.replace(at..at + removed, &inserted);
                    edit.handle(FieldEditEvent::TextChanged, Some(&layout), &text, &codes)
                }
                Step::EditUnnoticed { at, removed, inserted } => {
                    let at = at % (text.len() + 1);
                    text.replace(at..at + removed, &inserted);
                    Vec::new()
                }
            };
            let is_open = edit.open().is_some();
            match effects.as_slice() {
                [] => {}
                [FieldEditEffect::OpenInput { value }] => {
                    prop_assert!(!was_open && is_open);
                    prop_assert!(!value.contains(char::is_control));
                }
                [FieldEditEffect::Notify(FieldEditNotice::NotRecords | FieldEditNotice::Refused(_))] => {
                    prop_assert!(!was_open && !is_open);
                }
                [FieldEditEffect::CloseInput] | [FieldEditEffect::CloseInput, FieldEditEffect::Notify(FieldEditNotice::ClosedByChange)] => {
                    prop_assert!(was_open && !is_open);
                }
                [FieldEditEffect::Replace { range, text: replacement }, FieldEditEffect::CloseInput] => {
                    prop_assert!(was_open && !is_open);
                    let before = text.clone();
                    prop_assert!(range.start <= range.end && range.end <= before.len(), "{:?}", range);
                    prop_assert!(before.is_char_boundary(range.start) && before.is_char_boundary(range.end));
                    prop_assert!(!before.slice(range.clone()).contains('\n'));
                    prop_assert!(!replacement.contains('\n'));
                    let line = before.line_of(range.start);
                    text.replace(range.clone(), replacement);
                    prop_assert_eq!(text.line_count(), before.line_count());
                    for other in 0..text.line_count() {
                        if other == line {
                            let measured = layout.measure(&before.line(line));
                            prop_assert!(measured.is_ok());
                            prop_assert_eq!(layout.measure(&text.line(line)), measured);
                        } else {
                            prop_assert_eq!(text.line(other), before.line(other));
                        }
                    }
                    // 置き換えで本文が変わったと Shell が渡しても、もう閉じている
                    prop_assert_eq!(edit.handle(FieldEditEvent::TextChanged, Some(&layout), &text, &codes), nothing());
                }
                other => prop_assert!(false, "{:?}", other),
            }
        }
    }

    /// 開いたあと、本文が変わっていなければ、どんな値でも「入る（`Fits`）」と「確定で閉じる」は同じ。入るときの
    /// 残りとはみ出す桁は、値を測った長さと合う。開いたときの値は入り、そのまま確定しても本文に触れない
    #[test]
    fn room_fits_exactly_when_submitting_closes(
        layout in layouts(),
        text in text(),
        values in proptest::collection::vec(value(), 1..4),
    ) {
        let text = StringText::new(text);
        let codes = CodeWidths::default();
        for cursor in (0..=text.len()).filter(|&cursor| text.is_char_boundary(cursor)) {
            let (edit, effects) = start(&layout, &text, cursor);
            let Some(field) = edit.open() else {
                continue;
            };
            let len = field.columns().len();
            let [FieldEditEffect::OpenInput { value: initial }] = effects.as_slice() else {
                prop_assert!(false, "{:?}", effects);
                continue;
            };
            let initial_fits = matches!(edit.room(&layout, initial, &codes), Some(FieldRoom::Fits { .. }));
            prop_assert!(initial_fits);
            let mut unchanged = edit.clone();
            prop_assert_eq!(enter(&mut unchanged, &layout, &text, initial), [FieldEditEffect::CloseInput]);
            for value in &values {
                let room = edit.room(&layout, value, &codes);
                let mut submitted = edit.clone();
                let effects = enter(&mut submitted, &layout, &text, value);
                let fits = matches!(room, Some(FieldRoom::Fits { .. }));
                prop_assert_eq!(fits, submitted.open().is_none(), "{:?} {:?}", room, effects);
                prop_assert_eq!(effects.is_empty(), !fits);
                match (room, layout.measure(value)) {
                    (Some(FieldRoom::Fits { rest } | FieldRoom::PadDoesNotFit { rest, .. }), Ok(width)) => {
                        prop_assert_eq!(width + rest, len);
                    }
                    (Some(FieldRoom::TooLong { over }), Ok(width)) => prop_assert_eq!(width, len + over),
                    (Some(FieldRoom::Unencodable { character, .. }), Err(EncodeError::Unrepresentable { character: first, .. })) => {
                        prop_assert_eq!(character, first);
                    }
                    (Some(FieldRoom::LineBreak), _) => prop_assert!(value.contains('\n')),
                    other => prop_assert!(false, "{:?}", other),
                }
            }
        }
    }
}
