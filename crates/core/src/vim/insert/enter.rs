//! 打つモードに入るコマンド（`i` `a` `I` `A` `gI` `gi` `o` `O` `R`、矩形の `I` `A` `c`、`c` 系）と、`Ctrl-O` の
//! コマンドのあとに入り直すこと（[`rejoined`]）

use super::{Caret, lists_at};
use crate::pattern::Direction;
use crate::text::{Edit, RopeText};
use crate::transform::lists::Lists;
use crate::vim::command::{BlockEdge, Command, CommandKind, InsertAt};
use crate::vim::span::{Operand, Span};
use crate::vim::state::{Awaiting, Rejoin, Resume, TypingKind, Vim};
use crate::vim::step::{Change, Failed, Place, Remember, Seam, Step};
use crate::vim::text::block::RightEdge;
use crate::vim::text::{DisplayColumn, VimText};

/// `Ctrl-O` のコマンドを終えたあと（Normal で打ちかけがないとき）、`kind` の打つモードに入り直す `Step`。
/// 入り直したあとの入力は区切ったあとのもの（[`crate::vim::state::Typing::command`] は `None`）で、元に戻す段は
/// `Ctrl-O` のコマンドと分ける（打ったキーのとき。Neovim と同じ）。
///
/// 最後の文字の上にいて、行末で `Ctrl-O` を打って同じ行にいるか（`at`）、保ちたい列がカーソルより右（`$` の
/// あと・短い行へ `j`）なら、行末に入り直す（Neovim と同じ）。保ちたい列は持ち越す（`<C-o>$<C-o>j` は次の行の
/// 行末へ。Neovim と同じ）
pub(in crate::vim) fn rejoined(vim: &Vim, kind: TypingKind, at: Rejoin, text: &RopeText) -> Step {
    let text = VimText::new(text);
    let line = text.line(vim.cursor);
    let range = text.line_range(line);
    let column = text.display_column(vim.cursor, vim.settings.tab_width);
    let past = match vim.column {
        Some(DisplayColumn::End) => true,
        Some(DisplayColumn::At(kept)) => kept > column,
        None => false,
    };
    let cursor = if (at == Rejoin::LineEnd(line) || past)
        && vim.cursor == text.last_char_start(line)
        && !range.is_empty()
    {
        range.end
    } else {
        vim.cursor
    };
    let mut step = Step::stay(vim);
    step.typing(vim, kind, None, &[Caret::at(cursor)], Awaiting::Nothing);
    step.column = vim.column;
    step.remember
        .extend([Remember::ResetKeys, Remember::Resume(Resume::No)]);
    step.seam = Seam::Cut;
    step
}

impl Vim {
    /// 打つモードに入る（`carets` は主のカーソルが先。位置は `step` の編集を当てたあとのテキストのもの）
    pub(in crate::vim) fn enter_typing(
        &self,
        step: &mut Step,
        command: Command,
        kind: TypingKind,
        carets: &[Caret],
    ) {
        step.typing(self, kind, Some(command), carets, Awaiting::Nothing);
        step.remember.push(Remember::ResetKeys);
    }

    /// `i` `a` `I` `A` `gI` `gi`
    pub(in crate::vim) fn insert(
        &self,
        at: InsertAt,
        command: Command,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let line = text.line(self.cursor);
        let range = text.line_range(line);
        let offset = match at {
            InsertAt::Cursor => self.cursor,
            InsertAt::After => text.next(self.cursor).min(range.end),
            InsertAt::FirstNonBlank => text.indent_end(line),
            InsertAt::LineEnd => range.end,
            InsertAt::LineStart => range.start,
            InsertAt::LastInsert => self
                .memory
                .last_insert
                .map_or(self.cursor, |mark| mark.offset(text)),
        };
        // `gi` は、入ったあとは `i` と同じ（`.` は今のカーソルで入る。Neovim と同じ）
        let command = Command {
            kind: CommandKind::Insert(match at {
                InsertAt::LastInsert => InsertAt::Cursor,
                at => at,
            }),
            ..command
        };
        let mut step = Step::stay(self);
        self.enter_typing(&mut step, command, TypingKind::Insert, &[Caret::at(offset)]);
        step
    }

    /// `R`
    pub(in crate::vim) fn replace_mode(&self, command: Command) -> Step {
        let mut step = Step::stay(self);
        let kind = TypingKind::Replace(Vec::new());
        self.enter_typing(&mut step, command, kind, &[Caret::at(self.cursor)]);
        step
    }

    /// `o`（Forward）`O`: カーソルの行の下 / 上に、同じ字下げの行を開いて入る。Markdown のリストの項目の行なら、
    /// 字下げのあとに項目の印も入れる。何も打たずに抜けたら字下げを消す
    pub(in crate::vim) fn open_line(
        &self,
        direction: Direction,
        command: Command,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let line = text.line(self.cursor);
        let range = text.line_range(line);
        let head = self
            .opened_item(line, direction, text)
            .unwrap_or_else(|| self.settings.auto_indent(text.indentation(line)));
        // 下に開く行は、次の行の頭に入れる（空の行の行末は行頭でもあるので、行末に入れると、行を下へ押したことに
        // なって印が動く）。改行で終わらない最後の行では、行末に改行から入れる
        let (edit, line_start) = match direction {
            Direction::Forward if range.end == text.len() => (
                Edit::new(range.end..range.end, format!("\n{head}")),
                range.end + 1,
            ),
            Direction::Forward => (
                Edit::new(range.end + 1..range.end + 1, format!("{head}\n")),
                range.end + 1,
            ),
            Direction::Backward => (
                Edit::new(range.start..range.start, format!("{head}\n")),
                range.start,
            ),
        };
        let at = line_start + head.len();
        let mut step = Step::stay(self);
        step.change = Change::of(text, vec![edit]);
        let caret = Caret {
            blank: Some(line_start),
            ..Caret::at(at)
        };
        self.enter_typing(&mut step, command, TypingKind::Insert, &[caret]);
        step
    }

    /// `o` `O` で開く行に入れる、リストの項目の頭（字下げ・印・空白）。項目を続けないなら `None`
    fn opened_item(
        &self,
        line: usize,
        direction: Direction,
        text: &VimText<'_, RopeText>,
    ) -> Option<String> {
        if self.settings.lists == Lists::Off {
            return None;
        }
        let content = text.line_text(line);
        let (lists, around) = lists_at(self, text, line, &content);
        match direction {
            Direction::Forward => lists.open_below(&content, around, self.settings.shift_width),
            Direction::Backward => lists.open_above(&content),
        }
    }

    /// 矩形の `I` `A`: 選んだ行のそれぞれにカーソルを置いて入る（主のカーソルはいちばん上の行）。`I` は左の列に
    /// 届かない短い行を飛ばす。`A` は短い行を右の列まで空白で埋める（`$` で行末まで選んでいたら、埋めずに行末）
    pub(in crate::vim) fn block_insert(
        &self,
        edge: BlockEdge,
        command: Command,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let Some(visual) = self.visual() else {
            return Step::failed(self);
        };
        let tab_width = self.settings.tab_width;
        let block = self.block(text, visual.anchor, self.cursor);
        let mut step = Step::stay(self);
        step.leave_visual(self, text);
        let (mut edits, mut carets, mut shift) = (Vec::new(), Vec::new(), 0);
        for line in block.lines.clone() {
            let range = block.range(text, line, tab_width);
            let line_end = text.line_range(line).end;
            let width = text.display_column(line_end, tab_width);
            match (edge, block.right) {
                (BlockEdge::Left, _) if width < block.left => {}
                (BlockEdge::Left, _) => carets.push(Caret::at(range.start + shift)),
                (BlockEdge::Right, RightEdge::LineEnd) => carets.push(Caret::at(line_end + shift)),
                (BlockEdge::Right, RightEdge::Column(right)) if width > right => {
                    carets.push(Caret::at(range.end + shift));
                }
                (BlockEdge::Right, RightEdge::Column(right)) => {
                    let padding = " ".repeat(right + 1 - width);
                    let at = line_end + shift + padding.len();
                    carets.push(Caret {
                        blank: Some(line_end + shift),
                        ..Caret::at(at)
                    });
                    shift += padding.len();
                    edits.push(Edit::new(line_end..line_end, padding));
                }
            }
        }
        if carets.is_empty() {
            step.result = Err(Failed);
            return step;
        }
        step.change = Change::of(text, edits);
        self.enter_typing(&mut step, command, TypingKind::Insert, &carets);
        step
    }

    /// `c` で消したあと、入力を始めるカーソル（`step` は消したあと）。矩形なら、左の列に届く行のそれぞれの左の列。
    /// 行単位なら、残した字下げは何も打たなければ消す
    pub(in crate::vim) fn changed_carets(
        &self,
        operand: &Operand,
        step: &Step,
        text: &VimText<'_, RopeText>,
    ) -> Vec<Caret> {
        let tab_width = self.settings.tab_width;
        let at = match step.place {
            Place::At(at) => at,
            _ => operand.start,
        };
        match &operand.span {
            Span::Block(block) => {
                let mut removed = 0;
                let mut carets = Vec::new();
                for line in block.lines.clone() {
                    let range = block.range(text, line, tab_width);
                    let line_end = text.line_range(line).end;
                    if text.display_column(line_end, tab_width) >= block.left {
                        carets.push(Caret::at(range.start - removed));
                    }
                    removed += range.len();
                }
                carets
            }
            Span::Lines { first, .. } => vec![Caret {
                blank: Some(text.line_range(*first).start),
                ..Caret::at(at)
            }],
            Span::Chars(_) => vec![Caret::at(at)],
        }
    }

    /// 読むだけのレジスタを付けた `c`（`"/cw`）が、消さずに入力を始めるカーソル: 範囲の始まり。矩形なら、左の列に
    /// 届く行のそれぞれの左の列。行単位の Visual なら、起点の行の行頭とカーソルの前の方（Neovim と同じ）
    pub(in crate::vim) fn refused_carets(
        &self,
        operand: &Operand,
        text: &VimText<'_, RopeText>,
    ) -> Vec<Caret> {
        let tab_width = self.settings.tab_width;
        match (&operand.span, self.visual()) {
            (Span::Block(block), _) => block
                .lines
                .clone()
                .filter(|&line| {
                    let end = text.line_range(line).end;
                    text.display_column(end, tab_width) >= block.left
                })
                .map(|line| Caret::at(block.range(text, line, tab_width).start))
                .collect(),
            (Span::Lines { .. }, Some(visual)) => {
                let anchor = text.line_range(text.line(visual.anchor)).start;
                vec![Caret::at(anchor.min(self.cursor))]
            }
            (Span::Lines { .. } | Span::Chars(_), _) => vec![Caret::at(operand.start)],
        }
    }
}
