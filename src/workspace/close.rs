//! タブを閉じる前の確認。
//!
//! 失うもの（未保存の変更・スクラッチパッドの中身）があれば確かめてから、タブの状態機械に
//! `TabsEvent::Close` を送る。どのタブが対象かは `zz-core` の [`tab_queries`] が決める。

use gpui_kit::{Context, PromptLevel, Window};
use zz_core::app::document::{CloseCheck, Loss};
use zz_core::app::tab_queries::{self, Others};
use zz_core::app::tabs::{CloseMode, DocumentId, Pin, TabsEvent};

use super::Workspace;
use crate::i18n::{t, tf};

impl Workspace {
    /// タブを閉じる。失うものがあれば確かめる。ピン留めしたタブは閉じない
    pub(super) fn request_close(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hosted) = self.panes.get(&id) else {
            return;
        };
        if tab_queries::pin_of(self.tabs.tabs(), id) == Pin::Pinned {
            return;
        }
        let loss = match hosted.close_check(cx) {
            CloseCheck::Close => {
                self.close_all(vec![id], window, cx);
                return;
            }
            CloseCheck::Confirm(loss) => loss,
        };
        let detail = match loss {
            Loss::UnsavedChanges => t("Unsaved changes will be lost."),
            Loss::ScratchContent => t("The contents of this scratchpad will be lost."),
        };
        let title = tf!("Close \"{}\"?", hosted.title(cx));
        Self::confirm_then_close(vec![id], &title, detail, window, cx);
    }

    /// 選んでいるタブ以外（か、それより右）の、ピン留めしていないタブを閉じる
    pub(super) fn close_others(
        &mut self,
        scope: Others,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = tab_queries::closable_others(self.tabs.tabs(), self.tabs.selected(), scope);
        self.close_many(ids, window, cx);
    }

    /// ピン留めしていないタブをすべて閉じる（Vim の `:qa`）
    pub(super) fn close_unpinned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = tab_queries::unpinned(self.tabs.tabs());
        self.close_many(ids, window, cx);
    }

    /// まとめて閉じる。失うものがあるタブがあれば、1 回だけ確かめる
    fn close_many(&mut self, ids: Vec<DocumentId>, window: &mut Window, cx: &mut Context<Self>) {
        let (confirm, close): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| {
            self.panes
                .get(id)
                .is_some_and(|hosted| matches!(hosted.close_check(cx), CloseCheck::Confirm(_)))
        });
        self.close_all(close, window, cx);
        match confirm.as_slice() {
            [] => {}
            // 1 つだけなら、そのタブを閉じるときと同じく名前と失うものを出す（「1 tabs」と出さない）
            [id] => self.request_close(*id, window, cx),
            _ => {
                let title = tf!("{} tabs have unsaved changes. Close them?", confirm.len());
                let detail = t("Unsaved changes and scratchpad contents will be lost.");
                Self::confirm_then_close(confirm, &title, detail, window, cx);
            }
        }
    }

    /// 確かめて、「閉じる」が選ばれたら閉じる
    fn confirm_then_close(
        ids: Vec<DocumentId>,
        title: &str,
        detail: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = window.prompt(
            PromptLevel::Warning,
            title,
            Some(detail),
            &[t("Close"), t("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| this.close_all(ids, window, cx));
            }
        })
        .detach();
    }

    /// 確かめずに閉じる（確かめ終わったもの）
    fn close_all(&mut self, ids: Vec<DocumentId>, window: &mut Window, cx: &mut Context<Self>) {
        for id in ids {
            self.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
        }
    }
}
