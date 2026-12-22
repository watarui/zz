//! 変更箇所の印からの操作: 行番号の左の帯の印を押す（その変更の差分を開く）・印を右クリックする（その変更の差分を
//! 開く・その変更を戻すのメニュー）・次の変更と前の変更へ動く（Vim の `]c` `[c` と、パレットの「次の変更」
//! 「前の変更」）・カーソルの行の変更を戻す（パレットの「この変更を戻す」）を受ける。
//!
//! 印を押したことは本文の画面が伝え（`PaneEvent::MarkPressed`・`PaneEvent::MarkMenu`）、印と同じ相手と比べる差分の
//! タブはウインドウに開いてもらう（[`TextTabEvent::CompareAt`]）。印のメニューの並びは
//! `body_menu::change_mark_entries`。メニューの項目（`OpenDiffHere`・`RevertChangeHere`）は押した行と半分を持ち、
//! 選んだときに本文の画面が出している印から引き直す（印がなくなっていれば何もしない）。
//!
//! 次・前の変更の行き先は、本文の画面が出している印の始まりの行（[`crate::text_pane::TextPane::change_starts`]）。
//! Vim のキーを渡す前に Core の画面のないエディタへ渡す（[`TextTab::sync_change_starts`]）。表・プレビューの間は
//! 動かない（本文が隠れている）。差分の一覧は、作ったときに渡した一覧の変更の始まりのまま（パレットの「次の変更」
//! 「前の変更」は、差分のタブ（`DiffView`）が一覧の変更の間を動くので、外へ回す）。
//!
//! 「この変更を戻す」は、印の変更を比べる相手の中身に戻す（確かめない。元に戻す 1 回で戻る）。置き換えは本文の画面が
//! 出している印から作り（[`crate::text_pane::TextPane::restoration`]）、当てるのは Core の画面のないエディタ
//! （`Editor::restore`）。
//!
//! 保存していない変更を残して戻したタブは、比べる相手の保存済みの中身がディスクにしかない。本文の画面が頼んだら
//! （`PaneEvent::ReadSaved`）、ディスクから読んで返す（[`TextTab::read_saved`]）。HEAD の中身を読むのは `git`。

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Context, Div, InteractiveElement as _, Pixels, Point, Window};
use zz_core::app::change_marks::{MarkPress, MarkTarget, Restoration};
use zz_core::i18n::Message;
use zz_core::pattern::Direction;
use zz_core::text::{RopeText, TextSource as _};
use zz_core::vim::editor::{RestoredCursor, Taken};

use super::git::Unreadable;
use super::{TextTab, TextTabEvent};
use crate::actions::{
    NextDiffChange, OpenDiffHere, PreviousDiffChange, RevertChange, RevertChangeHere,
};
use crate::host::ReadAs;
use crate::notices::Shown;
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
            .on_action(cx.listener(|this, _: &RevertChange, window, cx| {
                let line = this.cursor_row(cx);
                let target = MarkTarget::CursorLine(line);
                this.revert_mark(target, RestoredCursor::LineStart, window, cx);
            }))
            .on_action(cx.listener(Self::open_diff_here))
            .on_action(cx.listener(|this, action: &RevertChangeHere, window, cx| {
                let (row, half) = (action.row, action.half);
                let target = MarkTarget::Pressed { row, half };
                this.revert_mark(target, RestoredCursor::Kept, window, cx);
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
            self.text_view
                .pane()
                .update(cx, |pane, _| pane.change_starts())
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

    /// `target` の印の変更を、比べる相手の中身に戻す（カーソルは `cursor`）。本文がファイルのテキストでなければ
    /// （表・プレビュー・差分の一覧）何もしない。テキストを変える操作を止めているなら（読み取り専用など）止めて
    /// 知らせる。カーソルの行に印がなければ知らせる（押した印がなくなっていたときは知らせない）
    fn revert_mark(
        &mut self,
        target: MarkTarget,
        cursor: RestoredCursor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows_marked_text() {
            return;
        }
        self.notices.clear();
        if self.document.blocks_edits() {
            self.notice_edit_blocked();
            cx.notify();
            return;
        }
        let Some(Restoration { range, text }) = self.text_view.pane().read(cx).restoration(target)
        else {
            log::debug!("change_marks.revert_refused reason=no_mark");
            if matches!(target, MarkTarget::CursorLine(_)) {
                let message = Message::new("No change on the cursor line");
                self.set_notice(Shown::info(&message));
                cx.notify();
            }
            return;
        };
        let (bytes_out, bytes_in) = (range.len(), text.len());
        self.prepare(cx);
        let pressed = self.editor.restore(range, &text, cursor);
        let reverted = pressed.taken == Taken::Editor;
        self.finish(pressed, window, cx);
        if reverted {
            log::debug!("change_marks.reverted bytes_out={bytes_out} bytes_in={bytes_in}");
        }
    }

    /// 印を右クリックした: 押した印の差分を開く・押した印の変更を戻すのメニューを、押した所に出す（読み取り専用の
    /// タブでは、戻すを選べない）
    pub(super) fn show_mark_menu(
        &self,
        press: MarkPress,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows_marked_text() {
            return;
        }
        log::debug!("change_marks.menu line={}", press.line);
        let entries =
            crate::body_menu::change_mark_entries(press.row, press.half, self.is_read_only());
        crate::menu_parts::native(NativeMenu::new(), entries).show(position, window, cx);
    }

    /// 印のメニューで、押した印の差分を開く（選んだときの印から引き直す。印がなくなっていれば何もしない）
    fn open_diff_here(&mut self, action: &OpenDiffHere, _: &mut Window, cx: &mut Context<Self>) {
        if !self.shows_marked_text() {
            return;
        }
        match self
            .text_view
            .pane()
            .read(cx)
            .mark_press(action.row, action.half)
        {
            Some(press) => Self::open_change_diff(press, cx),
            None => log::debug!("change_marks.open_refused reason=no_mark"),
        }
    }

    /// 本文の画面が、変更箇所の印の比べる相手（ディスクの保存済みの中身）を頼んだ（番号 `ticket`）: I/O ワーカーで、
    /// タブの文字コードで読み（読めなければ判別する）、返す。読めなかったときは、知らせを
    /// 出さずに印を出さない。前に頼まれた読みの結果は、本文の画面が番号を見て捨てる
    pub(super) fn read_saved(&mut self, ticket: u64, window: &mut Window, cx: &mut Context<Self>) {
        let encoding = self.document.encoding();
        let reading = self
            .document
            .path()
            .map(|path| self.host.read_file(path, ReadAs::Like(encoding)));
        cx.spawn_in(window, async move |this, cx| {
            let read = match reading {
                None => Err(Unreadable::NoFile),
                Some(reading) => match reading.await.file {
                    // Rope を作るのは中身の長さに比例するので、画面のスレッドでしない
                    Ok(file) => Ok(cx
                        .background_executor()
                        .spawn(async move { RopeText::new(&file.text) })
                        .await),
                    Err(error) => Err(Unreadable::from(error)),
                },
            };
            let _ = this.update(cx, |this, cx| {
                let saved = match read {
                    Ok(text) => {
                        log::debug!("change_marks.base_read source=saved bytes={}", text.len());
                        Some(text)
                    }
                    Err(reason) => {
                        log::warn!(
                            "change_marks.base_unreadable source=saved reason={}",
                            reason.name()
                        );
                        None
                    }
                };
                this.text_view
                    .pane()
                    .update(cx, |pane, cx| pane.base_read(ticket, saved, cx));
            });
        })
        .detach();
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
