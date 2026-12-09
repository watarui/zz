//! `gq` `gw`: 行を整形する（整形のしかたは `vim/format.rs`）

use std::cell::Cell;

use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::format::{self, DEFAULT_TEXT_WIDTH};
use crate::vim::state::{Mode, Operator};
use crate::vim::text::DisplayColumn;

use super::Step;

/// 整形したあとのカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FormatCursor {
    /// `gq`: 整形した最後の行の最初の空白でない文字。`next_line` なら（排他的なモーションを前の行までに縮めた
    /// とき。`gq}`）その次の行（`.` で続きの段落を整形できる。Neovim と同じ）
    LastLine { next_line: bool },
    /// `gw`: この位置にあった文字の所（つないだり折り返したりして動いた先。Neovim と同じ）
    Keep(usize),
}

impl FormatCursor {
    /// `operator` が整形なら、そのあとのカーソル（`end_adjusted` は [`FormatCursor::LastLine`] の `next_line`、
    /// `cursor` はオペレータを打ったときの位置）
    pub(super) const fn of(operator: Operator, end_adjusted: bool, cursor: usize) -> Option<Self> {
        match operator {
            Operator::Format => Some(Self::LastLine {
                next_line: end_adjusted,
            }),
            Operator::FormatKeepCursor => Some(Self::Keep(cursor)),
            _ => None,
        }
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `first` 行から `last` 行までを整形し（[`format::format_lines`]。幅は `:set tw`）、カーソルを `cursor` に置く
    pub(super) fn format_lines(&mut self, first: usize, last: usize, cursor: FormatCursor) {
        self.vim.mode = Mode::Normal;
        let width = match self.vim.memory.text_width {
            0 => DEFAULT_TEXT_WIDTH,
            width => width,
        };
        let lines: Vec<String> = (first..=last)
            .map(|line| self.text.line_text(line))
            .collect();
        // `gw` のカーソルの行と、行頭からのバイト数
        let kept = match cursor {
            FormatCursor::Keep(at) => {
                let line = self.text.line(at);
                Some((line, at - self.text.line_range(line).start))
            }
            FormatCursor::LastLine { .. } => None,
        };
        let tracked = kept
            .filter(|(line, _)| (first..=last).contains(line))
            .map(|(line, column)| (line - first, column));
        let text = &self.text;
        let above = |k: usize| first.checked_sub(k + 1).map(|line| text.line_text(line));
        let formatted = format::format_lines(&lines, width, self.tab_width(), tracked, &above);
        let last_formatted = first + formatted.lines.len() - 1;
        // 範囲の外のカーソル（ふつうはない）は、範囲より後ろなら増えた行の分ずらす
        let target = match (formatted.tracked, kept) {
            (Some((line, column)), _) => Some((first + line, column)),
            (None, Some((line, column))) if line > last => {
                Some((line + formatted.lines.len() - lines.len(), column))
            }
            (None, kept) => kept,
        };
        let start = self.text.line_range(first).start;
        let range = start..self.text.line_range(last).end;
        let ended_with_newline = self.text.ends_with_newline();
        let text = formatted.lines.join("\n");
        if formatted.broke {
            self.forget_line_undo();
        }
        let on_stuck = Cell::new(false);
        // Neovim は整形する行の全部を保存する（変わらない頭の行も）
        self.replace_changed_and_move(range, text, SavedLines::Range, |after| {
            let last_line = after.last_line_for_cursor(ended_with_newline);
            let cursor = match (cursor, target) {
                (FormatCursor::Keep(_), Some((line, column))) => {
                    let range = after.line_range(line.min(last_line));
                    after.clamp_normal((range.start + column).min(range.end))
                }
                (FormatCursor::LastLine { next_line }, _) => {
                    let line = last_formatted + usize::from(next_line);
                    after.first_non_blank(line.min(last_line))
                }
                (FormatCursor::Keep(at), None) => after.clamp_normal(at),
            };
            let stuck = formatted
                .stuck
                .map(|(line, column)| after.line_range(first + line).start + column);
            on_stuck.set(stuck == Some(cursor));
            cursor
        });
        // 折り返せなかった行の最後の文字にカーソルが戻ったら、上下に動くときの列は幅（[`format::Formatted::stuck`]）
        if on_stuck.get() {
            self.vim.memory.desired_column = Some(DisplayColumn::At(width));
        }
    }
}
