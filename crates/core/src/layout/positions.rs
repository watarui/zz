//! 位置の表: Shell が配置した文字列から作る、書記素ごとの位置（[`PiecePositions`]）。
//!
//! 文字の幅はフォントを読まないと分からないので、配置は Shell がする。ただし、タブの位置は Core が決める
//! （タブの幅 × 空白の幅の倍数まで進める）。そのため Shell は、タブで区切った文字列（[`runs`]）を 1 つずつ配置して、
//! グリフの位置と幅（[`ShapedRun`]）を返す。[`PiecePositions::new`] が、それとタブの位置から位置の表を作る。
//!
//! x は文字列の左端からの px。書記素の左端は減らない（右から左へ書く文字の並びは扱わず、減る所は前の左端にそろえる）。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::as_f32;

/// Shell が配置したグリフ 1 つ
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// 配置した文字列の中のバイトの位置
    pub index: usize,
    /// 左端の x（px。配置した文字列の左端から）
    pub x: f32,
}

/// Shell が配置した文字列 1 つ（[`runs`] の 1 つ）の結果
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<Glyph>,
    /// 配置した文字列の幅（px）
    pub width: f32,
}

/// `text` をタブで区切った、空でない文字列の範囲（左から）。Shell は、この 1 つずつを配置する
pub fn runs(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0;
    text.split('\t').filter_map(move |run| {
        let range = start..start + run.len();
        start = range.end + 1;
        (!range.is_empty()).then_some(range)
    })
}

/// `text` の [`runs`] の 1 つずつの左端の x（文字列の左端から。`runs` と同じ順）。`shaped` は、Shell がその 1 つずつを
/// 順に配置した結果で、タブは [`PiecePositions::new`] と同じく `tab_stop` の倍数の次の位置まで進む。
/// Shell は、配置した文字列を、文字列の左端からこの x の所に描く
#[must_use]
pub fn run_lefts(text: &str, shaped: &[ShapedRun], tab_stop: f32) -> Vec<f32> {
    let mut shaped = shaped.iter();
    let mut lefts = Vec::new();
    let mut x = 0.0_f32;
    let mut start = 0;
    let tabs = text.match_indices('\t').map(|(at, _)| at);
    for end in tabs.chain(std::iter::once(text.len())) {
        if end > start {
            lefts.push(x);
            x += shaped.next().map_or(0.0, |run| length(run.width));
        }
        if end < text.len() {
            x = next_tab_stop(x, tab_stop);
        }
        start = end + 1;
    }
    lefts
}

/// 書記素 1 つの位置
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grapheme {
    /// 頭のバイトの位置
    pub start: usize,
    /// 次の書記素の頭（最後の書記素なら文字列の長さ）
    pub end: usize,
    /// 左端の x
    pub left: f32,
    /// 右端の x（次の書記素の左端。最後の書記素なら文字列の幅）
    pub right: f32,
}

/// 配置する文字列 1 つの位置の表: 書記素ごとの、頭のバイトの位置と左端の x。それと全体の幅
#[derive(Debug, Clone, PartialEq)]
pub struct PiecePositions {
    /// 書記素ごとの（頭のバイトの位置, 左端の x）。頭の位置は増え、x は減らない
    graphemes: Vec<(usize, f32)>,
    /// 文字列の長さ（バイト）
    len: usize,
    /// 文字列の幅（px）
    width: f32,
}

impl PiecePositions {
    /// `text` と、Shell がその [`runs`] を順に配置した結果から作る。タブは、`tab_stop`（px）の倍数の次の位置まで進む。
    ///
    /// 書記素の左端は、その書記素に入るグリフの x のいちばん小さいもの。グリフのない書記素（合字の 2 つ目など）は、
    /// 前後のグリフのある書記素の間を等しく割る。配置した結果が足りない・数でない値は、幅 0 として扱う
    #[must_use]
    pub fn new(text: &str, runs: &[ShapedRun], tab_stop: f32) -> Self {
        let mut graphemes = Vec::new();
        let mut shaped = runs.iter();
        let mut x = 0.0_f32;
        let mut start = 0;
        let tabs = text.match_indices('\t').map(|(at, _)| at);
        for end in tabs.chain(std::iter::once(text.len())) {
            if end > start {
                let run = shaped.next();
                let width = run.map_or(0.0, |run| length(run.width));
                place_run(&text[start..end], start, run, x, width, &mut graphemes);
                x += width;
            }
            if end < text.len() {
                graphemes.push((end, x));
                x = next_tab_stop(x, tab_stop);
            }
            start = end + 1;
        }
        Self {
            graphemes,
            len: text.len(),
            width: x,
        }
    }

    /// 文字列の長さ（バイト）
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// 空の文字列か
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 文字列の幅（px）
    #[must_use]
    pub fn width(&self) -> f32 {
        self.width
    }

    /// 書記素の数
    #[must_use]
    pub fn grapheme_count(&self) -> usize {
        self.graphemes.len()
    }

    /// 書記素を左から順に
    pub fn graphemes(&self) -> impl Iterator<Item = Grapheme> + '_ {
        let ends = self
            .graphemes
            .iter()
            .skip(1)
            .copied()
            .chain(std::iter::once((self.len, self.width)));
        self.graphemes
            .iter()
            .zip(ends)
            .map(|(&(start, left), (end, right))| Grapheme {
                start,
                end,
                left,
                right,
            })
    }

    /// `offset` を含む書記素の番号（文字列の終わりとその後ろは書記素の数）
    fn index(&self, offset: usize) -> usize {
        if offset >= self.len {
            return self.graphemes.len();
        }
        self.graphemes
            .partition_point(|&(start, _)| start <= offset)
            .saturating_sub(1)
    }

    /// 番号の書記素の左端（書記素の数なら文字列の幅）
    fn left(&self, index: usize) -> f32 {
        self.graphemes.get(index).map_or(self.width, |&(_, x)| x)
    }

    /// 番号の書記素の頭（書記素の数なら文字列の長さ）
    fn start(&self, index: usize) -> usize {
        self.graphemes
            .get(index)
            .map_or(self.len, |&(start, _)| start)
    }

    /// `offset` を含む書記素の左端の x。文字列の終わりとその後ろは文字列の幅
    #[must_use]
    pub fn x_of(&self, offset: usize) -> f32 {
        self.left(self.index(offset))
    }

    /// `offset` を含む書記素の右端の x。文字列の終わりとその後ろは文字列の幅
    #[must_use]
    pub fn right_of(&self, offset: usize) -> f32 {
        let index = self.index(offset);
        if index >= self.graphemes.len() {
            return self.width;
        }
        self.left(index + 1)
    }

    /// `offset` を含む書記素の頭（文字列の終わりとその後ろは文字列の長さ）
    #[must_use]
    pub fn grapheme_start(&self, offset: usize) -> usize {
        self.start(self.index(offset))
    }

    /// `offset` を含む書記素の終わり（文字列の終わりとその後ろは文字列の長さ）
    #[must_use]
    pub fn grapheme_end(&self, offset: usize) -> usize {
        let index = self.index(offset);
        if index >= self.graphemes.len() {
            return self.len;
        }
        self.start(index + 1)
    }

    /// x にある書記素の頭。左端より左は最初の書記素、右端より右は文字列の長さ。幅のない書記素には当たらない
    #[must_use]
    pub fn offset_at(&self, x: f32) -> usize {
        // 右端が x 以下の書記素の数（右端は減らないので二分探索できる）
        let count = self.graphemes.len();
        let before = self.graphemes[1.min(count)..].partition_point(|&(_, left)| left <= x);
        if before + 1 < count || self.width > x {
            self.start(before)
        } else {
            self.len
        }
    }
}

/// 長さとして使える値（数でない・負なら 0）
fn length(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// x の次のタブの位置。ちょうどタブの位置（の近く）なら、その次。`tab_stop` が正の数でなければ進まない
fn next_tab_stop(x: f32, tab_stop: f32) -> f32 {
    /// タブの位置に着いているとみなす幅（タブの間隔に対する割合。px の足し算は f32 を通るので、ぴったりにならない）
    const SLACK: f32 = 1e-3;
    if !(tab_stop.is_finite() && tab_stop > 0.0) {
        return x;
    }
    ((x / tab_stop + SLACK).floor() + 1.0) * tab_stop
}

/// タブのない文字列 1 つの書記素を、`left` から並べて足す。`base` は文字列の頭の位置
fn place_run(
    text: &str,
    base: usize,
    run: Option<&ShapedRun>,
    left: f32,
    width: f32,
    out: &mut Vec<(usize, f32)>,
) {
    let starts: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
    let count = starts.len();
    // 書記素ごとの、入っているグリフのいちばん左の x
    let mut known: Vec<Option<f32>> = vec![None; count];
    for glyph in run.map_or(&[][..], |run| &run.glyphs) {
        if glyph.index >= text.len() || !glyph.x.is_finite() {
            continue;
        }
        let index = starts
            .partition_point(|&start| start <= glyph.index)
            .saturating_sub(1);
        if let Some(slot) = known.get_mut(index) {
            *slot = Some(slot.map_or(glyph.x, |x| x.min(glyph.x)));
        }
    }
    // 分かっている書記素（と、頭と終わり）を錨にして、間を等しく割る
    let mut anchors: Vec<(usize, f32)> = Vec::with_capacity(count + 2);
    if known.first().is_none_or(Option::is_none) {
        anchors.push((0, 0.0));
    }
    anchors.extend(
        known
            .iter()
            .enumerate()
            .filter_map(|(index, x)| x.map(|x| (index, x))),
    );
    anchors.push((count, width));
    let mut xs = vec![0.0_f32; count];
    for pair in anchors.windows(2) {
        let ((from, from_x), (to, to_x)) = (pair[0], pair[1]);
        for (step, x) in xs[from..to].iter_mut().enumerate() {
            *x = from_x + (to_x - from_x) * share(step, to - from);
        }
    }
    // 減らないように、文字列の幅を超えないように
    let mut last = 0.0_f32;
    for (start, x) in starts.into_iter().zip(xs) {
        let x = x.max(last).min(width);
        last = x;
        out.push((base + start, left + x));
    }
}

/// `part / whole`（書記素の数どうし。0 なら 0）
fn share(part: usize, whole: usize) -> f32 {
    if whole == 0 {
        return 0.0;
    }
    as_f32(super::as_f64(part) / super::as_f64(whole))
}

/// テストで使う位置の表: 書記素ごとに、半角は 1 マス、全角は 2 マス（[`super::cells`]）の幅で並べる。
/// 1 マスは [`CELL`] px、タブの間隔はタブの幅 4 のマス
#[cfg(test)]
pub(crate) mod measured {
    use super::*;
    use crate::config::TabWidth;
    use crate::layout::cells::cells;

    /// 1 マスの幅（px）
    pub(crate) const CELL: f32 = 10.0;

    /// タブの間隔（px）
    pub(crate) const TAB_STOP: f32 = 4.0 * CELL;

    /// `text` の [`runs`] を、1 マス [`CELL`] px で配置した結果（Shell の代わり）
    pub(crate) fn shaped(text: &str) -> Vec<ShapedRun> {
        runs(text)
            .map(|range| {
                let mut x = 0.0;
                let glyphs = cells(&text[range], 0, TabWidth::DEFAULT)
                    .map(|cell| {
                        let glyph = Glyph {
                            index: cell.bytes.start,
                            x,
                        };
                        x += cell_px(cell.width);
                        glyph
                    })
                    .collect();
                ShapedRun { glyphs, width: x }
            })
            .collect()
    }

    /// `text` の位置の表（1 マス [`CELL`] px）
    pub(crate) fn positions(text: &str) -> PiecePositions {
        PiecePositions::new(text, &shaped(text), TAB_STOP)
    }

    /// マスの数の幅（px）
    pub(crate) fn cell_px(cells: usize) -> f32 {
        as_f32(crate::layout::as_f64(cells)) * CELL
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::measured::{CELL, TAB_STOP, positions, shaped};
    use super::*;

    fn lefts(positions: &PiecePositions) -> Vec<(usize, f32)> {
        positions
            .graphemes()
            .map(|grapheme| (grapheme.start, grapheme.left))
            .collect()
    }

    /// 文字列ごとの左端は、位置の表の、その文字列の頭の x と同じ（タブの位置まで進んだ所）
    #[test]
    fn run_lefts_match_the_positions_of_the_run_starts() {
        for text in ["ab\t\tcd\te", "\tあ\tb", "abc", "", "\t\t"] {
            let table = positions(text);
            let starts: Vec<f32> = runs(text).map(|range| table.x_of(range.start)).collect();
            assert_eq!(run_lefts(text, &shaped(text), TAB_STOP), starts, "{text:?}");
        }
    }

    #[test]
    fn runs_are_the_text_between_tabs() {
        assert_eq!(runs("ab\t\tc\t").collect::<Vec<_>>(), [0..2, 4..5]);
        assert_eq!(runs("").count(), 0);
        assert_eq!(runs("\t").count(), 0);
    }

    /// 書記素の左端は、配置したグリフの位置。全角は半角の 2 つ分
    #[test]
    fn graphemes_sit_where_the_glyphs_are() {
        let positions = positions("aあb");
        assert_eq!(lefts(&positions), [(0, 0.0), (1, 10.0), (4, 30.0)]);
        assert_eq!(positions.width(), 40.0);
        // 文字の途中のバイトは、その文字の左端
        assert_eq!(positions.x_of(2), 10.0);
        assert_eq!(positions.right_of(2), 30.0);
        assert_eq!(positions.grapheme_start(2), 1);
        assert_eq!(positions.grapheme_end(2), 4);
        // 終わりとその後ろは、幅と長さ
        assert_eq!(positions.x_of(5), 40.0);
        assert_eq!(positions.x_of(99), 40.0);
        assert_eq!(positions.grapheme_end(5), 5);
    }

    /// タブは、タブの間隔の倍数の次の位置まで進む。ちょうどタブの位置なら、間隔の分だけ進む
    #[test]
    fn a_tab_reaches_the_next_tab_stop() {
        let positions = positions("a\tbcde\tf");
        assert_eq!(
            lefts(&positions),
            [
                (0, 0.0),
                (1, 10.0),
                (2, 40.0),
                (3, 50.0),
                (4, 60.0),
                (5, 70.0),
                (6, 80.0),
                (7, 120.0)
            ]
        );
        assert_eq!(positions.width(), 130.0);
        assert_eq!(PiecePositions::new("\t", &[], TAB_STOP).width(), TAB_STOP);
    }

    /// 合字: グリフのない書記素は、前後のグリフのある書記素の間を等しく割る
    #[test]
    fn graphemes_without_glyphs_share_the_space() {
        let run = ShapedRun {
            glyphs: vec![
                Glyph { index: 0, x: 0.0 },
                Glyph { index: 1, x: 10.0 },
                Glyph { index: 3, x: 30.0 },
            ],
            width: 40.0,
        };
        let positions = PiecePositions::new("a->b", &[run], TAB_STOP);
        assert_eq!(
            lefts(&positions),
            [(0, 0.0), (1, 10.0), (2, 20.0), (3, 30.0)]
        );
    }

    /// 結合文字の 2 つのグリフは、1 つの書記素に入る
    #[test]
    fn glyphs_of_one_grapheme_make_one_position() {
        let run = ShapedRun {
            glyphs: vec![
                Glyph { index: 0, x: 0.0 },
                Glyph { index: 1, x: 0.0 },
                Glyph { index: 3, x: 9.0 },
            ],
            width: 18.0,
        };
        let positions = PiecePositions::new("e\u{301}x", &[run], TAB_STOP);
        assert_eq!(lefts(&positions), [(0, 0.0), (3, 9.0)]);
    }

    /// 配置した結果が足りない・おかしいときも、位置の表はできる（減らず、幅を超えない）
    #[test]
    fn broken_shaping_still_gives_positions() {
        let run = ShapedRun {
            glyphs: vec![
                Glyph { index: 0, x: 50.0 },
                Glyph {
                    index: 1,
                    x: f32::NAN,
                },
                Glyph { index: 9, x: 1.0 },
            ],
            width: 20.0,
        };
        let positions = PiecePositions::new("ab", &[run], TAB_STOP);
        assert_eq!(lefts(&positions), [(0, 20.0), (1, 20.0)]);
        let positions = PiecePositions::new("ab\tc", &[], TAB_STOP);
        assert_eq!(positions.width(), TAB_STOP);
    }

    #[test]
    fn offset_at_finds_the_grapheme_under_the_point() {
        let positions = positions("aあb");
        assert_eq!(positions.offset_at(-5.0), 0);
        assert_eq!(positions.offset_at(9.9), 0);
        assert_eq!(positions.offset_at(10.0), 1);
        // 全角の右半分も、その文字
        assert_eq!(positions.offset_at(29.0), 1);
        assert_eq!(positions.offset_at(30.0), 4);
        assert_eq!(positions.offset_at(40.0), 5);
        assert_eq!(PiecePositions::new("", &[], TAB_STOP).offset_at(3.0), 0);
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
            0..24,
        )
        .prop_map(|parts| parts.concat())
    }

    proptest! {
        /// 書記素は隙間なく並び、左端は減らず、幅は書記素の幅の合計。書記素の頭は文字列の書記素の切れ目
        #[test]
        fn positions_cover_the_text_in_order(text in text()) {
            let positions = positions(&text);
            let starts: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
            let graphemes: Vec<Grapheme> = positions.graphemes().collect();
            prop_assert_eq!(graphemes.iter().map(|g| g.start).collect::<Vec<_>>(), starts);
            let mut x = 0.0;
            for grapheme in &graphemes {
                prop_assert!((grapheme.left - x).abs() < 1e-3, "{grapheme:?} {x}");
                prop_assert!(grapheme.right >= grapheme.left + CELL);
                x = grapheme.right;
            }
            prop_assert!((x - positions.width()).abs() < 1e-3);
        }
    }
}
