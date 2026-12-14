//! 文書の画面の検索・置換バー（バーそのものは [`crate::find_bar`]）。
//!
//! ここは、バーが返した依頼をエディタコンポーネントに当てる方法（[`FindBarOwner`]）と、バーを開く・閉じる・次を
//! 探す Action の受け口を持つ。プレビューでは描いた文字を探す（`preview/find_bar.rs`）。表表示では、一致を選んだら
//! その場所のセルへ動く。

use std::ops::Range;

use gpui_kit::base::input::Rope;
use gpui_kit::{App, Context, Window};
use zz_core::app::document::Verdict;
use zz_core::app::find::{FindEvent, FindNotice};
use zz_core::i18n::Message;
use zz_core::pattern::Direction;
use zz_core::text::RopeText;
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::editor::TextChange;
use super::notices::Shown;
use super::shared_text::SharedSource;
use crate::actions::{
    CloseFind, FindNext, FindPrevious, OpenFind, OpenReplace, UseSelectionForFind,
};
use crate::find_bar::{FindBarEffect, FindBarOwner, FindBarView, Moved, StateChange};

/// 依頼の当て方。一致を選ぶ・置き換えるときは、Vim の外で選択が変わったと取り違えて Vim に渡さない（渡すと Vim が
/// フォーカスをエディタ側へ戻し、入力欄から外れる）
impl FindBarOwner for DocumentView {
    fn find_bar(&self) -> &FindBarView {
        &self.find
    }

    /// 一致へ動いた・置き換えた（1 つ置換なら次の一致へ、なければ置き換えた文字の後ろへ。すべて置換なら最後に
    /// 置き換えた所の行へ）なら、Vim のキーで動かしたときと同じく、カーソルの上下に余白を空けて見せる
    /// （キーでもボタンでも。[`DocumentView::reveal_later`]）。バーを開いた・閉じたなら、本文の高さが次の配置で
    /// 変わる。高くなったら、最後の行より下の余分な空きを詰める（[`DocumentView::fit_after_next_layout`]。開く・
    /// 閉じるだけでは一致へ動かないので、動いたかどうかによらない）。低くなってカーソルの下の余白が欠けたら、
    /// 見せ直す（ウインドウの大きさを変えたときと同じ）
    fn run_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        // プレビューでは描いた文字を探す（`preview/find_bar.rs`）
        if self.shows_preview() {
            let verdict = self.run_find_in_preview(event, window, cx);
            self.sync_find_ruler(cx);
            return verdict;
        }
        let _span = crate::instrument::span("find.handle");
        let ran = crate::find_bar::run(self, event, window, cx);
        if let Moved::To(cursor) = ran.moved {
            Self::reveal_later(cursor, window, cx);
        }
        if ran.state == StateChange::Changed {
            self.fit_after_next_layout(cx);
        }
        self.sync_find_ruler(cx);
        cx.notify();
        ran.verdict
    }

    /// テキストと選択はエディタコンポーネントから読む。全体を 1 つの文字列で探すときは、タブの写しと今の版から
    /// 版の写しを借りる
    fn handle_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<FindBarEffect> {
        let (rope, selection) = {
            let state = self.editor.read(cx);
            (state.text().clone(), state.selected_range())
        };
        let source = SharedSource::new(&rope, &self.text_copy, self.document.generation());
        self.find
            .handle(event, &source, &rope, selection, window, cx)
    }

    fn find_text(&self, cx: &App) -> Rope {
        self.editor.read(cx).text().clone()
    }

    /// Vim の Visual モードから使ったなら、Visual モードの選択は捨てて Normal モードへ（一致を選ぶ。残すと、見えて
    /// いない Visual モードの選択にキーが効く。Insert モードの `Ctrl-O` から入った Visual モードなら Insert モードへ）。
    /// 表表示なら、見つかった場所のセルへ動く
    fn select_found(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_vim().is_some() {
            self.drop_visual_outside_vim(|vim, text| vim.drop_visual(text), cx);
        }
        self.select(range, cx);
        self.expect_current_selection(cx);
        self.table_follow_editor(window, cx);
    }

    /// Vim の Insert・置換モードで打っている途中なら、置き換えは打った分とも、あとで打つ分とも別の段
    fn replace_found(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let change = TextChange::Replace { range, text };
        let verdict = self.change_text_outside_vim(change, window, cx);
        if verdict == Verdict::Allow {
            self.expect_replaced_selection(cx);
        }
        verdict
    }

    fn focus_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_focus(window, cx);
    }

    fn show_find_notice(&mut self, notice: &FindNotice, _: &mut Context<Self>) {
        self.show_notice(notice);
    }
}

impl DocumentView {
    /// 検索バーに起きたことを渡し、返った依頼（選択・置き換え・フォーカス・知らせ）を当てる
    /// （[`FindBarOwner::run_find`]）
    pub(super) fn send_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _verdict = self.run_find(event, window, cx);
    }

    /// 置き換えで動いたエディタの選択（置き換えた文字の後ろ）を、検索が置いたものとして覚える。
    ///
    /// 次の一致があれば、続く依頼がそれを選び直す。最後の一致だったときは続かないので、この選択が残る。覚えないと
    /// Vim の外で変わったと取り違えて Vim に知らせ、Vim がフォーカスを本文へ戻す（置換欄から外れ、続けて打てない）。
    /// 知らせない代わりに、知らせたときに Vim が置くのと同じ所へ、ここで直す（[`Self::check_selection`] と同じく、
    /// 表表示・Vim を使わないとき・Insert モードでは直さない）: Visual モードを抜け、改行で終わるテキストの後ろの
    /// 空の行には入らず、Normal モードで置ける所（行末なら行の最後の文字）へ（Insert モードの `Ctrl-O` から入った
    /// Visual モードなら、Insert モードへ戻るので直さない）
    fn expect_replaced_selection(&mut self, cx: &mut Context<Self>) {
        if self.vim_places_cursor() {
            self.drop_visual_outside_vim(|vim, text| vim.drop_visual(text), cx);
            if self.vim.mode() == ModeKind::Normal {
                let (start, placed) = {
                    let state = self.editor.read(cx);
                    let text = RopeText(state.text());
                    let start = state.selected_range().start;
                    let off_trailing = self.vim.machine.off_trailing_line(&text, start);
                    (start, zz_core::vim::clamp_normal(&text, off_trailing))
                };
                if placed != start {
                    self.place_cursor(placed, cx);
                }
            }
        }
        self.expect_current_selection(cx);
    }

    /// バーを開いて、検索欄にフォーカスする
    pub(super) fn open_find(&mut self, _: &OpenFind, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(window, cx);
    }

    /// 置換は検索の別名: 同じバーを開いて、検索欄にフォーカスする（置換欄はいつも見えていて、Tab で移る）
    pub(super) fn open_replace(
        &mut self,
        _: &OpenReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_bar(window, cx);
    }

    /// バーを開いて検索欄にフォーカスする（プレビューでも開き、描いた文字を探す）
    fn open_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Show, window, cx);
    }

    /// バーを Vim の `/` のように開く（プレビューの `/`）: 検索欄の Enter で一致へ移ったら閉じて、本文に戻る
    /// （あとは `n` `N` で一致を送る）。ほかは [`Self::open_bar`] と同じ
    pub(super) fn open_bar_as_vim_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::ShowAsVimSearch, window, cx);
    }

    /// プレビューで見せているなら、次の同じ語を選ばずにテキストに戻る道を知らせる（下に隠したエディタの
    /// 選択を黙って動かさない）。知らせたら true。`q` でタブが閉じる使い捨てのタブ（キーの一覧）では、切り替えの
    /// コマンドを案内する
    pub(super) fn refuses_find_in_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.shows_preview() {
            return false;
        }
        let notice = if self.is_disposable() {
            Message::new("Find works in the text: use Toggle Markdown Preview to leave the preview")
        } else {
            Message::new("Find works in the text: press q to leave the preview")
        };
        self.show_notice(Shown::error(&notice));
        cx.notify();
        true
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

    pub(super) fn use_selection_for_find(
        &mut self,
        _: &UseSelectionForFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::UseSelection, window, cx);
        self.find.fill_pattern(window, cx);
    }
}
