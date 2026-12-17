//! Visual モード: 入る・種類を替える・端を入れ替える（`o` `O`）・選び直す（`gv`）

use super::command::{SwapEnds, VisualKind};
use super::state::{Mode, Vim, Visual};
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
