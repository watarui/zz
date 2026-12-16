//! 折り返した段（画面の見た目の行）で上下に動く（`gj` `gk`）。段の頭と終わり（`g0` `g$`）
//!
//! 段の区切りは Shell が答える（[`ScreenRows`]）。ここでは、画面の x（段の頭からの見た目の列 + 段の字下げ）を
//! 保って段を回数分たどり、行き先の段でその x にかかる文字を選ぶ。
//!
//! 保ちたい列は Neovim の `curswant` と同じく、行頭からの通しの見た目の列で覚える（段の頭までの列 + 段の中の列）。
//! `gj` のあとの `j` は、その通しの列へ動く（Neovim と同じ）。Neovim は段の幅が決まっている（文字ごとに切る）ので
//! 通しの列から段と x を割り算で出すが、zz の段は語の区切りで切れて長さがまちまちなので、動く前の段はカーソルの
//! ある段にし、x は「保ちたい列 - その段の頭の列 + 段の字下げ」で出す。行き先の段がその x より短ければ段の最後の
//! 文字に止まるが、保ちたい列は x のまま進める（Neovim と同じ。次の `gj` で長い段に来れば、元の x に戻る）。

use unicode_segmentation::UnicodeSegmentation;

use super::{CursorEnd, DisplayColumn, VimText};
use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::layout::screen::ScreenRows;
use crate::layout::soft_wrap::ScreenRow;
use crate::pattern::Direction;
use crate::text::TextSource;

/// 段で動いた行き先（[`VimText::screen_move`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenMove {
    pub offset: usize,
    /// 行き先で保つ列（行頭からの見た目の列。`$` のあとは行末のまま）
    pub column: DisplayColumn,
    /// 回数の分を動き切れたか（端の段で止まったら false）
    pub complete: bool,
}

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// `from` から段を `count` 個、下（`Forward`）か上へ動いた行き先。`want` は保ちたい列、`end` が
    /// [`CursorEnd::Newline`] なら行の最後の段で改行の位置にも置く（文字・矩形の Visual）。`rows` が `None` なら、どの行も 1 段。
    ///
    /// 1 段も動けなければ（最初の段の `gk`・最後の段の `gj`）`None`。途中で端に着いたら、そこまで動いて
    /// [`ScreenMove::complete`] を false にする（Neovim と同じく、呼び出し側が失敗にする）
    #[expect(
        clippy::too_many_arguments,
        reason = "段で動くのに要る値をそのまま受け取る"
    )]
    pub fn screen_move(
        &self,
        rows: Option<&dyn ScreenRows>,
        from: usize,
        want: DisplayColumn,
        count: usize,
        direction: Direction,
        end: CursorEnd,
        tab_width: TabWidth,
    ) -> Option<ScreenMove> {
        let mut line = self.line(from);
        let mut line_rows = self.screen_rows(rows, line);
        let line_start = self.line_range(line).start;
        // 動く前の段はカーソルのある段。保ちたい列からは決めない（段より右の列を保っていると、短い段では
        // 次の段の列になってしまう）
        let at = from.saturating_sub(line_start);
        let mut row = line_rows
            .iter()
            .rposition(|row| row.start <= at)
            .unwrap_or(0);
        // 画面の x（`$` のあとは段の終わりなので x を持たない）
        let x = match want {
            DisplayColumn::End => None,
            DisplayColumn::At(column) => {
                let current = line_rows.get(row).copied().unwrap_or(ScreenRow {
                    start: 0,
                    indent: 0,
                });
                let base = self.display_column(line_start + current.start, tab_width);
                Some(current.indent + column.saturating_sub(base))
            }
        };
        let last_line = self.last_line();
        let mut moved = 0;
        for _ in 0..count {
            if direction == Direction::Forward {
                if row + 1 < line_rows.len() {
                    row += 1;
                } else if line < last_line {
                    line += 1;
                    line_rows = self.screen_rows(rows, line);
                    row = 0;
                } else {
                    break;
                }
            } else if row > 0 {
                row -= 1;
            } else if line > 0 {
                line -= 1;
                line_rows = self.screen_rows(rows, line);
                row = line_rows.len() - 1;
            } else {
                break;
            }
            moved += 1;
        }
        if moved == 0 {
            return None;
        }
        let (offset, column) = self.land(line, &line_rows, row, x, end, tab_width);
        Some(ScreenMove {
            offset,
            column,
            complete: moved == count,
        })
    }

    /// `offset` のある段の頭と、段の最後の文字（`g0` `g$`）。行の最後の段なら行の最後の文字で、`end` が
    /// [`CursorEnd::Newline`] なら改行の位置（文字・矩形の Visual。Neovim は段に収まらない列へ動かすので、段がちょうど埋まった行では違う）。
    /// `rows` が `None` なら、どの行も 1 段
    pub fn screen_row_bounds(
        &self,
        rows: Option<&dyn ScreenRows>,
        offset: usize,
        end: CursorEnd,
    ) -> (usize, usize) {
        let line = self.line(offset);
        let line_rows = self.screen_rows(rows, line);
        let range = self.line_range(line);
        let at = offset.saturating_sub(range.start);
        let row = line_rows
            .iter()
            .rposition(|row| row.start <= at)
            .unwrap_or(0);
        let start = range.start + line_rows.get(row).map_or(0, |row| row.start);
        let row_end = match (line_rows.get(row + 1), end) {
            (Some(next), _) => self.previous(range.start + next.start),
            (None, CursorEnd::Newline) => range.end,
            (None, CursorEnd::LastChar) => self.last_char_start(line),
        };
        (start, row_end)
    }

    /// `line` 行目の段。渡された段は、1 段目の頭が 0 で、頭が昇順に行の中の文字の境界にあるものだけを使う
    /// （分からない・おかしい答えなら、折り返していない 1 段の行）。空にはならない
    fn screen_rows(&self, rows: Option<&dyn ScreenRows>, line: usize) -> Vec<ScreenRow> {
        let content = self.line_text(line);
        let mut result = vec![ScreenRow {
            start: 0,
            indent: 0,
        }];
        let given = rows.and_then(|rows| rows.rows(line, &content));
        for row in given.into_iter().flatten() {
            let after_last = result.last().is_some_and(|last| row.start > last.start);
            if after_last && row.start < content.len() && content.is_char_boundary(row.start) {
                result.push(row);
            }
        }
        result
    }

    /// 行き先の段（`line` 行目の `row` 段目）で、画面の x（`None` なら段の終わり）にかかる文字と、保つ列
    fn land(
        &self,
        line: usize,
        rows: &[ScreenRow],
        row: usize,
        x: Option<usize>,
        end: CursorEnd,
        tab_width: TabWidth,
    ) -> (usize, DisplayColumn) {
        let range = self.line_range(line);
        let start = rows.get(row).map_or(0, |row| row.start);
        let next = rows.get(row + 1).map(|row| row.start);
        // 段の終わり: 行の最後の段なら行の最後の文字（Visual なら改行の位置）、ほかは段の最後の文字
        let row_end = || match (next, end) {
            (Some(next), _) => self.previous(range.start + next),
            (None, CursorEnd::Newline) => range.end,
            (None, CursorEnd::LastChar) => self.last_char_start(line),
        };
        let Some(x) = x else {
            return (row_end(), DisplayColumn::End);
        };
        let x = x.saturating_sub(rows.get(row).map_or(0, |row| row.indent));
        let content = self.line_text(line);
        let row_limit = next.unwrap_or(content.len());
        let mut column = 0;
        let mut base = None;
        for (at, grapheme) in content.grapheme_indices(true) {
            if at >= row_limit {
                break;
            }
            let width = grapheme_cells(grapheme, column, tab_width);
            if at >= start {
                let base = *base.get_or_insert(column);
                if column + width > base + x {
                    return (range.start + at, DisplayColumn::At(base + x));
                }
            }
            column += width;
        }
        // 段がその x より短い
        (row_end(), DisplayColumn::At(base.unwrap_or(column) + x))
    }
}
