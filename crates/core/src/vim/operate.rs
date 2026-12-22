//! オペレータ（`d` `y` `c` `>` `<` `gu` `gU` `g~` `g?` `gc`）を範囲に当てる。
//!
//! 範囲（[`Operand`]）は、モーションの行き先・テキストオブジェクト・Visual の選択から作る（[`super::span`]）。
//! どの関数も Vim とテキストを読むだけで、結果を [`Step`] で返す。

use super::command::{
    BlockReach, Command, Count, Motion, ObjectKind, Operation, Operator, PendingOperator,
    RegisterName, Scope, Target, VisualKind,
};
use super::ex;
use super::motion::{Moved, Mover, Reach, Reaching, Screen, Wanted};
use super::notice::Notice;
use super::register::{RegisterOne, RegisterSource, Removal};
use super::span::{Landing, Operand, Shaping, Span, reach_span};
use super::state::{Mode, TypingKind, Vim, Visual};
use super::step::{Change, Failed, Place, Step};
use super::text::VimText;
use super::text::case::{Case, convert_case};
use super::text::comment::{is_comment, toggle_comments};
use super::text::indent::{Shift, shift_line};
use crate::text::{Edit, RopeText, TextSource};

/// 大文字・小文字を変えるオペレータの変え方
const fn case_of(operator: Operator) -> Option<Case> {
    match operator {
        Operator::Lowercase => Some(Case::Lower),
        Operator::Uppercase => Some(Case::Upper),
        Operator::ToggleCase => Some(Case::Toggle),
        Operator::Rot13 => Some(Case::Rot13),
        _ => None,
    }
}

/// 行をまたぐ文字単位の `d` で、始まりより前と終わりより後ろが空白だけなら行単位にする（空白だけの行を残さない。
/// Vim の `:help d`）
fn blank_around<T: TextSource + ?Sized>(text: &VimText<'_, T>, span: Span) -> Span {
    let Span::Chars(range) = &span else {
        return span;
    };
    let (first, last) = (text.line(range.start), text.line(range.end));
    let line_end = text.line_range(last).end;
    let rest = text.substring(range.end.min(line_end)..line_end);
    if last > first
        && range.start <= text.indent_end(first)
        && rest.trim_matches([' ', '\t']).is_empty()
    {
        Span::Lines { first, last }
    } else {
        span
    }
}

impl Vim {
    /// オペレータを範囲に当てる。Visual なら抜ける
    pub(super) fn operate(
        &self,
        operation: Operation,
        command: Command,
        text: &VimText<'_, RopeText>,
        screen: Screen<'_>,
    ) -> Step {
        let mut step = Step::stay(self);
        let Ok(operand) = self.operand(operation, command, text, screen, &mut step) else {
            step.result = Err(Failed);
            return step;
        };
        self.apply_operand(operation.operator, command, &operand, text, step)
    }

    /// オペレータのあとの検索（`d/foo<CR>`）: カーソルから、見つけた所 `reach` までに当てる（`command` は開いた
    /// コマンド）。探して消したものは、1 行の中でも `"1` に入れる（Neovim の `use_reg_one`）。動く前の位置を
    /// `''` とジャンプリストに覚える
    pub(super) fn operate_to(
        &self,
        pending: PendingOperator,
        command: Command,
        reach: Reach,
        text: &VimText<'_, RopeText>,
        mut step: Step,
    ) -> Step {
        let from = self.cursor;
        let start = from.min(reach.to);
        step.remember.extend(self.jumped(text, from, start));
        let operand = Operand {
            register_one: RegisterOne::Always,
            ..self.reach_operand(pending, from, reach, start, text)
        };
        self.apply_operand(pending.operator, command, &operand, text, step)
    }

    /// オペレータを範囲 `operand` に当てる。Visual なら抜ける
    fn apply_operand(
        &self,
        operator: Operator,
        command: Command,
        operand: &Operand,
        text: &VimText<'_, RopeText>,
        mut step: Step,
    ) -> Step {
        // Visual の回数は、ずらす段数（`V3>`）
        let times = match self.mode {
            Mode::Visual(_) => command.count.map_or(1, Count::get),
            Mode::Normal | Mode::Typing(_) | Mode::CommandLine(_) => 1,
        };
        step.leave_visual(self, text);
        step.column = None;
        // テキストを変えるだけのオペレータは、編集と当てたあとのカーソルを返す
        let (edits, place) = match operator {
            Operator::Yank => {
                self.yank(text, operand, command.register, &mut step);
                return step;
            }
            Operator::Delete | Operator::Change => {
                self.remove(operator, operand, command.register, text, &mut step);
                if operator == Operator::Change {
                    // 読むだけのレジスタに断られても、消さずに入力を始める（続けて打つ文字が Normal のコマンドに
                    // ならないように。Neovim と同じ）
                    let carets = if step.result.is_ok() {
                        self.changed_carets(operand, &step, text)
                    } else {
                        self.refused_carets(operand, text)
                    };
                    self.enter_typing(&mut step, command, TypingKind::Insert, &carets);
                }
                return step;
            }
            Operator::Indent | Operator::Outdent => {
                // `Ctrl-O` から戻るときに、行末より右の列なら行末に入り直すよう、着く列を保つ（Neovim と同じ）
                if let (true, Landing::Column(column)) = (self.paused(), operand.landing) {
                    step.column = Some(column);
                }
                let shift = if operator == Operator::Indent {
                    Shift::Indent
                } else {
                    Shift::Outdent
                };
                self.shift(shift, operand, times, text)
            }
            Operator::Lowercase => self.convert(Case::Lower, operand, text),
            Operator::Uppercase => self.convert(Case::Upper, operand, text),
            Operator::ToggleCase => self.convert(Case::Toggle, operand, text),
            Operator::Rot13 => self.convert(Case::Rot13, operand, text),
            Operator::Comment => {
                // 行のコメントの記号のない言語では、知らせて何もしない
                let Some(mark) = &self.settings.line_comment else {
                    step.place = Place::At(operand.start);
                    step.notify(Notice::NoLineComment);
                    return step;
                };
                comment(mark, operand, text)
            }
        };
        step.edit(text, edits, place);
        step
    }

    /// オペレータを当てる範囲。モーションが覚えること・知らせること・途中まで動いた位置は `step` に入れる
    fn operand(
        &self,
        operation: Operation,
        command: Command,
        text: &VimText<'_, RopeText>,
        screen: Screen<'_>,
        step: &mut Step,
    ) -> Result<Operand, Failed> {
        let pending = PendingOperator {
            operator: operation.operator,
            forced: operation.forced,
        };
        match (self.visual(), operation.target) {
            (Some(visual), Target::Selection) => Ok(self.selected(text, visual)),
            (Some(visual), Target::SelectedLines(reach)) => {
                Ok(match (visual.kind, reach) {
                    (VisualKind::Block, BlockReach::AsIs) => self.selected(text, visual),
                    (VisualKind::Block, BlockReach::ToLineEnd) => {
                        let operand = self.selected(text, visual);
                        Operand {
                            span: operand.span.to_line_end(),
                            ..operand
                        }
                    }
                    // 文字単位の選択も、行単位の選択と同じ行・同じ頭にする
                    _ => self.selected(
                        text,
                        Visual {
                            kind: VisualKind::Line,
                            ..visual
                        },
                    ),
                })
            }
            (None, Target::Lines) => {
                if operation.forced.is_none() {
                    return self.lines_operand(operation.operator, command.count, text);
                }
                // 重ねた形の前の `v` `V` `Ctrl-V` は、行単位の行き先として範囲の形を変える
                let from = self.cursor;
                let reach = self.lines_reach(operation.operator, command.count, text)?;
                Ok(self.reach_operand(pending, from, reach, from.min(reach.to), text))
            }
            (None, Target::Motion(motion)) => {
                let from = self.cursor;
                let reach =
                    self.operator_reach(operation.operator, motion, command, text, screen, step)?;
                // 当てたあとのカーソルは範囲の頭。前へ飛んでも、そこが動く前の位置なら（`y}`）覚えない（Neovim は
                // 動く前の位置を覚えてから、コマンドの終わりにカーソルがそこにあれば戻す。`checkpcmark`）
                let start = from.min(reach.to);
                if motion.is_jump() {
                    step.remember.extend(self.jumped(text, from, start));
                }
                Ok(Operand {
                    register_one: motion.register_one(),
                    ..self.reach_operand(pending, from, reach, start, text)
                })
            }
            (None, Target::Object(object)) => {
                let found = self.object_reach(object, command.count, operation.forced, text);
                // 括弧・タグは、見つからなくても探す前の位置を覚える（Neovim と同じ）
                if object.kind.is_jump() {
                    let to = found.as_ref().map_or(self.cursor, |&(from, _)| from);
                    step.remember.extend(self.jumped(text, self.cursor, to));
                }
                let (from, reach) = found.ok_or(Failed)?;
                // `yal` はカーソルを動かさない（`Ctrl-V` で矩形にしても。ほかのオペレータはテキストの頭へ。Neovim
                // と同じ）
                let yank_all = object.kind == ObjectKind::Line
                    && object.scope == Scope::Around
                    && operation.operator == Operator::Yank;
                let operand = self.reach_operand(pending, from, reach, from, text);
                Ok(if yank_all {
                    Operand {
                        start: self.cursor,
                        ..operand
                    }
                } else {
                    operand
                })
            }
            (None, Target::Comments) => Ok(self.comments_operand(text)),
            (None, Target::Match(direction)) => {
                match self.match_selection(direction, command.count, text) {
                    Ok((anchor, head)) => Ok(self.match_operand(anchor, head, text)),
                    Err(notice) => {
                        step.notify(notice);
                        Err(Failed)
                    }
                }
            }
            (None, Target::Selection | Target::SelectedLines(_)) | (Some(_), _) => Err(Failed),
        }
    }

    /// 同じオペレータを重ねた形（`dd` `guu`）: カーソルの行から回数分の行
    fn lines_operand(
        &self,
        operator: Operator,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Result<Operand, Failed> {
        let times = count.map_or(1, Count::get);
        let line = text.line(self.cursor);
        // 最後の行で回数を付けると失敗する（途中の行からなら、最後の行までに縮める。Vim と同じ）
        if times > 1 && line == text.last_line() {
            return Err(Failed);
        }
        let last = (line + times - 1).min(text.last_line());
        // `c` と大文字・小文字は、最後の行の最初の空白でない文字へ動いてから当てる（`guu` のカーソルと、消さずに
        // 入力を始める `"/cc` の位置は、そこと元の位置の前の方。Vim と同じ）
        let start = if operator == Operator::Change || case_of(operator).is_some() {
            self.cursor.min(text.first_non_blank(last))
        } else {
            self.cursor
        };
        Ok(Operand {
            span: Span::Lines { first: line, last },
            start,
            landing: Landing::Column(self.kept_column(text)),
            register_one: RegisterOne::Lines,
        })
    }

    /// 重ねた形（`dd` `>>`）の行き先: 回数分下の行の、最初の空白でない文字（`y` `>` `<` は保っていた列。Neovim の
    /// `nv_lineop`）。前に `v` `Ctrl-V` を付けると、ここまでの文字単位・矩形になる
    fn lines_reach(
        &self,
        operator: Operator,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Result<Reach, Failed> {
        let times = count.map_or(1, Count::get);
        let line = text.line(self.cursor);
        if times > 1 && line == text.last_line() {
            return Err(Failed);
        }
        let last = (line + times - 1).min(text.last_line());
        let to = match operator {
            Operator::Yank | Operator::Indent | Operator::Outdent => text.clamp_normal(
                text.display_offset(last, self.kept_column(text), self.settings.tab_width),
            ),
            _ => text.first_non_blank(last),
        };
        Ok(Reach {
            to,
            kind: Reaching::Lines,
            column: Wanted::Cursor,
        })
    }

    /// `dgn` `cgn`: 直前の検索の一致（`anchor` から `head` まで）を、文字単位の Visual で選んだのと同じく当てる
    fn match_operand(&self, anchor: usize, head: usize, text: &VimText<'_, RopeText>) -> Operand {
        let (lower, upper) = (anchor.min(head), anchor.max(head));
        let end = text.next(upper).min(text.content_end().max(lower));
        Operand {
            span: Span::Chars(lower..end),
            start: lower,
            landing: Landing::Column(self.kept_column(text)),
            register_one: RegisterOne::Lines,
        }
    }

    /// モーション・テキストオブジェクトの行き先 `reach` までの範囲（`from` は範囲のもう一方の端、`start` は
    /// 当てたあとにカーソルを置く範囲の頭。矩形にしたら左上の角）
    fn reach_operand(
        &self,
        pending: PendingOperator,
        from: usize,
        reach: Reach,
        start: usize,
        text: &VimText<'_, RopeText>,
    ) -> Operand {
        let tab_width = self.settings.tab_width;
        let (span, shaping) = reach_span(text, from, reach, pending.forced, tab_width);
        let span = if pending.operator == Operator::Delete && pending.forced.is_none() {
            blank_around(text, span)
        } else {
            span
        };
        // `>` `<` は、モーションが決めた列へ（`>g$`）。`V` で行単位にしたら、カーソルの列を保つ（`>V$`。Neovim と同じ）
        let landing = match (shaping, pending.operator, reach.column) {
            (Shaping::ExclusiveLinewise, Operator::Delete, _) => Landing::FirstNonBlank,
            (_, Operator::Indent | Operator::Outdent, Wanted::Set(column))
                if pending.forced != Some(VisualKind::Line) =>
            {
                Landing::Column(column)
            }
            _ => Landing::Column(self.kept_column(text)),
        };
        let start = match &span {
            Span::Block(block) => block.corner(text, tab_width),
            _ => start,
        };
        Operand {
            span,
            start,
            landing,
            register_one: RegisterOne::Lines,
        }
    }

    /// カーソルの行を含む、続いたコメントの行（`dgc`）。カーソルの行がコメントでなければ、カーソルの位置の空の範囲
    fn comments_operand(&self, text: &VimText<'_, RopeText>) -> Operand {
        let operand = |span| Operand {
            span,
            start: self.cursor,
            landing: Landing::Column(self.kept_column(text)),
            register_one: RegisterOne::Lines,
        };
        let line = text.line(self.cursor);
        let commented = |line: usize| {
            self.settings
                .line_comment
                .as_deref()
                .is_some_and(|mark| is_comment(&text.line_text(line), mark))
        };
        if !commented(line) {
            return operand(Span::Chars(self.cursor..self.cursor));
        }
        let first = (0..line)
            .rev()
            .take_while(|&above| commented(above))
            .last()
            .unwrap_or(line);
        let last = (line + 1..=text.last_line())
            .take_while(|&below| commented(below))
            .last()
            .unwrap_or(line);
        operand(Span::Lines { first, last })
    }

    /// オペレータに渡すモーションの行き先。`cw` `cW` は、単語の上なら単語の終わりまで（後ろの空白を残す。
    /// Neovim の既定の 'cpoptions' の `_`）。覚えること・知らせること・途中まで動いた位置は `step` に入れる
    fn operator_reach(
        &self,
        operator: Operator,
        motion: Motion,
        command: Command,
        text: &VimText<'_, RopeText>,
        screen: Screen<'_>,
        step: &mut Step,
    ) -> Result<Reach, Failed> {
        let from = self.cursor;
        if operator == Operator::Change
            && let Motion::WordForward(kind) = motion
            && from < text.line_range(text.line(from)).end
            && !text.word_class(from, kind).is_space()
        {
            let is_end = |at: usize| {
                let next = text.next(at);
                next >= text.line_range(text.line(at)).end
                    || text.word_class(next, kind) != text.word_class(at, kind)
            };
            let first = if is_end(from) {
                from
            } else {
                text.word_end(from, kind)
            };
            let times = command.count.map_or(1, Count::get);
            let to = (1..times).fold(first, |at, _| text.word_end(at, kind));
            return Ok(Reach {
                to,
                kind: Reaching::Inclusive,
                column: Wanted::Cursor,
            });
        }
        let moving = self.moving(text, screen, Mover::Operator(operator));
        let moved = self
            .resolve(&moving, motion, command.count, &mut step.remember)
            .unwrap_or_else(|notice| {
                step.notify(notice);
                Moved::Failed
            });
        match moved {
            Moved::To(reach) => Ok(reach),
            // 途中で止まったら当てないが、カーソルは止まった所へ動かす（Neovim と同じ）
            Moved::Partly { to, column } => {
                step.place = Place::At(to);
                step.column = column.kept(moving.column);
                Err(Failed)
            }
            Moved::Failed => Err(Failed),
        }
    }

    /// `y`: カーソルは範囲の頭。3 行以上なら知らせる（Neovim の 'report'）
    fn yank(
        &self,
        text: &VimText<'_, RopeText>,
        operand: &Operand,
        name: Option<RegisterName>,
        step: &mut Step,
    ) {
        step.place = Place::At(operand.start);
        // 読むだけのレジスタには書けない（Neovim と同じく失敗にする。マクロはそこで止まる）
        if matches!(name, Some(RegisterName::ReadOnly(_))) {
            step.result = Err(Failed);
            return;
        }
        let register = operand.span.register(text, self.settings.tab_width);
        step.yanked = operand.span.pieces(text, self.settings.tab_width);
        step.store(name, register, RegisterSource::Yank);
        let (first, last) = operand.span.lines(text);
        let lines = last - first + 1;
        if lines > 2 && !matches!(operand.span, Span::Block(_)) {
            step.notify(Notice::LinesYanked(lines));
        }
    }

    /// `d` `c`: 消したものをレジスタに入れる。`c` は、消したあとに入力を始める所へカーソルを置く（打つモードには
    /// `operate` が入れる）。3 行より多く消したら知らせる。読むだけのレジスタなら、消さずに失敗する
    fn remove(
        &self,
        operator: Operator,
        operand: &Operand,
        name: Option<RegisterName>,
        text: &VimText<'_, RopeText>,
        step: &mut Step,
    ) {
        step.place = Place::At(operand.start);
        let tab_width = self.settings.tab_width;
        let span = &operand.span;
        match span {
            // 空の範囲はレジスタを変えない（行頭の `d0`、空の行の `x`）
            Span::Chars(range) if range.is_empty() => {
                step.place = Place::At(range.start);
                return;
            }
            // 空の行 1 行だけの矩形も同じ（何行かあれば、空の行の矩形もレジスタに入れる。Neovim と同じ）
            Span::Block(block)
                if block.lines.len() == 1 && text.line_range(block.first()).is_empty() =>
            {
                return;
            }
            // テキストが空なら何もしない（Neovim は行のないバッファでは何もしない）
            Span::Lines { .. } if text.is_empty() => return,
            _ => {}
        }
        // 読むだけのレジスタには書けない（消す前に断る。消すものがなければ断らない。Neovim と同じ）。行単位なら、カーソルは最初の行の保っていた
        // 列へ（Neovim は行単位の `d` のあと、列を打つ前に戻す）。文字単位の選択なら、選択の前の端
        if matches!(name, Some(RegisterName::ReadOnly(_))) {
            match (&operand.span, self.visual()) {
                (Span::Lines { first, .. }, _) => {
                    step.place = Place::Column {
                        line: *first,
                        column: self.kept_column(text),
                    };
                }
                (Span::Chars(_), Some(visual)) => {
                    step.place = Place::At(visual.anchor.min(self.cursor));
                }
                _ => {}
            }
            step.result = Err(Failed);
            return;
        }
        let register = span.register(text, tab_width);
        let register_one = match span {
            Span::Block(_) => RegisterOne::Lines,
            Span::Chars(_) | Span::Lines { .. } => operand.register_one,
        };
        let removal = Removal::of(register.kind, &register.text, register_one);
        step.store(name, register, RegisterSource::Delete(removal));
        let edits = match span {
            Span::Chars(range) => vec![Edit::new(range.clone(), "")],
            Span::Lines { first, last } => {
                let (edit, place) = remove_lines(text, *first, *last, operator, operand.landing);
                step.place = place;
                edit.into_iter().collect()
            }
            Span::Block(block) => block
                .ranges(text, tab_width)
                .into_iter()
                .map(|range| Edit::new(range, ""))
                .collect(),
        };
        // 消した行の数（行単位なら範囲の行の数。ほかは消した改行の数で、終わりの空の行は数えない）
        let removed = match span {
            Span::Lines { first, last } => last - first + 1,
            Span::Chars(_) | Span::Block(_) => edits
                .iter()
                .map(|edit| text.substring(edit.range.clone()).matches('\n').count())
                .sum::<usize>()
                .min(text.last_line()),
        };
        step.change = Change::of(text, edits);
        if operator != Operator::Change
            && let Some(notice) = ex::removed_notice(removed, text)
        {
            step.notify(notice);
        }
    }

    /// `>` `<`: 範囲の行を `times` 段ずらす編集と、当てたあとのカーソル（最初の行の保っていた列）。矩形なら、矩形の
    /// 左端の後ろに空白を入れる / 消す（ちょうど左端で終わる行にも入れ、左端に届かない行と空の行は変えない。
    /// カーソルは左上の角）
    fn shift(
        &self,
        shift: Shift,
        operand: &Operand,
        times: usize,
        text: &VimText<'_, RopeText>,
    ) -> (Vec<Edit>, Place) {
        let (shift_width, tab_width) = (self.settings.shift_width, self.settings.tab_width);
        if let Span::Block(block) = &operand.span {
            let amount = shift_width.get() * times;
            let edits = block
                .ranges(text, tab_width)
                .into_iter()
                .filter(|range| {
                    !range.is_empty()
                        || (shift == Shift::Indent
                            && text.display_column(range.start, tab_width) == block.left
                            && !text.line_range(text.line(range.start)).is_empty())
                })
                .map(|range| match shift {
                    Shift::Indent => Edit::new(range.start..range.start, " ".repeat(amount)),
                    Shift::Outdent => {
                        let line_end = text.line_range(text.line(range.start)).end;
                        let rest = text.substring(range.start..line_end);
                        let spaces = rest.bytes().take(amount).take_while(|&b| b == b' ').count();
                        Edit::new(range.start..range.start + spaces, "")
                    }
                })
                .collect();
            return (edits, Place::At(operand.start));
        }
        let (first, last) = operand.span.lines(text);
        let shifted = (first..=last)
            .map(|line| {
                (0..times).fold(text.line_text(line), |content, _| {
                    shift_line(&content, shift, shift_width)
                })
            })
            .collect::<Vec<_>>()
            .join("\n");
        let edit = Edit::new(text.lines_content(first, last), shifted);
        (vec![edit], operand.landing.place(first))
    }

    /// `gu` `gU` `g~` `g?`: 範囲の文字の大文字・小文字を変える編集。カーソルは範囲の頭
    fn convert(
        &self,
        case: Case,
        operand: &Operand,
        text: &VimText<'_, RopeText>,
    ) -> (Vec<Edit>, Place) {
        let edits = operand
            .span
            .transformed(text, self.settings.tab_width, |part| {
                convert_case(case, part)
            });
        (edits, Place::At(operand.start))
    }
}

/// `gc`: 範囲の行のコメントを付け外す編集。カーソルは範囲の頭の行と列（変えたあとの行より右なら最後の文字）
fn comment(mark: &str, operand: &Operand, text: &VimText<'_, RopeText>) -> (Vec<Edit>, Place) {
    let start = operand.start;
    if let Span::Chars(range) = &operand.span
        && range.is_empty()
    {
        return (Vec::new(), Place::At(start));
    }
    let (first, last) = operand.span.lines(text);
    let lines: Vec<String> = (first..=last).map(|line| text.line_text(line)).collect();
    let toggled = toggle_comments(&lines, mark).join("\n");
    let line = text.line(start);
    let column = start - text.line_range(line).start;
    let edit = Edit::new(text.lines_content(first, last), toggled);
    (vec![edit], Place::Bytes { line, column })
}

/// 行単位の `d` `c` の編集と、当てたあとのカーソル。`c` は最初の行の字下げを残して、その後ろから入力する。空の
/// 1 行だけなら行を消さない（編集は `None`。Neovim は空のバッファの行を消さない）
fn remove_lines(
    text: &VimText<'_, RopeText>,
    first: usize,
    last: usize,
    operator: Operator,
    landing: Landing,
) -> (Option<Edit>, Place) {
    if operator == Operator::Change {
        let indent = text.indentation(first);
        let place = Place::At(text.line_range(first).start + indent.len());
        return (
            Some(Edit::new(text.lines_content(first, last), indent)),
            place,
        );
    }
    if text.last_line() == 0 && text.line_range(0).is_empty() {
        return (None, Place::At(0));
    }
    let start = text.line_range(first).start;
    let end = text.line_range_with_newline(last).end;
    // 改行で終わらない最後の行なら、前の行の改行を消す
    let start = if end == text.line_range(last).end && start > 0 {
        start - 1
    } else {
        start
    };
    (Some(Edit::new(start..end, "")), landing.place(first))
}
