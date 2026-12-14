//! 表示のキャッシュ（[`LayoutCache`]）: 行ごとの配置（[`LineLayout`]）を覚える。
//!
//! - 覚えるのは、Shell が配置した文字列（[`Piece`]）の分だけ（見えている行だけを測る）
//! - 画面の幅か、折り返すかが変わったら、折り返しだけをやり直す。タブの位置を決める値（タブの幅・空白の幅）が
//!   変わったら、位置の表を捨てる（[`LayoutCache::fit`]）。フォントが変わったら、Shell が [`LayoutCache::clear`] で捨てる
//! - 覚える書記素の数には上限があり、超えたら、入れたのが古いものから捨てる（長い行は、かたまりごとに捨てる）
//! - 行の中身が変わったら、その行だけ捨てる。行が増えたり減ったりしたら、後ろの行の番号をずらす
//!   （[`LayoutCache::edited`]。本文の型の変更から [`LineChange::of`] で作った行の変わり方を、当てた順に渡す）

use std::collections::BTreeMap;

use super::line::LineLayout;
use super::positions::{PiecePositions, ShapedRun, runs};
use super::scroll::{Screen, SoftWrap};
use crate::config::TabWidth;
use crate::text::TextChange;

/// 覚える書記素の数の上限（位置の表 1 つの書記素は 16 バイトなので、約 16 MiB）
const GRAPHEME_BUDGET: usize = 1 << 20;

/// 配置する文字列の場所
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PieceKey {
    pub line: usize,
    pub part: Part,
}

/// 行のどの部分か
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// 行の全部
    Whole,
    /// 長い行の、番号のかたまり（[`super::chunks`]）
    Chunk(usize),
}

/// 配置する文字列 1 つ: 行 1 つか、長い行のかたまり 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    key: PieceKey,
    /// 文字列の頭（行の頭からのバイトの位置）
    start: usize,
    /// 行の長さ（バイト。改行を除く）
    line_len: usize,
    text: String,
}

impl Piece {
    /// 行 `line` の全部（中身は `text`。改行を含まない）
    #[must_use]
    pub fn whole(line: usize, text: String) -> Self {
        Self {
            key: PieceKey {
                line,
                part: Part::Whole,
            },
            start: 0,
            line_len: text.len(),
            text,
        }
    }

    /// 長さ `line_len` の長い行 `line` の、かたまり `chunk`（頭は行の頭から `start` バイト目、中身は `text`）
    #[must_use]
    pub fn chunk(line: usize, chunk: usize, start: usize, line_len: usize, text: String) -> Self {
        Self {
            key: PieceKey {
                line,
                part: Part::Chunk(chunk),
            },
            start,
            line_len,
            text,
        }
    }

    #[must_use]
    pub fn key(&self) -> PieceKey {
        self.key
    }

    /// 文字列の頭（行の頭からのバイトの位置）
    #[must_use]
    pub fn start(&self) -> usize {
        self.start
    }

    /// 配置する文字列（タブを含む）
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// タブで区切った、空でない文字列の範囲。Shell は、この 1 つずつを配置して [`ShapedRun`] にする
    pub fn runs(&self) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        runs(&self.text)
    }
}

/// 位置の表と折り返しを決めた、画面の値
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fit {
    /// タブの位置を決める値（変わったら位置の表を捨てる）
    tab_width: TabWidth,
    space_width: f32,
    /// 折り返しを決める値（変わったら折り返しだけをやり直す）
    soft_wrap: SoftWrap,
    width: f32,
}

impl Fit {
    fn of(screen: &Screen) -> Self {
        Self {
            tab_width: screen.tab_width,
            space_width: screen.space_width,
            soft_wrap: screen.soft_wrap,
            width: screen.width,
        }
    }

    fn same_tabs(&self, other: &Self) -> bool {
        self.tab_width == other.tab_width
            && self.space_width.to_bits() == other.space_width.to_bits()
    }

    fn same_wrap(&self, other: &Self) -> bool {
        self.soft_wrap == other.soft_wrap && self.width.to_bits() == other.width.to_bits()
    }
}

/// 覚えた行 1 つ
#[derive(Debug, Clone)]
struct Entry {
    layout: LineLayout,
    /// 配置した文字列ごとの、入れた順の番号（古いものから捨てる）
    ticks: BTreeMap<Part, u64>,
}

/// 行ごとの配置を覚える
#[derive(Debug, Clone, Default)]
pub struct LayoutCache {
    lines: BTreeMap<usize, Entry>,
    /// 覚えている配置を決めた画面の値（まだ何も入れていなければ `None`）
    fit: Option<Fit>,
    /// 次に入れる文字列の番号
    tick: u64,
    /// 覚えている書記素の数
    graphemes: usize,
}

impl LayoutCache {
    /// 行 `line` の配置（覚えていなければ `None`）
    #[must_use]
    pub fn line(&self, line: usize) -> Option<&LineLayout> {
        self.lines.get(&line).map(|entry| &entry.layout)
    }

    /// 覚えている行を、行の番号の順に
    pub fn lines(&self) -> impl Iterator<Item = (usize, &LineLayout)> + '_ {
        self.lines
            .iter()
            .map(|(&line, entry)| (line, &entry.layout))
    }

    /// 行 `line` の画面の行の数（覚えていない行は 1 と数える）
    #[must_use]
    pub fn row_count(&self, line: usize) -> usize {
        self.line(line).map_or(1, |layout| layout.rows().len())
    }

    /// Shell が配置した文字列を入れる（[`Self::fit`] してから入れる）。同じ場所に覚えていたものは置き換える
    pub fn insert(&mut self, piece: &Piece, runs: &[ShapedRun], screen: &Screen) {
        self.fit(screen);
        let positions = PiecePositions::new(&piece.text, runs, screen.tab_stop());
        self.tick += 1;
        let PieceKey { line, part } = piece.key;
        self.graphemes += positions.grapheme_count();
        match part {
            Part::Whole => {
                self.remove_line(line);
                let layout = LineLayout::whole(positions, wrap_width(screen));
                let ticks = BTreeMap::from([(Part::Whole, self.tick)]);
                self.lines.insert(line, Entry { layout, ticks });
            }
            Part::Chunk(chunk) => {
                // 同じ長さの、かたまりに分けた配置に足す（ほかの配置なら置き換える）
                let fits = self
                    .line(line)
                    .is_some_and(|layout| layout.is_chunked() && layout.len() == piece.line_len);
                if !fits {
                    self.remove_line(line);
                    let layout = LineLayout::chunked(piece.line_len, screen.space_width);
                    let ticks = BTreeMap::new();
                    self.lines.insert(line, Entry { layout, ticks });
                }
                if let Some(entry) = self.lines.get_mut(&line) {
                    self.graphemes -= entry.layout.insert_chunk(chunk, piece.start, positions);
                    entry.ticks.insert(part, self.tick);
                }
            }
        }
        self.evict();
    }

    /// 行が変わった: 変わった行を捨て、後ろの行の番号をずらす
    pub fn edited(&mut self, change: LineChange) {
        let lines = std::mem::take(&mut self.lines);
        for (line, entry) in lines {
            match change.moved(line) {
                Some(moved) => {
                    self.lines.insert(moved, entry);
                }
                None => self.graphemes -= entry.layout.grapheme_count(),
            }
        }
    }

    /// 画面に合わせる。タブの幅か空白の幅が変わったら全部捨て、画面の幅か折り返すかが変わったら、折り返しだけを
    /// やり直す
    pub fn fit(&mut self, screen: &Screen) {
        let fit = Fit::of(screen);
        match self.fit {
            Some(old) if !old.same_tabs(&fit) => self.clear(),
            Some(old) if !old.same_wrap(&fit) => {
                // 折り返すなら行の全部が要るので、かたまりに分けた配置は捨てる
                if screen.soft_wrap == SoftWrap::On {
                    let chunked: Vec<usize> = self
                        .lines
                        .iter()
                        .filter(|(_, entry)| entry.layout.is_chunked())
                        .map(|(&line, _)| line)
                        .collect();
                    for line in chunked {
                        self.remove_line(line);
                    }
                }
                for entry in self.lines.values_mut() {
                    entry.layout.rewrap(wrap_width(screen));
                }
            }
            _ => {}
        }
        self.fit = Some(fit);
    }

    /// 全部捨てる（フォントが変わったとき・テキストが全部変わったとき）
    pub fn clear(&mut self) {
        self.lines.clear();
        self.graphemes = 0;
    }

    fn remove_line(&mut self, line: usize) {
        if let Some(entry) = self.lines.remove(&line) {
            self.graphemes -= entry.layout.grapheme_count();
        }
    }

    /// 覚えている書記素が上限を超えていたら、入れたのが古いものから捨てる（最後に入れたものは残す）
    fn evict(&mut self) {
        while self.graphemes > GRAPHEME_BUDGET {
            let oldest = self
                .lines
                .iter()
                .flat_map(|(&line, entry)| {
                    entry
                        .ticks
                        .iter()
                        .map(move |(&part, &tick)| (tick, line, part))
                })
                .min();
            match oldest {
                Some((tick, line, Part::Whole)) if tick < self.tick => self.remove_line(line),
                Some((tick, line, part @ Part::Chunk(chunk))) if tick < self.tick => {
                    if let Some(entry) = self.lines.get_mut(&line) {
                        self.graphemes -= entry.layout.remove_chunk(chunk);
                        entry.ticks.remove(&part);
                        if entry.ticks.is_empty() {
                            self.lines.remove(&line);
                        }
                    }
                }
                _ => break,
            }
        }
    }
}

/// 行の変わり方: 元の行 `start..old_end` が、新しい行 `start..new_end` になった（ほかの行の中身は変わらない）。
///
/// 1 行の中の編集は `start..start + 1` が `start..start + 1` に、行を 1 つ割ったなら `start..start + 1` が
/// `start..start + 2` になる
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineChange {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

impl LineChange {
    /// 本文の型の変更 1 つの、行の変わり方: 変わった所の始まりの行から前の終わりの行までが、始まりの行から後の
    /// 終わりの行までになった（変わった所の終わりが行の頭でも、その行を変わった行に数える）
    #[must_use]
    pub fn of(change: &TextChange) -> Self {
        Self {
            start: change.start_position().line,
            old_end: change.old_end_position().line + 1,
            new_end: change.new_end_position().line + 1,
        }
    }

    /// 元の行 `line` の、変わったあとの番号。中身が変わった行なら `None`
    #[must_use]
    pub fn moved(&self, line: usize) -> Option<usize> {
        if line < self.start {
            Some(line)
        } else if line < self.old_end {
            None
        } else {
            (line + self.new_end).checked_sub(self.old_end)
        }
    }
}

/// 折り返す幅（折り返さないなら `None`）
fn wrap_width(screen: &Screen) -> Option<f32> {
    match screen.soft_wrap {
        SoftWrap::On => Some(screen.width),
        SoftWrap::Off => None,
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! テストで使う: Shell の代わりに、1 マス 10 px で配置して入れる

    use super::*;
    use crate::layout::positions::measured::shaped;

    /// 行 `line`（中身 `text`）を、1 マス 10 px で配置して入れる
    pub(crate) fn measure(cache: &mut LayoutCache, line: usize, text: &str, screen: &Screen) {
        let piece = Piece::whole(line, text.to_string());
        cache.insert(&piece, &shaped(text), screen);
    }

    /// 1 マス 10 px で配置して入れる
    pub(crate) fn measure_piece(cache: &mut LayoutCache, piece: &Piece, screen: &Screen) {
        cache.insert(piece, &shaped(piece.text()), screen);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::testing::{measure, measure_piece};
    use super::*;
    use crate::layout::scroll::testing::screen;
    use crate::text::{Edit, RopeText, Selections, TextBuffer, TextChanges, TextSource as _};

    fn starts(cache: &LayoutCache, line: usize) -> Vec<usize> {
        cache.line(line).map_or_else(Vec::new, |layout| {
            layout.rows().iter().map(|row| row.start).collect()
        })
    }

    #[test]
    fn inserted_lines_are_wrapped_to_the_screen() {
        let mut cache = LayoutCache::default();
        let narrow = Screen {
            width: 30.0,
            ..screen(5, SoftWrap::On)
        };
        measure(&mut cache, 2, "abcdefg", &narrow);
        assert_eq!(starts(&cache, 2), [0, 3, 6]);
        assert_eq!(cache.row_count(2), 3);
        // 覚えていない行は 1 と数える
        assert_eq!(cache.row_count(1), 1);
    }

    /// 幅が変わったら折り返しだけをやり直す。折り返さないなら 1 つの画面の行
    #[test]
    fn a_new_width_rewraps_without_measuring_again() {
        let mut cache = LayoutCache::default();
        let narrow = Screen {
            width: 30.0,
            ..screen(5, SoftWrap::On)
        };
        measure(&mut cache, 0, "abcdefg", &narrow);
        cache.fit(&Screen {
            width: 40.0,
            ..narrow
        });
        assert_eq!(starts(&cache, 0), [0, 4]);
        cache.fit(&Screen {
            soft_wrap: SoftWrap::Off,
            ..narrow
        });
        assert_eq!(starts(&cache, 0), [0]);
    }

    /// タブの位置を決める値が変わったら、位置の表を捨てる
    #[test]
    fn new_tab_stops_drop_the_positions() {
        let mut cache = LayoutCache::default();
        let before = screen(5, SoftWrap::On);
        measure(&mut cache, 0, "a\tb", &before);
        cache.fit(&Screen {
            space_width: 9.0,
            ..before
        });
        assert!(cache.line(0).is_none());
        measure(&mut cache, 0, "a\tb", &before);
        cache.fit(&Screen {
            tab_width: TabWidth::new(8).unwrap(),
            ..before
        });
        assert!(cache.line(0).is_none());
    }

    /// 上限を超えたら、入れたのが古いものから捨てる
    #[test]
    fn the_oldest_lines_go_first_past_the_budget() {
        let mut cache = LayoutCache::default();
        let screen = screen(5, SoftWrap::Off);
        let half = "a".repeat(GRAPHEME_BUDGET / 2);
        measure(&mut cache, 0, &half, &screen);
        measure(&mut cache, 1, &half, &screen);
        measure(&mut cache, 2, "b", &screen);
        assert!(cache.line(0).is_none());
        assert!(cache.line(1).is_some() && cache.line(2).is_some());
    }

    /// 長い行のかたまりは、同じ行の配置に足していき、上限を超えたら、入れたのが古いかたまりから 1 つずつ捨てる
    #[test]
    fn chunks_join_their_line_and_go_one_by_one() {
        let mut cache = LayoutCache::default();
        let screen = screen(5, SoftWrap::Off);
        let chunk = "a".repeat(GRAPHEME_BUDGET / 4);
        let len = chunk.len() * 8;
        for index in [3, 1, 2] {
            let piece = Piece::chunk(0, index, index * chunk.len(), len, chunk.clone());
            measure_piece(&mut cache, &piece, &screen);
        }
        let layout = cache
            .line(0)
            .map(|layout| (layout.is_chunked(), layout.len()));
        assert_eq!(layout, Some((true, len)));
        let measured = |cache: &LayoutCache| {
            cache.line(0).map_or_else(Vec::new, |layout| {
                layout
                    .measured_chunks()
                    .iter()
                    .map(|chunk| chunk.index)
                    .collect()
            })
        };
        assert_eq!(measured(&cache), [1, 2, 3]);
        measure(&mut cache, 1, &chunk, &screen);
        measure(&mut cache, 2, &chunk, &screen);
        assert_eq!(measured(&cache), [1, 2]);
        // 折り返すなら、かたまりに分けた配置は捨てる
        cache.fit(&Screen {
            soft_wrap: SoftWrap::On,
            ..screen
        });
        assert!(cache.line(0).is_none());
    }

    /// 本文の型の変更から作る行の変わり方: 1 行の中は 1 行が 1 行に、改行を入れたら 1 行が 2 行に、行をつないだら
    /// 2 行が 1 行に
    #[test]
    fn line_changes_come_from_text_changes() {
        let changes = |edit: Edit| {
            let mut buffer = TextBuffer::new(RopeText::new("ab\ncd\nef"), &Selections::cursor(0));
            buffer.edit(vec![edit], &Selections::cursor(0)).unwrap();
            match buffer.take_changes() {
                TextChanges::Each(changes) => changes.iter().map(LineChange::of).collect(),
                TextChanges::All => Vec::new(),
            }
        };
        let change = |start, old_end, new_end| LineChange {
            start,
            old_end,
            new_end,
        };
        assert_eq!(changes(Edit::new(4..4, "x")), [change(1, 2, 2)]);
        assert_eq!(changes(Edit::new(4..4, "\n")), [change(1, 2, 3)]);
        assert_eq!(changes(Edit::new(2..3, "")), [change(0, 2, 1)]);
    }

    #[test]
    fn line_changes_move_the_lines_after_them() {
        let split = LineChange {
            start: 2,
            old_end: 3,
            new_end: 4,
        };
        assert_eq!(
            [1, 2, 3, 9].map(|line| split.moved(line)),
            [Some(1), None, Some(4), Some(10)]
        );
        let joined = LineChange {
            start: 2,
            old_end: 5,
            new_end: 3,
        };
        assert_eq!(
            [2, 4, 5].map(|line| joined.moved(line)),
            [None, None, Some(3)]
        );
    }

    fn line() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![Just("a"), Just("あ"), Just("\t"), Just(" ")],
            0..30,
        )
        .prop_map(|parts| parts.concat())
    }

    /// 編集 1 つ: 行 `start..start + removed` を、新しい行に置き換える
    fn edit() -> impl Strategy<Value = (usize, usize, Vec<String>)> {
        (
            0usize..12,
            0usize..3,
            proptest::collection::vec(line(), 0..3),
        )
    }

    proptest! {
        /// 本文の型の変更から作った行の変わり方は、変わった所の外の行を、同じ中身の行へずらす。行の数は、変わった
        /// 行の数の差だけ変わる
        #[test]
        fn line_changes_of_text_changes_keep_the_other_lines(
            text in "[a\n]{0,12}",
            edits in proptest::collection::vec((0usize..14, 0usize..14, "[b\n]{0,3}"), 1..4),
        ) {
            let mut buffer = TextBuffer::new(RopeText::new(&text), &Selections::cursor(0));
            for (a, b, inserted) in edits {
                let len = buffer.text().len();
                let range = a.min(b).min(len)..a.max(b).min(len);
                buffer.edit(vec![Edit::new(range, inserted)], &Selections::cursor(0)).unwrap();
            }
            let TextChanges::Each(changes) = buffer.take_changes() else {
                return Err(TestCaseError::fail("too many changes"));
            };
            let mut before = RopeText::new(&text);
            for change in &changes {
                let after = change.text();
                let lines = LineChange::of(change);
                prop_assert_eq!(
                    after.line_count() + (lines.old_end - lines.start),
                    before.line_count() + (lines.new_end - lines.start)
                );
                for line in 0..before.line_count() {
                    if let Some(moved) = lines.moved(line) {
                        prop_assert_eq!(after.line(moved), before.line(line), "{:?}", lines);
                    }
                }
                before = after.clone();
            }
        }

        /// 行を足し消しして、変わった行を測り直したあとのキャッシュは、全部を測り直した結果と同じ
        #[test]
        fn edited_caches_match_measuring_everything_again(
            lines in proptest::collection::vec(line(), 1..12),
            edits in proptest::collection::vec(edit(), 1..6),
            cells in 2u16..20,
        ) {
            let screen = Screen {
                width: f32::from(cells) * 10.0,
                ..screen(5, SoftWrap::On)
            };
            let mut lines = lines;
            let mut cache = LayoutCache::default();
            for (line, text) in lines.iter().enumerate() {
                measure(&mut cache, line, text, &screen);
            }
            for (start, removed, inserted) in edits {
                let start = start.min(lines.len());
                let old_end = (start + removed).min(lines.len());
                let new_end = start + inserted.len();
                lines.splice(start..old_end, inserted);
                cache.edited(LineChange { start, old_end, new_end });
                for (line, text) in lines.iter().enumerate() {
                    if cache.line(line).is_none() {
                        measure(&mut cache, line, text, &screen);
                    }
                }
                let mut fresh = LayoutCache::default();
                for (line, text) in lines.iter().enumerate() {
                    measure(&mut fresh, line, text, &screen);
                }
                let cached: Vec<_> = cache.lines().collect();
                let measured: Vec<_> = fresh.lines().collect();
                prop_assert_eq!(cached, measured);
                prop_assert_eq!(cache.graphemes, fresh.graphemes);
            }
        }
    }
}
