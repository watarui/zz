//! マスの幅: 文字列を書記素ごとに分け、見た目の幅（マスの数）を割り当てる。
//!
//! 数え方は Vim の列と同じ（全角は 2、曖昧な幅は 1、タブは次のタブの位置まで、幅のない文字も 1）。Vim の
//! 見た目の列（[`crate::vim`] が行を移るときに保つ列）も、[`grapheme_cells`] で数える。
//! 表示の計算は、文字の位置を GPUI が配置した位置で決める。マスの数を使うのは、まだ配置していない所の幅を
//! 見積もるときだけ。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::config::TabWidth;

/// 書記素 1 つのマス
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// 文字列の中のバイトの範囲（書記素 1 つ）
    pub bytes: Range<usize>,
    /// 左端のマス（文字列の頭を [`cells`] の `column` として数える）
    pub column: usize,
    /// マスの数（1 以上）
    pub width: usize,
}

/// 書記素 1 つのマスの数。`column` から始まるタブは次の `tab_width` の倍数まで、ほかは `unicode-width`
/// （全角は 2、曖昧な幅は 1。Neovim の既定の `ambiwidth=single`）。幅のない文字も 1 にする（マスに当たらない
/// 文字を作らない）
#[must_use]
pub fn grapheme_cells(grapheme: &str, column: usize, tab_width: TabWidth) -> usize {
    if grapheme == "\t" {
        let tab_width = tab_width.get();
        tab_width - column % tab_width
    } else {
        unicode_width::UnicodeWidthStr::width(grapheme).max(1)
    }
}

/// `text` を書記素ごとのマスに分ける。`column` は文字列の頭のマス（タブの幅を決める）
pub fn cells(text: &str, column: usize, tab_width: TabWidth) -> impl Iterator<Item = Cell> + '_ {
    let mut at = column;
    text.grapheme_indices(true).map(move |(start, grapheme)| {
        let width = grapheme_cells(grapheme, at, tab_width);
        let cell = Cell {
            bytes: start..start + grapheme.len(),
            column: at,
            width,
        };
        at += width;
        cell
    })
}

/// `text` の幅（マスの数）。`column` は文字列の頭のマス
#[must_use]
pub fn width_in_cells(text: &str, column: usize, tab_width: TabWidth) -> usize {
    cells(text, column, tab_width)
        .last()
        .map_or(0, |cell| cell.column + cell.width - column)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn widths(text: &str) -> Vec<(usize, usize)> {
        cells(text, 0, TabWidth::DEFAULT)
            .map(|cell| (cell.column, cell.width))
            .collect()
    }

    #[test]
    fn ascii_is_one_cell_each() {
        assert_eq!(widths("ab"), [(0, 1), (1, 1)]);
    }

    /// 全角は 2 マス、半角のカタカナは 1 マス
    #[test]
    fn wide_characters_are_two_cells() {
        assert_eq!(widths("あ漢ｱ"), [(0, 2), (2, 2), (4, 1)]);
        assert_eq!(width_in_cells("あ漢ｱ", 0, TabWidth::DEFAULT), 5);
    }

    /// タブは次のタブの位置まで。ちょうどタブの位置なら、タブの幅だけ進む
    #[test]
    fn a_tab_reaches_the_next_tab_stop() {
        assert_eq!(
            widths("a\tbcc\td"),
            [(0, 1), (1, 3), (4, 1), (5, 1), (6, 1), (7, 1), (8, 1)]
        );
        assert_eq!(grapheme_cells("\t", 4, TabWidth::DEFAULT), 4);
        assert_eq!(widths("あ\tx"), [(0, 2), (2, 2), (4, 1)]);
    }

    /// タブの位置は、文字列の頭のマスから数える
    #[test]
    fn the_tab_stops_count_from_the_given_column() {
        assert_eq!(
            cells("\tb", 2, TabWidth::DEFAULT)
                .map(|cell| (cell.column, cell.width))
                .collect::<Vec<_>>(),
            [(2, 2), (4, 1)]
        );
    }

    /// 結合文字は前の文字と 1 つの書記素になり、幅のない文字も 1 マス
    #[test]
    fn combining_marks_join_their_base_and_zero_width_is_one_cell() {
        assert_eq!(widths("e\u{301}か\u{3099}"), [(0, 1), (1, 2)]);
        assert_eq!(widths("\u{200B}"), [(0, 1)]);
    }

    fn text() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                Just("a"),
                Just(" "),
                Just("\t"),
                Just("あ"),
                Just("ｱ"),
                Just("e\u{301}"),
                Just("\u{301}"),
                Just("😀"),
                Just("👍🏽"),
                Just("🇯🇵"),
                Just("\u{200B}"),
            ],
            0..24,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        /// 幅の合計は文字列の幅。マスは隙間なく並ぶ
        #[test]
        fn cell_widths_add_up_to_the_text_width(text in text(), column in 0usize..9) {
            let mut at = column;
            let mut sum = 0;
            for cell in cells(&text, column, TabWidth::DEFAULT) {
                prop_assert_eq!(cell.column, at);
                prop_assert!(cell.width >= 1);
                at += cell.width;
                sum += cell.width;
            }
            prop_assert_eq!(sum, width_in_cells(&text, column, TabWidth::DEFAULT));
        }

        /// マスは書記素をまたがない: 範囲は書記素 1 つずつで、つなぐと文字列の全部
        #[test]
        fn cells_never_split_a_grapheme(text in text()) {
            let ranges: Vec<Range<usize>> = cells(&text, 0, TabWidth::DEFAULT)
                .map(|cell| cell.bytes)
                .collect();
            let graphemes: Vec<Range<usize>> = text
                .grapheme_indices(true)
                .map(|(start, grapheme)| start..start + grapheme.len())
                .collect();
            prop_assert_eq!(&ranges, &graphemes);
            let joined: String = ranges.iter().map(|range| &text[range.clone()]).collect();
            prop_assert_eq!(joined, text);
        }
    }
}
