//! 表示のキャッシュ（[`LayoutCache`]）: 行ごとの配置（[`LineLayout`]）を覚える。
//!
//! - 覚えるのは、Shell が配置した文字列（[`Piece`]）の分だけ（見えている行だけを測る）
//! - 画面の幅か、折り返すかが変わったら、折り返しだけをやり直す。タブの位置を決める値（タブの幅・空白の幅）が
//!   変わったら、位置の表を捨てる（[`LayoutCache::fit`]）。フォントが変わったら、Shell が [`LayoutCache::clear`] で捨てる
//! - 覚える書記素の数には上限があり、超えたら、入れたのが古いものから捨てる

use std::collections::BTreeMap;

use super::line::LineLayout;
use super::positions::{PiecePositions, ShapedRun, runs};
use super::scroll::{Screen, SoftWrap};
use crate::config::TabWidth;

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
}

/// 配置する文字列 1 つ: 行 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    key: PieceKey,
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
            text,
        }
    }

    #[must_use]
    pub fn key(&self) -> PieceKey {
        self.key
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
        match part {
            Part::Whole => {
                self.remove_line(line);
                self.graphemes += positions.grapheme_count();
                let layout = LineLayout::whole(positions, wrap_width(screen));
                let ticks = BTreeMap::from([(Part::Whole, self.tick)]);
                self.lines.insert(line, Entry { layout, ticks });
            }
        }
        self.evict();
    }

    /// 画面に合わせる。タブの幅か空白の幅が変わったら全部捨て、画面の幅か折り返すかが変わったら、折り返しだけを
    /// やり直す
    pub fn fit(&mut self, screen: &Screen) {
        let fit = Fit::of(screen);
        match self.fit {
            Some(old) if !old.same_tabs(&fit) => self.clear(),
            Some(old) if !old.same_wrap(&fit) => {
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
                _ => break,
            }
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
}

#[cfg(test)]
mod tests {
    use super::testing::measure;
    use super::*;
    use crate::layout::scroll::testing::screen;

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
}
