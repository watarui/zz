//! Visual モード: 入る・種類を替える・端を入れ替える（`o` `O`）・選び直す（`gv`）

use super::command::{
    BlockReach, CommandKind, CommandLineKind, Count, Motion, Operation, SwapEnds, Target,
    VisualKind,
};
use super::motion::{Moved, Mover, Reach, Screen};
use super::state::{Mode, SelectionSize, SizeRight, Vim, Visual};
use super::step::{Place, Step};
use super::text::block::corner_columns;
use super::text::{DisplayColumn, VimText};
use crate::text::RopeText;

impl Vim {
    /// `v` `V` `Ctrl-V`: Normal なら Visual に入り、Visual なら同じ種類で抜け、違う種類に替える
    pub(super) fn toggle_visual(&self, kind: VisualKind, text: &VimText<'_, RopeText>) -> Step {
        let mut step = Step::stay(self);
        match self.mode {
            Mode::Normal | Mode::Typing(_) | Mode::CommandLine(_) => {
                step.mode = Mode::Visual(Visual {
                    kind,
                    anchor: self.cursor,
                });
            }
            Mode::Visual(visual) if visual.kind == kind => step.leave_visual(self, text),
            Mode::Visual(visual) => step.mode = Mode::Visual(Visual { kind, ..visual }),
        }
        step
    }

    /// 回数付きの `v` `V` `Ctrl-V`: 最後にオペレータを当てた選択の種類と大きさに、回数を掛けて選ぶ（種類は打った
    /// キーによらない。Neovim と同じ）。まだ当てていなければ、`kind` で回数の文字か行を選ぶ
    pub(super) fn sized_visual(
        &self,
        kind: VisualKind,
        count: Count,
        text: &VimText<'_, RopeText>,
        screen: Screen<'_>,
    ) -> Step {
        let mut step = Step::stay(self);
        let anchor = self.cursor;
        let visual = |kind| Mode::Visual(Visual { kind, anchor });
        let Some(size) = self.memory.last_size else {
            step.mode = visual(kind);
            let motion = match kind {
                VisualKind::Line => Motion::Down,
                VisualKind::Char | VisualKind::Block => Motion::Right,
            };
            if let Some(more) = Count::new(count.get() - 1)
                && let Moved::To(Reach { to, column, .. }) | Moved::Partly { to, column } = self
                    .moving(text, screen, Mover::Visual)
                    .resolve(motion, anchor, Some(more))
            {
                step.place = Place::At(to);
                step.column = column.kept(self.kept_column(text));
            }
            return step;
        };
        step.mode = visual(size.kind);
        let first = text.line(anchor);
        let line = match (size.kind, size.lines) {
            (VisualKind::Char, 1) => first,
            (_, lines) => (first + lines * count.get() - 1).min(text.last_line()),
        };
        let from = text.cursor_display_column(anchor, self.settings.tab_width);
        let column = match (size.kind, size.right) {
            (_, SizeRight::LineEnd) => DisplayColumn::End,
            (VisualKind::Line, _) => DisplayColumn::At(from),
            (_, SizeRight::Width(width)) => {
                DisplayColumn::At((from + width * count.get()).saturating_sub(1))
            }
            (_, SizeRight::Column(column)) => DisplayColumn::At(column),
        };
        step.place = Place::Column { line, column };
        step.column =
            (column == DisplayColumn::End || size.kind == VisualKind::Block).then_some(column);
        step
    }

    /// コマンド `kind` がオペレータとして当たる今の選択の大きさ（Visual でないか、選択に当てるコマンドでなければ
    /// `None`）。文字単位の選択を行単位に直して当てるもの（`Y` など）は、行単位の大きさ
    pub(super) fn acted_size(
        &self,
        command: CommandKind,
        text: &VimText<'_, RopeText>,
    ) -> Option<SelectionSize> {
        let visual = self.visual()?;
        // `:` も、Neovim はオペレータとして当てる
        let operates = matches!(
            command,
            CommandKind::Operate(_) | CommandKind::CommandLine(CommandLineKind::Ex, _)
        );
        if !(operates || command.repeats() || command.enters_typing()) {
            return None;
        }
        let reach = match command {
            CommandKind::Operate(Operation {
                target: Target::SelectedLines(reach),
                ..
            }) => Some(reach),
            _ => None,
        };
        let kind = match (visual.kind, reach) {
            (VisualKind::Char, Some(_)) => VisualKind::Line,
            (kind, _) => kind,
        };
        let to_line_end = self.column == Some(DisplayColumn::End)
            || (kind == VisualKind::Block && reach == Some(BlockReach::ToLineEnd));
        let (first, last) = self.selected_lines(text, visual);
        let tab_width = self.settings.tab_width;
        let right = if to_line_end {
            SizeRight::LineEnd
        } else if kind == VisualKind::Char && first < last {
            let end = visual.anchor.max(self.cursor);
            SizeRight::Column(corner_columns(text, end, end, tab_width).1)
        } else {
            let (left, right) = corner_columns(text, visual.anchor, self.cursor, tab_width);
            SizeRight::Width(right - left + 1)
        };
        Some(SelectionSize {
            kind,
            lines: last - first + 1,
            right,
        })
    }

    /// `o`: 両端を入れ替える。矩形の `O`: 同じ行のまま、左右の端を入れ替える
    pub(super) fn swap_ends(&self, swap: SwapEnds, text: &VimText<'_, RopeText>) -> Step {
        let mut step = Step::stay(self);
        let Mode::Visual(visual) = self.mode else {
            return step;
        };
        let (anchor, head) = match swap {
            SwapEnds::Opposite => (self.cursor, visual.anchor),
            SwapEnds::SameLine => {
                let tab_width = self.settings.tab_width;
                // `$` で行末まで選んでいても、両端の文字の列で入れ替える
                let (left, right) = corner_columns(text, visual.anchor, self.cursor, tab_width);
                let at = |offset: usize, column: usize| {
                    text.display_offset(text.line(offset), DisplayColumn::At(column), tab_width)
                };
                // 動く側の端が右の列にあれば左の列へ、左にあれば右へ
                let head_left = text.display_column(self.cursor, tab_width) <= left;
                let (head_column, anchor_column) = if head_left {
                    (right, left)
                } else {
                    (left, right)
                };
                // 動く側の端が短い行にあって動けないなら、逆に割り当てる（矩形は変わらない。Neovim と同じ）
                if at(self.cursor, head_column) == self.cursor {
                    (
                        at(visual.anchor, head_column),
                        at(self.cursor, anchor_column),
                    )
                } else {
                    (
                        at(visual.anchor, anchor_column),
                        at(self.cursor, head_column),
                    )
                }
            }
        };
        step.mode = Mode::Visual(Visual { anchor, ..visual });
        step.place = Place::At(head);
        step.column = None;
        step
    }

    /// `gv`: 最後に抜けた Visual の選択を選び直す。Visual の中なら、今の選択と入れ替える（抜けるときに今の選択を
    /// 覚えるので、次の `gv` で戻る。Neovim と同じ）。選択を覚えていなければ失敗
    pub(super) fn reselect(&self, text: &VimText<'_, RopeText>) -> Step {
        let Some(last) = self.memory.last_visual else {
            return Step::failed(self);
        };
        let mut step = Step::stay(self);
        step.leave_visual(self, text);
        step.mode = Mode::Visual(Visual {
            kind: last.kind,
            anchor: last.anchor.offset(text),
        });
        step.place = Place::At(last.head.offset(text));
        step.column = last.column;
        step
    }
}
