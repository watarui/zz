//! タブ・ウインドウを閉じる前の確認。
//!
//! 失うもの（未保存の変更・スクラッチパッドの中身）があれば確かめてから、タブの状態機械に
//! `TabsEvent::Close` を送る。どのタブが対象かは `zz-core` の [`tab_queries`] が決める。
//!
//! まとめて閉じるときは、確かめなくてよいタブを先に閉じ、確かめるタブは答えを待ってから閉じる。
//! 閉じる時が前後しても、開き直す順（閉じたタブの一覧）はタブの並びの右からにそろえる。
//!
//! ウインドウを閉じる・終了するときは、ふつうはセッションに残るので確かめない。差分ビューアとして
//! 呼ばれたウインドウ（セッションに書かない）だけ、同じ確認を出す（[`Workspace::may_close_window`]）。

use std::path::PathBuf;

use gpui_kit::{App, Context, PromptLevel, Window};
use zz_core::app::document::{CloseCheck, Loss};
use zz_core::app::tab_queries::{self, Others};
use zz_core::app::tabs::{CloseMode, DocumentId, Pin, TabsEvent};
use zz_core::cli::Launch;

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
        if !self.panes.contains_key(&id) {
            return;
        }
        if tab_queries::pin_of(self.tabs.tabs(), id) == Pin::Pinned {
            return;
        }
        match self.loss_prompt(&[id], cx) {
            None => self.close_all(vec![id], &order, window, cx),
            Some((title, detail)) => {
                Self::confirm_then(&title, detail, window, cx, move |this, window, cx| {
                    this.close_all(vec![id], &order, window, cx);
                });
            }
        }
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
        let (confirm, close): (Vec<_>, Vec<_>) =
            ids.into_iter().partition(|id| self.loses_on_close(*id, cx));
        self.close_all(close, &[], window, cx);
        match confirm.as_slice() {
            [] => {}
            // 1 つだけなら、そのタブを閉じるときと同じ（ピン留めは、ここに来る前に除いてある）
            [id] => self.request_close_among(*id, order, window, cx),
            _ => {
                if let Some((title, detail)) = self.loss_prompt(&confirm, cx) {
                    Self::confirm_then(&title, detail, window, cx, move |this, window, cx| {
                        this.close_all(confirm, &order, window, cx);
                    });
                }
            }
        }
    }

    /// ウインドウを今すぐ閉じてよいか（ウインドウの閉じるボタン・終了）。
    ///
    /// ふつうの起動では、未保存の変更もスクラッチパッドもセッションに残るので、いつでも閉じてよい。
    /// 差分ビューアとして呼ばれたウインドウはセッションに書かないので、失うもののあるタブ
    /// （ピン留めしたタブも）があれば `false` を返して、タブをまとめて閉じるときと同じ確認を出す。
    /// 「閉じる」が選ばれたらウインドウを閉じる（取り消されたら何もしない）
    pub(super) fn may_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.launch == Launch::Normal {
            return true;
        }
        let losing: Vec<DocumentId> = self
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.id)
            .filter(|id| self.loses_on_close(*id, cx))
            .collect();
        let Some((title, detail)) = self.loss_prompt(&losing, cx) else {
            return true;
        };
        Self::confirm_then(&title, detail, window, cx, |_, window, _| {
            window.remove_window();
        });
        false
    }

    /// ウインドウを閉じる（タイトルバーの閉じるボタン・終了）。失うものがあれば確かめてから
    pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close_window(window, cx) {
            window.remove_window();
        }
    }

    /// 閉じると失うもののあるタブか
    fn loses_on_close(&self, id: DocumentId, cx: &App) -> bool {
        self.panes
            .get(&id)
            .is_some_and(|hosted| matches!(hosted.close_check(cx), CloseCheck::Confirm(_)))
    }

    /// 失うもののあるタブ `ids` を閉じる前に尋ねる文（見出しと説明）。尋ねるものがなければ `None`。
    /// 1 つだけなら、そのタブの名前と失うものを出す（「1 tabs」と出さない）
    fn loss_prompt(&self, ids: &[DocumentId], cx: &App) -> Option<(String, &'static str)> {
        match ids {
            [] => None,
            [id] => {
                let hosted = self.panes.get(id)?;
                let detail = match hosted.close_check(cx) {
                    CloseCheck::Close => return None,
                    CloseCheck::Confirm(Loss::UnsavedChanges) => t("Unsaved changes will be lost."),
                    CloseCheck::Confirm(Loss::ScratchContent) => {
                        t("The contents of this scratchpad will be lost.")
                    }
                };
                Some((tf!("Close \"{}\"?", hosted.title(cx)), detail))
            }
            _ => Some((
                tf!("{} tabs have unsaved changes. Close them?", ids.len()),
                t("Unsaved changes and scratchpad contents will be lost."),
            )),
        }
    }

    /// 確かめて、「閉じる」が選ばれたら `then` を動かす（取り消されたら何もしない）
    fn confirm_then(
        title: &str,
        detail: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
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
                let _ = this.update_in(cx, then);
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
