//! タブ・ウインドウを閉じる前の確認。
//!
//! 失うもの（未保存の変更・無題のタブの中身）があれば確かめてから、タブの状態機械に
//! `TabsEvent::Close` を送る。どのタブが対象かは `zz-core` の [`tab_queries`] が決める。
//!
//! まとめて閉じるときは、確かめなくてよいタブを先に閉じ、確かめるタブは答えを待ってから閉じる。
//! 閉じる時が前後しても、開き直す順（閉じたタブの一覧）はタブの並びの右からにそろえる。
//!
//! ウインドウを閉じる・終了するときは、ふつうはセッションに残るので確かめない。セッションに残らない機微なタブ
//! （言語の定義に `sensitive = true`）に失うものがあれば確かめる。セッションを持たないウインドウ（差分ビューア・
//! ほかの zz がセッションを使っている。セッションに書かない）は、タブを閉じるときと同じ確認を出す
//! （[`Workspace::may_close_window`]）。
//!
//! 尋ねたことと答えはログに書く（`debug`）: `tabs.close_asked count=1 loss=unsaved`・`tabs.close_answered close=true`。
//! タブの名前は書かない。

use std::path::PathBuf;

use gpui_kit::base::Root;
use gpui_kit::{AnyView, App, Context, Entity, Window};
use zz_core::app::document::{CloseCheck, Loss};
use zz_core::app::tab_queries::{self, Others};
use zz_core::app::tabs::{CloseMode, Pin, TabId, TabsEvent};
use zz_core::cli::Launch;
use zz_core::prompt::Choices;

use super::Workspace;
use super::tab_slot::TabSlot;
use crate::i18n::{t, tf};

/// 何のために尋ねるか（何を失うタブとして数えるかと、説明の文が変わる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asking {
    /// タブを閉じる（セッションを持たないウインドウを閉じる・終了するときも同じ。セッションに書かないので）
    Close,
    /// ふつうの起動で、ウインドウを閉じる・終了する。セッションに残らない機微なタブだけを数える
    Quit,
}

impl Asking {
    /// この場面で確かめるか（閉じるならタブを閉じるときの答え、終了ならセッションに残るかも見た答え）
    fn check(self, slot: &TabSlot, cx: &App) -> CloseCheck {
        match self {
            Self::Close => slot.close_check(cx),
            Self::Quit => slot.quit_check(cx),
        }
    }
}

/// 閉じる前に尋ねること（[`Workspace::loss_prompt`]）
struct LossPrompt {
    /// 見出し（タブの名前を含む）
    title: String,
    /// 説明
    detail: &'static str,
    /// 失うもののあるタブの数（ログの `count=`）
    count: usize,
    /// 失うもの（ログの `loss=`）: タブ 1 つなら `unsaved`（保存していない変更）・`untitled`（無題のタブの中身）、
    /// いくつもなら `several`
    loss: &'static str,
}

impl Workspace {
    /// タブを閉じる。失うものがあれば確かめる。ピン留めしたタブは閉じない
    pub(super) fn request_close(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.request_close_among(id, Vec::new(), window, cx);
    }

    /// タブを 1 つ閉じる。`order` は、まとめて閉じるうちの 1 つのときの、閉じたあとに開き直す順をそろえる並び
    /// （[`Self::close_all`]）
    fn request_close_among(
        &mut self,
        id: TabId,
        order: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.slots.contains_key(&id) {
            return;
        }
        if tab_queries::pin_of(self.tabs.tabs(), id) == Pin::Pinned {
            return;
        }
        match self.loss_prompt(&[id], Asking::Close, cx) {
            None => self.close_all(vec![id], &order, window, cx),
            Some(prompt) => {
                Self::confirm_then(&prompt, window, cx, move |this, window, cx| {
                    this.close_all(vec![id], &order, window, cx);
                });
            }
        }
    }

    /// タブを、保存していない変更を捨てて、尋ねずに閉じる（`:q!` `ZQ`）。尋ねて「閉じる」と答えたときと同じ道で
    /// 閉じるので、セッションに残した保存していない本文も残らない。ピン留めしたタブは閉じない（`:q` と同じ。タブの
    /// 並びも閉じないが、閉じないタブを捨てたとログに書かないよう、ここで除く）
    pub(super) fn discard(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.slots.contains_key(&id) || tab_queries::pin_of(self.tabs.tabs(), id) == Pin::Pinned
        {
            return;
        }
        log::debug!("tabs.discarded count=1");
        self.close_all(vec![id], &[], window, cx);
    }

    /// ピン留めしていないタブをすべて、保存していない変更を捨てて、尋ねずに閉じる（Vim の `:qa!`）
    pub(super) fn discard_unpinned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = tab_queries::unpinned(self.tabs.tabs());
        log::debug!("tabs.discarded count={}", ids.len());
        // 並びの順に閉じるので、開き直す順もそのまま
        self.close_all(ids, &[], window, cx);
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
    fn close_many(&mut self, ids: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        // 閉じるタブのファイル（タブの並びの順）。確かめたあとに閉じたタブも、この順で開き直せるようにする
        let order: Vec<PathBuf> = ids
            .iter()
            .filter_map(|id| self.slots.get(id)?.path(cx))
            .collect();
        let (confirm, close): (Vec<_>, Vec<_>) = ids
            .into_iter()
            .partition(|id| self.loses(*id, Asking::Close, cx));
        self.close_all(close, &[], window, cx);
        match confirm.as_slice() {
            [] => {}
            // 1 つだけなら、そのタブを閉じるときと同じ（ピン留めは、ここに来る前に除いてある）
            [id] => self.request_close_among(*id, order, window, cx),
            _ => {
                if let Some(prompt) = self.loss_prompt(&confirm, Asking::Close, cx) {
                    Self::confirm_then(&prompt, window, cx, move |this, window, cx| {
                        this.close_all(confirm, &order, window, cx);
                    });
                }
            }
        }
    }

    /// ウインドウを今すぐ閉じてよいか（ウインドウの閉じるボタン・終了）。
    ///
    /// ふつうの起動では、未保存の変更も無題のタブもセッションに残るので、閉じてよい。セッションに残らない
    /// 機微なタブに失うものがあるときだけ確かめる（[`Asking::Quit`]）。セッションを持たないウインドウ（差分
    /// ビューア・ほかの zz がセッションを使っている）はセッションに書かないので、失うもののあるタブを全部数えて、
    /// タブをまとめて閉じるときと同じ確認を出す。
    /// どちらも、ピン留めしたタブも数える。尋ねるときは `false` を返し、「閉じる」が選ばれたらウインドウを閉じる
    /// （取り消されたら何もしない）
    pub(super) fn may_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let asking = match self.launch {
            Launch::Normal => Asking::Quit,
            Launch::DiffOnly | Launch::SessionHeld => Asking::Close,
        };
        let losing: Vec<TabId> = self
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.id)
            .filter(|id| self.loses(*id, asking, cx))
            .collect();
        let Some(prompt) = self.loss_prompt(&losing, asking, cx) else {
            return true;
        };
        Self::confirm_then(&prompt, window, cx, |_, window, _| {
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

    /// アプリ全体の終了の受け口（メインのウインドウがないとき = 最小化したウインドウだけのときなどは、終了が
    /// Workspace を通らずに直にここへ来る）から、どのウインドウにも失うものを確かめる（[`Self::may_close_window`]）。
    /// 尋ねたウインドウは前に出す（最小化したままでは問いが見えない）。どこでも尋ねなければ `true`（すぐ終了して
    /// よい）。尋ねたら「閉じる」でそのウインドウが閉じ、最後のウインドウが閉じるとアプリが終わる
    pub fn may_quit(cx: &mut App) -> bool {
        let mut asked = false;
        for handle in cx.windows() {
            let asked_here = handle.update(cx, |view, window, cx| {
                let Some(workspace) = Self::held_by(view, cx) else {
                    return false;
                };
                let asked =
                    !workspace.update(cx, |workspace, cx| workspace.may_close_window(window, cx));
                if asked {
                    window.activate_window();
                }
                asked
            });
            asked |= asked_here.unwrap_or(false);
        }
        !asked
    }

    /// ウインドウの根の画面が持つ Workspace（本物のアプリは `Root` で包む。テストは包まないこともある）
    fn held_by(view: AnyView, cx: &App) -> Option<Entity<Self>> {
        match view.downcast::<Self>() {
            Ok(workspace) => Some(workspace),
            Err(view) => view
                .downcast::<Root>()
                .ok()
                .and_then(|root| root.read(cx).view().clone().downcast::<Self>().ok()),
        }
    }

    /// 閉じると失うもののあるタブか（`asking` の場面で）
    fn loses(&self, id: TabId, asking: Asking, cx: &App) -> bool {
        self.slots
            .get(&id)
            .is_some_and(|slot| matches!(asking.check(slot, cx), CloseCheck::Confirm(_)))
    }

    /// 失うもののあるタブ `ids` を閉じる前に尋ねること。尋ねるものがなければ `None`。
    /// 1 つだけなら、そのタブの名前と失うものを出す（「1 tabs」と出さない）。終了のときの説明は、機微なタブが
    /// 次の起動に残らないこと（終了で尋ねるのは、機微なタブだけ）
    fn loss_prompt(&self, ids: &[TabId], asking: Asking, cx: &App) -> Option<LossPrompt> {
        // 閉じるときの説明 `closing` を、終了のときは替える
        let explain = |closing: &'static str| match asking {
            Asking::Close => closing,
            Asking::Quit => {
                t("Sensitive tabs are not kept for the next launch. Unsaved changes will be lost.")
            }
        };
        match ids {
            [] => None,
            [id] => {
                let slot = self.slots.get(id)?;
                let (detail, loss) = match asking.check(slot, cx) {
                    CloseCheck::Close => return None,
                    CloseCheck::Confirm(Loss::UnsavedChanges) => {
                        (t("Unsaved changes will be lost."), "unsaved")
                    }
                    CloseCheck::Confirm(Loss::UntitledContent) => (
                        t("The contents of this untitled tab will be lost."),
                        "untitled",
                    ),
                };
                Some(LossPrompt {
                    title: tf!("Close \"{}\"?", slot.title(cx)),
                    detail: explain(detail),
                    count: 1,
                    loss,
                })
            }
            _ => Some(LossPrompt {
                title: tf!("{} tabs have unsaved changes. Close them?", ids.len()),
                detail: explain(t(
                    "Unsaved changes and the contents of untitled tabs will be lost.",
                )),
                count: ids.len(),
                loss: "several",
            }),
        }
    }

    /// 確かめて、「閉じる」が選ばれたら `then` を動かす（取り消されたら何もしない）。尋ねたことと答えをログに書く
    fn confirm_then(
        prompt: &LossPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        log::debug!(
            "tabs.close_asked count={} loss={}",
            prompt.count,
            prompt.loss
        );
        let answer = crate::prompt::ask(
            &prompt.title,
            Some(prompt.detail),
            &Choices::lose_or_cancel(zz_core::text!("Close")),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let close = answer.await.affirms();
            log::debug!("tabs.close_answered close={close}");
            if close {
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
        ids: Vec<TabId>,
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
