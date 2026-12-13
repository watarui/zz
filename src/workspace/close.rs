//! タブ・ウインドウを閉じる前の確認と、ウインドウを閉じる前の待ち。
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
//! （[`Workspace::loss_lets_window_close`]）。
//!
//! 閉じようとしたタブが裏で保存を書いている途中で、書けたら失うものがなくなるなら（[`CloseCheck::AfterWriting`]。
//! `:w` のすぐあとの `:q`）、尋ねずに書き終えるのを待ってから決め直す。書けて、ほかに変更がなければ尋ねずに閉じ、
//! 書けなかったら尋ねる。まとめて閉じるときは、そのタブだけを待つ。ウインドウを閉じるときは、待つタブがあれば
//! 尋ねずに全部を待ってから決め直す（書けなかったタブも合わせて 1 回で尋ねる）。
//!
//! 尋ねたことと答えはログに書く（`debug`）: `tabs.close_asked count=1 loss=unsaved`・`tabs.close_answered close=true`。
//! 書き終えるのを待つときは `tabs.close_postponed count=`（待つタブの数）。タブの名前は書かない。
//!
//! 閉じると決まったウインドウ（終了も）は、そのウインドウのタブ（閉じたタブも）が裏で書いている保存と、終わる前の
//! 設定・データのフォルダの書き出し（セッションなど）を、画面のスレッドを止めずに、時間の上限なしで書き終えるまで
//! 待ってから閉じる（[`Workspace::exit_wait_lets_window_close`]）。ほかのウインドウの保存は待たず、ほかの
//! ウインドウは動く。保存を待つ前に 1 度セッションを書き出す（書いているタブは、保存していない変更として本文
//! ごと）。待つ間は覆い（[`ExitWaitView`]）が閉じるウインドウの編集を止め、少しあとから「保存の終わりを待って
//! います」と「待たずに終了」を出す。「待たずに終了」は名前を替える保存を手放して（元のファイルは前のまま。一時
//! ファイルのパスはセッションに書き、次の起動で消す）、待たずに閉じる（その場で書いている保存は、プロセスが
//! 終わると書きかけになりうる）。OS から直に終了を頼まれたときだけは、[`EXIT_WAIT_LIMIT`] までブロックして待つ
//! （[`Workspace::finish_on_exit`]）。ログ: `app.exit_wait_started saves=`・`app.exit_wait_shown`・
//! `app.exit_wait_finished`・`app.exit_wait_abandoned saves= in_place=`・`file.writes_abandoned count=`・
//! `app.data_writes_unfinished count=`。

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::{AnyView, App, AppContext as _, Context, Entity, Focusable as _, Window};
use zz_core::app::document::{CloseCheck, Loss};
use zz_core::app::save_method::Abandon;
use zz_core::app::tab_queries::{self, Others};
use zz_core::app::tabs::{CloseMode, Pin, TabId, TabsEvent};
use zz_core::cli::Launch;
use zz_core::prompt::Choices;

use super::Workspace;
use super::exit_wait::{ExitWait, ExitWaitView, QuitWithoutWaiting, Stage, Waiting};
use super::tab_slot::TabSlot;
use crate::host::{HostFuture, WriteOutcome};
use crate::i18n::{t, tf};

/// OS から直に終了を頼まれたときに、裏で書いている保存と終わる前の書き出しを、ブロックして待つ上限
/// （[`Workspace::finish_on_exit`]）
pub(super) const EXIT_WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 書いている保存 `writes` のうち、名前を替える保存を手放す（[`WriteOutcome::abandon`]。名前を替えず、その場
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

    /// ウインドウを今すぐ閉じてよいか（ウインドウの閉じるボタン・終了）。失うものを確かめ
    /// （[`Self::loss_lets_window_close`]）、失うものがなければ、裏で書いている保存と終わる前の書き出しを待つ
    /// （[`Self::exit_wait_lets_window_close`]）。待たずに閉じてよければ `true`。尋ねる・待つなら `false` を返し、
    /// 答えたあと・待ち終えたあとでウインドウを閉じる。もう待っていれば、何もせずに `false`
    pub(super) fn may_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.exit_wait.is_waiting() {
            return false;
        }
        self.loss_lets_window_close(window, cx)
            && self.exit_wait_lets_window_close("close", window, cx)
    }

    /// ウインドウを閉じると失うものがないか。
    ///
    /// ふつうの起動では、未保存の変更も無題のタブもセッションに残るので、失うものはない。セッションに残らない
    /// 機微なタブに失うものがあるときだけ確かめる（[`Asking::Quit`]）。セッションを持たないウインドウ（差分
    /// ビューア・ほかの zz がセッションを使っている）はセッションに書かないので、失うもののあるタブを全部数えて、
    /// タブをまとめて閉じるときと同じ確認を出す。
    /// どちらも、ピン留めしたタブも数える。尋ねるときは `false` を返し、「閉じる」が選ばれたら、書き終えるのを
    /// 待ってからウインドウを閉じる（取り消されたら何もしない）。
    ///
    /// 書いている保存を書き終えれば失うものがなくなるタブがあれば、尋ねずに `false` を返して書き終えるのを待ち、
    /// 決め直す（失うものがなくなっていればウインドウを閉じる）。閉じてから待つと、書けなかったときに尋ねられない
    pub(super) fn loss_lets_window_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
            return true;
        };
        Self::confirm_then(&prompt, window, cx, |this, window, cx| {
            if this.exit_wait_lets_window_close("close", window, cx) {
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

    /// 閉じると決まったウインドウ（失うものを確かめ終えた。終了も）を、今閉じてよいか。このウインドウのタブ（閉じた
    /// タブも）が裏で書いている保存がなく、終わる前の書き出し（[`Self::request_exit_writes`]）もすぐ書き終えれば
    /// `true`。`at` は書き出しのログに書く時の名前（`close`・`quit`）。
    ///
    /// 待つものがあれば `false` を返し、画面のスレッドを止めずに待つ（[`Self::wait_then_close`]）。待つ間は覆い
    /// （[`ExitWaitView`]）が編集を止める。保存を待つときは、待つ前に 1 度セッションを書き出す（書いているタブは、
    /// 保存していない変更として本文ごと。書き終えずにプロセスが終わっても、本文を失わない）。もう待っていれば
    /// `false`、もう待ち終えていれば `true`
    pub(super) fn exit_wait_lets_window_close(
        &mut self,
        at: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.exit_wait {
            ExitWait::Finished => return true,
            ExitWait::Waiting(_) => return false,
            ExitWait::Open => {}
        }
        let saves = self.writes_in_flight(cx);
        if !saves.is_empty() {
            self.persist_now(cx);
            self.wait_then_close(Stage::Saves, saves, at, window, cx);
            return false;
        }
        self.request_exit_writes(at, cx);
        if self.exit_data_writes.finished_now() {
            self.exit_wait = ExitWait::Finished;
            return true;
        }
        self.wait_then_close(Stage::Data, Vec::new(), at, window, cx);
        false
    }

    /// 覆いを出して、`stage` から待ち始める。保存を待ち終えたら終わる前の書き出しを頼み、それも書き終えたら
    /// ウインドウを閉じる。保存を書き終えて、書き終えた処理のあとで次の保存を始めるタブもあるので、書いている保存が
    /// なくなるまで見直す
    fn wait_then_close(
        &mut self,
        stage: Stage,
        saves: Vec<WriteOutcome>,
        at: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::info!("app.exit_wait_started saves={}", saves.len());
        let cover = cx.new(|cx| ExitWaitView::new(saves, cx));
        let quit = cx.subscribe_in(
            &cover,
            window,
            move |this, _, _: &QuitWithoutWaiting, window, cx| {
                this.quit_without_waiting(at, window, cx);
            },
        );
        window.focus(&cover.focus_handle(cx), cx);
        self.exit_wait = ExitWait::Waiting(Waiting {
            stage,
            cover,
            _quit: quit,
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // 待つのをやめた（待たずに終了した・ブロックして待った）・ウインドウが消えたら、ここで終わる
            loop {
                let Ok(Some(ends)) = this.update(cx, Self::saves_to_wait_for) else {
                    return;
                };
                if ends.is_empty() {
                    break;
                }
                for end in ends {
                    end.await;
                }
            }
            let Ok(Some(data)) = this.update(cx, |this, cx| this.start_data_wait(at, cx)) else {
                return;
            };
            data.await;
            let _ = this.update_in(cx, |this, window, _| {
                if this.exit_wait.is_waiting() {
                    this.exit_wait = ExitWait::Finished;
                    log::info!("app.exit_wait_finished");
                    window.remove_window();
                }
            });
        })
        .detach();
    }

    /// 保存を待つ段なら、今書いている保存が書き終えて、書き終えた処理を済ませたら終わる Future（書いている保存が
    /// なければ空）。覆いが見る保存も替える。書き出しを待つ段なら空。もう待っていなければ `None`
    fn saves_to_wait_for(&mut self, cx: &mut Context<Self>) -> Option<Vec<HostFuture<()>>> {
        let ExitWait::Waiting(Waiting { stage, cover, .. }) = &self.exit_wait else {
            return None;
        };
        if *stage == Stage::Data {
            return Some(Vec::new());
        }
        let cover = cover.clone();
        let saves = self.writes_in_flight(cx);
        let mut ends: Vec<HostFuture<()>> = saves
            .iter()
            .map(|save| Box::pin(save.ended()) as HostFuture<()>)
            .collect();
        if !saves.is_empty() {
            ends.extend(
                self.documents()
                    .filter_map(|(_, view)| view.read(cx).write_finished())
                    .map(|finished| Box::pin(finished) as HostFuture<()>),
            );
        }
        cover.update(cx, |cover, cx| cover.set_saves(saves, cx));
        Some(ends)
    }

    /// 保存を待ち終えたら、終わる前の書き出しを頼んで、書き出しを待つ段に移る。返すのは、書き出しを全部書き終えたら
    /// 終わる Future（もう待っていなければ `None`）
    fn start_data_wait(
        &mut self,
        at: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<impl Future<Output = ()> + use<>> {
        let ExitWait::Waiting(waiting) = &mut self.exit_wait else {
            return None;
        };
        if waiting.stage == Stage::Saves {
            waiting.stage = Stage::Data;
            let cover = waiting.cover.clone();
            cover.update(cx, |cover, cx| cover.set_saves(Vec::new(), cx));
            self.request_exit_writes(at, cx);
        }
        Some(self.exit_data_writes.finished())
    }

    /// 覆いの「待たずに終了」: 書いている保存のうち名前を替える保存を手放し（その場で書いている保存は、プロセスが
    /// 終わると書きかけになりうる）、まだなら終わる前の書き出しを頼んで、書き終えるのを待たずにウインドウを閉じる
    /// （OS から直に終了を頼まれたときのように、あとから待たない）
    fn quit_without_waiting(
        &mut self,
        at: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ExitWait::Waiting(waiting) = std::mem::replace(&mut self.exit_wait, ExitWait::Finished)
        else {
            return;
        };
        let saves = self.writes_in_flight(cx);
        let in_place = abandon_writes(&saves);
        if waiting.stage == Stage::Saves {
            self.request_exit_writes(at, cx);
        }
        log::info!(
            "app.exit_wait_abandoned saves={} in_place={in_place}",
            saves.len()
        );
        window.remove_window();
    }

    /// 終わる前の書き出しを頼む（ウインドウを閉じる時・終了する時）: 書けた保存を各タブの付帯情報に当て、`--wait` の
    /// 待ちに返事をし、記録を止め、セッションと使用回数を書き出し、聞いている途中の初期設定で決めた分を書き、
    /// 機微なタブから写したクリップボードを消す。書き終えるのは、閉じる前の待ち（[`Self::exit_data_writes`]）。
    /// `at` は使用回数のログに書く時の名前（`close`・`quit`）
    fn request_exit_writes(&mut self, at: &'static str, cx: &mut App) {
        self.settle_writes_on_quit(cx);
        self.close_all_waits();
        self.stop_recording_on_exit(cx);
        self.persist_now(cx);
        self.write_usage_now(at, cx);
        self.write_setup_on_exit();
        self.clipboard_quitting(cx);
    }

    /// ウインドウが消える時・OS から直に終了を頼まれた時（GPUI は終了の Future を少ししか待たないので、画面のスレッド
    /// で [`EXIT_WAIT_LIMIT`] までブロックして待つ。尋ねる先はもうない）。閉じる前に待ち終えていれば何もしない。
    ///
    /// まだ保存を待っていなければ（ウインドウを直に消した・確かめずに終了した）、書いている保存を上限まで待つ（待つ
    /// 前に 1 度セッションを書き出す）。待っている途中なら、そこから待つ。書き終えなかった名前を替える保存は手放し、
    /// 終わる前の書き出しを頼んで、同じ上限まで書き終えるのを待つ。書き終えなかった書き出しの数はログに残す
    pub(super) fn finish_on_exit(&mut self, at: &'static str, cx: &mut App) {
        let stage = match std::mem::replace(&mut self.exit_wait, ExitWait::Finished) {
            ExitWait::Finished => return,
            ExitWait::Open => None,
            ExitWait::Waiting(waiting) => Some(waiting.stage),
        };
        let _span = crate::instrument::span("app.exit_wait");
        let deadline = std::time::Instant::now() + EXIT_WAIT_LIMIT;
        if stage != Some(Stage::Data) {
            let saves = self.writes_in_flight(cx);
            if !saves.is_empty() {
                if stage.is_none() {
                    self.persist_now(cx);
                }
                let unfinished = self.host.wait_for_writes(&saves, EXIT_WAIT_LIMIT);
                abandon_writes(&unfinished);
            }
            self.request_exit_writes(at, cx);
        }
        let unfinished = self.exit_data_writes.wait_until(deadline);
        if unfinished > 0 {
            log::warn!("app.data_writes_unfinished count={unfinished}");
        }
    }

    /// ウインドウを閉じる（タイトルバーの閉じるボタン・終了）。失うものがあれば確かめてから
    pub(super) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close_window(window, cx) {
            window.remove_window();
        }
    }

    /// アプリ全体の終了の受け口（[`crate::actions::Quit`]）: 終了してよければ（[`Self::may_quit`]）、終了する。
    /// 確かめるのは今の処理を終えてから（ウインドウのキーやメニューから来ると、そのウインドウを処理している間は
    /// そのウインドウに触れない）
    pub fn quit(cx: &mut App) {
        cx.defer(|cx| {
            if Self::may_quit(cx) {
                cx.quit();
            }
        });
    }

    /// 今終了してよいか。アプリ全体の終了の受け口（メインのウインドウがないとき = 最小化したウインドウだけのとき
    /// なども、終了が Workspace を通らずに直にここへ来る）から、どのウインドウにも失うものを確かめる
    /// （[`Self::loss_lets_window_close`]。待っているウインドウは確かめ終えている）。尋ねたウインドウは前に出す
    /// （最小化したままでは問いが見えない）。尋ねたら終了せず、「閉じる」でそのウインドウが閉じ、最後のウインドウが
    /// 閉じるとアプリが終わる。
    ///
    /// どこでも尋ねなければ、どのウインドウも書き終えるのを待つ（[`Self::exit_wait_lets_window_close`]）。どれも
    /// 待たずに閉じてよければ `true`（すぐ終了してよい）。待つウインドウがあれば、待たないウインドウは今閉じて
    /// `false` を返す（待つウインドウは書き終えてから閉じ、最後のウインドウが閉じるとアプリが終わる）
    pub fn may_quit(cx: &mut App) -> bool {
        let mut asked = false;
        let mut cleared = Vec::new();
        for handle in cx.windows() {
            let checked = handle.update(cx, |view, window, cx| {
                let workspace = Self::held_by(view, cx)?;
                let clear = workspace.update(cx, |workspace, cx| {
                    workspace.exit_wait.is_waiting() || workspace.loss_lets_window_close(window, cx)
                });
                if !clear {
                    window.activate_window();
                }
                Some(clear)
            });
            match checked {
                Ok(Some(true)) => cleared.push(handle),
                Ok(Some(false)) => asked = true,
                Ok(None) | Err(_) => {}
            }
        }
        if asked {
            return false;
        }
        let mut closable = Vec::new();
        let mut waiting = false;
        for handle in cleared {
            let closes = handle.update(cx, |view, window, cx| {
                let workspace = Self::held_by(view, cx)?;
                Some(workspace.update(cx, |workspace, cx| {
                    workspace.exit_wait_lets_window_close("quit", window, cx)
                }))
            });
            match closes {
                Ok(Some(true)) => closable.push(handle),
                Ok(Some(false)) => waiting = true,
                Ok(None) | Err(_) => {}
            }
        }
        if !waiting {
            return true;
        }
        for handle in closable {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        false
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
