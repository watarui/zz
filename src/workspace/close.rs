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
//! 閉じようとしたタブが裏で保存を書いている途中で、書けたら失うものがなくなるなら（[`CloseCheck::AfterWriting`]。
//! `:w` のすぐあとの `:q`）、尋ねずに書き終えるのを待ってから決め直す。書けて、ほかに変更がなければ尋ねずに閉じ、
//! 書けなかったら尋ねる。まとめて閉じるときは、そのタブだけを待つ。ウインドウを閉じるときは、待つタブがあれば
//! 尋ねずに全部を待ってから決め直す（書けなかったタブも合わせて 1 回で尋ねる）。
//!
//! 尋ねたことと答えはログに書く（`debug`）: `tabs.close_asked count=1 loss=unsaved`・`tabs.close_answered close=true`。
//! 書き終えるのを待つときは `tabs.close_postponed count=`（待つタブの数）。タブの名前は書かない。
//!
//! 閉じてよいと決まったウインドウ（終了も）は、そのウインドウのタブ（閉じたタブも）が裏で書いている保存を、
//! 画面のスレッドで [`EXIT_WAIT_LIMIT`] まで待ってから閉じる（[`Workspace::writes_let_window_close`]）。待つ前に 1 度
//! セッションを書き出す（書いているタブは、保存していない変更として本文ごと）。待っても書き終えず、残りがどれも名前を
//! 替える保存なら、尋ねずに手放して閉じる（元のファイルは前のまま。一時ファイルのパスはセッションに書き、次の起動で
//! 消す）。その場で書いている保存が 1 つでもあれば「保存がまだ終わっていません」と尋ね、「待つ」ならもう 1 度上限まで
//! 待ち、「終了する」なら名前を替える保存を手放して、待たずに閉じる（その場で書いている保存は、プロセスが終わると
//! 書きかけになりうる）。ほかのウインドウの保存は待たない。尋ねたことと答えと手放した数はログに書く:
//! `file.writes_unfinished_asked count=`・`file.writes_unfinished_answered quit=`・`file.writes_abandoned count=`。

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::{AnyView, App, Context, Entity, Window};
use zz_core::app::document::{CloseCheck, Loss};
use zz_core::app::save_method::{Abandon, WritePhase};
use zz_core::app::tab_queries::{self, Others};
use zz_core::app::tabs::{CloseMode, Pin, TabId, TabsEvent};
use zz_core::cli::Launch;
use zz_core::prompt::Choices;

use super::Workspace;
use super::tab_slot::TabSlot;
use crate::host::WriteOutcome;
use crate::i18n::{t, tf};

/// 終了するとき・ウインドウを閉じるときに、裏で書いている保存を待つ上限（過ぎたら尋ねる）
pub(super) const EXIT_WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 終了するとき・ウインドウを閉じるときに、裏で書いている保存を待つか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ExitWrites {
    /// 上限まで待つ
    #[default]
    Await,
    /// 待っても書き終えず、名前を替える保存だけが残って手放した・尋ねられて「終了する」を選んだ（もう待たない）
    Abandoned,
}

/// 書き終えなかった保存 `writes` のうち、名前を替える保存を手放す（[`WriteOutcome::abandon`]。名前を替えず、その場
/// でも書かずに、一時ファイルを消して終わる）。手放した数をログに書き（`file.writes_abandoned count=`）、手放せ
/// なかった（その場で書いている）保存の数を返す
fn abandon_writes(writes: &[WriteOutcome]) -> usize {
    let (abandoned, in_place): (Vec<Abandon>, Vec<Abandon>) = writes
        .iter()
        .map(WriteOutcome::abandon)
        .partition(|answer| matches!(answer, Abandon::Abandoned { .. }));
    if !abandoned.is_empty() {
        log::info!("file.writes_abandoned count={}", abandoned.len());
    }
    in_place.len()
}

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

/// 書いている保存を書き終えてから決め直す、閉じる依頼（[`Workspace::close_after_writing`]。同じ依頼は 1 つだけ
/// 待つ: 待っている間にもう 1 度頼まれても、書けなかったときに 2 度尋ねない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseAfterWriting {
    /// タブを閉じる
    Tab(TabId),
    /// ウインドウを閉じる（終了も）
    Window,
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
        if matches!(
            self.check(id, Asking::Close, cx),
            CloseCheck::AfterWriting(_)
        ) {
            let again = order.clone();
            let waits = self.close_after_writing(
                CloseAfterWriting::Tab(id),
                &[id],
                move |this, window, cx| this.request_close_among(id, again, window, cx),
                window,
                cx,
            );
            if waits {
                return;
            }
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

    /// まとめて閉じる。失うものがあるタブがあれば、1 回だけ確かめる。書いている保存を書き終えれば失うものがなくなる
    /// タブは、それぞれ書き終えてから決め直す
    fn close_many(&mut self, ids: Vec<TabId>, window: &mut Window, cx: &mut Context<Self>) {
        // 閉じるタブのファイル（タブの並びの順）。確かめたあとに閉じたタブも、この順で開き直せるようにする
        let order: Vec<PathBuf> = ids
            .iter()
            .filter_map(|id| self.slots.get(id)?.path(cx))
            .collect();
        let (writing, ids): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| {
            matches!(
                self.check(*id, Asking::Close, cx),
                CloseCheck::AfterWriting(_)
            )
        });
        for id in writing {
            self.request_close_among(id, order.clone(), window, cx);
        }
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
    /// （取り消されたら何もしない）。
    ///
    /// 書いている保存を書き終えれば失うものがなくなるタブがあれば、尋ねずに `false` を返して書き終えるのを待ち、
    /// 決め直す（失うものがなくなっていればウインドウを閉じる）。閉じてから待つと、書けなかったときに尋ねられない。
    ///
    /// 閉じてよいと決まったら（尋ねて「閉じる」が選ばれたときも）、裏で書いている保存を上限まで待ち、書き終え
    /// なければ尋ねて `false` を返す（[`Self::writes_let_window_close`]）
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
        let writing: Vec<TabId> = losing
            .iter()
            .copied()
            .filter(|id| matches!(self.check(*id, asking, cx), CloseCheck::AfterWriting(_)))
            .collect();
        if !writing.is_empty()
            && self.close_after_writing(
                CloseAfterWriting::Window,
                &writing,
                Self::close_window,
                window,
                cx,
            )
        {
            return false;
        }
        let Some(prompt) = self.loss_prompt(&losing, asking, cx) else {
            return self.writes_let_window_close(window, cx);
        };
        Self::confirm_then(&prompt, window, cx, |this, window, cx| {
            if this.writes_let_window_close(window, cx) {
                window.remove_window();
            }
        });
        false
    }

    /// このウインドウのタブ（閉じたタブも）が、裏で書いている途中の保存（書き終えた閉じたタブの保存は忘れる）
    pub(super) fn writes_in_flight(&mut self, cx: &App) -> Vec<WriteOutcome> {
        self.writes_after_close.retain(WriteOutcome::is_writing);
        let mut writes: Vec<WriteOutcome> = self
            .documents()
            .flat_map(|(_, view)| view.read(cx).writes_in_flight().collect::<Vec<_>>())
            .collect();
        writes.extend(self.writes_after_close.iter().cloned());
        writes
    }

    /// 終了するとき・ウインドウを閉じるときに、このウインドウの裏で書いている保存を [`EXIT_WAIT_LIMIT`] まで画面の
    /// スレッドで待つ。待つ前に 1 度セッションを書き出す（書いているタブは、保存していない変更として本文ごと。
    /// 待っても書き終えずにプロセスが終わっても、本文を失わない）。返すのは書き終えなかった保存（書いている保存が
    /// ない・「終了する」を選んだあとなら空）
    pub(super) fn await_writes_on_exit(&mut self, cx: &App) -> Vec<WriteOutcome> {
        if self.exit_writes == ExitWrites::Abandoned {
            return Vec::new();
        }
        let writes = self.writes_in_flight(cx);
        if writes.is_empty() {
            return writes;
        }
        self.persist_now(cx);
        self.host.wait_for_writes(&writes, EXIT_WAIT_LIMIT)
    }

    /// 閉じてよいと決まったウインドウ（終了も）を、裏で書いている保存から見て今閉じてよいか。上限まで待って
    /// （[`Self::await_writes_on_exit`]）書き終えれば `true`。書き終えなければ尋ねて `false` を返し、答えのあとで
    /// 閉じる（「待つ」なら、もう 1 度待ってから決め直す）
    pub(super) fn writes_let_window_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let unfinished = self.await_writes_on_exit(cx);
        if unfinished.is_empty() {
            return true;
        }
        // 残りがどれも名前を替える保存なら、尋ねずに手放して閉じる（元のファイルは前のまま。変更は待つ前に書き出した
        // セッションに残る）。手放す間にその場で書き始めた保存があれば尋ねる
        let abandonable = unfinished
            .iter()
            .all(|write| write.phase() != WritePhase::InPlace);
        if abandonable && abandon_writes(&unfinished) == 0 {
            self.exit_writes = ExitWrites::Abandoned;
            return true;
        }
        Self::ask_about_unfinished_writes(unfinished.len(), window, cx);
        false
    }

    /// 閉じる前に待っていないウインドウ（直に消した・終了を直に頼まれた）の、裏で書いている保存を上限まで待ち
    /// （[`Self::await_writes_on_exit`]）、書き終えなかった名前を替える保存を手放す（尋ねる先はもうない）
    pub(super) fn finish_writes_on_exit(&mut self, cx: &App) {
        let unfinished = self.await_writes_on_exit(cx);
        abandon_writes(&unfinished);
    }

    /// 終了するとき・ウインドウを閉じるときに頼んだ、設定・データのフォルダの書く仕事（[`Self::exit_data_writes`]。
    /// セッション・状態ファイルなど）を、まとめて [`EXIT_WAIT_LIMIT`] まで画面のスレッドで待つ（尋ねる先はもうない。
    /// GPUI は終了の Future を少ししか待たないので、ブロックして待つ）。書き終えなかった数はログに残す
    pub(super) fn wait_for_data_writes(&mut self) {
        let writes = std::mem::take(&mut self.exit_data_writes);
        let count = writes.len();
        if count == 0 {
            return;
        }
        let _span = crate::instrument::span("app.exit_wait");
        let finished = std::cell::Cell::new(0);
        smol::block_on(smol::future::or(
            async {
                for write in writes {
                    write.await;
                    finished.set(finished.get() + 1);
                }
            },
            async {
                smol::Timer::after(EXIT_WAIT_LIMIT).await;
            },
        ));
        let unfinished = count - finished.get();
        if unfinished > 0 {
            log::warn!("app.data_writes_unfinished count={unfinished}");
        }
    }

    /// 待っても書き終えない保存が `count` 個あると尋ねる（「待つ」「終了する」）。ほかの問いが出ていれば、それに
    /// 答えてから尋ねる（出さずに取り消しと答えると、「待つ」と読んで待ち続けるため）
    fn ask_about_unfinished_writes(count: usize, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_prompt() {
            let answered = crate::prompt::answered(window, cx);
            cx.spawn_in(window, async move |this, cx| {
                answered.await;
                let _ = this.update_in(cx, |_, window, cx| {
                    Self::ask_about_unfinished_writes(count, window, cx);
                });
            })
            .detach();
            return;
        }
        log::info!("file.writes_unfinished_asked count={count}");
        let answer = crate::prompt::ask(
            t("Saving is not finished"),
            Some(t(
                "If you quit now, a file being saved may be left incomplete.",
            )),
            &Choices::lose_or(zz_core::text!("Quit"), zz_core::text!("Wait")),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let quit = answer.await.affirms();
            log::info!("file.writes_unfinished_answered quit={quit}");
            let _ = this.update_in(cx, |this, window, cx| {
                if quit {
                    // 名前を替える保存は手放す（その場で書いている保存は、プロセスの終わりで止まる）
                    let writes = this.writes_in_flight(cx);
                    abandon_writes(&writes);
                    this.exit_writes = ExitWrites::Abandoned;
                    window.remove_window();
                } else if this.writes_let_window_close(window, cx) {
                    window.remove_window();
                }
            });
        })
        .detach();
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

    /// `asking` の場面で、タブを閉じる前に確かめるか（ないタブは確かめない）
    fn check(&self, id: TabId, asking: Asking, cx: &App) -> CloseCheck {
        self.slots
            .get(&id)
            .map_or(CloseCheck::Close, |slot| asking.check(slot, cx))
    }

    /// 今閉じると失うもののあるタブか（`asking` の場面で。書き終えれば失うものがなくなるタブも、今は失う）
    fn loses(&self, id: TabId, asking: Asking, cx: &App) -> bool {
        self.check(id, asking, cx) != CloseCheck::Close
    }

    /// `ids` のタブが書いている保存を全部書き終えたら、`then` で閉じる依頼を決め直す（尋ねずに待つ。
    /// [`CloseCheck::AfterWriting`]）。待つなら `true`。同じ依頼 `request` をもう待っていれば、何もせずに `true`。
    /// 待つ保存が 1 つもなければ（付帯情報は書いている途中と答えたのに、タブの画面に書いている保存がない）、待たずに
    /// `false`（呼び出し元は今までどおり確かめる。待つものがないのに待つと、決め直すたびにまた待って回り続ける）
    fn close_after_writing(
        &mut self,
        request: CloseAfterWriting,
        ids: &[TabId],
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.closing_after_writing.contains(&request) {
            return true;
        }
        let finished: Vec<_> = ids
            .iter()
            .filter_map(|id| self.content(*id)?.document()?.read(cx).write_finished())
            .collect();
        // 読み終えてから書く戻したタブ（`:wqa`）は、読み終えるのを待ってから、書き終えるのを待つ
        let (loading, loaded): (Vec<TabId>, Vec<_>) = ids
            .iter()
            .filter_map(|id| Some((*id, self.slots.get(id)?.loaded_before_writing()?)))
            .unzip();
        if finished.is_empty() && loaded.is_empty() {
            return false;
        }
        log::debug!(
            "tabs.close_postponed count={}",
            finished.len() + loaded.len()
        );
        self.closing_after_writing.push(request);
        cx.spawn_in(window, async move |this, cx| {
            for finished in finished {
                finished.await;
            }
            for loaded in loaded {
                loaded.await;
            }
            for id in loading {
                let written = this
                    .read_with(cx, |this, cx| {
                        this.content(id)?.document()?.read(cx).write_finished()
                    })
                    .ok()
                    .flatten();
                if let Some(written) = written {
                    written.await;
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.closing_after_writing
                    .retain(|waiting| *waiting != request);
                then(this, window, cx);
            });
        })
        .detach();
        true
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
                // 書き終えるのを待てなかったタブ（[`CloseCheck::AfterWriting`]）も、今閉じると失うので尋ねる
                let (detail, loss) = match asking.check(slot, cx) {
                    CloseCheck::Close => return None,
                    CloseCheck::Confirm(Loss::UnsavedChanges)
                    | CloseCheck::AfterWriting(Loss::UnsavedChanges) => {
                        (t("Unsaved changes will be lost."), "unsaved")
                    }
                    CloseCheck::Confirm(Loss::UntitledContent)
                    | CloseCheck::AfterWriting(Loss::UntitledContent) => (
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
