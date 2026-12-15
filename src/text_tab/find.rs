//! 検索・置換バー（[`crate::find_bar`]。文書の画面と同じバー）を本文の上に出し、バーが返した依頼を Core の画面の
//! ないエディタに当てる。一致を選ぶ（`HeadlessEditor::select_match`）・置き換える（`replace_match`）は、どちらも
//! Vim には選択が変わったと知らせない（Visual モードは捨て、Normal モードのカーソルは一致の頭）。一致へ動いたら、
//! 一致の頭が見えるようにスクロールする（一致が画面より長くても、頭を見せる）。
//!
//! 一致の塗りは、バーを開いている間はバーの一致で、Vim の検索は塗らない。閉じていれば Vim の検索（Vim を使う
//! ときだけ）。文書の画面と同じ。ルーラーには、バーが数えたファイル全体の一致（近いものをまとめた範囲）を出す。
//! 数え直しを待っている間は前のまま、閉じたら消す。
//!
//! テキストが変わったら（[`TextEdited`]）、バーを開いていれば数え直す。数えるのは裏で、上限と、大きいテキストで
//! 数え始めるまで待つ時間は文書の画面と同じ（[`crate::find_bar`]）。

use std::ops::Range;

use gpui_kit::base::input::Rope;
use gpui_kit::{App, Context, Window};
use zz_core::app::document::Verdict;
use zz_core::app::find::{FindEvent, FindNotice, VimSearchStep};
use zz_core::config::KeyStyle;
use zz_core::pattern::Direction;
use zz_core::vim::Taken;

use super::TextTab;
use crate::actions::{
    CloseFind, FindNext, FindPrevious, OpenFind, OpenReplace, UseSelectionForFind,
};
use crate::find_bar::{FindBarEffect, FindBarOwner, FindBarView, Moved, RulerMatches, StateChange};
use crate::notices::Shown;
use crate::text_pane::{PaintedMatches, TextPane};

/// テキストのタブのテキストが変わった（自分で受けて、開いている検索バーに数え直してもらう。テキストを変える入口に
/// ウインドウを渡さないものがあるので、変わったことだけを知らせ、受けたときにウインドウをもらう）
pub(super) struct TextEdited;

impl FindBarOwner for TextTab {
    fn find_bar(&self) -> &FindBarView {
        &self.find
    }

    fn run_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let _span = crate::instrument::span("find.handle");
        // プレビューの間は、描いた文字を探す
        if self.shows_preview() {
            return self.run_find_in_preview(event, window, cx);
        }
        self.prepare(cx);
        let ran = crate::find_bar::run(self, event, window, cx);
        if let Moved::To(cursor) = ran.moved {
            self.pane.update(cx, |pane, cx| match cursor {
                Some(at) => pane.reveal(at, cx),
                None => pane.reveal_cursor(cx),
            });
        }
        // 開いた・閉じたら、本文の画面の高さが次に描くときに変わる。高くなったら、最後の行より下の余分な空きを詰める
        // （低くなってカーソルの下の余白が欠けたら、ウインドウを低くしたときと同じく、本文の画面が見せ直す）。表を
        // 出している間は、本文の画面を描かない
        if ran.state == StateChange::Changed && !self.shows_table() {
            self.pane.update(cx, TextPane::fit_after_resize);
        }
        // 開いた・閉じたら、塗る一致が替わる（開いた・閉じただけでは選択は変わらない）
        self.show_selections(cx);
        self.sync_find_ruler(cx);
        cx.notify();
        ran.verdict
    }

    fn handle_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<FindBarEffect> {
        let rope = self.editor.text().rope().clone();
        let selection = self.editor.selection();
        self.find
            .handle(event, self.editor.text(), &rope, selection, window, cx)
    }

    fn find_text(&self, _: &App) -> Rope {
        self.editor.text().rope().clone()
    }

    fn select_found(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let requests = self.editor.select_match(range);
        self.show_changes(cx);
        self.run_requests(requests, window, cx);
        // 表を出していれば、一致のセルへ動く
        crate::table_pane::table_follow_editor(self, window, cx);
    }

    fn replace_found(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let pressed = self.editor.replace_match(range, text);
        if pressed.taken == Taken::Blocked {
            let notice = self.document.blocked_edit_notice();
            self.set_notice(Shown::of(&notice));
            return Verdict::Block;
        }
        self.show_changes(cx);
        self.run_requests(pressed.requests, window, cx);
        Verdict::Allow
    }

    fn focus_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_body(window, cx);
    }

    fn show_find_notice(&mut self, notice: &FindNotice, _: &mut Context<Self>) {
        self.set_notice(Shown::of(notice));
    }

    fn vim_search(&mut self, step: VimSearchStep, window: &mut Window, cx: &mut Context<Self>) {
        self.vim_search_step(step, window, cx);
    }
}

impl TextTab {
    /// 検索バーに起きたことを渡し、返った依頼を当てる（[`FindBarOwner::run_find`]）
    pub(super) fn send_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _verdict = self.run_find(event, window, cx);
    }

    /// 本文に塗る一致: バーを開いていればバーの一致、閉じていれば Vim の検索（Vim を使わないとき・`:noh` のあと・
    /// まだ探していないなら塗らない）。バーの選んでいる一致は、今の選択にそろえてから読む
    pub(super) fn painted_matches(&mut self) -> Option<PaintedMatches> {
        // プレビューの間は、下に隠した本文に塗らない（バーの一致は描いた文字の位置）
        if self.shows_preview() {
            return None;
        }
        if self.find.is_open() {
            self.find
                .selection_changed(self.editor.text(), self.editor.selection());
            return self.find.highlight().map(PaintedMatches::FindBar);
        }
        match self.editor.key_style() {
            KeyStyle::Vim => self
                .editor
                .vim()
                .search_highlight()
                .map(PaintedMatches::Vim),
            KeyStyle::Plain => None,
        }
    }

    /// ルーラーの一致のマークを、バーの今の状態にそろえる。閉じていれば消し、数え直しを待っている間は触らない
    pub(super) fn sync_find_ruler(&mut self, cx: &mut Context<Self>) {
        match self.find.ruler_matches() {
            RulerMatches::Hidden => {
                self.pane
                    .update(cx, |pane, cx| pane.show_ruler_matches(&[], cx));
            }
            RulerMatches::Waiting => {}
            // 今のマークと同じなら出し直さない
            RulerMatches::Counted(groups) => {
                let shown = self
                    .pane
                    .update(cx, |pane, cx| pane.show_ruler_matches(groups, cx));
                if shown {
                    log::debug!("find_bar.ruler marks={}", groups.len());
                }
            }
        }
    }

    /// テキストが変わった（[`TextEdited`]）: 表を出していれば索引を作り直してもらい、バーを開いていれば数え直して
    /// もらう
    pub(super) fn text_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::table_pane::table_text_changed(self, window, cx);
        if self.find.is_open() {
            self.send_find(FindEvent::TextChanged, window, cx);
        }
    }

    /// バーを開いて、検索欄にフォーカスする
    pub(super) fn open_find(&mut self, _: &OpenFind, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Show, window, cx);
    }

    /// 置換は検索の別名: 同じバーを開いて、検索欄にフォーカスする（置換欄はいつも見えていて、Tab で移る）
    pub(super) fn open_replace(
        &mut self,
        _: &OpenReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Show, window, cx);
    }

    /// Esc: バーを閉じる
    pub(super) fn close_find(
        &mut self,
        _: &CloseFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Hide, window, cx);
    }

    pub(super) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Next(Direction::Forward), window, cx);
    }

    pub(super) fn find_previous(
        &mut self,
        _: &FindPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Next(Direction::Backward), window, cx);
    }

    /// 選択を検索語にする（バーは開かない。開いていれば、検索欄にも入れる）
    pub(super) fn use_selection_for_find(
        &mut self,
        _: &UseSelectionForFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::UseSelection, window, cx);
        self.find.fill_pattern(window, cx);
    }

    /// 本文の上に出す検索バー（閉じていれば `None`）
    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        self.find.render(cx)
    }
}

/// テストが読む、検索バー
#[cfg(test)]
impl TextTab {
    pub(crate) fn find(&self) -> &FindBarView {
        &self.find
    }
}
