//! 固定長のレコードの項目の色（[`RecordLayout`] の [`LineScanner`]）。
//!
//! 隣り合う項目を 2 色で交互に塗り、`values` にない値の項目は注意の色にする（名前のない所は塗らない）。
//! 2 色のどちらにするかは、種類の中の項目の番号（桁の順）で決める。名前のない所を挟んでも、行が短くて前の項目が
//! 欠けても、同じ項目はどの行でも同じ色になる。どの色にするかは Shell が決める（[`FieldTint`]）。
//!
//! 行をまたぐ状態はない（どの行の色も、その行だけで決まる）。見えている行だけを塗ればよいので、大きいテキストでも
//! 付ける。項目に分けられない行（読めない行）は塗らない。読めない行は 3 つ: [`LONG_LINE_BYTES`] より長い行（対応表を
//! 1 文字ごとに作るので、作らない）・その文字コードで書けない字のある行（桁を数えられない）・種類の分からない行。
//! `format` に合わない値は色にしない。

use std::ops::Range;

use super::lines::{LineScanner, Scanned};
use crate::layout::LONG_LINE_BYTES;
use crate::records::{FieldValue, LineColumns, RecordLayout};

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

impl LineScanner for RecordLayout {
    type State = ();
    type ColorTag = FieldTint;

    /// 項目ごとに、行の中の範囲が空でなければ 1 つ（範囲は [`crate::records::FieldOnLine::offsets`]。項目は桁の順で
    /// 重ならず、範囲は文字の頭から文字の頭までなので、昇順で重ならず文字の境目にある）。読めない行は印なし
    fn scan(&self, line: &str, (): ()) -> Scanned<FieldTint, ()> {
        // 長すぎる行は、対応表を作る前に見る
        let marks = if line.len() > LONG_LINE_BYTES {
            Vec::new()
        } else {
            self.columns(line)
                .map_or_else(|_| Vec::new(), |columns| paints(&columns))
        };
        Scanned { marks, next: () }
    }

    fn is_stateless(&self) -> bool {
        true
    }
}

/// 行の項目の塗り（種類が分からない行は塗らない）
fn paints(columns: &LineColumns<'_>) -> Vec<(Range<usize>, FieldTint)> {
    columns
        .fields()
        .into_iter()
        .map(|on_line| {
            let tint = match on_line.value {
                FieldValue::Unknown(_) => FieldTint::UnknownValue,
                _ if on_line.index.is_multiple_of(2) => FieldTint::Even,
                _ => FieldTint::Odd,
            };
            (on_line.offsets, tint)
        })
        .filter(|(offsets, _)| !offsets.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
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
    fn painted(layout: &RecordLayout, line: &str) -> Vec<(String, FieldTint)> {
        layout
            .scan(line, ())
            .marks
            .into_iter()
            .map(|(range, paint)| (line[range].to_string(), paint))
            .collect()
    }

    /// 項目の (中身, 色) の並び
    fn pairs(expected: &[(&str, FieldTint)]) -> Vec<(String, FieldTint)> {
        expected
            .iter()
            .map(|(text, tint)| ((*text).to_string(), *tint))
            .collect()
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
            ("  ".to_string(), UnknownValue)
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

    /// 種類の分からない行・書けない字のある行・長すぎる行は塗らない
    #[test]
    fn unreadable_lines_are_not_tinted() {
        let sample = sample();
        assert_eq!(painted(&sample, "03AA 1234abc"), []);
        assert_eq!(painted(&sample, ""), []);
        assert_eq!(painted(&sample, "02AA 1234😀"), []);
        let at_the_limit = format!("02AA 1234abc{}", "x".repeat(LONG_LINE_BYTES - 12));
        assert_eq!(at_the_limit.len(), LONG_LINE_BYTES);
        assert_eq!(painted(&sample, &at_the_limit).len(), 4);
        assert_eq!(painted(&sample, &format!("{at_the_limit}x")), []);
    }

    /// テキストを `runs` で塗ると、行ごとに塗ったものを行の頭からの位置にずらしたものと同じ（改行と名前のない所は色なし）
    #[test]
    fn runs_over_lines_agree_with_each_line() {
        let layout = sample();
        let text = "02AA 1234abc\n03xx\n02ZZ 12\n";
        let all = runs(
            &layout,
            &mut LineStates::new(),
            &StringText::new(text),
            &(0..text.len()),
        );
        let mut expected: Vec<(Range<usize>, FieldTint)> = Vec::new();
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let content = line.trim_end_matches('\n');
            for (range, paint) in layout.scan(content, ()).marks {
                expected.push((start + range.start..start + range.end, paint));
            }
            start += line.len();
        }
        let painted: Vec<(Range<usize>, FieldTint)> = all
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

    /// 印が、空でなく、昇順で重ならず、文字の境目にあり、行の中
    fn assert_well_formed(
        marks: &[(Range<usize>, FieldTint)],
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
            ];
            for layout in &layouts {
                assert_well_formed(&layout.scan(&line, ()).marks, &line)?;
            }
        }
    }
}
