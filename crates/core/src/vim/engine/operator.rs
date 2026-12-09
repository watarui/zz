//! オペレータ（`d` `c` `y` `>` `<` `gu` `gU` `g~` `g?` `gq` `gw` `gc`）を範囲に当てる
//!
//! 範囲はモーション・テキストオブジェクト・Visual モードの選択から来る。矩形選択は `block.rs`。
//! オペレータのあとの `v` `V` `Ctrl-V`（`dvj` `dVw` `d Ctrl-V j`）は、範囲の形を変えてから当てる
//! （[`Step::forced`]）。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::config::TabWidth;
use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::effect::VimEffect;
use crate::vim::ex::ShiftDirection;
use crate::vim::state::{Mode, OnLeave, Operator, Visual, VisualKind};
use crate::vim::text::{Column, DisplayColumn, VimText};

use super::Step;
use super::format::FormatCursor;
use super::motion::MotionKind;

/// 行単位の `d` `>` `<` のあとにカーソルを置く列
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Landing {
    /// 最初の空白でない文字（Ex の `:d` `:>`。Neovim と同じ）
    FirstNonBlank,
    /// オペレータを当てる前に保っていた列（Normal・Visual。Neovim の既定 `nostartofline`）。見た目の列を `tab_width` で数える。
    /// `past_end` なら、列が行より右のとき行末の後ろに置く（Insert モードの `Ctrl-O` のコマンド。Neovim と同じ）
    Kept {
        column: DisplayColumn,
        tab_width: usize,
        past_end: bool,
    },
}

impl Landing {
    pub(super) fn on<T: TextSource + ?Sized>(self, text: &VimText<'_, T>, line: usize) -> usize {
        match self {
            Self::FirstNonBlank => text.first_non_blank(line),
            Self::Kept {
                column,
                tab_width,
                past_end,
            } => {
                let offset = text.display_offset(line, column, tab_width);
                if past_end {
                    offset
                } else {
                    text.clamp_normal(offset)
                }
            }
        }
    }
}

/// `>` `<` なら字下げの向き
pub(super) fn shift_direction(operator: Operator) -> Option<ShiftDirection> {
    match operator {
        Operator::Indent => Some(ShiftDirection::Indent),
        Operator::Outdent => Some(ShiftDirection::Outdent),
        _ => None,
    }
}

/// 1 行を 1 段字下げする / 戻す。タブで字下げした行はタブ 1 つ、ほかは空白 `width` 個。空行には足さない。
///
/// 字下げしてから戻すと元に戻る（テストで確かめている）。
pub(super) fn shift_line(content: &str, direction: ShiftDirection, width: TabWidth) -> String {
    let width = width.get();
    let uses_tab = content.starts_with('\t');
    match direction {
        ShiftDirection::Indent if content.is_empty() => String::new(),
        ShiftDirection::Indent if uses_tab => format!("\t{content}"),
        ShiftDirection::Indent => format!("{}{content}", " ".repeat(width)),
        ShiftDirection::Outdent if uses_tab => content[1..].to_string(),
        ShiftDirection::Outdent => {
            let spaces = content
                .bytes()
                .take(width)
                .take_while(|&b| b == b' ')
                .count();
            content[spaces..].to_string()
        }
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// オペレータのキー。Visual なら選択範囲に、同じオペレータを重ねたら（`dd` `>>` `guu`）行単位で当てる。
    pub(super) fn operator_key(&mut self, operator: Operator) {
        if self.vim.mode.visual().is_some() {
            self.apply_visual_operator(operator);
            return;
        }
        match self.vim.pending.operator {
            // オペレータのあとの `gc` は、コメントの行のかたまり（`dgc`。`gcgc` も行ではなくかたまり）
            Some((pending, _)) if operator == Operator::Comment => self.comment_object(pending),
            Some((pending, _)) if pending == operator => self.apply_to_lines(operator),
            None => {
                let count = self.vim.pending.count.take();
                self.vim.pending.operator = Some((operator, count));
            }
            Some(_) => self.clear_pending(),
        }
    }

    /// カーソルの行から回数分の行にオペレータを当てる（`dd` `yy` `>>` `S` `Y`）
    pub(super) fn apply_to_lines(&mut self, operator: Operator) {
        let lines = self.take_count() - 1;
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        // 最後の行で回数を付けると失敗する（途中の行からなら、最後の行までに縮める。Vim と同じ）
        if lines > 0 && line == self.text.last_line() {
            self.clear_pending();
            return;
        }
        let last = (line + lines).min(self.text.last_line());
        // Vim は最後の行の最初の空白でない文字へ動いてから当てる（`guu` のカーソルはそこと元の位置の前の方）。
        // ヤンクは動かず（`yy` `Y` のあとのカーソルはそのまま）、`>>` `<<` は上下に動くときの列へ動く
        // （`U` のあとのカーソルが、その列と元の位置の前の方になる。Neovim の `nostartofline`）
        let target = if matches!(
            operator,
            Operator::Yank | Operator::Indent | Operator::Outdent
        ) {
            let column = Column::At(self.text.column(cursor));
            self.text.clamp_normal(self.text.offset(last, column))
        } else {
            self.text.first_non_blank(last)
        };
        // 元に戻す段が覚えるカーソルは、範囲の頭（`cc` `guu` はカーソルと最初の空白でない文字の前の方）。`dd` だけは
        // 打つ前のカーソル（Neovim と同じ。`target` は消したあとのカーソルにも使うので変えない）
        let change_from = (operator == Operator::Delete).then_some(cursor);
        self.apply_operator_from(
            operator,
            (cursor, target),
            MotionKind::Linewise,
            false,
            change_from,
        );
    }

    /// 行をまたぐ文字単位の範囲 `lower..upper`（終わりは `last_line`）の始まりより前と終わりより後ろが空白だけか。
    /// そうなら `d` は行単位（空白だけの行を残さない。Vim の `:help d`）
    fn blank_around(&self, lower: usize, upper: usize, last_line: usize, kind: MotionKind) -> bool {
        let first_line = self.text.line(lower);
        if kind == MotionKind::Linewise
            || last_line <= first_line
            || lower > self.text.indent_end(first_line)
        {
            return false;
        }
        let after = if kind == MotionKind::Inclusive {
            self.text.next(upper)
        } else {
            upper
        };
        let line_end = self.text.line_range(last_line).end;
        let rest = self.text.substring(after.min(line_end)..line_end);
        rest.trim_matches([' ', '\t']).is_empty()
    }

    /// オペレータのあとの `v` `V`（[`Step::force`]）で、`to` で終わる `kind` の範囲の形を変える
    /// （Neovim の `motion_force`）。`v` は行単位なら排他的な文字単位にし、文字単位なら包含と排他を入れ替える。
    /// `V` は行単位にする。
    ///
    /// 排他的な範囲が行末（最後の文字の後ろ）で終わるなら、先に最後の文字までの包含にしておく（Neovim はそう
    /// 持つ。`adjust_cursor`。`dvw` `dvl` はそこから入れ替える）。行単位のモーション（`j` `k` `G`）の行き先は、
    /// 短い行では最後の文字（Neovim の `coladvance` は Normal モードでは行末に置かない。`dvj`）
    pub(super) fn forced(
        &self,
        to: usize,
        kind: MotionKind,
        force: VisualKind,
    ) -> (usize, MotionKind) {
        let line = self.text.line_range(self.text.line(to));
        let (to, kind) = if kind == MotionKind::Exclusive && to == line.end && to > line.start {
            (self.text.previous(to), MotionKind::Inclusive)
        } else if kind == MotionKind::Linewise {
            (self.text.clamp_normal(to), kind)
        } else {
            (to, kind)
        };
        let kind = match (force, kind) {
            (VisualKind::Line, _) => MotionKind::Linewise,
            (_, MotionKind::Linewise | MotionKind::Inclusive) => MotionKind::Exclusive,
            (_, MotionKind::Exclusive) => MotionKind::Inclusive,
        };
        (to, kind)
    }

    /// オペレータのあとの `v` `V` `Ctrl-V`（[`Step::force`]）を当てる。矩形なら、動く前と動いた先を角にした矩形の
    /// Visual でオペレータを当て終えて `None`。ほかは範囲の終わりと種類（`v` `V` で変えたもの）と、形を決めたか。
    /// `visual`（Visual モードの選択に当てる）なら何もしない
    fn apply_force(
        &mut self,
        operator: Operator,
        (from, to): (usize, usize),
        kind: MotionKind,
        visual: bool,
    ) -> Option<(usize, MotionKind, bool)> {
        let force = match self.force.take().filter(|_| !visual) {
            // 整形は矩形でも行に当てる。`gw` のカーソルは動く前の所へ戻すので、行単位と同じに扱う（Neovim と同じ）
            Some(VisualKind::Block)
                if matches!(operator, Operator::Format | Operator::FormatKeepCursor) =>
            {
                Some(VisualKind::Line)
            }
            force => force,
        };
        match force {
            // `gc` は矩形の行に当てる（どの行までかは `comment_block`）
            Some(VisualKind::Block) if operator == Operator::Comment => {
                self.comment_block(from, to, kind);
                None
            }
            // 動かない排他的・行単位のモーション（`d Ctrl-V gc` で、カーソルの行がコメントでない・最初の空白でない
            // 文字の上の `d Ctrl-V d` `d Ctrl-V _`）は、矩形にしても範囲が空: `d` `c` は何も消さない（Neovim は
            // 行単位のモーションも排他的に数える。`oap->empty`）
            Some(VisualKind::Block)
                if matches!(kind, MotionKind::Exclusive | MotionKind::Linewise)
                    && from == to
                    && matches!(operator, Operator::Delete | Operator::Change) =>
            {
                Some((to, MotionKind::Exclusive, false))
            }
            Some(VisualKind::Block) => {
                let (to, _) = self.forced(to, kind, VisualKind::Char);
                self.clear_pending();
                let visual = Visual {
                    kind: VisualKind::Block,
                    anchor: from,
                    head: to,
                };
                self.vim.mode = Mode::Visual(visual);
                self.apply_visual_operator(operator);
                // 元に戻す段が覚えるカーソルは、Visual モードの矩形と同じく左上の角（オペレータが自分で出したもの
                // はそのまま。入れる所を探すのと同じく、積んだ依頼の頭から見る）
                if !self
                    .out
                    .iter()
                    .any(|effect| matches!(effect, VimEffect::CursorBeforeChange(_)))
                {
                    self.change_from_before_edits(self.visual_change_from(visual));
                }
                None
            }
            Some(force) => {
                let (to, kind) = self.forced(to, kind, force);
                Some((to, kind, true))
            }
            None => Some((to, kind, false)),
        }
    }

    /// `from` から `to` までにオペレータを当てる。`visual` なら包含の範囲に改行も含める。
    pub(super) fn apply_operator(
        &mut self,
        operator: Operator,
        from: usize,
        to: usize,
        kind: MotionKind,
        visual: bool,
    ) {
        self.apply_operator_from(operator, (from, to), kind, visual, None);
    }

    /// [`Self::apply_operator`] と同じ。元に戻す段が覚えるカーソル（変える前のカーソル）は `change_from`
    /// （`None` なら範囲の頭: 打つ前のカーソルと行き先の前の方。Neovim は当てる前にカーソルをそこへ動かす）。
    /// ヤンクと整形（`gq` `gw`。Neovim は元に戻すためにカーソルを戻す）は、打つ前のカーソルのまま
    fn apply_operator_from(
        &mut self,
        operator: Operator,
        (from, to): (usize, usize),
        kind: MotionKind,
        visual: bool,
        change_from: Option<usize>,
    ) {
        let Some((to, mut kind, forced)) = self.apply_force(operator, (from, to), kind, visual)
        else {
            return;
        };
        self.clear_pending();
        let mut landing = self.kept_landing(self.cursor());
        self.vim.memory.desired_column = None;
        if operator != Operator::Yank
            && let Some(recording) = &mut self.vim.memory.recording
        {
            recording.operated = true;
        }
        let (lower, mut upper) = (from.min(to), from.max(to));
        let (first_line, mut last_line) = (self.text.line(lower), self.text.line(upper));
        // 排他的なモーションの終わりを前の行までに縮めたか（Neovim の `end_adjusted`。`gq}` のカーソル）
        let mut end_adjusted = false;
        // 排他的なモーションが次の行の行頭で終わったら、前の行の行末で終える（`d/}` は改行を残し、
        // `>b` で前の行へ戻ったら前の行だけ）。そのうえで始まりより前が空白だけなら行単位にする
        // （空行の `dw`、行頭からの `d}`）。Vim の `:help exclusive` と `:help exclusive-linewise`
        if kind == MotionKind::Exclusive
            && !visual
            && last_line > first_line
            && upper == self.text.line_range(last_line).start
        {
            last_line -= 1;
            upper = self.text.line_range(last_line).end;
            end_adjusted = true;
            if lower <= self.text.indent_end(first_line) {
                kind = MotionKind::Linewise;
                // こうして行単位になった `d` は、保っていた列ではなく最初の空白でない文字へ置く
                // （Neovim の `end_adjusted`。行頭からの `d(` `das` など）
                if operator == Operator::Delete {
                    landing = Landing::FirstNonBlank;
                }
            }
        }
        // 形を決めた範囲は行単位にしない（Neovim の `motion_force`）
        if operator == Operator::Delete
            && !visual
            && !forced
            && self.blank_around(lower, upper, last_line, kind)
        {
            kind = MotionKind::Linewise;
        }
        if !matches!(
            operator,
            Operator::Yank | Operator::Format | Operator::FormatKeepCursor
        ) {
            let from = change_from.unwrap_or(lower);
            // 2 行以上を行単位で変える `c` は、2 行目の同じ列（Neovim は 2 行目から下を先に消すとき、カーソルを
            // 1 行下へ動かしてから段を始める）
            let from = if operator == Operator::Change
                && kind == MotionKind::Linewise
                && last_line > first_line
            {
                self.same_byte_column(from, first_line + 1)
            } else {
                from
            };
            self.change_from(from);
        }
        // 読むだけのレジスタには書けない（`read_only.rs`）
        if self.writes_read_only(operator) {
            let landing = (!end_adjusted).then_some(landing);
            self.refuse_read_only_range(operator, kind, visual, (lower, upper), landing);
            return;
        }
        if operator == Operator::Comment {
            // 空の排他的な範囲（行頭での `gc0`）は何もしない。ただしテキストの先頭では 1 行目に当てる（Neovim の
            // `'[` `']` は、排他的な範囲の終わりを 1 文字戻せないときだけ空にならない）
            if kind == MotionKind::Exclusive && lower == upper && lower > 0 {
                return;
            }
            self.save_line_for_operator(operator, kind, (lower, upper), last_line, visual);
            self.toggle_comments(first_line, last_line, lower);
            return;
        }
        self.save_line_for_operator(operator, kind, (lower, upper), last_line, visual);
        if let Some(direction) = shift_direction(operator) {
            self.shift_lines(first_line, last_line, direction, 1, first_line, landing);
            return;
        }
        // 整形は行に当てる
        if let Some(cursor) = FormatCursor::of(operator, end_adjusted, self.cursor()) {
            self.format_lines(first_line, last_line, cursor);
            return;
        }
        let is_case = operator.case_key().is_some();
        if kind == MotionKind::Linewise {
            if is_case {
                let start = self.text.line_range(first_line).start;
                let end = self.text.line_range(last_line).end;
                // カーソルは範囲の先頭の行ではなく、元の位置と行き先の前の方（`gUk` は上の行の同じ列。Vim と同じ）
                self.convert_case(operator, start..end, lower);
            } else {
                self.apply_linewise(operator, first_line, last_line, lower, landing);
            }
            return;
        }
        if kind == MotionKind::Inclusive {
            let next = self.text.next(upper);
            // Visual 以外では、包含モーションでも改行は含めない。Visual でも最後の行の改行は含めない
            // （[`Step::visual_operand`]）
            upper = if visual {
                self.charwise_operand_end(upper, next)
            } else {
                next.min(self.text.line_range(last_line).end.max(upper))
            };
        }
        if is_case {
            self.convert_case(operator, lower..upper, lower);
            return;
        }
        self.apply_charwise(operator, lower..upper);
    }

    /// 文字単位の範囲に `y` `d` `c` を当てる（空の範囲の `d` `c` はレジスタを変えない）
    fn apply_charwise(&mut self, operator: Operator, range: Range<usize>) {
        let lower = range.start;
        if !range.is_empty() || operator == Operator::Yank {
            self.store_charwise(range.clone(), operator);
        }
        match operator {
            Operator::Yank => {
                self.vim.mode = Mode::Normal;
                let target = self.text.clamp_normal(lower);
                self.move_cursor(target);
            }
            Operator::Delete => {
                self.vim.mode = Mode::Normal;
                self.replace_changed_and_move(range, String::new(), SavedLines::Changed, |after| {
                    after.clamp_normal(lower)
                });
            }
            Operator::Change => {
                // 空の範囲の `c`（行頭の `c0`、空の行の `C` など）も、Neovim は段を作り、やり直せる段を捨てる
                if range.is_empty() {
                    self.drop_redo();
                } else {
                    self.replace(range, "");
                }
                self.enter_insert(lower, OnLeave::Nothing);
            }
            // 字下げと大文字・小文字・コメントは上で処理している
            Operator::Indent
            | Operator::Outdent
            | Operator::Lowercase
            | Operator::Uppercase
            | Operator::ToggleCase
            | Operator::Rot13
            | Operator::Format
            | Operator::FormatKeepCursor
            | Operator::Comment => {}
        }
    }

    /// 行単位で当てる（`dd` `yy` `cc` `:d`）。行単位の `d` のあとのカーソルは `landing`
    pub(super) fn apply_linewise(
        &mut self,
        operator: Operator,
        first: usize,
        last: usize,
        cursor: usize,
        landing: Landing,
    ) {
        let register = self.linewise_register(first, last);
        let from = self.lines_span(first, last);
        let taken = self.taken(operator, true);
        self.store_register(register, taken, vec![from]);
        match operator {
            // ヤンクのあとは `cursor`（元の位置とモーションの先の前の方。`ygg` は 1 行目の保ちたい列、
            // `yk` は上の行の同じ列。Neovim と同じ）
            Operator::Yank => {
                self.vim.mode = Mode::Normal;
                let target = self.text.clamp_normal(cursor);
                self.move_cursor(target);
            }
            Operator::Delete => {
                self.vim.mode = Mode::Normal;
                let start = self.text.line_range_with_newline(first).start;
                let end = self.text.line_range_with_newline(last).end;
                // 最終行に改行がないときは、前の行の改行を消す
                let ends_without_newline = self.text.line_range(last).end == end;
                let delete_start = if ends_without_newline && start > 0 {
                    start - 1
                } else {
                    start
                };
                let ended_with_newline = self.text.ends_with_newline();
                self.replace_and_move(delete_start..end, String::new(), |after| {
                    landing.on(
                        after,
                        first.min(after.last_line_for_cursor(ended_with_newline)),
                    )
                });
            }
            Operator::Change => {
                let indent = self.text.indentation(first);
                let start = self.text.line_range(first).start;
                let content_end = self.text.line_range(last).end;
                let at = start + indent.len();
                // 空の行・字下げだけの行の `cc` も、Neovim は段を作り、やり直せる段を捨てる（何も変えない置き換えも
                // 渡す: 段は抜けて字下げを消しても、打っても、`cc` のカーソルから）
                if indent == self.text.substring(start..content_end) {
                    self.drop_redo();
                }
                self.replace(start..content_end, indent);
                self.enter_insert(at, OnLeave::StripAutoIndent);
            }
            Operator::Indent | Operator::Outdent => {
                if let Some(direction) = shift_direction(operator) {
                    self.shift_lines(first, last, direction, 1, first, landing);
                }
            }
            // apply_operator で処理している
            Operator::Lowercase
            | Operator::Uppercase
            | Operator::ToggleCase
            | Operator::Rot13
            | Operator::Format
            | Operator::FormatKeepCursor
            | Operator::Comment => {}
        }
    }

    /// `gu` `gU` `g~` `g?`: 範囲の大文字・小文字を変えて（rot13 も）、`cursor` にカーソルを置く
    pub(super) fn convert_case(&mut self, operator: Operator, range: Range<usize>, cursor: usize) {
        self.vim.mode = Mode::Normal;
        let converted = operator.convert_case(&self.text.substring(range.clone()));
        // Neovim は範囲の全部を保存する（変わらない行も）
        self.replace_changed_and_move(range, converted, SavedLines::Range, |after| {
            after.clamp_normal(cursor)
        });
    }

    /// `line` 行の、`offset` と同じ列。列は行頭からのバイトで数え（Neovim の列）、行が短ければ行末、文字の途中なら
    /// その文字の頭
    fn same_byte_column(&self, offset: usize, line: usize) -> usize {
        let column = offset - self.text.line_range(self.text.line(offset)).start;
        let range = self.text.line_range(line);
        let content = self.text.line_text(line);
        if column >= content.len() {
            return range.end;
        }
        let within = content
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .take_while(|&at| at <= column)
            .last()
            .unwrap_or(0);
        range.start + within
    }

    /// `>` `<`: `first` 行から `last` 行までを `times` 段字下げする / 戻す（[`shift_line`]）。カーソルは `cursor_line` 行の `landing`
    pub(super) fn shift_lines(
        &mut self,
        first: usize,
        last: usize,
        direction: ShiftDirection,
        times: usize,
        cursor_line: usize,
        landing: Landing,
    ) {
        self.vim.mode = Mode::Normal;
        let width = self.vim.settings.shift_width;
        let replacement = (first..=last)
            .map(|line| {
                (0..times).fold(self.text.line_text(line), |content, _| {
                    shift_line(&content, direction, width)
                })
            })
            .collect::<Vec<_>>()
            .join("\n");
        let start = self.text.line_range(first).start;
        let range = start..self.text.line_range(last).end;
        // Neovim は範囲の全部を保存する（字下げの変わらない行も）
        self.replace_changed_and_move(range, replacement, SavedLines::Range, |after| {
            landing.on(after, cursor_line)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn indent_adds_spaces_or_one_tab_but_not_to_empty_lines() {
        let indent = |content| shift_line(content, ShiftDirection::Indent, TabWidth::DEFAULT);
        assert_eq!(indent("a"), "    a");
        assert_eq!(indent("\ta"), "\t\ta");
        assert_eq!(indent(""), "");
    }

    #[test]
    fn outdent_removes_up_to_width_spaces_or_one_tab() {
        let outdent = |content| shift_line(content, ShiftDirection::Outdent, TabWidth::DEFAULT);
        assert_eq!(outdent("      a"), "  a");
        assert_eq!(outdent("  a"), "a");
        assert_eq!(outdent("\t\ta"), "\ta");
        assert_eq!(outdent("a"), "a");
    }

    proptest! {
        /// 字下げしてから戻すと元の行に戻る
        #[test]
        fn outdent_undoes_indent(content in "[ \ta-zあ]{0,12}", width in 1usize..=16) {
            let width = TabWidth::new(width).unwrap();
            let indented = shift_line(&content, ShiftDirection::Indent, width);
            prop_assert_eq!(shift_line(&indented, ShiftDirection::Outdent, width), content);
        }
    }
}
