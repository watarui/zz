//! 矩形選択（`Ctrl-v`）
//!
//! 矩形の範囲の計算、矩形だけのコマンド（`I` `A` `O`）、オペレータ、行ごとの置き換え、
//! Insert モードを抜けるときにほかの行へ同じ文字列を入れる処理、矩形でヤンクしたものの貼り付け。

use std::ops::Range;

use crate::text::TextSource;
use crate::vim::state::{
    BlockInsert, Mode, Operator, Register, RegisterKind, ShortLines, Visual, VisualKind,
};
use crate::vim::text::{Column, VimText};

use super::Step;
use super::operator::shift_direction;
use super::register::Taken;

/// 矩形選択の列の範囲（0 始まりの文字数、両端を含む）。右端が `None` なら行末まで（`$`）。
///
/// `desired` は上下に動くときに保つ列。短い行へ動いても、動く前の列で矩形の幅を保つ。
fn block_columns<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    desired: Option<Column>,
) -> (usize, Option<usize>) {
    let anchor = text.column(visual.anchor);
    let head = match desired {
        Some(Column::At(column)) => column,
        _ => text.column(visual.head),
    };
    let right = (desired != Some(Column::End)).then(|| anchor.max(head));
    (anchor.min(head), right)
}

/// 矩形選択の行ごとの範囲（上の行から）。矩形に届かない短い行は長さ 0。
fn block_ranges<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    desired: Option<Column>,
) -> Vec<Range<usize>> {
    let first = text.line(visual.lower());
    let last = text.line(visual.upper());
    let (left, right) = block_columns(text, visual, desired);
    (first..=last)
        .map(|line| {
            let line_end = text.line_range(line).end;
            let start = text.offset(line, Column::At(left));
            let end = right.map_or(line_end, |right| {
                let right = text.offset(line, Column::At(right));
                if right < line_end {
                    text.next(right)
                } else {
                    line_end
                }
            });
            start..end.max(start)
        })
        .collect()
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 矩形選択の列の範囲（[`block_columns`]）
    fn block_columns(&self, visual: Visual) -> (usize, Option<usize>) {
        block_columns(&self.text, visual, self.vim.memory.desired_column)
    }

    /// 矩形選択の行ごとの範囲（[`block_ranges`]）
    pub(super) fn block_ranges(&self, visual: Visual) -> Vec<Range<usize>> {
        block_ranges(&self.text, visual, self.vim.memory.desired_column)
    }

    /// `Ctrl-v`: 矩形選択を始める（ほかの Visual モードなら矩形に変える）。矩形選択の中なら抜ける
    pub(super) fn toggle_block_visual(&mut self) {
        match self.vim.mode.visual() {
            Some(Visual {
                kind: VisualKind::Block,
                ..
            }) => self.exit_visual(),
            visual => {
                let cursor = self.cursor();
                let (anchor, head) = visual.map_or((cursor, cursor), |v| (v.anchor, v.head));
                self.set_visual(Visual {
                    kind: VisualKind::Block,
                    anchor,
                    head,
                });
            }
        }
    }

    /// 矩形選択だけのコマンド。処理したら true。
    pub(super) fn block_command(&mut self, ch: char, visual: Visual) -> bool {
        match ch {
            'I' => self.block_insert(visual, BlockEdge::Left),
            'A' => self.block_insert(visual, BlockEdge::Right),
            'O' => {
                // 同じ行のまま、左右の端を入れ替える
                let anchor_column = Column::At(self.text.column(visual.anchor));
                let head_column = Column::At(self.text.column(visual.head));
                let anchor_line = self.text.line(visual.anchor);
                let head_line = self.text.line(visual.head);
                self.set_visual(Visual {
                    anchor: self
                        .text
                        .clamp_normal(self.text.offset(anchor_line, head_column)),
                    head: self
                        .text
                        .clamp_normal(self.text.offset(head_line, anchor_column)),
                    ..visual
                });
            }
            // 矩形選択の上には貼らない（キーだけ受け取る）
            'p' | 'P' => {}
            _ => return false,
        }
        true
    }

    /// `I` `A`: 矩形の左端 / 右端の後ろから入力を始める。抜けるときにほかの行にも入れる
    fn block_insert(&mut self, visual: Visual, edge: BlockEdge) {
        let ranges = self.block_ranges(visual);
        let (left, right) = self.block_columns(visual);
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        self.vim.mode = Mode::Normal;
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        if edge == BlockEdge::Left {
            self.begin_block_insert(top.start, first, last, Column::At(left), ShortLines::Skip);
            return;
        }
        let column = right.map(|right| right + 1);
        let mut start = top.end;
        if let Some(column) = column {
            // 矩形に届かない最初の行は空白で埋める
            let line_end = self.text.line_range(first).end;
            let line_columns = self.text.column(line_end);
            if line_columns < column {
                let padding = " ".repeat(column - line_columns);
                start = line_end + padding.len();
                self.replace(line_end..line_end, padding);
            }
        }
        let column = column.map_or(Column::End, Column::At);
        self.begin_block_insert(start, first, last, column, ShortLines::Pad);
    }

    fn begin_block_insert(
        &mut self,
        start: usize,
        first: usize,
        last: usize,
        column: Column,
        short_lines: ShortLines,
    ) {
        let block = (last > first).then_some(BlockInsert {
            start,
            first_line: first + 1,
            last_line: last,
            column,
            short_lines,
        });
        self.enter_insert(start, block);
    }

    /// 矩形選択の `d` `x` `y` `c` `s` `>` `<`
    pub(super) fn apply_block_operator(&mut self, operator: Operator, visual: Visual) {
        let ranges = self.block_ranges(visual);
        let (left, _) = self.block_columns(visual);
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        if let Some(direction) = shift_direction(operator) {
            self.shift_lines(first, last, direction, 1);
            return;
        }
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        let pieces: Vec<String> = ranges
            .iter()
            .map(|range| self.text.substring(range.clone()))
            .collect();
        self.store_register(
            Register {
                text: pieces.join("\n"),
                kind: RegisterKind::Blockwise,
            },
            Taken::of(operator),
        );
        if operator == Operator::Yank {
            let target = self.text.clamp_normal(top.start);
            self.move_cursor(target);
            return;
        }
        // 下の行から消すと、上の行の位置がずれない
        for range in ranges.iter().rev().filter(|range| !range.is_empty()) {
            self.replace(range.clone(), "");
        }
        if operator == Operator::Change {
            self.begin_block_insert(top.start, first, last, Column::At(left), ShortLines::Skip);
        } else {
            // 下の行の編集は上の行の位置を変えないので、最初の行の編集だけを当てて位置を決める
            let target = self.after(top.clone(), "", |after| after.clamp_normal(top.start));
            self.move_cursor(target);
        }
    }

    /// 矩形選択の各行の部分を置き換える（`r` `~` `u` `U`）
    pub(super) fn transform_block(&mut self, visual: Visual, transform: impl Fn(&str) -> String) {
        let ranges = self.block_ranges(visual);
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        let mut top_text = self.text.substring(top.clone());
        for range in ranges.iter().rev().filter(|range| !range.is_empty()) {
            let original = self.text.substring(range.clone());
            let replaced = transform(&original);
            if *range == top {
                top_text.clone_from(&replaced);
            }
            if replaced != original {
                self.replace(range.clone(), replaced);
            }
        }
        // 下の行の編集は上の行の位置を変えないので、最初の行の編集だけを当てて位置を決める
        let target = self.after(top.clone(), &top_text, |after| {
            after.clamp_normal(top.start)
        });
        self.move_cursor(target);
    }

    /// Insert モードを抜けるときに、矩形選択の `I` `A` `c` で入力した文字列をほかの行にも入れる。
    /// 入力した行より下の行だけを書き換えるので、入力した行の位置はずれない。
    pub(super) fn replicate_block_insert(&mut self, end: usize) {
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return;
        };
        let Some(block) = insert.block.take() else {
            return;
        };
        if end <= block.start || self.text.line(end) != self.text.line(block.start) {
            return;
        }
        let inserted = self.text.substring(block.start..end);
        for line in (block.first_line..=block.last_line.min(self.text.last_line())).rev() {
            let line_end = self.text.line_range(line).end;
            let line_columns = self.text.column(line_end);
            match block.column {
                Column::End => self.replace(line_end..line_end, inserted.clone()),
                Column::At(column) if line_columns < column => {
                    // `I` `c` は短い行を飛ばし、`A` は空白で埋める
                    if block.short_lines == ShortLines::Pad {
                        let padding = " ".repeat(column - line_columns);
                        self.replace(line_end..line_end, format!("{padding}{inserted}"));
                    }
                }
                Column::At(column) => {
                    let offset = self.text.offset(line, Column::At(column));
                    self.replace(offset..offset, inserted.clone());
                }
            }
        }
    }

    /// 矩形でヤンクした内容を、カーソルの列から下の行へ 1 行ずつ貼る（足りない行は増やし、短い行は空白で埋める）
    pub(super) fn put_block(&mut self, content: &str, after: bool) {
        let pieces: Vec<&str> = content.split('\n').collect();
        let cursor = self.cursor();
        let first_line = self.text.line(cursor);
        let column = self.text.column(cursor)
            + usize::from(after && !self.text.line_range(first_line).is_empty());
        // 行が足りなければ末尾に空行を足す
        let missing = (first_line + pieces.len()).saturating_sub(self.text.last_line() + 1);
        let len = self.text.len();
        let newlines = "\n".repeat(missing);
        if missing > 0 {
            self.replace(len..len, newlines.clone());
        }
        let extended = self.text.patched(len..len, &newlines);
        let extended = VimText::new(&extended);
        // 下の行から入れるので、上の行の位置はずれない
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for (index, piece) in pieces.iter().enumerate().rev() {
            let line = first_line + index;
            let line_end = extended.line_range(line).end;
            let line_columns = extended.column(line_end);
            let edit = if line_columns < column {
                let padding = " ".repeat(column - line_columns);
                (line_end..line_end, format!("{padding}{piece}"))
            } else {
                let offset = extended.offset(line, Column::At(column));
                (offset..offset, (*piece).to_string())
            };
            edits.push(edit);
        }
        let target = edits.last().map(|(range, text)| {
            let patched = extended.patched(range.clone(), text);
            let after = VimText::new(&patched);
            after.clamp_normal(after.offset(first_line, Column::At(column)))
        });
        for (range, text) in edits {
            self.replace(range, text);
        }
        if let Some(target) = target {
            self.move_cursor(target);
        }
    }
}

/// 矩形のどちらの端から入力するか（`I` は左端、`A` は右端の後ろ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockEdge {
    Left,
    Right,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Buffer;
    use proptest::prelude::*;

    fn block(anchor: usize, head: usize) -> Visual {
        Visual {
            kind: VisualKind::Block,
            anchor,
            head,
        }
    }

    #[test]
    fn block_ranges_cut_the_same_columns_from_each_line() {
        let buffer = Buffer::new("abcd\nefgh\nij".to_string());
        let text = VimText::new(&buffer);
        // 1 行目の b から、上下に動いても保っている 3 文字目まで（3 行目は短いので行末まで）
        assert_eq!(
            block_ranges(&text, block(1, 11), Some(Column::At(2))),
            [1..3, 6..8, 11..12]
        );
        // `$` のあとは行末まで
        assert_eq!(
            block_ranges(&text, block(1, 11), Some(Column::End)),
            [1..4, 6..9, 11..12]
        );
    }

    #[test]
    fn block_columns_are_ordered_whichever_side_the_head_is_on() {
        let buffer = Buffer::new("abcd\nefgh".to_string());
        let text = VimText::new(&buffer);
        assert_eq!(block_columns(&text, block(3, 5), None), (0, Some(3)));
        assert_eq!(block_columns(&text, block(5, 3), None), (0, Some(3)));
    }

    proptest! {
        /// 矩形の範囲は 1 行に 1 つ、上の行から順に並び、それぞれの行の中に収まる
        #[test]
        fn block_ranges_stay_within_their_lines(
            content in "[a-cあ\n]{1,30}",
            a in any::<prop::sample::Index>(),
            b in any::<prop::sample::Index>(),
            to_end: bool,
        ) {
            let starts: Vec<usize> = content.char_indices().map(|(at, _)| at).collect();
            let (anchor, head) = (starts[a.index(starts.len())], starts[b.index(starts.len())]);
            let buffer = Buffer::new(content.clone());
            let text = VimText::new(&buffer);
            let desired = to_end.then_some(Column::End);
            let ranges = block_ranges(&text, block(anchor, head), desired);
            let first = text.line(anchor.min(head));
            let last = text.line(anchor.max(head));
            prop_assert_eq!(ranges.len(), last - first + 1);
            for (line, range) in (first..=last).zip(&ranges) {
                let line_range = text.line_range(line);
                prop_assert!(range.start <= range.end);
                prop_assert!(line_range.start <= range.start && range.end <= line_range.end);
                prop_assert!(content.is_char_boundary(range.start));
                prop_assert!(content.is_char_boundary(range.end));
            }
        }
    }
}
