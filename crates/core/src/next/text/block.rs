//! 矩形（矩形の Visual と、オペレータのあとの `Ctrl-V`）の形: 両端の行と、見た目の列

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::VimText;
use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::text::TextSource;

/// 矩形の形: 両端の行と、見た目の列
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// 行（終わりを含まない）
    pub lines: Range<usize>,
    /// 左の端の見た目の列（含む）
    pub left: usize,
    pub right: RightEdge,
}

/// 矩形の右の端
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightEdge {
    /// この見た目の列まで（含む）
    Column(usize),
    /// どの行も行末まで（`$` で選んだ）
    LineEnd,
}

/// `anchor` と `head` の文字がかかる見た目の列の、左の端と右の端（両端を含む。幅の広い文字とタブも全部。
/// 改行の上なら 1 桁）
pub fn corner_columns<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    anchor: usize,
    head: usize,
    tab_width: TabWidth,
) -> (usize, usize) {
    let span = |at: usize| {
        let start = text.display_column(at, tab_width);
        let end = match text.char_at(at) {
            Some('\n') | None => start + 1,
            Some(_) => text.display_column(text.next(at), tab_width).max(start + 1),
        };
        (start, end - 1)
    };
    let (anchor_left, anchor_right) = span(anchor);
    let (head_left, head_right) = span(head);
    (anchor_left.min(head_left), anchor_right.max(head_right))
}

impl Block {
    /// `anchor` と `head` の文字を角にする矩形（右の端は列）
    pub fn of<T: TextSource + ?Sized>(
        text: &VimText<'_, T>,
        anchor: usize,
        head: usize,
        tab_width: TabWidth,
    ) -> Self {
        let (left, right) = corner_columns(text, anchor, head, tab_width);
        let (first, last) = (text.line(anchor), text.line(head));
        Self {
            lines: first.min(last)..first.max(last) + 1,
            left,
            right: RightEdge::Column(right),
        }
    }

    /// どの行も行末まで伸ばした矩形
    #[must_use]
    pub fn to_line_end(&self) -> Self {
        Self {
            right: RightEdge::LineEnd,
            ..self.clone()
        }
    }

    /// 最初の行
    #[must_use]
    pub const fn first(&self) -> usize {
        self.lines.start
    }

    /// 行 `line` のうち、矩形にかかる範囲（文字の途中では切らない）。矩形の左より短い行は、行末の空の範囲
    pub fn range<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        line: usize,
        tab_width: TabWidth,
    ) -> Range<usize> {
        let line_range = text.line_range(line);
        let content = text.line_text(line);
        let mut column = 0;
        let mut start = None;
        let mut end = line_range.end;
        for (at, grapheme) in content.grapheme_indices(true) {
            let width = grapheme_cells(grapheme, column, tab_width);
            if start.is_none() && column + width > self.left {
                start = Some(line_range.start + at);
            }
            if let RightEdge::Column(right) = self.right
                && column > right
            {
                end = line_range.start + at;
                break;
            }
            column += width;
        }
        let start = start.unwrap_or(line_range.end);
        start..end.max(start)
    }

    /// 行ごとの、矩形にかかる範囲（上から）
    pub fn ranges<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
    ) -> Vec<Range<usize>> {
        self.lines
            .clone()
            .map(|line| self.range(text, line, tab_width))
            .collect()
    }

    /// 左上の角（最初の行の、矩形にかかる範囲の頭）
    pub fn corner<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
    ) -> usize {
        self.range(text, self.first(), tab_width).start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;

    #[test]
    fn a_block_covers_the_columns_of_both_corners() {
        let source = StringText::new("abcdef\nab\nabcdef");
        let text = VimText::new(&source);
        // 1 行目の `b` と 3 行目の `d`
        let block = Block::of(&text, 1, 13, TabWidth::DEFAULT);
        assert_eq!(
            (block.lines.clone(), block.left, block.right),
            (0..3, 1, RightEdge::Column(3))
        );
        assert_eq!(block.range(&text, 0, TabWidth::DEFAULT), 1..4);
        // 短い行は、かかる所まで
        assert_eq!(block.range(&text, 1, TabWidth::DEFAULT), 8..9);
    }

    #[test]
    fn a_block_to_the_line_end_takes_every_line_to_its_end() {
        let source = StringText::new("abcdef\nab");
        let text = VimText::new(&source);
        let block = Block::of(&text, 1, 8, TabWidth::DEFAULT).to_line_end();
        assert_eq!(block.range(&text, 0, TabWidth::DEFAULT), 1..6);
        assert_eq!(block.range(&text, 1, TabWidth::DEFAULT), 8..9);
    }

    #[test]
    fn a_line_shorter_than_the_block_gives_an_empty_range_at_its_end() {
        let source = StringText::new("abcdef\na\nabcdef");
        let text = VimText::new(&source);
        let block = Block::of(&text, 3, 14, TabWidth::DEFAULT);
        assert_eq!(block.range(&text, 1, TabWidth::DEFAULT), 8..8);
    }
}
