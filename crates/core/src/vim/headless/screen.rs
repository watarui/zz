//! 画面の写し: 本文のどこが見えているかを、段（折り返したあとの画面の行）で数える。
//!
//! 画面のないエディタはスクロールの位置を持たない（見えている範囲は渡されるもの、スクロールは頼むもの）。
//! 文字の升目に描く画面は、ここの [`Screen`] に一番上の段を持たせ、描く段（[`ShownRow`]）と、渡す見えている範囲
//! （[`Viewport`]）をここから作る。GUI ではエディタコンポーネントがする仕事。
//!
//! 一番上は「行と、その行の中の段」で持つ。文書の頭からの通しの段の番号は持たないので、動かす手間は動く段の数に
//! 比例する（全部の行の段を数えない）

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::GraphemeWrap;
use crate::text::TextSource;
use crate::vim::text::grapheme_width;
use crate::vim::{ScreenPosition, ScreenRows as _, Viewport};

#[cfg(test)]
mod tests;

/// カーソルの上下に残したい段の数（低い画面では [`Screen::scroll_margin`] が減らす）
const SCROLL_MARGIN: usize = 3;

/// 段の場所: 行（0 始まり）と、その行の中の段（0 始まり）。並びは画面の上から下
type RowAt = (usize, usize);

/// 本文の見えている所。段（折り返したあとの画面の行）で数える。
///
/// テキストは持たず、口ごとに受け取る。テキストが短くなって一番上がテキストの外になっていたら、最後の行・
/// 最後の段に丸めて読む（どの口も落ちない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// 一番上の段のある行（0 始まり）
    top_line: usize,
    /// その行の中の段（0 始まり）
    top_row: usize,
    /// 見えている段の数（1 以上）
    rows: usize,
    wrap: GraphemeWrap,
}

/// 描く 1 段
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownRow {
    /// 行（0 始まり）
    pub line: usize,
    /// 行の 1 段目か（行番号を出す段）
    pub first: bool,
    /// テキストの中の範囲（改行は含まない）
    pub bytes: Range<usize>,
    /// 段の頭の、行頭からの見た目の列（1 段目は 0）。続きの段のタブの幅は、ここから数えて決める
    pub column: usize,
}

impl Screen {
    /// 一番上を文書の頭にして始める。`rows` は見えている段の数（0 なら 1 にする）
    #[must_use]
    pub fn new(rows: usize, wrap: GraphemeWrap) -> Self {
        Self {
            top_line: 0,
            top_row: 0,
            rows: rows.max(1),
            wrap,
        }
    }

    /// 画面の大きさ・折り返しを替える。一番上の行は保ち、段はその行の 1 段目に戻す（列数が変わると、
    /// 行の中の段が変わる）
    pub fn resize(&mut self, rows: usize, wrap: GraphemeWrap) {
        self.top_row = 0;
        self.rows = rows.max(1);
        self.wrap = wrap;
    }

    /// 折り返し
    #[must_use]
    pub fn wrap(&self) -> GraphemeWrap {
        self.wrap
    }

    /// 見えている段の数（1 以上）
    #[must_use]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// カーソルの上下に残す段の数。カーソルの段と上下の余白が画面に収まるよう、`(段の数 - 1) / 2` までに抑える
    /// （低い画面ではカーソルが真ん中に来る）
    #[must_use]
    pub fn scroll_margin(&self) -> usize {
        SCROLL_MARGIN.min(self.rows.saturating_sub(1) / 2)
    }

    /// 描く段（一番上から、多くて見えている段の数だけ。テキストの終わりで止まる。少なくとも 1 つ）
    #[must_use]
    pub fn shown_rows<T: TextSource + ?Sized>(&self, text: &T) -> Vec<ShownRow> {
        let (top_line, top_row) = self.top(text);
        let mut shown = Vec::with_capacity(self.rows);
        for line in top_line..=last_line(text) {
            let content = text.line(line);
            let line_start = text.line_start(line);
            let heads = self.row_heads(line, &content);
            let skipped = if line == top_line { top_row } else { 0 };
            for (row, &(start, column)) in heads.iter().enumerate().skip(skipped) {
                if shown.len() == self.rows {
                    return shown;
                }
                let end = heads.get(row + 1).map_or(content.len(), |&(next, _)| next);
                shown.push(ShownRow {
                    line,
                    first: row == 0,
                    bytes: line_start + start..line_start + end,
                    column,
                });
            }
            if shown.len() == self.rows {
                break;
            }
        }
        shown
    }

    /// 状態機械に渡す見えている範囲: 見えている行は描く段の最初と最後の行、1 画面の行数はその行の数、
    /// 見えている文字は描く段の範囲
    #[must_use]
    pub fn viewport<T: TextSource + ?Sized>(&self, text: &T) -> Viewport {
        let shown = self.shown_rows(text);
        let lines = match (shown.first(), shown.last()) {
            (Some(first), Some(last)) => first.line..=last.line,
            _ => 0..=0,
        };
        Viewport {
            page_lines: lines.clone().count(),
            visible_lines: Some(lines),
            scroll_margin: self.scroll_margin(),
            visible_text: Some(shown.into_iter().map(|row| row.bytes).collect()),
        }
    }

    /// `offset` の画面の位置（上からの段・左からの見た目の列。どちらも 0 始まり）。見えていなければ `None`。
    /// 端末の本物のカーソルを置くのに使う。
    ///
    /// 列は段の頭からの見た目の幅。タブは行頭からの通しの列で数える（折り返しと同じ数え方）。行の終わりは
    /// 最後の段の、最後の字の次の列（段がちょうど埋まっていれば、列は折り返しの列数と同じになる）。
    /// テキストの外の `offset` は終わりに、字の途中の `offset` は字の頭に丸める
    #[must_use]
    pub fn cell_of<T: TextSource + ?Sized>(
        &self,
        text: &T,
        offset: usize,
    ) -> Option<(usize, usize)> {
        let offset = offset.min(text.len());
        let line = text.line_of(offset);
        let line_end = text.line_start(line) + text.line(line).len();
        let shown = self.shown_rows(text);
        let (index, row) = shown
            .iter()
            .enumerate()
            .rfind(|(_, row)| row.line == line && row.bytes.start <= offset)?;
        // 段の終わりは次の段の頭。行の終わりだけは、最後の段に置く
        let inside = offset < row.bytes.end || (offset == row.bytes.end && offset == line_end);
        if !inside {
            return None;
        }
        let tab_width = self.wrap.tab_width.max(1);
        let mut column = row.column;
        let content = text.slice(row.bytes.clone());
        for (at, grapheme) in content.grapheme_indices(true) {
            if row.bytes.start + at + grapheme.len() > offset {
                break;
            }
            column += grapheme_width(grapheme, column, tab_width);
        }
        Some((index, column - row.column))
    }

    /// 段の数だけ動かす（正なら下へ）。文書の頭より上・最後の段より下へは行かない（最後の段が一番上に
    /// 来る所まで行ける。下には空の段が見える）
    pub fn scroll_by<T: TextSource + ?Sized>(&mut self, text: &T, rows: isize) {
        let top = self.top(text);
        let top = if rows >= 0 {
            self.step_down(text, top, rows.unsigned_abs())
        } else {
            self.step_up(text, top, rows.unsigned_abs())
        };
        self.set_top(top);
    }

    /// `cursor` のある行（折り返した段の全部）を、画面の上・真ん中・下へ置く。上と下は
    /// [`Self::scroll_margin`] の段を空ける。真ん中は、行の上に「画面の段 − 行の段」の半分（切り捨て）を残す
    /// （偶数の段では、カーソルの行は真ん中のすぐ上の段。Neovim と同じ）。行の段が画面に入りきらなければ、
    /// 行の 1 段目を一番上にする
    pub fn scroll_cursor_to<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        cursor: usize,
        to: ScreenPosition,
    ) {
        let (line, _) = self.row_of(text, cursor);
        let count = self.row_count(text, line);
        let margin = self.scroll_margin();
        let above = match to {
            ScreenPosition::Top => margin,
            ScreenPosition::Center => self.rows.saturating_sub(count) / 2,
            ScreenPosition::Bottom => self.rows.saturating_sub(margin + count),
        };
        let top = self.step_up(text, (line, 0), above);
        self.set_top(top);
    }

    /// `cursor` の段の上下に [`Self::scroll_margin`] の段が見えるよう動かす（空いていれば動かさない）。
    ///
    /// 動かすのは、足りない側の余白がちょうどになる所まで。文書の頭より上へは行かない（頭の近くでは上の余白が
    /// 欠ける）。下は最後の段より下の空きを使って空ける
    pub fn reveal<T: TextSource + ?Sized>(&mut self, text: &T, cursor: usize) {
        let cursor = self.row_of(text, cursor);
        let top = self.top(text);
        let margin = self.scroll_margin();
        // カーソルの段を、上からこの段より下には置かない
        let lowest = self.rows - 1 - margin;
        let above = if cursor < top {
            margin
        } else {
            match self.rows_down(text, top, cursor, lowest) {
                Some(rows) if rows < margin => margin,
                Some(_) => return,
                None => lowest,
            }
        };
        let top = self.step_up(text, cursor, above);
        self.set_top(top);
    }

    fn set_top(&mut self, (line, row): RowAt) {
        self.top_line = line;
        self.top_row = row;
    }

    /// 今のテキストでの一番上（テキストの外なら、最後の行・最後の段に丸める）
    fn top<T: TextSource + ?Sized>(&self, text: &T) -> RowAt {
        let line = self.top_line.min(last_line(text));
        let row = self.top_row.min(self.row_count(text, line) - 1);
        (line, row)
    }

    /// `line` 行目の段の数（1 以上）
    fn row_count<T: TextSource + ?Sized>(&self, text: &T, line: usize) -> usize {
        self.wrap
            .rows(line, &text.line(line))
            .map_or(1, |rows| rows.len().max(1))
    }

    /// `line` 行目（中身は `content`）の段ごとの、段の頭（行頭からのバイト）と、行頭からの見た目の列。
    /// [`Self::row_count`] と同じ数だけ返す
    fn row_heads(&self, line: usize, content: &str) -> Vec<(usize, usize)> {
        let starts: Vec<usize> = self
            .wrap
            .rows(line, content)
            .filter(|rows| !rows.is_empty())
            .map_or_else(
                || vec![0],
                |rows| rows.iter().map(|row| row.start).collect(),
            );
        let tab_width = self.wrap.tab_width.max(1);
        let mut heads = Vec::with_capacity(starts.len());
        let mut pending = starts.iter().copied().peekable();
        let mut column = 0;
        for (at, grapheme) in content.grapheme_indices(true) {
            while let Some(start) = pending.next_if(|&start| start <= at) {
                heads.push((start, column));
            }
            column += grapheme_width(grapheme, column, tab_width);
        }
        heads.extend(pending.map(|start| (start.min(content.len()), column)));
        heads
    }

    /// `offset` のある段（テキストの外の `offset` は終わりに丸める。段の境目は、後ろの段）
    fn row_of<T: TextSource + ?Sized>(&self, text: &T, offset: usize) -> RowAt {
        let offset = offset.min(text.len());
        let line = text.line_of(offset);
        let in_line = offset.saturating_sub(text.line_start(line));
        let row = self
            .wrap
            .rows(line, &text.line(line))
            .map_or(0, |rows| rows.partition_point(|row| row.start <= in_line))
            .saturating_sub(1);
        (line, row)
    }

    /// `from` から上へ `rows` 段（行の 1 段目からは、前の行の最後の段へ。文書の頭で止まる）
    fn step_up<T: TextSource + ?Sized>(&self, text: &T, from: RowAt, rows: usize) -> RowAt {
        let (mut line, mut row) = from;
        let mut left = rows;
        loop {
            if left <= row {
                return (line, row - left);
            }
            if line == 0 {
                return (0, 0);
            }
            left -= row + 1;
            line -= 1;
            row = self.row_count(text, line) - 1;
        }
    }

    /// `from` から下へ `rows` 段（行の最後の段からは、次の行の 1 段目へ。最後の行の最後の段で止まる）
    fn step_down<T: TextSource + ?Sized>(&self, text: &T, from: RowAt, rows: usize) -> RowAt {
        let last_line = last_line(text);
        let (mut line, mut row) = from;
        let mut left = rows;
        loop {
            let last_row = self.row_count(text, line) - 1;
            let below = last_row.saturating_sub(row);
            if left <= below {
                return (line, row + left);
            }
            if line >= last_line {
                return (line, last_row);
            }
            left -= below + 1;
            line += 1;
            row = 0;
        }
    }

    /// `from` から下の `to` までの段の数（`from <= to`）。`limit` を超えたら、そこで数えるのをやめて `None`
    /// （遠い行まで数えない）
    fn rows_down<T: TextSource + ?Sized>(
        &self,
        text: &T,
        from: RowAt,
        to: RowAt,
        limit: usize,
    ) -> Option<usize> {
        if from.0 == to.0 {
            let rows = to.1.saturating_sub(from.1);
            return (rows <= limit).then_some(rows);
        }
        let mut rows = self.row_count(text, from.0).saturating_sub(from.1);
        for line in from.0 + 1..to.0 {
            if rows > limit {
                return None;
            }
            rows += self.row_count(text, line);
        }
        rows += to.1;
        (rows <= limit).then_some(rows)
    }
}

/// 最後の行（0 始まり）
fn last_line<T: TextSource + ?Sized>(text: &T) -> usize {
    text.line_count().saturating_sub(1)
}
