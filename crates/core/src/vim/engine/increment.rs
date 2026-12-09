//! `Ctrl-A` `Ctrl-X`（数を足す・引く）。Visual モードでは選んだ行ごとに、`g Ctrl-A` は行ごとに増やしながら

use std::ops::Range;

use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::number;
use crate::vim::state::{Mode, Visual, VisualKind};

use super::Step;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Normal モードの `Ctrl-A`（`add`）/ `Ctrl-X`: カーソルの上か後ろの最初の数に回数を足す。
    /// カーソルは新しい数の最後の文字へ（Vim と同じ）。数がなければ何もせずに失敗する（マクロの再生は止める）が、
    /// `.` はこの `Ctrl-A` を繰り返す（Neovim と同じ）
    pub(super) fn increment(&mut self, add: bool) {
        let count = self.take_count();
        let delta = signed(count, add);
        let cursor = self.cursor();
        // 数がなくても、変える前の行として覚える（Neovim と同じ）
        self.save_line_at(cursor);
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.operated = true;
        }
        let line = self.text.line_range(self.text.line(cursor));
        let content = self.text.substring(line.clone());
        let Some((range, text)) = number::add(&content, cursor - line.start, delta) else {
            // 数がなくても、Neovim は数を探す前に段を始めるので、やり直せる段を捨てる
            self.drop_redo();
            self.vim.failed = true;
            return;
        };
        let start = line.start + range.start;
        let last = start + text.len() - 1;
        self.replace(start..line.start + range.end, text);
        self.move_cursor(last);
    }

    /// Visual モードの `Ctrl-A` / `Ctrl-X`: 選んだ行ごとに、選んだ範囲の中の最初の数に足す。
    /// `progressive`（`g Ctrl-A`）なら、数のあった行ごとに 1 倍・2 倍…と増やす（連番を作る）。
    /// 終わったら Visual を抜け、選択の頭へ（Vim と同じ。頭が行末より後ろなら行の最後の文字へ）
    pub(super) fn increment_visual(&mut self, visual: Visual, add: bool, progressive: bool) {
        let count = self.take_count();
        let step = signed(count, add);
        self.save_line_for_visual(visual);
        let pieces = self.visual_pieces(visual);
        // 選んだ行（Neovim は数のない行も含めて、選んだ行の全部を保存する）
        let lines = match (pieces.first(), pieces.last()) {
            (Some(first), Some(last)) => {
                self.text.line_range(self.text.line(first.start)).start
                    ..self.text.line_range(self.text.line(last.end)).end
            }
            _ => 0..0,
        };
        let mut found = 0;
        // 何倍にするかは前の行から数える
        let mut edits = Vec::new();
        for piece in pieces {
            let content = self.text.substring(piece.clone());
            let multiple = if progressive { found + 1 } else { 1 };
            if let Some((range, text)) = number::add(&content, 0, step.saturating_mul(multiple)) {
                found += 1;
                edits.push((piece.start + range.start..piece.start + range.end, text));
            }
        }
        let top = visual.lower();
        let start = match visual.kind {
            VisualKind::Line => self.text.line_range(self.text.line(top)).start,
            VisualKind::Char => top,
            VisualKind::Block => self
                .block_ranges(visual)
                .first()
                .map_or(top, |range| range.start),
        };
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        if edits.is_empty() {
            self.drop_redo();
        } else {
            // 選んだ行をまとめて 1 つの置き換えにする（後ろの数から置き換えると、前の数の位置がずれない）
            let mut replaced = self.text.substring(lines.clone());
            for (range, text) in edits.into_iter().rev() {
                replaced.replace_range(range.start - lines.start..range.end - lines.start, &text);
            }
            self.replace_saving(lines, replaced, SavedLines::Range);
        }
        // 数を変えるのは頭より後ろなので、変える前のテキストで丸めてよい
        self.move_cursor(self.text.clamp_normal(start));
    }

    /// Visual モードの選択を行ごとに分けた範囲（改行は含めない）
    fn visual_pieces(&self, visual: Visual) -> Vec<Range<usize>> {
        if visual.kind == VisualKind::Block {
            return self.block_ranges(visual);
        }
        let (lower, upper) = (visual.lower(), visual.upper());
        let (first, last) = (self.text.line(lower), self.text.line(upper));
        (first..=last)
            .map(|line| {
                let range = self.text.line_range(line);
                if visual.kind == VisualKind::Line {
                    return range;
                }
                let start = if line == first { lower } else { range.start };
                let end = if line == last {
                    self.text.next(upper).min(range.end)
                } else {
                    range.end
                };
                start..end.max(start)
            })
            .collect()
    }
}

/// 回数に向きの符号を付ける
fn signed(count: usize, add: bool) -> i64 {
    let count = i64::try_from(count).unwrap_or(i64::MAX);
    if add { count } else { -count }
}
