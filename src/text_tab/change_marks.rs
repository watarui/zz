//! 変更箇所の印からの操作（パレットの「次の変更」「前の変更」「この変更を戻す」）を受ける。
//!
//! ファイルのタブでは、まだ使えない。黙って何もしない形にせず、まだ使えないと知らせる。差分の一覧の「次の変更」
//! 「前の変更」は、差分のタブ（`DiffView`）が一覧の変更の間を動くので、外へ回す。

use gpui_kit::{Context, Div, InteractiveElement as _};

use super::TextTab;
use crate::actions::{NextDiffChange, PreviousDiffChange, RevertChange};

impl TextTab {
    /// 変更箇所の印からの操作を受ける
    pub(super) fn with_change_mark_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &NextDiffChange, _, cx| {
                this.move_between_changes("Next Change", cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousDiffChange, _, cx| {
                this.move_between_changes("Previous Change", cx);
            }))
            .on_action(cx.listener(|this, _: &RevertChange, _, cx| {
                this.tell_unavailable("Revert This Change", cx);
            }))
    }

    /// 変更の間を動く操作（`command` はパレットの名前）: 差分の一覧なら外（差分のタブ）へ回し、ファイルのタブなら
    /// まだ使えないと知らせる
    fn move_between_changes(&mut self, command: &str, cx: &mut Context<Self>) {
        if self.is_diff_listing() {
            cx.propagate();
            return;
        }
        self.tell_unavailable(command, cx);
    }
}
