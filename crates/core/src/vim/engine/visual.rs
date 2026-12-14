//! Visual モード（文字・行）の選択とコマンド
//!
//! Shift + 矢印で選ぶとき、エディタ側で選択が変わったとき（マウスのドラッグなど）もここで扱う。
//! 矩形選択だけのことは `block.rs`。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::key::{Key, KeyInput, Modifier};
use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::effect::VimEffect;
use crate::vim::ex::Joining;
use crate::vim::input::SelectionHead;
use crate::vim::keymap::{BlockReach, Motion};
use crate::vim::state::{Mark, Mode, Operator, Reselect, Visual, VisualKind};
use crate::vim::text::{Column, DisplayColumn, VimText};

use super::Step;
use super::format::FormatCursor;
use super::marks::char_start_at_or_before;
use super::motion::MotionKind;
use super::operator::shift_direction;

/// Visual モード（文字・行）で選んでいる範囲。行単位なら行末の改行まで含める
pub(in crate::vim) fn visual_selection<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
) -> Range<usize> {
    let (lower, upper) = (visual.lower(), visual.upper());
    if visual.kind == VisualKind::Line {
        let start = text.line_range_with_newline(text.line(lower)).start;
        let end = text.line_range_with_newline(text.line(upper)).end;
        return start..end;
    }
    lower..text.next(upper).min(text.len())
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    pub(super) fn set_visual(&mut self, visual: Visual) {
        self.vim.mode = Mode::Visual(visual);
        self.show_visual();
    }

    /// Esc と同じく、Vim のキーで Visual モードを抜ける: Normal モードに戻り、カーソルを動かす側の端に置く。
    /// Vim の外で抜けるときは、カーソルを動かさない [`crate::vim::Vim::drop_visual`]
    pub(super) fn escape_visual(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        self.vim.mode = Mode::Normal;
        self.escaped_visual = true;
        // 抜けたら上下に動くときの列は決め直す（`v<Esc>j` は今の列から。Vim と同じ）
        self.vim.memory.desired_column = None;
        let target = self.text.clamp_normal(visual.head);
        self.move_cursor(target);
    }

    /// Visual の `gt` `gT`: タブを移る前に Normal モードに戻る（Neovim はタブを移ると Visual を終える）。
    /// カーソルは動かす側の端（Esc と同じ）。`gv` と `'<` `'>` のために、キーの入口が抜ける前の選択を覚える。
    /// Esc と違い、上下に動くときの列は保つ（`vj$gt` で移り、戻って `j` を打つと行末へ。Neovim と同じ）
    pub(super) fn escape_visual_for_tab(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        self.vim.mode = Mode::Normal;
        self.escaped_visual = true;
        let target = self.text.clamp_normal(visual.head);
        self.move_cursor(target);
    }

    pub(super) fn visual_selection(&self, visual: Visual) -> Range<usize> {
        visual_selection(&self.text, visual)
    }

    /// Visual モードの選択のうち、消す・貼るときに当たる範囲。文字単位なら、最後の行の改行は含めない（改行で終わる
    /// テキストの最後の改行は、最後の行の終わりの印。Neovim の最後の行には含める改行がないので、`v$d` で
    /// 行の中だけを消す）。見せる選択（[`Self::visual_selection`]）は改行を含めたまま
    pub(super) fn visual_operand(&self, visual: Visual) -> Range<usize> {
        let range = self.visual_selection(visual);
        if visual.kind == VisualKind::Char {
            range.start..self.charwise_operand_end(range.start, range.end)
        } else {
            range
        }
    }

    /// 文字単位の選択（`start` から `end` の手前まで）に当てる範囲の終わり。最後の行の改行は含めない。ただし Vim の外で
    /// 最後の改行まで選んだ（すべてを選択・終わりまでのドラッグ）選択のままなら、エディタの描く終わりの空の行まで
    /// 届いているので含める（[`crate::vim::Vim`] の `selected_through_final_newline`）
    pub(super) fn charwise_operand_end(&self, start: usize, end: usize) -> usize {
        if self.vim.selected_through_final_newline && end == self.text.len() {
            end
        } else {
            end.min(self.text.content_end().max(start))
        }
    }

    /// Visual モードの選択範囲をエディタに出す（矩形選択なら行ごとの範囲）
    pub(super) fn show_visual(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if visual.kind != VisualKind::Block {
            let range = self.visual_selection(visual);
            self.out.push(VimEffect::Select(range));
            return;
        }
        let visible: Vec<Range<usize>> = self
            .block_ranges(visual)
            .into_iter()
            .filter(|range| !range.is_empty())
            .collect();
        let ranges = if visible.is_empty() {
            std::iter::once(visual.head..visual.head).collect()
        } else {
            visible
        };
        self.out.push(VimEffect::SelectBlock(ranges));
    }

    /// `gv`: 直前の選択を選び直す
    pub(super) fn reselect_visual(&mut self) {
        let Some(last) = self.vim.memory.last_visual else {
            return;
        };
        if let Some(current) = self.vim.visual_to_remember(&self.text) {
            self.vim.memory.last_visual = Some(current);
        }
        // 覚えた行と列の所（行がなくなっていれば最後の行、列が行より長ければ行末）。Visual モードでは改行の位置にも
        // 置ける（`v$` で選んだ改行も選び直す）。ほかは Normal モードで置ける位置へ
        let place = |Mark { line, column }: Mark| {
            let line = line.min(self.text.raw_last_line());
            let start = self.text.line_range(line).start;
            let offset = start + char_start_at_or_before(&self.text.line_text(line), column);
            if offset == self.text.line_range(line).end {
                offset
            } else {
                self.text.clamp_normal(offset)
            }
        };
        let (anchor, head) = (place(last.anchor), place(last.head));
        self.vim.memory.desired_column = last.column;
        self.vim.selected_through_final_newline = last.through_final_newline;
        self.set_visual(Visual {
            kind: last.kind,
            anchor,
            head,
        });
        // `gv` で選び直した選択は打ち直せない（`.` は同じ大きさを選び直す。Neovim と同じ）
        self.reselect_same_size();
    }

    /// `v` `V` `Ctrl-V`: その種類の Visual を始める。Visual の中なら種類を変え（両端は保つ）、同じ種類なら抜ける
    pub(super) fn switch_visual(&mut self, kind: VisualKind) {
        match self.vim.mode.visual() {
            Some(visual) if visual.kind == kind => self.escape_visual(),
            Some(visual) => self.set_visual(Visual { kind, ..visual }),
            None => {
                let cursor = self.cursor();
                let count = self.vim.pending.count.take();
                if let (Some(count), Some(reselect)) = (count, self.vim.memory.reselect) {
                    self.reselect_counted(cursor, count, reselect);
                } else {
                    self.set_visual(Visual {
                        kind,
                        anchor: cursor,
                        head: cursor,
                    });
                    // 回数があれば、その数の文字（行単位なら行）を選ぶ
                    if let Some(count) = count.filter(|&count| count > 1) {
                        self.vim.pending.count = Some(count - 1);
                        let motion = if kind == VisualKind::Line {
                            Motion::Down
                        } else {
                            Motion::Right
                        };
                        self.apply_motion(motion, None);
                    }
                }
                self.keep_visual_keys();
            }
        }
    }

    /// 回数付きの `v` `V` `Ctrl-V`（前に Visual モードのオペレータを当てたあと）: カーソルから、覚えた大きさ
    /// （[`Reselect`]）の `count` 倍を選ぶ。モードは覚えたもの（打ったキーによらない。Neovim の `nv_visual` と同じ）。
    /// 行単位・矩形・複数行の文字単位は行数を `count` 倍し、1 行の文字単位と矩形は幅を `count` 倍する。複数行の
    /// 文字単位は最後の行の覚えた列まで、行末まで選んでいたなら行末まで
    fn reselect_counted(&mut self, cursor: usize, count: usize, reselect: Reselect) {
        let tab_width = self.tab_width();
        let line = self.text.line(cursor);
        let line = if reselect.kind != VisualKind::Char || reselect.lines > 1 {
            (line + (reselect.lines * count).saturating_sub(1)).min(self.text.last_line())
        } else {
            line
        };
        let head = match (reselect.kind, reselect.column) {
            (_, DisplayColumn::End) => self.text.line_range(line).end,
            (VisualKind::Char, DisplayColumn::At(width)) if reselect.lines <= 1 => {
                let start = self.text.cursor_display_column(cursor, tab_width);
                let column = (start + width * count).saturating_sub(1);
                self.text
                    .display_offset(line, DisplayColumn::At(column), tab_width)
            }
            (VisualKind::Char, column) => self.text.display_offset(line, column, tab_width),
            (VisualKind::Block, DisplayColumn::At(width)) => {
                let column = (self.text.column(cursor) + width * count).saturating_sub(1);
                self.text.offset(line, Column::At(column))
            }
            (VisualKind::Line, DisplayColumn::At(_)) => self
                .text
                .clamp_normal(self.text.offset(line, Column::At(self.text.column(cursor)))),
        };
        self.set_visual(Visual {
            kind: reselect.kind,
            anchor: cursor,
            head,
        });
        self.vim.memory.desired_column =
            (reselect.column == DisplayColumn::End).then_some(DisplayColumn::End);
    }

    /// Visual モードのオペレータが当たった選択 `visual` の大きさ（[`Reselect`]。Neovim の `do_pending_operator` が
    /// 覚えるのと同じ）。`column` は、そのとき保っていた列
    pub(super) fn reselect_of(&self, visual: Visual, column: Option<DisplayColumn>) -> Reselect {
        let tab_width = self.tab_width();
        let (lower, upper) = (visual.lower(), visual.upper());
        let lines = self.text.line(upper) - self.text.line(lower) + 1;
        // 終わりの文字の最後の見た目の列（改行・空の行なら、その位置の列）
        let end = self.text.display_column(upper, tab_width);
        let end = match self.text.char_at(upper) {
            Some(ch) if ch != '\n' => self
                .text
                .display_column(upper + ch.len_utf8(), tab_width)
                .saturating_sub(1)
                .max(end),
            _ => end,
        };
        let column = match visual.kind {
            _ if column == Some(DisplayColumn::End) => DisplayColumn::End,
            VisualKind::Block => {
                let (left, right) = self.block_columns(visual);
                DisplayColumn::At(right.unwrap_or(left) + 1 - left)
            }
            VisualKind::Char if lines == 1 => {
                DisplayColumn::At(end + 1 - self.text.display_column(lower, tab_width))
            }
            VisualKind::Line if lines == 1 => DisplayColumn::At(end + 1),
            VisualKind::Char | VisualKind::Line => DisplayColumn::At(end),
        };
        Reselect {
            kind: visual.kind,
            lines,
            column,
        }
    }

    /// Visual の `o`: 選択の両端を入れ替える（カーソルが反対の端へ行く）
    pub(super) fn swap_visual_ends(&mut self) {
        if let Some(visual) = self.vim.mode.visual() {
            self.set_visual(Visual {
                anchor: visual.head,
                head: visual.anchor,
                ..visual
            });
        }
    }

    /// `J` `gJ`: 選んだ行をつなぐ（1 行だけなら次の行と）
    pub(super) fn join_visual(&mut self, visual: Visual, joining: Joining) {
        let lower = self.text.line(visual.lower());
        let upper = self.text.line(visual.upper());
        self.vim.mode = Mode::Normal;
        self.join_lines((upper - lower + 1).max(2), Some(lower), joining);
    }

    /// 大文字の `X` `D`（消す）`Y`（ヤンク）`C` `S` `R`（変更）: 選んだ行全体に当てる。矩形では `block` まで:
    /// `D` `C` は矩形の左端から行末まで、`X` `Y` は矩形のまま（`x` `y` と同じ）。`S` `R` は矩形でも行全体（Vim と同じ）
    pub(super) fn apply_to_visual_lines(
        &mut self,
        operator: Operator,
        block: BlockReach,
        visual: Visual,
    ) {
        match (visual.kind, block) {
            (VisualKind::Block, BlockReach::AsIs) => {}
            (VisualKind::Block, BlockReach::ToLineEnd) => {
                self.vim.memory.desired_column = Some(DisplayColumn::End);
            }
            _ => {
                self.vim.mode = Mode::Visual(Visual {
                    kind: VisualKind::Line,
                    ..visual
                });
            }
        }
        self.apply_visual_operator(operator);
    }

    /// 選択範囲にオペレータを当てる（`d` `y` `c` `>` `<` `gu` …）。打ちかけのキー（回数・レジスタ）は捨てる
    /// （レジスタはこのキーの間 `self.register` に残っていて、当てるときはそれを使う）
    pub(super) fn apply_visual_operator(&mut self, operator: Operator) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if operator.case_key().is_some() {
            self.change_visual_case(operator);
            self.clear_pending();
            return;
        }
        // 整形は選んだ行に当てる（矩形でも）。`gw` のカーソルは動く側の端（Neovim と同じ）
        if matches!(operator, Operator::Format | Operator::FormatKeepCursor) {
            self.clear_pending();
            self.vim.memory.desired_column = None;
            if let Some(recording) = &mut self.vim.memory.recording {
                recording.operated = true;
            }
            let cursor = if operator == Operator::Format {
                FormatCursor::LastLine { next_line: false }
            } else {
                FormatCursor::Keep(visual.head)
            };
            let first = self.text.line(visual.lower());
            let last = self.text.line(visual.upper());
            if first == last {
                self.save_line_at(visual.head);
            }
            // 元に戻す段が覚えるカーソルは、オペレータを打ったときのカーソル（動く側の端。Neovim の `cursor_start`）
            if !self
                .out
                .iter()
                .any(|effect| matches!(effect, VimEffect::CursorBeforeChange(_)))
            {
                self.change_from(visual.head);
            }
            self.format_lines(first, last, cursor);
            return;
        }
        if operator == Operator::Comment {
            self.comment_selection(visual);
            return;
        }
        // Visual モードの回数はずらす段数（`V3>`。Vim と同じ）
        if let Some(direction) = shift_direction(operator) {
            let times = self.take_count();
            self.clear_pending();
            self.save_line_for_visual(visual);
            if visual.kind == VisualKind::Block {
                self.shift_block(visual, direction, times);
            } else {
                let landing = self.kept_landing(visual.head);
                self.vim.memory.desired_column = None;
                let first = self.text.line(visual.lower());
                let last = self.text.line(visual.upper());
                self.shift_lines(first, last, direction, times, first, landing);
            }
            return;
        }
        if visual.kind == VisualKind::Block {
            self.clear_pending();
            self.apply_block_operator(operator, visual);
            return;
        }
        let kind = if visual.kind == VisualKind::Line {
            MotionKind::Linewise
        } else {
            MotionKind::Inclusive
        };
        // 行単位の `d` のあとは、動く側の端で保っていた列へ（Normal に戻すと、カーソルが選択の端でなくなる）
        self.vim.memory.desired_column = Some(self.kept_column(visual.head));
        self.vim.mode = Mode::Normal;
        let start = self.visual_start(visual);
        self.apply_operator(operator, start, visual.upper(), kind, true);
    }

    /// 選択に当てたあとのカーソルの位置（選択の先頭）。行単位なら、起点の行の行頭とカーソルの前の方
    /// （`Vjy` は起点の行の行頭、`Vky` は上の行のカーソルの列。Vim と同じ）
    pub(super) fn visual_start(&self, visual: Visual) -> usize {
        match visual.kind {
            VisualKind::Line => {
                let anchor_line = self.text.line_range(self.text.line(visual.anchor)).start;
                anchor_line.min(visual.head)
            }
            VisualKind::Char | VisualKind::Block => visual.lower(),
        }
    }

    /// Visual モードの選択を変えたときに、元に戻す段が覚えるカーソル（Neovim と同じ）: 行単位なら起点の行の行頭と
    /// カーソルの前の方、矩形なら左上の角、文字単位なら選択の頭
    pub(super) fn visual_change_from(&self, visual: Visual) -> usize {
        match visual.kind {
            VisualKind::Block => self
                .block_ranges(visual)
                .first()
                .map_or(visual.lower(), |range| range.start),
            VisualKind::Line | VisualKind::Char => self.visual_start(visual),
        }
    }

    /// Visual モードの `r{char}`: 選択した文字を（改行以外）すべて置き換える
    pub(super) fn replace_visual(&mut self, replacement: char) {
        if replacement == '\n' {
            return;
        }
        // 行単位の選択なら、カーソルは最初の行の行頭（ほかの変換と違う。Vim と同じ）
        let line_start = self
            .vim
            .mode
            .visual()
            .filter(|visual| visual.kind == VisualKind::Line)
            .map(|visual| self.text.line_range(self.text.line(visual.lower())).start);
        self.transform_visual(|text| {
            text.graphemes(true)
                .map(|grapheme| if grapheme == "\n" { '\n' } else { replacement })
                .collect()
        });
        // 選択は最初の行の行頭から置き換えるので、置き換えたあとも行頭の位置は変わらない
        if let Some(start) = line_start {
            self.remove_cursor_moves();
            self.move_cursor(start);
        }
    }

    /// Visual モードの `~` `u` `U`（`gu` `gU` `g~` も）
    pub(super) fn change_visual_case(&mut self, operator: Operator) {
        self.transform_visual(|text| operator.convert_case(text));
    }

    /// 選択した文字列を `transform` で置き換え、Normal モードに戻って選択の先頭にカーソルを置く。
    /// 矩形選択なら行ごとに置き換える。
    fn transform_visual(&mut self, transform: impl Fn(&str) -> String) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        self.save_line_for_visual(visual);
        if visual.kind == VisualKind::Block {
            self.transform_block(visual, transform);
            return;
        }
        let range = self.visual_selection(visual);
        let content = transform(&self.text.substring(range.clone()));
        self.vim.mode = Mode::Normal;
        let start = self.visual_start(visual);
        // Neovim は選択の行の全部を保存する（変わらない行も）
        self.replace_saving_and_move(range, content, SavedLines::Range, |after| {
            after.clamp_normal(start)
        });
    }

    /// Shift と矢印キー: 普通のエディタと同じく範囲を選ぶ。Normal なら Visual にしてから動かし、
    /// Visual ならそのまま動かす。Insert ではエディタコンポーネントに任せる（エディタコンポーネントが選ぶ）
    pub(super) fn shift_arrow(&mut self, input: KeyInput) -> bool {
        let arrow = matches!(input.key, Key::Left | Key::Right | Key::Up | Key::Down);
        let plain = KeyInput {
            modifier: Modifier::None,
            ..input
        };
        match self.vim.mode {
            Mode::Normal if arrow && self.vim.pending.is_idle() => {
                self.key(KeyInput {
                    key: Key::Char('v'),
                    ..plain
                });
                self.key(plain)
            }
            Mode::Visual(_) if arrow => self.key(plain),
            _ => false,
        }
    }

    /// エディタ側で選択が変わったとき（マウス・Shift + 矢印など）。
    /// 選択がなくなれば Normal モードに、ドラッグで選んだら Visual モードにする。
    pub(super) fn selection_changed(&mut self) {
        let selection = self.view.selection.clone();
        let current = self.vim.mode.visual();
        if matches!(
            self.vim.mode,
            Mode::Insert(_) | Mode::Replace(_) | Mode::CommandLine(_)
        ) {
            return;
        }
        if let Some(visual) = current
            && visual.kind == VisualKind::Block
        {
            // 矩形選択では、エディタからは表示した最初の範囲だけが届く
            let first = self
                .block_ranges(visual)
                .into_iter()
                .find(|range| !range.is_empty())
                .unwrap_or(visual.head..visual.head);
            if selection == first {
                return;
            }
        }
        if selection.is_empty() {
            // マウスのクリックなどで Visual モードを抜けた: 検索バーで抜けたときと同じく、`gv` のために覚える。
            // Insert モードの `Ctrl-O` から入った Visual モードなら Insert モードへ戻るので、押した所（行末も）から打つ
            self.vim.drop_visual(self.view.text);
            self.clear_pending();
            if self.vim.mode == Mode::Normal {
                let clamped = self.text.clamp_normal(selection.start);
                if clamped != selection.start {
                    self.move_cursor(clamped);
                }
            }
            return;
        }
        // 改行で終わるテキストの最後の改行まで選んだ（すべてを選択・終わりまでのドラッグ）なら、選択はエディタの描く
        // 終わりの空の行まで届いているので、この Visual モードの間は `d` で最後の改行まで消す（その行は行として
        // 覚えない。Vim のキーで選んだ最後の行の改行は消さない: [`Self::visual_operand`]）。今の Visual と同じ範囲を
        // 選び直した（`ggvG$` のあとのすべてを選択）ときも、外で選んだので決め直す
        self.vim.selected_through_final_newline =
            selection.end == self.text.len() && self.text.raw_ends_with_newline();
        if let Some(visual) = current
            && selection == self.visual_selection(visual)
        {
            return;
        }
        let mut next = Visual {
            kind: VisualKind::Char,
            anchor: selection.start,
            head: self.text.previous(selection.end),
        };
        // カーソルが選択の始まりの側にある（下から上へ引っ張った）か、右端はそのままで左端だけ動いた（Shift + ← で
        // 広げた）なら、左端を動かす側にする
        let left_moved = current.is_some_and(|visual| {
            visual.kind == VisualKind::Char && {
                let previous = self.visual_selection(visual);
                previous.end == selection.end && previous.start != selection.start
            }
        });
        if self.view.head == SelectionHead::Start || left_moved {
            next.anchor = self.text.previous(selection.end);
            next.head = selection.start;
        }
        self.vim.mode = Mode::Visual(next);
        // Vim の外で選んだ選択は打ち直せない（`.` は同じ大きさを選び直す）
        self.reselect_same_size();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;
    use proptest::prelude::*;

    fn visual(kind: VisualKind, anchor: usize, head: usize) -> Visual {
        Visual { kind, anchor, head }
    }

    #[test]
    fn charwise_selection_includes_the_character_under_the_head() {
        let buffer = StringText::new("abc\nあい\n".to_string());
        let text = VimText::new(&buffer);
        assert_eq!(
            visual_selection(&text, visual(VisualKind::Char, 1, 0)),
            0..2
        );
        // 「い」は 3 バイト
        assert_eq!(
            visual_selection(&text, visual(VisualKind::Char, 4, 7)),
            4..10
        );
    }

    #[test]
    fn linewise_selection_covers_whole_lines_with_their_newlines() {
        let buffer = StringText::new("abc\nde\nf".to_string());
        let text = VimText::new(&buffer);
        assert_eq!(
            visual_selection(&text, visual(VisualKind::Line, 5, 1)),
            0..7
        );
        // 最終行に改行がなければ、テキストの末尾まで
        assert_eq!(
            visual_selection(&text, visual(VisualKind::Line, 8, 8)),
            7..8
        );
    }

    proptest! {
        /// 選択範囲は両端の文字を含み、テキストからはみ出さない
        #[test]
        fn selection_contains_both_ends(
            content in "[a-cあ\n]{1,20}",
            a in any::<prop::sample::Index>(),
            b in any::<prop::sample::Index>(),
            linewise: bool,
        ) {
            let starts: Vec<usize> = content.char_indices().map(|(at, _)| at).collect();
            let (anchor, head) = (starts[a.index(starts.len())], starts[b.index(starts.len())]);
            let buffer = StringText::new(content.clone());
            let text = VimText::new(&buffer);
            let kind = if linewise { VisualKind::Line } else { VisualKind::Char };
            let range = visual_selection(&text, visual(kind, anchor, head));
            prop_assert!(range.end <= content.len());
            prop_assert!(range.start <= anchor.min(head));
            prop_assert!(range.end > anchor.max(head));
        }
    }
}
