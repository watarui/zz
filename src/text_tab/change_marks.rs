//! 変更箇所の印からの操作: 行番号の左の帯の印を押す（その変更の差分を開く）と、パレットの「次の変更」「前の変更」
//! 「この変更を戻す」を受ける。
//!
//! 印を押したことは本文の画面が伝え（`PaneEvent::MarkPressed`）、印と同じ相手と比べる差分のタブはウインドウに
//! 開いてもらう（[`TextTabEvent::CompareAt`]）。
//!
//! パレットの「次の変更」「前の変更」「この変更を戻す」は、ファイルのタブではまだ使えない。黙って何もしない形にせず、
//! まだ使えないと知らせる。差分の一覧の「次の変更」「前の変更」は、差分のタブ（`DiffView`）が一覧の変更の間を動く
//! ので、外へ回す。

use gpui_kit::{Context, Div, InteractiveElement as _};
use zz_core::app::change_marks::MarkPress;

use super::{TextTab, TextTabEvent};
use crate::actions::{NextDiffChange, PreviousDiffChange, RevertChange};
use crate::registry::Compare;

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

    /// 押した印と同じ相手の差分のタブを、その変更の行で開くようウインドウに頼む（このタブのカーソル・選択・モードは
    /// 動かさない）
    pub(super) fn open_change_diff(press: MarkPress, cx: &mut Context<Self>) {
        log::debug!(
            "change_marks.pressed line={} with={}",
            press.line,
            press.source.name()
        );
        cx.emit(TextTabEvent::CompareAt {
            with: Compare::from(press.source),
            line: press.line,
        });
    }
}
