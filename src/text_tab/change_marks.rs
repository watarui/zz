//! 変更箇所の印からの操作: 行番号の左の帯の印を押す（その変更の差分を開く）・次の変更と前の変更へ動く（Vim の
//! `]c` `[c` と、パレットの「次の変更」「前の変更」）と、パレットの「この変更を戻す」を受ける。
//!
//! 印を押したことは本文の画面が伝え（`PaneEvent::MarkPressed`）、印と同じ相手と比べる差分のタブはウインドウに
//! 開いてもらう（[`TextTabEvent::CompareAt`]）。
//!
//! 次・前の変更の行き先は、本文の画面が出している印の始まりの行（[`crate::text_pane::TextPane::change_starts`]）。
//! Vim のキーを渡す前に Core の画面のないエディタへ渡す（[`TextTab::sync_change_starts`]）。表・プレビューの間は
//! 動かない（本文が隠れている）。差分の一覧は、作ったときに渡した一覧の変更の始まりのまま（パレットの「次の変更」
//! 「前の変更」は、差分のタブ（`DiffView`）が一覧の変更の間を動くので、外へ回す）。
//!
//! パレットの「この変更を戻す」は、ファイルのタブではまだ使えない。黙って何もしない形にせず、まだ使えないと知らせる。

use gpui_kit::{Context, Div, InteractiveElement as _, Window};
use zz_core::app::change_marks::MarkPress;
use zz_core::pattern::Direction;

use super::{TextTab, TextTabEvent};
use crate::actions::{NextDiffChange, PreviousDiffChange, RevertChange};
use crate::registry::Compare;

impl TextTab {
    /// 変更箇所の印からの操作を受ける
    pub(super) fn with_change_mark_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &NextDiffChange, window, cx| {
                this.move_between_changes(Direction::Forward, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousDiffChange, window, cx| {
                this.move_between_changes(Direction::Backward, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevertChange, _, cx| {
                this.tell_unavailable("Revert This Change", cx);
            }))
    }

    /// 本文がファイルのテキストか（表・プレビュー・差分の一覧では、印からの操作をしない）
    fn shows_marked_text(&self) -> bool {
        !self.is_diff_listing() && !self.shows_table() && !self.shows_preview()
    }

    /// Vim の `]c` `[c` の行き先を、Core の画面のないエディタに渡す: ファイルのタブは、本文の画面が出している印の
    /// 始まりの行（表・プレビューの間は空）。差分の一覧は、作ったときに渡した一覧の変更の始まりのまま
    pub(super) fn sync_change_starts(&mut self, cx: &mut Context<Self>) {
        if self.is_diff_listing() {
            return;
        }
        let starts = if self.shows_marked_text() {
            self.pane.update(cx, |pane, _| pane.change_starts())
        } else {
            Vec::new()
        };
        self.editor.set_change_starts(starts);
    }

    /// 次 / 前の変更へ（パレット・メニュー。Vim の `]c` `[c` と同じ行へ。尽きたら動かない）: 差分の一覧なら外
    /// （差分のタブ）へ回す。表・プレビューの間は動かない
    fn move_between_changes(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_diff_listing() {
            cx.propagate();
            return;
        }
        if !self.shows_marked_text() {
            return;
        }
        self.sync_change_starts(cx);
        self.jump_to_change(direction, window, cx);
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
