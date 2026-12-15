//! 行の配置（[`LineLayout`]）と、テキストの位置と画面の位置の行き来（[`position_of`]・[`offset_at`]）。
//!
//! 位置は、行の中のバイトの位置と、画面の位置（行の中の何番目の画面の行か・その画面の行の左端からの x）。
//! x は f64 にする（長い行は、行の頭からの px が f32 では足りなくなるため）。
//!
//! 長い行（[`super::chunks`]）は、測ったかたまりだけを持つ。測っていないかたまりの幅は「[`CHUNK_BYTES`] ×
//! 空白の幅」と見積もるので、行の頭からの x は見積もり。測ったかたまりが並んでいる所では、ずれずにつながる。

use std::collections::BTreeMap;
use std::ops::Range;

use super::chunks::CHUNK_BYTES;
use super::positions::PiecePositions;
use super::soft_wrap::{ScreenRow, soft_wrap};
use super::{as_f32, as_f64};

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
    /// 長い行を、かたまりごとに配置した（折り返さない）
    Chunked(Chunked),
}

/// 長い行の、測ったかたまり
#[derive(Debug, Clone, PartialEq)]
struct Chunked {
    /// 行の長さ（バイト）
    len: usize,
    /// 測っていない所の、1 バイトの幅の見積もり（空白の幅）
    byte_width: f64,
    /// 測ったかたまり（かたまりの番号から）
    chunks: BTreeMap<usize, Chunk>,
}

/// 測ったかたまり 1 つ
#[derive(Debug, Clone, PartialEq)]
struct Chunk {
    /// 頭（行の頭からのバイトの位置）
    start: usize,
    positions: PiecePositions,
}

impl Chunk {
    fn end(&self) -> usize {
        self.start + self.positions.len()
    }

    fn width(&self) -> f64 {
        f64::from(self.positions.width())
    }
}

/// 測ったかたまり 1 つ
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredChunk {
    pub index: usize,
    /// 行の中のバイトの範囲
    pub bytes: Range<usize>,
    /// 頭の x（行の頭から。前に測っていないかたまりがあれば見積もり）
    pub x: f64,
    pub width: f64,
}

/// 折り返さない行の画面の行
const ONE_ROW: [ScreenRow; 1] = [ScreenRow {
    start: 0,
    indent: 0,
}];

impl Chunked {
    /// 測っていないかたまりの幅の見積もり
    fn unit(&self) -> f64 {
        as_f64(CHUNK_BYTES) * self.byte_width
    }

    /// かたまり `chunk` の頭の x（行の頭から。測っていないかたまりは見積もり）
    fn chunk_x(&self, chunk: usize) -> f64 {
        let unit = self.unit();
        let measured: f64 = self
            .chunks
            .range(..chunk)
            .map(|(_, measured)| measured.width() - unit)
            .sum();
        as_f64(chunk) * unit + measured
    }

    /// 測ったかたまりを、頭の x と一緒に左から
    fn measured(&self) -> impl Iterator<Item = (usize, f64, &Chunk)> + '_ {
        let unit = self.unit();
        let mut extra = 0.0;
        self.chunks.iter().map(move |(&index, chunk)| {
            let x = as_f64(index) * unit + extra;
            extra += chunk.width() - unit;
            (index, x, chunk)
        })
    }

    /// `offset` を含む、測ったかたまりと、その頭の x（行の終わりは、行の終わりで終わるかたまり）
    fn locate(&self, offset: usize) -> Option<(f64, &Chunk)> {
        let (&index, chunk) = self.chunks.range(..=offset / CHUNK_BYTES).next_back()?;
        let inside = (chunk.start..chunk.end()).contains(&offset)
            || (offset == self.len && chunk.end() == self.len);
        inside.then(|| (self.chunk_x(index), chunk))
    }

    /// 測っていない所の x の見積もり
    fn estimate(&self, offset: usize) -> f64 {
        let chunk = offset / CHUNK_BYTES;
        self.chunk_x(chunk) + as_f64(offset - chunk * CHUNK_BYTES) * self.byte_width
    }

    fn x_of(&self, offset: usize) -> f64 {
        let offset = offset.min(self.len);
        match self.locate(offset) {
            Some((x, chunk)) => x + f64::from(chunk.positions.x_of(offset - chunk.start)),
            None => self.estimate(offset),
        }
    }

    fn right_of(&self, offset: usize) -> f64 {
        let offset = offset.min(self.len);
        match self.locate(offset) {
            Some((x, chunk)) => x + f64::from(chunk.positions.right_of(offset - chunk.start)),
            None => self.estimate(offset) + self.byte_width,
        }
    }

    fn grapheme_end(&self, offset: usize) -> usize {
        match self.locate(offset.min(self.len)) {
            Some((_, chunk)) => chunk.start + chunk.positions.grapheme_end(offset - chunk.start),
            None => (offset + 1).min(self.len),
        }
    }

    /// x（行の頭から）にある書記素の頭。測っていない所なら、いちばん近い測ったかたまりの端（書記素の切れ目）
    fn offset_at(&self, x: f64) -> usize {
        let mut nearest = (f64::INFINITY, 0);
        for (_, left, chunk) in self.measured() {
            let right = left + chunk.width();
            if (left..right).contains(&x) {
                return chunk.start + chunk.positions.offset_at(as_f32(x - left));
            }
            for (edge, offset) in [(left, chunk.start), (right, chunk.end())] {
                if (x - edge).abs() < nearest.0 {
                    nearest = ((x - edge).abs(), offset);
                }
            }
        }
        nearest.1
    }

    /// x（行の頭から）のあるかたまりの番号（見積もり）
    fn chunk_at_x(&self, x: f64) -> usize {
        let unit = self.unit();
        let mut extra = 0.0;
        for (index, left, chunk) in self.measured() {
            if x < left {
                break;
            }
            if x < left + chunk.width() {
                return index;
            }
            extra += chunk.width() - unit;
        }
        let last = self.len.div_ceil(CHUNK_BYTES).max(1) - 1;
        let estimate = ((x - extra) / unit).floor();
        if estimate.is_nan() || estimate <= 0.0 {
            return 0;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "正の数で、かたまりの数で抑える"
        )]
        let chunk = estimate.min(as_f64(last)) as usize;
        chunk
    }
}

impl LineLayout {
    /// 行の全部の位置の表から作る。`wrap_width` が `Some` なら、その幅（px）で折り返す
    #[must_use]
    pub fn whole(positions: PiecePositions, wrap_width: Option<f32>) -> Self {
        let rows = rows_of(&positions, wrap_width);
        Self {
            kind: Kind::Whole { positions, rows },
        }
    }

    /// 長さ `len` の長い行の、まだどのかたまりも測っていない配置。測っていない所は 1 バイトを `byte_width` px と見積もる
    #[must_use]
    pub fn chunked(len: usize, byte_width: f32) -> Self {
        Self {
            kind: Kind::Chunked(Chunked {
                len,
                byte_width: f64::from(byte_width),
                chunks: BTreeMap::new(),
            }),
        }
    }

    /// 長い行の配置に、かたまり `index`（頭は `start`）の位置の表を入れる。置き換えたかたまりの書記素の数を返す。
    /// 行の全部の配置なら何もしない
    pub(crate) fn insert_chunk(
        &mut self,
        index: usize,
        start: usize,
        positions: PiecePositions,
    ) -> usize {
        match &mut self.kind {
            Kind::Whole { .. } => 0,
            Kind::Chunked(chunked) => chunked
                .chunks
                .insert(index, Chunk { start, positions })
                .map_or(0, |old| old.positions.grapheme_count()),
        }
    }

    /// 長い行の配置から、かたまり `index` を捨てる。捨てたかたまりの書記素の数を返す
    pub(crate) fn remove_chunk(&mut self, index: usize) -> usize {
        match &mut self.kind {
            Kind::Whole { .. } => 0,
            Kind::Chunked(chunked) => chunked
                .chunks
                .remove(&index)
                .map_or(0, |old| old.positions.grapheme_count()),
        }
    }

    /// かたまりに分けた配置か
    #[must_use]
    pub fn is_chunked(&self) -> bool {
        matches!(self.kind, Kind::Chunked(_))
    }

    /// かたまり `index` を測ってあるか（行の全部の配置なら、いつも測ってある）
    #[must_use]
    pub fn has_chunk(&self, index: usize) -> bool {
        match &self.kind {
            Kind::Whole { .. } => true,
            Kind::Chunked(chunked) => chunked.chunks.contains_key(&index),
        }
    }

    /// かたまり `index` の頭の x（行の頭から。測っていないかたまりは見積もり。行の全部の配置なら 0）
    #[must_use]
    pub fn chunk_x(&self, index: usize) -> f64 {
        match &self.kind {
            Kind::Whole { .. } => 0.0,
            Kind::Chunked(chunked) => chunked.chunk_x(index),
        }
    }

    /// x（行の頭から）のあるかたまりの番号（見積もり。行の全部の配置なら 0）
    #[must_use]
    pub fn chunk_at_x(&self, x: f64) -> usize {
        match &self.kind {
            Kind::Whole { .. } => 0,
            Kind::Chunked(chunked) => chunked.chunk_at_x(x),
        }
    }

    /// 測ったかたまりを左から（行の全部の配置なら、行の全部を番号 0 のかたまり 1 つとして）
    #[must_use]
    pub fn measured_chunks(&self) -> Vec<MeasuredChunk> {
        match &self.kind {
            Kind::Whole { positions, .. } => vec![MeasuredChunk {
                index: 0,
                bytes: 0..positions.len(),
                x: 0.0,
                width: f64::from(positions.width()),
            }],
            Kind::Chunked(chunked) => chunked
                .measured()
                .map(|(index, x, chunk)| MeasuredChunk {
                    index,
                    bytes: chunk.start..chunk.end(),
                    x,
                    width: chunk.width(),
                })
                .collect(),
        }
    }

    /// 折り返しだけをやり直す（位置の表はそのまま。長い行は折り返さない）
    pub(crate) fn rewrap(&mut self, wrap_width: Option<f32>) {
        match &mut self.kind {
            Kind::Whole { positions, rows } => *rows = rows_of(positions, wrap_width),
            Kind::Chunked(_) => {}
        }
    }

    /// 書記素の数（位置の表が持つ分）
    pub(crate) fn grapheme_count(&self) -> usize {
        match &self.kind {
            Kind::Whole { positions, .. } => positions.grapheme_count(),
            Kind::Chunked(chunked) => chunked
                .chunks
                .values()
                .map(|chunk| chunk.positions.grapheme_count())
                .sum(),
        }
    }

    /// 折り返した画面の行（1 つ以上）
    #[must_use]
    pub fn rows(&self) -> &[ScreenRow] {
        match &self.kind {
            Kind::Whole { rows, .. } => rows,
            Kind::Chunked(_) => &ONE_ROW,
        }
    }

    /// 行の長さ（バイト。改行を除く）
    #[must_use]
    pub fn len(&self) -> usize {
        match &self.kind {
            Kind::Whole { positions, .. } => positions.len(),
            Kind::Chunked(chunked) => chunked.len,
        }
    }

    /// 空の行か
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 画面の行 `row` のバイトの範囲（行の中の位置）
    #[must_use]
    pub fn row_range(&self, row: usize) -> Range<usize> {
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
            Kind::Chunked(chunked) => chunked.x_of(offset),
        }
    }

    /// `offset` を含む書記素の右端（行の頭からの px）。行の終わりとその後ろは行の幅
    #[must_use]
    pub fn right_of(&self, offset: usize) -> f64 {
        match &self.kind {
            Kind::Whole { positions, .. } => f64::from(positions.right_of(offset)),
            Kind::Chunked(chunked) => chunked.right_of(offset),
        }
    }

    /// `offset` を含む書記素の終わり（行の終わりとその後ろは行の長さ）
    #[must_use]
    pub fn grapheme_end(&self, offset: usize) -> usize {
        match &self.kind {
            Kind::Whole { positions, .. } => positions.grapheme_end(offset),
            Kind::Chunked(chunked) => chunked.grapheme_end(offset),
        }
    }
}

fn rows_of(positions: &PiecePositions, wrap_width: Option<f32>) -> Vec<ScreenRow> {
    match wrap_width {
        Some(width) => soft_wrap(positions, width),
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
/// 最後の画面の行なら行の終わり、ほかの画面の行ならその画面の行の最後の書記素。画面の行が行の外なら、最後の画面の行。
/// 長い行の測っていない所は、いちばん近い測ったかたまりの端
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
        Kind::Chunked(chunked) => chunked.offset_at(point.x.max(0.0)),
    };
    if row < last && offset >= range.end {
        // 続きの画面の行がある: その画面の行の最後の書記素（範囲は空でない）
        return start_of_last_grapheme(layout, range);
    }
    offset.max(range.start)
}

/// 範囲の最後の書記素の頭（続きの画面の行があるのは、行の全部の配置だけ）
fn start_of_last_grapheme(layout: &LineLayout, range: Range<usize>) -> usize {
    match &layout.kind {
        Kind::Whole { positions, .. } => positions
            .grapheme_start(range.end.saturating_sub(1))
            .max(range.start),
        Kind::Chunked(_) => range.start,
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

    /// 長い行: かたまり 1 つ（1,024 バイト目から）だけを、1 バイト 10 px で測った。測っていない所は 1 バイト 5 px
    fn one_chunk_measured() -> LineLayout {
        let mut layout = LineLayout::chunked(5000, 5.0);
        layout.insert_chunk(1, 1024, positions(&"a".repeat(1024)));
        layout
    }

    /// 測ったかたまりの位置は、その頭の見積もりから数える。測っていない所は見積もり
    #[test]
    fn chunked_lines_place_measured_chunks_after_estimates() {
        let layout = one_chunk_measured();
        assert_eq!(layout.rows().len(), 1);
        assert_eq!(layout.chunk_x(1), 5120.0);
        assert_eq!(layout.chunk_x(2), 15360.0);
        assert_eq!(layout.x_of(1030), 5180.0);
        assert_eq!(layout.right_of(1030), 5190.0);
        assert_eq!(layout.x_of(100), 500.0);
        assert_eq!(layout.x_of(2048), 15360.0);
        assert_eq!(layout.chunk_at_x(5119.0), 0);
        assert_eq!(layout.chunk_at_x(5120.0), 1);
        assert_eq!(layout.chunk_at_x(15360.0), 2);
        assert_eq!(layout.chunk_at_x(1e12), 4);
        assert_eq!(layout.chunk_at_x(-5.0), 0);
    }

    /// クリックは、測ったかたまりの中ならその書記素、測っていない所なら、いちばん近い測ったかたまりの端
    #[test]
    fn clicks_on_chunked_lines_land_on_measured_graphemes() {
        let layout = one_chunk_measured();
        assert_eq!(offset_at(&layout, point(0, 5185.0)), 1030);
        assert_eq!(offset_at(&layout, point(0, 100.0)), 1024);
        assert_eq!(offset_at(&layout, point(0, 99_999.0)), 2048);
        assert_eq!(
            offset_at(&LineLayout::chunked(5000, 5.0), point(0, 50.0)),
            0
        );
        for offset in 1024..=2048 {
            assert_eq!(offset_at(&layout, position_of(&layout, offset)), offset);
        }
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
