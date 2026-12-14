//! 行の配置（[`LineLayout`]）と、テキストの位置と画面の位置の行き来（[`position_of`]・[`offset_at`]）。
//!
//! 位置は、行の中のバイトの位置と、画面の位置（行の中の何番目の画面の行か・その画面の行の左端からの x）。
//! x は f64 にする（長い行は、行の頭からの px が f32 では足りなくなるため）。

use super::as_f32;
use super::positions::PiecePositions;
use super::wrap::{ScreenRow, wrap};

/// 画面の上の位置: 行の中の何番目の画面の行か、と、その画面の行の左端からの x（px）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    pub row: usize,
    pub x: f64,
}

/// 行 1 つの配置: 位置の表と、折り返した画面の行
#[derive(Debug, Clone, PartialEq)]
pub struct LineLayout {
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// 行の全部を 1 つの文字列として配置した
    Whole {
        positions: PiecePositions,
        /// 折り返した画面の行（空にしない。1 つ目の頭は 0）
        rows: Vec<ScreenRow>,
    },
}

/// 折り返さない行の画面の行
const ONE_ROW: [ScreenRow; 1] = [ScreenRow {
    start: 0,
    indent: 0,
}];

impl LineLayout {
    /// 行の全部の位置の表から作る。`wrap_width` が `Some` なら、その幅（px）で折り返す
    #[must_use]
    pub fn whole(positions: PiecePositions, wrap_width: Option<f32>) -> Self {
        let rows = rows_of(&positions, wrap_width);
        Self {
            kind: Kind::Whole { positions, rows },
        }
    }

    /// 折り返しだけをやり直す（位置の表はそのまま）
    pub(crate) fn rewrap(&mut self, wrap_width: Option<f32>) {
        match &mut self.kind {
            Kind::Whole { positions, rows } => *rows = rows_of(positions, wrap_width),
        }
    }

    /// 書記素の数（位置の表が持つ分）
    pub(crate) fn grapheme_count(&self) -> usize {
        match &self.kind {
            Kind::Whole { positions, .. } => positions.grapheme_count(),
        }
    }

    /// 折り返した画面の行（1 つ以上）
    #[must_use]
    pub fn rows(&self) -> &[ScreenRow] {
        match &self.kind {
            Kind::Whole { rows, .. } => rows,
        }
    }

    /// 行の長さ（バイト。改行を除く）
    #[must_use]
    pub fn len(&self) -> usize {
        match &self.kind {
            Kind::Whole { positions, .. } => positions.len(),
        }
    }

    /// 空の行か
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 画面の行 `row` のバイトの範囲（行の中の位置）
    #[must_use]
    pub fn row_range(&self, row: usize) -> std::ops::Range<usize> {
        let rows = self.rows();
        let row = row.min(rows.len() - 1);
        let end = rows.get(row + 1).map_or(self.len(), |next| next.start);
        rows[row].start..end
    }

    /// `offset` のある画面の行。画面の行の頭は、その画面の行に入る
    #[must_use]
    pub fn row_of(&self, offset: usize) -> usize {
        self.rows()
            .partition_point(|row| row.start <= offset)
            .saturating_sub(1)
    }

    /// 行の頭からの x（px）。`offset` を含む書記素の左端。行の終わりとその後ろは行の幅
    #[must_use]
    pub fn x_of(&self, offset: usize) -> f64 {
        match &self.kind {
            Kind::Whole { positions, .. } => f64::from(positions.x_of(offset)),
        }
    }

    /// `offset` を含む書記素の右端（行の頭からの px）。行の終わりとその後ろは行の幅
    #[must_use]
    pub fn right_of(&self, offset: usize) -> f64 {
        match &self.kind {
            Kind::Whole { positions, .. } => f64::from(positions.right_of(offset)),
        }
    }

    /// `offset` を含む書記素の終わり（行の終わりとその後ろは行の長さ）
    #[must_use]
    pub fn grapheme_end(&self, offset: usize) -> usize {
        match &self.kind {
            Kind::Whole { positions, .. } => positions.grapheme_end(offset),
        }
    }
}

fn rows_of(positions: &PiecePositions, wrap_width: Option<f32>) -> Vec<ScreenRow> {
    match wrap_width {
        Some(width) => wrap(positions, width),
        None => ONE_ROW.to_vec(),
    }
}

/// テキストの位置（行の中のバイトの位置）を、画面の位置にする。画面の行の頭は、その画面の行の左端。
/// 書記素の途中なら、その書記素の左端
#[must_use]
pub fn position_of(layout: &LineLayout, offset: usize) -> ScreenPoint {
    let row = layout.row_of(offset);
    let left = layout.x_of(layout.row_range(row).start);
    ScreenPoint {
        row,
        x: layout.x_of(offset) - left,
    }
}

/// 画面の位置を、テキストの位置（行の中のバイトの位置。書記素の頭）にする。マウスのクリックで使う。
///
/// x にある書記素の頭を返す（全角の右半分もその文字）。画面の行の左端より左はその画面の行の頭、右端より右は、
/// 最後の画面の行なら行の終わり、ほかの画面の行ならその画面の行の最後の書記素。画面の行が行の外なら、最後の画面の行
#[must_use]
pub fn offset_at(layout: &LineLayout, point: ScreenPoint) -> usize {
    let last = layout.rows().len() - 1;
    let row = point.row.min(last);
    let range = layout.row_range(row);
    let offset = match &layout.kind {
        Kind::Whole { positions, .. } => {
            let left = f64::from(positions.x_of(range.start));
            positions.offset_at(as_f32(left + point.x.max(0.0)))
        }
    };
    if row < last && offset >= range.end {
        // 続きの画面の行がある: その画面の行の最後の書記素（範囲は空でない）
        return start_of_last_grapheme(layout, range);
    }
    offset.max(range.start)
}

/// 範囲の最後の書記素の頭
fn start_of_last_grapheme(layout: &LineLayout, range: std::ops::Range<usize>) -> usize {
    match &layout.kind {
        Kind::Whole { positions, .. } => positions
            .grapheme_start(range.end.saturating_sub(1))
            .max(range.start),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use unicode_segmentation::UnicodeSegmentation;

    use super::*;
    use crate::layout::positions::measured::{CELL, positions};

    fn wrapped(text: &str, cells: u16) -> LineLayout {
        LineLayout::whole(positions(text), Some(f32::from(cells) * CELL))
    }

    fn point(row: usize, x: f64) -> ScreenPoint {
        ScreenPoint { row, x }
    }

    #[test]
    fn positions_on_one_row_are_the_left_edges() {
        let layout = LineLayout::whole(positions("aあb"), None);
        assert_eq!(position_of(&layout, 0), point(0, 0.0));
        assert_eq!(position_of(&layout, 1), point(0, 10.0));
        // 文字の途中は、その文字の左端
        assert_eq!(position_of(&layout, 2), point(0, 10.0));
        assert_eq!(position_of(&layout, 5), point(0, 40.0));
    }

    /// 折り返した続きの画面の行は、その画面の行の左端から数える。画面の行の頭はその画面の行に入る
    #[test]
    fn positions_on_wrapped_rows_count_from_the_row_start() {
        // "abc" / "def" / "g"
        let layout = wrapped("abcdefg", 3);
        assert_eq!(position_of(&layout, 3), point(1, 0.0));
        assert_eq!(position_of(&layout, 5), point(1, 20.0));
        assert_eq!(position_of(&layout, 7), point(2, 10.0));
    }

    #[test]
    fn offsets_are_found_under_the_point() {
        let layout = wrapped("abcdefg", 3);
        assert_eq!(offset_at(&layout, point(1, 15.0)), 4);
        // 画面の行の左端より左は頭
        assert_eq!(offset_at(&layout, point(1, -5.0)), 3);
        // 続きのある画面の行の右端より右は、その画面の行の最後の書記素
        assert_eq!(offset_at(&layout, point(0, 99.0)), 2);
        // 最後の画面の行の右端より右は、行の終わり
        assert_eq!(offset_at(&layout, point(2, 99.0)), 7);
        // 行の外の画面の行は、最後の画面の行
        assert_eq!(offset_at(&layout, point(9, 0.0)), 6);
    }

    /// 全角の右半分も、その文字
    #[test]
    fn the_right_half_of_a_wide_character_is_that_character() {
        let layout = LineLayout::whole(positions("aあb"), None);
        assert_eq!(offset_at(&layout, point(0, 29.0)), 1);
        assert_eq!(offset_at(&layout, point(0, 30.0)), 4);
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
                Just("🇯🇵"),
            ],
            0..40,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        /// テキストの位置 → 画面の位置 → テキストの位置で元に戻る（書記素の頭と、行の終わり）
        #[test]
        fn positions_and_offsets_round_trip(text in text(), cells in 1u16..12) {
            let layout = wrapped(&text, cells);
            let ends = text
                .grapheme_indices(true)
                .map(|(at, _)| at)
                .chain(std::iter::once(text.len()));
            for offset in ends {
                let point = position_of(&layout, offset);
                prop_assert_eq!(offset_at(&layout, point), offset, "{:?}", point);
                prop_assert_eq!(point.row, layout.row_of(offset));
            }
        }

        /// 画面の位置 → テキストの位置 → 画面の位置で、同じ画面の行の、同じか左の位置に戻る
        #[test]
        fn offsets_land_on_the_same_row(text in text(), cells in 1u16..12, row in 0usize..8, x in -20.0f64..200.0) {
            let layout = wrapped(&text, cells);
            let row = row.min(layout.rows().len() - 1);
            let back = position_of(&layout, offset_at(&layout, point(row, x)));
            prop_assert_eq!(back.row, row);
            prop_assert!(back.x <= x.max(0.0), "{back:?}");
        }
    }
}
