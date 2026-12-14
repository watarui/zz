//! 矩形選択（`Ctrl-V`）
//!
//! 矩形の範囲の計算、矩形だけのコマンド（`I` `A` `O` `p` `P`）、オペレータ、行ごとの置き換え、
//! Insert モードを抜けるときにほかの行へ同じ文字列を入れる処理、矩形でヤンクしたものの貼り付け。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::keymap::PutSide;
use crate::vim::state::{
    AutoIndent, BlockInsert, Mode, OnLeave, Operator, Register, RegisterKind, Removal, ShortLines,
    Visual,
};
use crate::vim::text::{Column, DisplayColumn, VimText};

use super::Step;
use super::register::{PutCursor, PutOver, line_after_put};
use crate::vim::ex::ShiftDirection;
use crate::vim::state::Taken;

/// 矩形選択の列の範囲（0 始まりの文字数、両端を含む）。右端が `None` なら行末まで（`$`）。
///
/// 列はカーソルの今の列（短い行へ上下に動いたら、その行の改行の位置。Vim と同じ）。`desired` が行末（`$`）なら
/// 右端は行末まで。
fn block_columns<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    desired: Option<DisplayColumn>,
) -> (usize, Option<usize>) {
    let anchor = text.column(visual.anchor);
    let head = text.column(visual.head);
    let right = (desired != Some(DisplayColumn::End)).then(|| anchor.max(head));
    (anchor.min(head), right)
}

/// 矩形選択の行ごとの範囲（上の行から）。矩形に届かない短い行は長さ 0。
pub(in crate::vim) fn block_ranges<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    desired: Option<DisplayColumn>,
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
    pub(super) fn block_columns(&self, visual: Visual) -> (usize, Option<usize>) {
        block_columns(&self.text, visual, self.vim.memory.desired_column)
    }

    /// 矩形選択の行ごとの範囲（[`block_ranges`]）
    pub(super) fn block_ranges(&self, visual: Visual) -> Vec<Range<usize>> {
        block_ranges(&self.text, visual, self.vim.memory.desired_column)
    }

    /// 矩形でヤンク・削除してレジスタに入れる文字列（`columns` は [`Self::block_columns`]、`ranges` は
    /// [`Self::block_ranges`]。上下に動くときの列を消す前に求めたもの。行を改行でつなぐ）。矩形の左端に届かない
    /// 短い行は、矩形の幅の空白にする（Neovim の `block_prep` と同じ。左端でちょうど終わる行は空のまま。`$` の
    /// 矩形の幅は、いちばん長い行の終わりから左端までより 1 つ多い）
    pub(super) fn block_register_text(
        &self,
        visual: Visual,
        (left, right): (usize, Option<usize>),
        ranges: &[Range<usize>],
    ) -> String {
        let first = self.text.line(visual.lower());
        let line_length = |line: usize| self.text.column(self.text.line_range(line).end);
        let width = match right {
            Some(right) => right + 1 - left,
            None => (first..first + ranges.len())
                .map(line_length)
                .max()
                .map_or(0, |longest| (longest + 1).saturating_sub(left)),
        };
        let pieces: Vec<String> = ranges
            .iter()
            .zip(first..)
            .map(|(range, line)| {
                if range.is_empty() && line_length(line) < left {
                    " ".repeat(width)
                } else {
                    self.text.substring(range.clone())
                }
            })
            .collect();
        pieces.join("\n")
    }

    /// 矩形選択だけのコマンド。`I` `A` は割り当ての表に載せない。`O` `p` `P` は表の行（両端の入れ替え・貼り付け）
    /// より先に、矩形の意味で受ける。処理したら true。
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
            'p' => self.put_key(PutSide::After, PutCursor::On),
            'P' => self.put_key(PutSide::Before, PutCursor::On),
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
        // 抜けたら矩形の左上へ戻る（右に打った文字はその位置を動かさない）
        let leave_at = Some(top.start);
        if edge == BlockEdge::Left {
            self.begin_block_insert(
                top.start,
                (first, last),
                Column::At(left),
                ShortLines::Skip,
                leave_at,
            );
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
        self.begin_block_insert(start, (first, last), column, ShortLines::Pad, leave_at);
    }

    /// 矩形の `first` 行から `last` 行への入力を `start` から始める。1 行だけで戻る位置もなければ、ふつうの入力
    fn begin_block_insert(
        &mut self,
        start: usize,
        (first, last): (usize, usize),
        column: Column,
        short_lines: ShortLines,
        leave_at: Option<usize>,
    ) {
        let block = (last > first || leave_at.is_some()).then_some(BlockInsert {
            start,
            leave_at,
            first_line: first + 1,
            last_line: last,
            column,
            short_lines,
            indent: AutoIndent::Kept,
        });
        self.enter_insert(
            start,
            block.map_or(OnLeave::Nothing, OnLeave::ReplicateBlock),
        );
    }

    /// 矩形選択の `d` `x` `y` `c` `s`（`>` `<` は [`Self::shift_block`]）。
    /// 1 行だけの空の矩形（空の行）の `d` `c` `s` `C` は、消すものがないのでレジスタを変えない（文字単位の
    /// `D` `x` と空の範囲の `c` と同じ。`d` は Neovim と同じで、`c` は Neovim と違える zz の決めごと）。
    /// 2 行以上の矩形と `y` は、空でもレジスタに入れる（Neovim と同じ）
    pub(super) fn apply_block_operator(&mut self, operator: Operator, visual: Visual) {
        let ranges = self.block_ranges(visual);
        let columns = self.block_columns(visual);
        let left = columns.0;
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        let taken_text = self.block_register_text(visual, columns, &ranges);
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        // 読むだけのレジスタには書けない（`read_only.rs`）。変更は消さずに各行へ入れる
        if self.writes_read_only(operator) {
            self.vim.failed = true;
            if operator == Operator::Change {
                self.begin_block_insert(
                    top.start,
                    (first, last),
                    Column::At(left),
                    ShortLines::Skip,
                    None,
                );
            } else {
                let target = self.text.clamp_normal(top.start);
                self.move_cursor(target);
            }
            return;
        }
        let nothing_to_delete = matches!(operator, Operator::Delete | Operator::Change)
            && ranges.len() == 1
            && top.is_empty();
        if !nothing_to_delete {
            // 2 行以上にかかる矩形は行をまたいだものとして `"1` へ、1 行なら `"-` へ（Neovim と同じ）
            let taken = self.taken(operator, ranges.len() > 1);
            self.store_register(
                Register {
                    text: taken_text,
                    kind: RegisterKind::Blockwise,
                },
                taken,
                ranges.clone(),
            );
        }
        if operator == Operator::Yank {
            let target = self.text.clamp_normal(top.start);
            self.move_cursor(target);
            return;
        }
        self.save_line_for_visual(visual);
        self.delete_ranges(&ranges);
        if operator == Operator::Change {
            self.begin_block_insert(
                top.start,
                (first, last),
                Column::At(left),
                ShortLines::Skip,
                None,
            );
        } else {
            // 下の行の編集は上の行の位置を変えないので、最初の行の編集だけを当てて位置を決める
            let target = self.after(top.clone(), "", |after| after.clamp_normal(top.start));
            self.move_cursor(target);
        }
    }

    /// 矩形選択の `>` `<`: 行全体ではなく、矩形の左端の列から `times` 段ずらす（Vim と同じ）。
    /// `>` は左端に空白を入れ（左端に届かない短い行は飛ばす）、`<` は左端から続く空白を、ずらす幅まで消す。
    /// カーソルは矩形の左上
    pub(super) fn shift_block(&mut self, visual: Visual, direction: ShiftDirection, times: usize) {
        let (left, _) = self.block_columns(visual);
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let tab_width = self.vim.settings.shift_width.get();
        let width = tab_width * times;
        let top_left = self.text.offset(first, Column::At(left));
        let mut edits = Vec::new();
        for line in first..=last {
            let line_range = self.text.line_range(line);
            let line_end = line_range.end;
            // 左の列に届かない行と、空行は飛ばす（空行に空白を足さない。Vim と同じ）
            if line_range.is_empty() || self.text.column(line_end) < left {
                continue;
            }
            let start = self.text.offset(line, Column::At(left));
            let edit = match direction {
                ShiftDirection::Indent => (start..start, " ".repeat(width)),
                ShiftDirection::Outdent => {
                    let mut removed = 0;
                    let end = self
                        .text
                        .substring(start..line_end)
                        .chars()
                        .map_while(|ch| match ch {
                            ' ' => Some((1, ch)),
                            '\t' => Some((tab_width, ch)),
                            _ => None,
                        })
                        .take_while(|&(columns, _)| {
                            let fits = removed < width;
                            removed += columns;
                            fits
                        })
                        .fold(start, |at, (_, ch)| at + ch.len_utf8());
                    (start..end, String::new())
                }
            };
            if edit.0.is_empty() && edit.1.is_empty() {
                continue;
            }
            edits.push(edit);
        }
        if edits.is_empty() {
            // ずらす行がなくても、Neovim は段を作り、やり直せる段を捨てる
            self.drop_redo();
            self.move_cursor(self.text.clamp_normal(top_left));
            return;
        }
        // Neovim は矩形の行の全部を保存する（ずらさない行も）ので、まとめて 1 つの置き換えにする（下の行から
        // 書き換えると、上の行の位置がずれない）
        let lines = self.text.line_range(first).start..self.text.line_range(last).end;
        let mut shifted = self.text.substring(lines.clone());
        for (range, text) in edits.iter().rev() {
            shifted.replace_range(range.start - lines.start..range.end - lines.start, text);
        }
        self.replace_saving_and_move(lines, shifted, SavedLines::Range, |after| {
            after.clamp_normal(top_left)
        });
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
        let mut changed = false;
        for range in ranges.iter().rev().filter(|range| !range.is_empty()) {
            let original = self.text.substring(range.clone());
            let replaced = transform(&original);
            if *range == top {
                top_text.clone_from(&replaced);
            }
            if replaced != original {
                changed = true;
                self.replace(range.clone(), replaced);
            }
        }
        // 何も変えなくても、Neovim は段を作り、やり直せる段を捨てる
        if !changed {
            self.drop_redo();
        }
        // 下の行の編集は上の行の位置を変えないので、最初の行の編集だけを当てて位置を決める
        let target = self.after(top.clone(), &top_text, |after| {
            after.clamp_normal(top.start)
        });
        self.move_cursor(target);
    }

    /// Insert モードを抜けるときに、矩形選択の `I` `A` `c` で入力した文字列をほかの行にも入れる。
    /// 入力した行より下の行だけを書き換えるので、入力した行の位置はずれない。
    /// 後始末はここで取り出す（字下げを消すかは、呼ぶ前に決めてある）。抜けたあとのカーソルの位置
    /// （[`BlockInsert::leave_at`]）を返す
    pub(super) fn replicate_block_insert(&mut self, end: usize) -> Option<usize> {
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return None;
        };
        let OnLeave::ReplicateBlock(block) = std::mem::take(&mut insert.on_leave) else {
            return None;
        };
        // 何も打たずに抜けたら、ふつうの Insert と同じくカーソルを 1 文字左へ（Vim と同じ）。改行して入力した
        // 行を離れたら、ほかの行には入れず、カーソルもふつうの Insert と同じ（Neovim と同じ）
        if end <= block.start || self.text.line(end) != self.text.line(block.start) {
            return None;
        }
        let inserted = self.text.substring(block.start..end);
        // 矩形の行は選んだときにあった行で、`c` で中身を消しても行の数は変わらない。最後の行が空になって
        // テキストが改行で終わっても、その行にも入れる（Neovim と同じ）
        for line in (block.first_line..=block.last_line.min(self.text.raw_last_line())).rev() {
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
        block.leave_at
    }

    /// 矩形の行ごとの範囲を消す（下の行から消すと、上の行の位置がずれない）
    fn delete_ranges(&mut self, ranges: &[Range<usize>]) {
        for range in ranges.iter().rev().filter(|range| !range.is_empty()) {
            self.replace(range.clone(), "");
        }
    }

    /// 矩形でヤンクした内容を、カーソルの列から下の行へ 1 行ずつ貼る（`p` `P`）。
    /// 回数を付けたら、矩形を回数分だけ横に並べる（短い行は矩形の幅まで空白で埋めてから次を並べる。Vim と同じ）
    pub(super) fn put_block(
        &mut self,
        content: &str,
        after: bool,
        count: usize,
        put_cursor: PutCursor,
    ) {
        let pieces: Vec<&str> = content.split('\n').collect();
        let width = pieces
            .iter()
            .map(|piece| piece.graphemes(true).count())
            .max()
            .unwrap_or_default();
        let repeated: Vec<String> = pieces
            .iter()
            .map(|piece| {
                let padding = " ".repeat(width - piece.graphemes(true).count());
                let mut line = format!("{piece}{padding}").repeat(count.saturating_sub(1));
                line.push_str(piece);
                line
            })
            .collect();
        let pieces: Vec<&str> = repeated.iter().map(String::as_str).collect();
        let cursor = self.cursor();
        let first_line = self.text.line(cursor);
        let column = self.text.column(cursor)
            + usize::from(after && !self.text.line_range(first_line).is_empty());
        self.put_block_at(
            &pieces,
            first_line,
            column,
            &[],
            put_cursor.landing(BlockEnd::Bottom),
        );
    }

    /// Insert モードの `Ctrl-R` で矩形のレジスタ（`content`）を貼る: カーソルの列から下の行へ入れ、カーソルは最後の
    /// 行の入れたものの後ろ（Neovim の `PUT_CURSEND`）。貼ったあとのカーソルを返す
    pub(super) fn put_block_typing(&mut self, content: &str) -> usize {
        let pieces: Vec<&str> = content.split('\n').collect();
        let cursor = self.view.selection.start;
        let first_line = self.text.line(cursor);
        let column = self.text.column(cursor);
        let put = block_put_edits(&self.text, &pieces, first_line, column, &[]);
        let target = put.landing(BlockLanding::Typing);
        for (range, text) in put.edits {
            self.replace(range, text);
        }
        self.move_cursor(target);
        target
    }

    /// 矩形選択の `p` `P`: 矩形をレジスタの内容で置き換える（Vim と同じ）。
    /// 1 行の文字列なら各行の矩形を同じ文字列に、矩形のレジスタならその矩形に入れ替える。行単位なら矩形を消して
    /// 矩形の下（`side` が `Before` なら上）の行に、複数行の文字列なら矩形を消して左上から貼る
    pub(super) fn put_over_block(
        &mut self,
        visual: Visual,
        side: PutSide,
        put: PutOver,
        put_cursor: PutCursor,
    ) {
        let Some(register) = self.register_to_put() else {
            return;
        };
        let ranges = self.block_ranges(visual);
        let columns = self.block_columns(visual);
        let left = columns.0;
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        let taken_text = self.block_register_text(visual, columns, &ranges);
        self.save_line_for_visual(visual);
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        if put == PutOver::Swap {
            self.store_register_to(
                None,
                Register {
                    text: taken_text,
                    kind: RegisterKind::Blockwise,
                },
                Taken::Delete(if ranges.len() > 1 {
                    Removal::LINES
                } else {
                    Removal::in_line(false)
                }),
                ranges.clone(),
            );
        }
        let text = register.text.as_str();
        match register.kind {
            RegisterKind::Blockwise => {
                let pieces: Vec<&str> = text.split('\n').collect();
                let landing = put_cursor.landing(BlockEnd::Bottom);
                self.put_block_at(&pieces, first, left, &ranges, landing);
            }
            RegisterKind::Charwise if !text.contains('\n') => {
                // 矩形の左端に届かない短い行には貼らない（Vim と同じ。矩形のレジスタなら空白で埋めて貼る）
                let pieces: Vec<&str> = (first..=last)
                    .map(|line| {
                        let end = self.text.line_range(line).end;
                        if self.text.column(end) < left {
                            ""
                        } else {
                            text
                        }
                    })
                    .collect();
                // カーソルは最初の行の貼った最後の文字へ。`gp` は貼ったものの後ろへ（Neovim と同じ）
                let landing = put_cursor.landing(BlockEnd::Top);
                self.put_block_at(&pieces, first, left, &ranges, landing);
            }
            RegisterKind::Charwise => {
                // 下の行の矩形を消し、最初の行の矩形を貼るものと入れ替える。カーソルは貼った先頭の文字へ
                // （`gp` は貼ったものの後ろへ。下の行の矩形は貼ったものより後ろなので、消しても位置は変わらない）
                let target = self.after(top.clone(), text, |after| match put_cursor {
                    PutCursor::On => after.clamp_normal(top.start),
                    PutCursor::Past => after.clamp_normal(top.start + text.len()),
                });
                self.delete_ranges(ranges.get(1..).unwrap_or_default());
                self.replace(top, text);
                self.move_cursor(target);
            }
            RegisterKind::Linewise => {
                let below = side == PutSide::After;
                let line = if below { last } else { first };
                let lines = text.matches('\n').count();
                let ended_with_newline = self.text.ends_with_newline();
                let (position, content, first_line) =
                    self.lines_insertion(text.to_string(), line, below);
                // `gp` `gP` は貼った最後の行の次の行の頭へ（矩形の行の中を消しても、行の頭は動かない）
                let target = self.after(position..position, &content, |after| match put_cursor {
                    PutCursor::On => after.first_non_blank(first_line),
                    PutCursor::Past => {
                        line_after_put(after, first_line + lines, ended_with_newline)
                    }
                });
                if below {
                    // 矩形より後ろに入れるので、先に入れても矩形の位置はずれない。
                    // カーソルの位置は、上で消した分だけ前へずれる
                    let deleted: usize = ranges.iter().map(ExactSizeIterator::len).sum();
                    self.replace(position..position, content);
                    self.delete_ranges(&ranges);
                    self.move_cursor(target - deleted);
                } else {
                    self.delete_ranges(&ranges);
                    self.replace(position..position, content);
                    self.move_cursor(target);
                }
            }
        }
    }

    /// 矩形の内容（`pieces`。上の行から）を、`first_line` 行の `column` 列から下の行へ 1 行ずつ入れる。
    /// `selected`（矩形選択の行ごとの範囲。上の行から）の行は、その範囲と入れ替える（入れるものがなければ消すだけ）。
    /// 行が足りなければ末尾に足し、短い行は空白で埋める。カーソルは `landing`
    fn put_block_at(
        &mut self,
        pieces: &[&str],
        first_line: usize,
        column: usize,
        selected: &[Range<usize>],
        landing: BlockLanding,
    ) {
        let put = block_put_edits(&self.text, pieces, first_line, column, selected);
        let target = put.landing(landing);
        for (range, text) in put.edits {
            self.replace(range, text);
        }
        self.move_cursor(target);
    }

    /// 文字の Visual の `p` `P` で矩形のレジスタ（`content`）を貼る: 選択（`selected`）を消し、消した所の列から
    /// 下の行へ矩形として貼る（Vim と同じ。カーソルは貼った矩形の左上へ。`gp` `gP` は最後の行の貼ったものの後ろへ）
    pub(super) fn put_block_over_characters(
        &mut self,
        selected: Range<usize>,
        content: &str,
        put_cursor: PutCursor,
    ) {
        let pieces: Vec<&str> = content.split('\n').collect();
        let deleted = self.text.patched(selected.clone(), "");
        let deleted = VimText::new(&deleted);
        let first_line = deleted.line(selected.start);
        let column = deleted.column(selected.start);
        let put = block_put_edits(&deleted, &pieces, first_line, column, &[]);
        let target = put.landing(put_cursor.landing(BlockEnd::Bottom));
        self.replace(selected, "");
        for (range, text) in put.edits {
            self.replace(range, text);
        }
        self.move_cursor(target);
    }
}

/// 矩形を貼ったあと、`gp` `gP` でカーソルを置く行
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlockEnd {
    /// 最初の行（1 行の文字列を矩形選択の各行に貼ったとき。Neovim と同じ。`p` `P` も、その行の貼った最後の文字へ）
    Top,
    /// 最後の行
    Bottom,
}

/// 矩形を貼ったあとのカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlockLanding {
    /// 入れた矩形の左上（`p` `P`）
    TopLeft,
    /// 最初の行の、入れた最後の文字（1 行の文字列を矩形選択の各行に貼った `p` `P`）
    TopLast,
    /// その行の、入れたものの後ろ（`gp` `gP`。行末なら最後の文字）
    End(BlockEnd),
    /// 最後の行の、入れたものの後ろ（行末でも丸めない。Insert モードの `Ctrl-R`）
    Typing,
}

impl PutCursor {
    /// 矩形を貼ったあとのカーソル（`gp` `gP` なら `end` の行の、入れたものの後ろ）
    pub(super) const fn landing(self, end: BlockEnd) -> BlockLanding {
        match (self, end) {
            (Self::On, BlockEnd::Top) => BlockLanding::TopLast,
            (Self::On, BlockEnd::Bottom) => BlockLanding::TopLeft,
            (Self::Past, end) => BlockLanding::End(end),
        }
    }
}

/// 矩形を貼る編集（前から順に当てる）と、当てたあとのカーソルの位置
struct BlockPut {
    edits: Vec<(Range<usize>, String)>,
    /// 入れた矩形の左上
    top_left: usize,
    /// 最初の行の、入れたものの後ろ
    top_end: usize,
    /// 最初の行の、入れた最後の文字（入れたものがなければ [`Self::top_end`]）
    top_last: usize,
    /// 最後の行の、入れたものの後ろ（短い分の右を埋めた空白も入れたもの。Neovim と同じ）
    bottom_end: usize,
    /// [`Self::bottom_end`] と同じだが、行末でも丸めない（Insert モードのカーソル）
    bottom_typing: usize,
}

impl BlockPut {
    const fn landing(&self, landing: BlockLanding) -> usize {
        match landing {
            BlockLanding::TopLeft => self.top_left,
            BlockLanding::TopLast => self.top_last,
            BlockLanding::End(BlockEnd::Top) => self.top_end,
            BlockLanding::End(BlockEnd::Bottom) => self.bottom_end,
            BlockLanding::Typing => self.bottom_typing,
        }
    }
}

/// 矩形の内容（`pieces`）を `text` の `first_line` 行の `column` 列から下の行へ入れる編集と、当てたあとのカーソルの
/// 位置（[`BlockPut`]）。`selected` は [`Step::put_block_at`] と同じ
fn block_put_edits<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    pieces: &[&str],
    first_line: usize,
    column: usize,
    selected: &[Range<usize>],
) -> BlockPut {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // 行が足りなければ末尾に空行を足す
    let missing = (first_line + pieces.len()).saturating_sub(text.last_line() + 1);
    let len = text.len();
    let newlines = "\n".repeat(missing);
    if missing > 0 {
        edits.push((len..len, newlines.clone()));
    }
    let extended = text.patched(len..len, &newlines);
    let extended = VimText::new(&extended);
    let width = pieces
        .iter()
        .map(|piece| piece.graphemes(true).count())
        .max()
        .unwrap_or_default();
    // 下の行から入れるので、上の行の位置はずれない
    let mut lines: Vec<(Range<usize>, String)> = Vec::new();
    for index in (0..pieces.len().max(selected.len())).rev() {
        let line = first_line + index;
        let piece = pieces.get(index).copied().unwrap_or_default();
        let line_end = extended.line_range(line).end;
        let line_columns = extended.column(line_end);
        if line_columns < column {
            // 矩形に届かない短い行は、左を空白で埋めてから入れる
            if !piece.is_empty() {
                let padding = " ".repeat(column - line_columns);
                lines.push((line_end..line_end, format!("{padding}{piece}")));
            }
            continue;
        }
        let range = selected.get(index).cloned().unwrap_or_else(|| {
            let offset = extended.offset(line, Column::At(column));
            offset..offset
        });
        let mut text = piece.to_string();
        if index < pieces.len() && range.end < line_end {
            // 後ろに文字があれば、短い分の右を空白で埋めて後ろの列をそろえる（Vim と同じ）
            let short = width - piece.graphemes(true).count();
            text.push_str(&" ".repeat(short));
        }
        lines.push((range, text));
    }
    // ある行の編集だけを当てて、その行の位置を決める（下の行の編集は上の行の位置を変えない。上の行の編集の
    // 伸び縮みの分はずらす）。入れるものがない行は、その行の行末
    let on_line = |line: usize, top_left: bool| {
        let (range, text) = lines
            .iter()
            .find(|(range, _)| extended.line(range.start) == line)
            .cloned()
            .unwrap_or_else(|| {
                let end = extended.line_range(line).end;
                (end..end, String::new())
            });
        let shift: isize = lines
            .iter()
            .filter(|(range, _)| extended.line(range.start) < line)
            .map(|(range, text)| text.len().cast_signed() - range.len().cast_signed())
            .sum();
        let patched = extended.patched(range.clone(), &text);
        let after = VimText::new(&patched);
        let at = if top_left {
            after.offset(line, Column::At(column))
        } else {
            range.start + text.len()
        };
        let last = if text.is_empty() {
            at
        } else {
            after.previous(at)
        };
        (
            after.clamp_normal(at).saturating_add_signed(shift),
            at.saturating_add_signed(shift),
            after.clamp_normal(last).saturating_add_signed(shift),
        )
    };
    let last_line = first_line + pieces.len().saturating_sub(1);
    let ((top_left, _, _), (top_end, _, top_last), (bottom_end, bottom_typing, _)) = (
        on_line(first_line, true),
        on_line(first_line, false),
        on_line(last_line, false),
    );
    edits.extend(lines);
    BlockPut {
        edits,
        top_left,
        top_end,
        top_last,
        bottom_end,
        bottom_typing,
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
    use crate::text::StringText;
    use crate::vim::state::VisualKind;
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
        let buffer = StringText::new("abcd\nefgh\nij".to_string());
        let text = VimText::new(&buffer);
        // 1 行目の b から、3 行目の行末（改行の位置。3 文字目）まで。3 行目は短いので行末まで
        assert_eq!(
            block_ranges(&text, block(1, 12), Some(DisplayColumn::At(2))),
            [1..3, 6..8, 11..12]
        );
        // 上下に動くときに覚えている列ではなく、今の列で決める
        assert_eq!(
            block_ranges(&text, block(1, 11), Some(DisplayColumn::At(3))),
            [1..2, 6..7, 11..12]
        );
        // `$` のあとは行末まで
        assert_eq!(
            block_ranges(&text, block(1, 11), Some(DisplayColumn::End)),
            [1..4, 6..9, 11..12]
        );
    }

    #[test]
    fn block_columns_are_ordered_whichever_side_the_head_is_on() {
        let buffer = StringText::new("abcd\nefgh".to_string());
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
            let buffer = StringText::new(content.clone());
            let text = VimText::new(&buffer);
            let desired = to_end.then_some(DisplayColumn::End);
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
