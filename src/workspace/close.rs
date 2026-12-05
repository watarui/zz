//! タブを閉じる前の確認。
//!
//! 失うもの（未保存の変更・スクラッチパッドの中身）があれば確かめてから、タブの状態機械に
//! `TabsEvent::Close` を送る。どのタブが対象かは `zz-core` の [`tab_queries`] が決める。
//!
//! まとめて閉じるときは、確かめなくてよいタブを先に閉じ、確かめるタブは答えを待ってから閉じる。
//! 閉じる時が前後しても、開き直す順（閉じたタブの一覧）はタブの並びの右からにそろえる。

use std::path::PathBuf;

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
        self.request_close_among(id, Vec::new(), window, cx);
    }

    /// タブを 1 つ閉じる。`order` は、まとめて閉じるうちの 1 つのときの、閉じたあとに開き直す順をそろえる並び
    /// （[`Self::close_all`]）
    fn request_close_among(
        &mut self,
        id: DocumentId,
        order: Vec<PathBuf>,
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
                self.close_all(vec![id], &order, window, cx);
                return;
            }
            CloseCheck::Confirm(loss) => loss,
        };
        let detail = match loss {
            Loss::UnsavedChanges => t("Unsaved changes will be lost."),
            Loss::ScratchContent => t("The contents of this scratchpad will be lost."),
        };
        let title = tf!("Close \"{}\"?", hosted.title(cx));
        Self::confirm_then_close(vec![id], order, &title, detail, window, cx);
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
        // 閉じるタブのファイル（タブの並びの順）。確かめたあとに閉じたタブも、この順で開き直せるようにする
        let order: Vec<PathBuf> = ids
            .iter()
            .filter_map(|id| self.panes.get(id)?.path(cx))
            .collect();
        let (confirm, close): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| {
            self.panes
                .get(id)
                .is_some_and(|hosted| matches!(hosted.close_check(cx), CloseCheck::Confirm(_)))
        });
        self.close_all(close, &[], window, cx);
        match confirm.as_slice() {
            [] => {}
            // 1 つだけなら、そのタブを閉じるときと同じく名前と失うものを出す（「1 tabs」と出さない）
            [id] => self.request_close_among(*id, order, window, cx),
            _ => {
                let title = tf!("{} tabs have unsaved changes. Close them?", confirm.len());
                let detail = t("Unsaved changes and scratchpad contents will be lost.");
                Self::confirm_then_close(confirm, order, &title, detail, window, cx);
            }
        }
    }

    /// 確かめて、「閉じる」が選ばれたら閉じる（`order` は [`Self::close_all`] に渡す）
    fn confirm_then_close(
        ids: Vec<DocumentId>,
        order: Vec<PathBuf>,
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
                let _ = this.update_in(cx, |this, window, cx| {
                    this.close_all(ids, &order, window, cx);
                });
            }
        })
        .detach();
    }

    /// 確かめずに閉じる（確かめ終わったもの）。
    ///
    /// `order` は、まとめて閉じたタブのファイル（タブの並びの順）。確かめなくてよいタブを先に閉じているので、
    /// 閉じた順のままだと開き直す順が並びとずれる。閉じ終えたら、この並びに積み直す（空なら何もしない）
    fn close_all(
        &mut self,
        ids: Vec<DocumentId>,
        order: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            self.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
        }
        self.closed.restack(order);
    }
}
