//! 固定長のレコードの項目の色と、伏せる所（[`RecordLayout`] の [`LineScanner`]）。
//!
//! 隣り合う項目を 2 色で交互に塗り、`values` にない値の項目は注意の色にする（名前のない所は塗らない）。
//! 2 色のどちらにするかは、種類の中の項目の番号（桁の順）で決める。名前のない所を挟んでも、行が短くて前の項目が
//! 欠けても、同じ項目はどの行でも同じ色になる。どの色にするかは Shell が決める（[`FieldTint`]）。
//!
//! 伏せる項目（定義の `sensitive`）には、その印を付ける（[`Cover::Masked`]）。走査が答えるのは「どこを伏せるか」
//! までで、今伏せているか（タブの切り替え）と、どう伏せて描くかは Shell が決める。
//!
//! 行をまたぐ状態はない（どの行の色も、その行だけで決まる）。見えている行だけを塗ればよいので、大きいテキストでも
//! 付ける。項目に分けられない行（読めない行）は 3 つ: 長すぎる行（対応表を 1 文字ごとに作るので、作らない）・その
//! 文字コードで書けない字のある行（桁を数えられない）・種類の分からない行。読めない行は、伏せる項目のない定義では
//! 塗らず、伏せる項目のある定義では行の全部を [`FieldPaint::Unreadable`] にする（どの桁が伏せる項目かを決められない
//! ので、丸ごと伏せる）。長すぎるの境は、伏せる項目のない定義では [`LONG_LINE_BYTES`]、ある定義では
//! [`MASKABLE_LINE_BYTES`]。`format` に合わない値は色にしない。
//!
//! 伏せる項目は、桁の端をまたぐ全角の字も、その字ごと伏せる（始まりの側は前の項目の印から外す。終わりの側は、
//! 項目の範囲がもとから字の終わりまで）。
//!
//! 伏せる項目のある定義では、読める行でも、定義の幅より先（レコードが改行なしでつながった行の 2 件目からなど）を
//! [`FieldPaint::Unreadable`] にする（そこに何があるかを決められないので、伏せる側に倒す）。幅をまたぐ字は、その字ごと
//! 伏せる側に入れ、前の項目の印から外す。

use std::ops::Range;

use super::lines::{LineScanner, Scanned};
use crate::layout::LONG_LINE_BYTES;
use crate::records::{FieldValue, LineColumns, RecordLayout};

/// 伏せる項目のある定義で、項目に分けて走査する行の長さの上限（バイト）。これより長い行は、読めない行として
/// 丸ごと伏せる（[`FieldPaint::Unreadable`]）。
///
/// エディタコンポーネントは、ある長さを超える行には色付け（ハイライタ）を尋ねない。伏せ方は色付けの塗りを土台に
/// するので、尋ねられない行では、項目に分けても伏せられない。上流の色付けが届かない長さより手前で、伏せる側に倒す
/// （上流の長さの数え方と多少ずれても抜けないよう、余裕を取った値）。上流の `MAX_HIGHLIGHT_LINE_LENGTH` より
/// 小さくなければならない。上流を上げるときに読み直す
pub const MASKABLE_LINE_BYTES: usize = 8_000;

/// 項目の色の種類（どの色にするかは Shell が決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldTint {
    /// 種類の中の番号が偶数の項目
    Even,
    /// 種類の中の番号が奇数の項目
    Odd,
    /// `values` にない値の項目（番号によらない）
    UnknownValue,
}

/// 項目を伏せるか（どう伏せて描くかは Shell が決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// 伏せない項目
    Open,
    /// 伏せる項目（定義の `sensitive`）
    Masked,
}

/// 項目の塗り（走査の印）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldPaint {
    /// 項目: 色（番号と値で決まる）と、伏せる項目か
    Field { tint: FieldTint, cover: Cover },
    /// 読めない所: 読めない行の全部（行の種類が分からない・書けない字がある・長すぎる）か、読める行の定義の幅より先。
    /// 伏せる項目のある定義でだけ出す
    Unreadable,
}

impl LineScanner for RecordLayout {
    type State = ();
    type ColorTag = FieldPaint;

    /// 項目ごとに、行の中の範囲が空でなければ 1 つ（範囲は [`crate::records::FieldOnLine::offsets`]。項目は桁の順で
    /// 重ならず、範囲は文字の頭から文字の頭までなので、昇順で重ならず文字の境目にある）。読めない行は、伏せる項目の
    /// ある定義なら行の全部で 1 つ（空の行は印なし）、ない定義なら印なし
    fn scan(&self, line: &str, (): ()) -> Scanned<FieldPaint, ()> {
        // 長すぎる行は、対応表を作る前に見る。伏せる項目があるかは、2 つの境の間の長さの行でだけ尋ねる
        let too_long = line.len() > LONG_LINE_BYTES
            || (line.len() > MASKABLE_LINE_BYTES && self.has_masked_field());
        let marks = if too_long {
            unreadable(self, line)
        } else {
            match self.columns(line) {
                Ok(columns) => paints(self, line, &columns),
                Err(_) => unreadable(self, line),
            }
        };
        Scanned { marks, next: () }
    }

    fn is_stateless(&self) -> bool {
        true
    }
}

/// 行の項目の塗り（種類が分からなければ、読めない行）。伏せる項目のある定義では、幅より先を読めない所にする
fn paints(
    layout: &RecordLayout,
    line: &str,
    columns: &LineColumns<'_>,
) -> Vec<(Range<usize>, FieldPaint)> {
    let fields = columns.fields();
    // 項目が 1 つもないのは、種類の分からない行か、項目を書いていない種類の行
    if fields.is_empty() && columns.classify().is_none() {
        return unreadable(layout, line);
    }
    let mut marks: Vec<(Range<usize>, FieldPaint)> = fields
        .into_iter()
        .map(|on_line| {
            let tint = match on_line.value {
                FieldValue::Unknown(_) => FieldTint::UnknownValue,
                _ if on_line.index.is_multiple_of(2) => FieldTint::Even,
                _ => FieldTint::Odd,
            };
            // 伏せる項目は、始まりの桁をまたぐ字から
            let (offsets, cover) = if on_line.field.is_masked() {
                (columns.touching(on_line.field.span()), Cover::Masked)
            } else {
                (on_line.offsets, Cover::Open)
            };
            (offsets, FieldPaint::Field { tint, cover })
        })
        .filter(|(offsets, _)| !offsets.is_empty())
        .collect();
    // 前の項目の印は、次の印（伏せる項目なら、またぐ字の頭）の手前までに縮める
    let mut next_start = usize::MAX;
    for (range, _) in marks.iter_mut().rev() {
        range.end = range.end.min(next_start);
        next_start = range.start;
    }
    marks.retain(|(range, _)| !range.is_empty());
    if let Some(past) = columns.past_width()
        && layout.has_masked_field()
    {
        // 幅をまたぐ字は、前の項目から外して伏せる側に入れる
        marks.retain_mut(|(range, _)| {
            range.end = range.end.min(past.start);
            range.start < range.end
        });
        marks.push((past, FieldPaint::Unreadable));
    }
    marks
}

/// 読めない行の印: 伏せる項目のある定義なら行の全部（空の行は印なし）、ない定義なら印なし
fn unreadable(layout: &RecordLayout, line: &str) -> Vec<(Range<usize>, FieldPaint)> {
    if line.is_empty() || !layout.has_masked_field() {
        return Vec::new();
    }
    vec![(0..line.len(), FieldPaint::Unreadable)]
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::records::RecordField;
    use crate::syntax::LanguageDefinition;
    use crate::syntax::lines::{LineStates, runs};
    use crate::text::StringText;

    /// 作り話のレイアウト（幅は 12 で、桁は Shift_JIS のバイト）。明細の行だけに種類があり、5 桁目は名前のない所
    const SAMPLE: &str = r#"
name = "Sample Records"
[records]
width = 12
encoding = "Shift_JIS"
[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 2, values = { "AA" = "Alpha", "BB" = "Beta" } },
  { name = "Amount", at = 6, len = 4, align = "right", pad = "0" },
  { name = "Name", at = 10, len = 3 },
]
"#;

    /// [`SAMPLE`] の Amount を伏せる項目にし、項目を書いていない種類（`09` の行）を足したもの
    fn masked_sample() -> RecordLayout {
        layout(&format!(
            "sensitive = true\n{}\n[[records.kind]]\nname = \"Trailer\"\nwhen = [{{ at = 1, len = 2, is = [\"09\"] }}]\n",
            SAMPLE.replace("pad = \"0\" }", "pad = \"0\", sensitive = true }")
        ))
    }

    fn layout(definition: &str) -> RecordLayout {
        LanguageDefinition::parse(definition)
            .unwrap()
            .records()
            .unwrap()
            .clone()
    }

    fn sample() -> RecordLayout {
        layout(SAMPLE)
    }

    /// 塗った範囲を、行の中身と塗りの組にする
    fn painted(layout: &RecordLayout, line: &str) -> Vec<(String, FieldPaint)> {
        layout
            .scan(line, ())
            .marks
            .into_iter()
            .map(|(range, paint)| (line[range].to_string(), paint))
            .collect()
    }

    /// 伏せない項目の塗り
    const fn open(tint: FieldTint) -> FieldPaint {
        FieldPaint::Field {
            tint,
            cover: Cover::Open,
        }
    }

    /// 伏せる項目の塗り
    const fn masked(tint: FieldTint) -> FieldPaint {
        FieldPaint::Field {
            tint,
            cover: Cover::Masked,
        }
    }

    /// 伏せない項目の (中身, 色) の並び
    fn pairs(expected: &[(&str, FieldTint)]) -> Vec<(String, FieldPaint)> {
        expected
            .iter()
            .map(|(text, tint)| ((*text).to_string(), open(*tint)))
            .collect()
    }

    /// 行の全部が読めない行の印
    fn whole(line: &str) -> Vec<(String, FieldPaint)> {
        vec![(line.to_string(), FieldPaint::Unreadable)]
    }

    /// 項目を番号で交互に塗る。名前のない所（5 桁目）は塗らず、そのあとの項目も種類の中の番号で塗る
    #[test]
    fn fields_are_tinted_by_their_number_in_the_kind() {
        use FieldTint::{Even, Odd};
        assert_eq!(
            painted(&sample(), "02AA 1234abc"),
            pairs(&[("02", Even), ("AA", Odd), ("1234", Even), ("abc", Odd)])
        );
        assert!(sample().is_stateless());
    }

    /// `values` にない値の項目は、番号によらず注意の色。空白だけの値も、`values` になければ同じ
    #[test]
    fn an_unknown_value_gets_the_warning_tint() {
        use FieldTint::{Even, Odd, UnknownValue};
        assert_eq!(
            painted(&sample(), "02ZZ 1234abc"),
            pairs(&[
                ("02", Even),
                ("ZZ", UnknownValue),
                ("1234", Even),
                ("abc", Odd)
            ])
        );
        assert_eq!(
            painted(&sample(), "02   1234abc")[1],
            ("  ".to_string(), open(UnknownValue))
        );
    }

    /// 行が短ければ、届いた所まで塗る（読めない値は注意の色にしない）。届かない項目は塗らない
    #[test]
    fn a_short_line_is_tinted_up_to_its_end() {
        use FieldTint::{Even, Odd};
        assert_eq!(
            painted(&sample(), "02AA 12"),
            pairs(&[("02", Even), ("AA", Odd), ("12", Even)])
        );
        // 行が項目の途中で終わるなら、値は読めない（知らない値ではない）
        assert_eq!(
            painted(&sample(), "02A"),
            pairs(&[("02", Even), ("A", Odd)])
        );
        assert_eq!(painted(&sample(), "02"), pairs(&[("02", Even)]));
    }

    /// 前の項目が欠けても（範囲が空でも）、あとの項目の色は変わらない
    #[test]
    fn a_missing_field_does_not_shift_the_tints() {
        // 「見」が 2〜3 桁目なので、3 桁目だけの項目 A には始まる字がない
        let layout = layout(
            "name = \"A\"\n[records]\nwidth = 5\nencoding = \"Shift_JIS\"\n\
             [[records.kind]]\nname = \"Any\"\n\
             fields = [{ name = \"A\", at = 3, len = 1 }, { name = \"B\", at = 4, len = 2 }]\n",
        );
        assert_eq!(painted(&layout, "0見ab"), pairs(&[("ab", FieldTint::Odd)]));
    }

    /// 伏せる項目のない定義では、種類の分からない行・書けない字のある行・長すぎる行は塗らない（読めない行の印も
    /// 出さない）。長すぎるの境は、伏せる項目のある定義の境より長い
    #[test]
    fn a_layout_without_masked_fields_scans_as_before() {
        let sample = sample();
        assert!(!sample.has_masked_field());
        assert_eq!(painted(&sample, "03AA 1234abc"), []);
        assert_eq!(painted(&sample, ""), []);
        assert_eq!(painted(&sample, "02AA 1234😀"), []);
        let at_the_limit = format!("02AA 1234abc{}", "x".repeat(LONG_LINE_BYTES - 12));
        assert_eq!(at_the_limit.len(), LONG_LINE_BYTES);
        assert_eq!(painted(&sample, &at_the_limit).len(), 4);
        assert_eq!(painted(&sample, &format!("{at_the_limit}x")), []);
        // 伏せる項目のある定義の境を超えても、ふつうに塗る
        let past_maskable = format!("02AA 1234abc{}", "x".repeat(MASKABLE_LINE_BYTES - 11));
        assert_eq!(past_maskable.len(), MASKABLE_LINE_BYTES + 1);
        assert_eq!(painted(&sample, &past_maskable).len(), 4);
    }

    /// 伏せる項目には印が付き、行が短ければ届いた所まで。ほかの項目の色は、伏せる項目のない定義と同じ
    #[test]
    fn a_masked_field_is_marked_masked() {
        use FieldTint::{Even, Odd, UnknownValue};
        let masked_sample = masked_sample();
        assert!(masked_sample.has_masked_field());
        assert_eq!(
            painted(&masked_sample, "02ZZ 1234abc"),
            [
                ("02".to_string(), open(Even)),
                ("ZZ".to_string(), open(UnknownValue)),
                ("1234".to_string(), masked(Even)),
                ("abc".to_string(), open(Odd)),
            ]
        );
        assert_eq!(
            painted(&masked_sample, "02AA 12"),
            [
                ("02".to_string(), open(Even)),
                ("AA".to_string(), open(Odd)),
                ("12".to_string(), masked(Even)),
            ]
        );
        // 伏せる項目に全角の字があっても、その字ごと
        assert_eq!(
            painted(&masked_sample, "02AA 1見a")[2],
            ("1見a".to_string(), masked(Even))
        );
    }

    /// 伏せる項目のある定義では、種類の分からない行・書けない字のある行・長すぎる行は、行の全部を読めない行にする。
    /// 空の行と、項目を書いていない種類の行は印なし
    #[test]
    fn unreadable_lines_are_covered_whole_when_a_field_is_masked() {
        let masked_sample = masked_sample();
        for line in ["03AA 1234abc", "0", "02AA 1234😀", "😀"] {
            assert_eq!(painted(&masked_sample, line), whole(line), "{line}");
        }
        let too_long = format!("02AA 1234abc{}", "x".repeat(LONG_LINE_BYTES));
        assert_eq!(painted(&masked_sample, &too_long), whole(&too_long));
        assert_eq!(painted(&masked_sample, ""), []);
        assert_eq!(painted(&masked_sample, "09 anything"), []);
    }

    /// 伏せる項目の始まりの桁をまたぐ全角の字は、その字ごと伏せる（前の項目にかかる字は、前の項目の印から外す）
    #[test]
    fn a_wide_character_over_the_start_of_a_masked_field_is_masked() {
        // 名前のない所（5 桁目）と伏せる項目にかかる字
        assert_eq!(
            painted(&masked_sample(), "02AA見234abc")[2],
            ("見234".to_string(), masked(FieldTint::Even))
        );
        // すぐ前の項目と伏せる項目にかかる字
        let adjacent = layout(&format!(
            "sensitive = true\n{}",
            SAMPLE.replace(
                "at = 6, len = 4, align = \"right\", pad = \"0\" }",
                "at = 5, len = 5, sensitive = true }"
            )
        ));
        assert_eq!(
            painted(&adjacent, "02A見234abc")[1..3],
            [
                ("A".to_string(), open(FieldTint::Odd)),
                ("見234a".to_string(), masked(FieldTint::Even)),
            ]
        );
        // 前の項目が、またぐ字だけなら、前の項目の印はなくなる
        let narrow = layout(&format!(
            "sensitive = true\n{}",
            SAMPLE
                .replace(
                    "at = 3, len = 2, values = { \"AA\" = \"Alpha\", \"BB\" = \"Beta\" } }",
                    "at = 3, len = 1 }"
                )
                .replace(
                    "at = 6, len = 4, align = \"right\", pad = \"0\" }",
                    "at = 4, len = 5, sensitive = true }"
                )
        ));
        assert_eq!(
            painted(&narrow, "02見234abcde"),
            [
                ("02".to_string(), open(FieldTint::Even)),
                ("見234a".to_string(), masked(FieldTint::Even)),
                ("cde".to_string(), open(FieldTint::Odd)),
            ]
        );
    }

    /// 伏せる項目のある定義では、定義の幅より先（レコードが改行なしでつながった行の 2 件目から）を、読めない所として
    /// 伏せる。幅をまたぐ字は、その字ごと伏せる側。伏せる項目のない定義では、幅より先は塗らない
    #[test]
    fn the_part_past_the_width_is_covered_when_a_field_is_masked() {
        use FieldTint::{Even, Odd};
        let joined = "02AA 1234abc02BB 5678def";
        assert_eq!(
            painted(&masked_sample(), joined),
            [
                ("02".to_string(), open(Even)),
                ("AA".to_string(), open(Odd)),
                ("1234".to_string(), masked(Even)),
                ("abc".to_string(), open(Odd)),
                ("02BB 5678def".to_string(), FieldPaint::Unreadable),
            ]
        );
        assert_eq!(painted(&sample(), joined).len(), 4);
        // 幅（12 桁）をまたぐ全角の字は、前の項目から外して伏せる
        assert_eq!(
            painted(&masked_sample(), "02ZZ 1234ab見c")[3..],
            [
                ("ab".to_string(), open(Odd)),
                ("見c".to_string(), FieldPaint::Unreadable),
            ]
        );
    }

    /// 伏せる項目のある定義では、[`MASKABLE_LINE_BYTES`] ちょうどの行はふつうに走査し、それより長い行は行の全部を
    /// 読めない行にする（上流が色付けを尋ねない長さより手前）。伏せる項目のない定義の境（[`LONG_LINE_BYTES`]）より短い
    #[test]
    fn a_line_longer_than_the_maskable_limit_is_unreadable() {
        const _: () = assert!(MASKABLE_LINE_BYTES < LONG_LINE_BYTES);
        let masked_sample = masked_sample();
        let at_the_limit = format!("02AA 1234abc{}", "x".repeat(MASKABLE_LINE_BYTES - 12));
        assert_eq!(at_the_limit.len(), MASKABLE_LINE_BYTES);
        let marks = painted(&masked_sample, &at_the_limit);
        assert_eq!(marks.len(), 5);
        assert_eq!(marks[2], ("1234".to_string(), masked(FieldTint::Even)));
        assert_eq!(marks[4].1, FieldPaint::Unreadable);
        let past = format!("{at_the_limit}x");
        assert_eq!(painted(&masked_sample, &past), whole(&past));
        // 全角の字で数えても、バイトで比べる
        let wide = format!(
            "02AA 1234abc{}",
            "見".repeat((MASKABLE_LINE_BYTES - 12) / 3 + 1)
        );
        assert!(wide.len() > MASKABLE_LINE_BYTES);
        assert_eq!(painted(&masked_sample, &wide), whole(&wide));
    }

    /// テキストを `runs` で塗ると、行ごとに塗ったものを行の頭からの位置にずらしたものと同じ（改行と名前のない所は色なし）
    #[test]
    fn runs_over_lines_agree_with_each_line() {
        for layout in [sample(), masked_sample()] {
            let text = "02AA 1234abc\n03xx\n02ZZ 12\n";
            let all = runs(
                &layout,
                &mut LineStates::new(),
                &StringText::new(text),
                &(0..text.len()),
            );
            let mut expected: Vec<(Range<usize>, FieldPaint)> = Vec::new();
            let mut start = 0;
            for line in text.split_inclusive('\n') {
                let content = line.trim_end_matches('\n');
                for (range, paint) in layout.scan(content, ()).marks {
                    expected.push((start + range.start..start + range.end, paint));
                }
                start += line.len();
            }
            let painted: Vec<(Range<usize>, FieldPaint)> = all
                .iter()
                .filter_map(|(range, paint)| paint.map(|paint| (range.clone(), paint)))
                .collect();
            assert_eq!(painted, expected);
            // 覆う範囲は隙間なく続く
            assert_eq!(all.first().map(|(range, _)| range.start), Some(0));
            assert_eq!(all.last().map(|(range, _)| range.end), Some(text.len()));
            for pair in all.windows(2) {
                assert_eq!(pair[0].0.end, pair[1].0.start);
            }
        }
    }

    /// 勝手な行: 種類の頭（分かるもの・分からないもの・なし）に勝手な字を続け、ときどき長さの境のまわりまで伸ばす
    fn any_line() -> impl Strategy<Value = String> {
        (
            prop_oneof![Just(""), Just("02"), Just("09"), Just("03"), Just("0")],
            "[0-9A-Z ｱ見¥\\\\😀]{0,16}",
            prop_oneof![
                4 => Just(0usize),
                1 => MASKABLE_LINE_BYTES - 20..MASKABLE_LINE_BYTES + 4,
            ],
        )
            .prop_map(|(head, body, padding)| {
                let line = format!("{head}{body}");
                let padding = padding.saturating_sub(line.len());
                format!("{line}{}", "x".repeat(padding))
            })
    }

    /// 印が、空でなく、昇順で重ならず、文字の境目にあり、行の中
    fn assert_well_formed(
        marks: &[(Range<usize>, FieldPaint)],
        line: &str,
    ) -> Result<(), TestCaseError> {
        let mut end = 0;
        for (range, _) in marks {
            prop_assert!(
                end <= range.start && range.start < range.end && range.end <= line.len(),
                "{:?}",
                marks
            );
            prop_assert!(line.is_char_boundary(range.start) && line.is_char_boundary(range.end));
            end = range.end;
        }
        Ok(())
    }

    proptest! {
        /// どんな行でも、塗る範囲は空でなく、昇順で重ならず、文字の境目にあり、行の中
        #[test]
        fn marks_are_sorted_disjoint_and_on_char_boundaries(
            line in "[0-9A-Z ｱ見¥\\\\😀]{0,16}",
        ) {
            let layouts = [
                sample(),
                layout(&SAMPLE.replace("encoding = \"Shift_JIS\"", "encoding = \"UTF-8\"")),
                layout(&SAMPLE.replace("encoding = \"Shift_JIS\"", "unit = \"char\"")),
                layout(&SAMPLE.replace("when = [{ at = 1, len = 2, is = [\"02\"] }]\n", "")),
                masked_sample(),
            ];
            for layout in &layouts {
                assert_well_formed(&layout.scan(&line, ()).marks, &line)?;
            }
        }

        /// 伏せる項目のある定義で、どんな行でも: (a) 種類が分かる行で、伏せる項目（明細の 6–9 桁目）にかかる字と、幅
        /// （12 桁）より先にかかる字のバイトは、どれも伏せる印（`Cover::Masked` か `Unreadable`）の中、ほかの字は
        /// 伏せる印の外、(b) 読めない行（種類が分からない・書けない字がある・[`MASKABLE_LINE_BYTES`] より長い）は、
        /// 行の全部が 1 つの `Unreadable`、(c) 印は昇順で重ならず字の境目にある。(a) の桁は、走査の対応表を使わずに、
        /// 字ごとに Shift_JIS のバイト数で数え直す
        #[test]
        fn every_byte_of_a_masked_field_is_covered(line in any_line()) {
            let masked_sample = masked_sample();
            let marks = masked_sample.scan(&line, ()).marks;
            assert_well_formed(&marks, &line)?;
            let kind = (line.len() <= MASKABLE_LINE_BYTES)
                .then(|| masked_sample.columns(&line).ok())
                .flatten()
                .and_then(|columns| columns.classify());
            match kind {
                Some(kind) => {
                    let secret = kind.fields().iter().any(RecordField::is_masked);
                    let hides_at = |byte: usize| {
                        marks.iter().find(|(range, _)| range.contains(&byte)).is_some_and(|(_, paint)| {
                            matches!(paint, FieldPaint::Unreadable | FieldPaint::Field { cover: Cover::Masked, .. })
                        })
                    };
                    let mut column = 0;
                    for (at, character) in line.char_indices() {
                        let mut utf8 = [0; 4];
                        let (bytes, _, unmappable) = encoding_rs::SHIFT_JIS.encode(character.encode_utf8(&mut utf8));
                        prop_assert!(!unmappable);
                        let (start, end) = (column, column + bytes.len());
                        column = end;
                        let hidden = (secret && start < 9 && end > 5) || end > 12;
                        for byte in at..at + character.len_utf8() {
                            prop_assert_eq!(hides_at(byte), hidden, "{} {:?}", byte, marks);
                        }
                    }
                }
                None if line.is_empty() => prop_assert!(marks.is_empty()),
                None => prop_assert_eq!(marks, vec![(0..line.len(), FieldPaint::Unreadable)]),
            }
        }

        /// 伏せる項目のない定義は、伏せる印も読めない行の印も出さない
        #[test]
        fn a_layout_without_masked_fields_marks_nothing_masked(line in any_line()) {
            for (_, paint) in sample().scan(&line, ()).marks {
                prop_assert!(matches!(paint, FieldPaint::Field { cover: Cover::Open, .. }), "{:?}", paint);
            }
        }
    }
}
