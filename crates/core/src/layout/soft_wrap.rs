//! 折り返し: 1 つの行の位置の表を、画面の幅で画面の行（[`ScreenRow`]）に分ける。
//!
//! 書記素ごとに左から詰め、次の書記素が幅に収まらなければ、そこで次の画面の行にする（語の区切りは見ない）。
//! 書記素の途中では分けない。幅より広い書記素は、1 つで 1 つの画面の行にする。

use super::positions::PiecePositions;

/// 折り返した行の 1 つ（画面の行）。Vim の `gj` `gk` にも、この形で渡す（[`super::screen::ScreenRows`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRow {
    /// 画面の行の頭（行頭からのバイトの位置）
    pub start: usize,
    /// 画面の行の頭の前に空けて描くマスの数（続きの画面の行の字下げ。1 つ目の画面の行は 0）。表示の計算
    /// （[`soft_wrap`]）は字下げしないので、いつも 0
    pub indent: usize,
}

/// 幅に収まっているとみなす、はみ出しの幅（px の足し算は f32 を通るので、ぴったりにならない）
const SLACK: f32 = 1e-3;

/// 位置の表 `positions`（1 つの行の全部）を、幅 `width`（px）で画面の行に分ける。1 つ目の画面の行の頭は 0。
/// 幅が数でなければ、分けない
#[must_use]
pub fn soft_wrap(positions: &PiecePositions, width: f32) -> Vec<ScreenRow> {
    let mut rows = vec![ScreenRow {
        start: 0,
        indent: 0,
    }];
    let (mut row_start, mut row_left) = (0, 0.0_f32);
    for grapheme in positions.graphemes() {
        if grapheme.start > row_start && grapheme.right - row_left > width + SLACK {
            rows.push(ScreenRow {
                start: grapheme.start,
                indent: 0,
            });
            (row_start, row_left) = (grapheme.start, grapheme.left);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use unicode_segmentation::UnicodeSegmentation;

    use super::*;
    use crate::layout::positions::measured::{CELL, positions};

    fn starts(text: &str, width: f32) -> Vec<usize> {
        soft_wrap(&positions(text), width)
            .into_iter()
            .map(|row| row.start)
            .collect()
    }

    #[test]
    fn a_line_that_fits_is_one_row() {
        assert_eq!(starts("abc", 30.0), [0]);
        assert_eq!(starts("", 30.0), [0]);
    }

    /// 次の書記素が収まらない所で分ける。全角は 2 マスなので、1 マス余っても次へ送る
    #[test]
    fn rows_break_before_the_grapheme_that_does_not_fit() {
        assert_eq!(starts("abcdefg", 30.0), [0, 3, 6]);
        assert_eq!(starts("abあい", 30.0), [0, 2, 5]);
    }

    /// 幅より広い書記素は、1 つで 1 つの画面の行
    #[test]
    fn a_grapheme_wider_than_the_screen_takes_a_row_of_its_own() {
        assert_eq!(starts("aあb", 5.0), [0, 1, 4]);
    }

    /// 幅が数でなければ分けない
    #[test]
    fn a_width_that_is_not_a_number_keeps_one_row() {
        assert_eq!(starts("abcdefg", f32::NAN), [0]);
    }

    fn text() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                Just("a"),
                Just(" "),
                Just("\t"),
                Just("あ"),
                Just("e\u{301}"),
                Just("😀"),
                Just("👍🏽"),
                Just("🇯🇵"),
            ],
            0..40,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        /// 分けた画面の行をつなぐと元の行になる: 頭は 0 から増えていき、行の中にある
        #[test]
        fn rows_join_back_into_the_line(text in text(), cells in 1u16..12) {
            let width = f32::from(cells) * CELL;
            let rows = soft_wrap(&positions(&text), width);
            prop_assert_eq!(rows[0].start, 0);
            for pair in rows.windows(2) {
                prop_assert!(pair[0].start < pair[1].start);
            }
            let mut ends: Vec<usize> = rows.iter().skip(1).map(|row| row.start).collect();
            ends.push(text.len());
            let joined: String = rows
                .iter()
                .zip(ends)
                .map(|(row, end)| &text[row.start..end])
                .collect();
            prop_assert_eq!(joined, text);
        }

        /// どの画面の行も幅に収まる（書記素 1 つで幅より広いときだけ、はみ出す）。書記素の途中で分かれない
        #[test]
        fn rows_fit_the_width_and_keep_graphemes_whole(text in text(), cells in 1u16..12) {
            let width = f32::from(cells) * CELL;
            let positions = positions(&text);
            let rows = soft_wrap(&positions, width);
            let boundaries: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
            let mut ends: Vec<usize> = rows.iter().skip(1).map(|row| row.start).collect();
            ends.push(text.len());
            for (row, end) in rows.iter().zip(ends) {
                prop_assert!(row.start == 0 || boundaries.contains(&row.start));
                let graphemes = positions
                    .graphemes()
                    .filter(|grapheme| (row.start..end).contains(&grapheme.start))
                    .count();
                let row_width = positions.x_of(end) - positions.x_of(row.start);
                prop_assert!(row_width <= width + SLACK || graphemes == 1, "{row:?} {row_width}");
            }
        }
    }
}
