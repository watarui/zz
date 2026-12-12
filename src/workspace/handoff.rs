//! 端末の `zz`（渡し役。[`crate::handoff`]）が動いている zz に渡したファイルを開き、ウインドウを前に出す。
//! `wait` の頼み（`zz --wait`）なら、開いたタブを全部閉じるまで待って返事をする。
//!
//! 頼みは外からウインドウへ届くもので、ウインドウから外界へ頼む口（`Host`）は通さない。macOS の「このアプリで開く」
//! （`on_open_urls`。[`super::arguments`]）と同じく、`main` が受け口のスレッドからチャネルに送り、ここが画面の
//! スレッドで受ける。画面を出さないテストは、受け口を開かずにチャネルへ直に送る。
//!
//! - 受けたら、開く前に渡し役へ `ok` を返す（[`Arrival::accept`]。開くのに時間がかかっても、渡し役が `ok` を待つ
//!   時間を使わない）。返せなければ開かない。受けるウインドウがなくて捨てた頼みには `ok` を返さない
//! - 開き方は起動の引数と同じ（[`Workspace::open_arguments`]: 開く・開いていれば選ぶ・位置・開けない知らせ）。
//!   起動のときにあった無題のタブを閉じるかは起動のときに決め終えているので、ここでは閉じない
//! - 待ちは Core の [`Waits`]。開き終えたら、各ファイルを引数と同じに読み解いてタブの ID にし（開く前に尋ねて
//!   いるファイルは、まだタブがないので開けなかった扱い）、タブを閉じるたび・ウインドウを閉じた・終了するときに
//!   知らせる。返事の口（[`Answer`]）は待ちの ID ごとに預かり、返事の依頼で取り出して 1 行書く

use std::collections::HashMap;

use gpui_kit::{App, Context, Window};
use smol::channel::Receiver;
use zz_core::app::tabs::{TabId, TabsEffect};
use zz_core::app::waits::{WaitEffect, WaitEvent, WaitId, Waits};
use zz_core::cli::Wait;
use zz_core::cli::handoff::Handoff;

use super::Workspace;
use super::arguments::ArgumentsThen;
use crate::handoff::listen::{Answer, Arrival};

/// `wait` の頼みの待ちと、待ちごとの返事の口
#[derive(Default)]
pub(super) struct Waiting {
    waits: Waits,
    answers: HashMap<WaitId, Answer>,
    /// 最後に振った待ちの ID
    last_id: u64,
}

impl Workspace {
    /// 渡された頼みを、届くたびに開いて前に出す（ウインドウを作ったあと、起動の引数を開いてから呼ぶ。
    /// ウインドウができる前に届いたものはチャネルに溜まっていて、ここで開く）
    pub fn receive_handoffs(
        arrivals: Receiver<Arrival>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(arrival) = arrivals.recv().await {
                // ウインドウがもうなければ、頼みは受けずに捨てる（`ok` を返さないので、渡し役は返事がないとして
                // 1 で終わる）
                let taken = this.update_in(cx, |this, window, cx| {
                    this.take_handoff(arrival, window, cx);
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// 頼み 1 つを受けて（渡し役に `ok` を返して）開き、ウインドウを前に出す。`wait` の頼みなら待ちを始める。
    /// `ok` を返せなければ（渡し役が待つのをやめた・切れた）開かない
    fn take_handoff(&mut self, arrival: Arrival, window: &mut Window, cx: &mut Context<Self>) {
        let Some((handoff, answer)) = arrival.accept() else {
            return;
        };
        let requests = handoff.requests();
        let then = match handoff.wait {
            // 待たない頼みの返事の口は使わない（捨てると渡し役とのつながりが切れる。渡し役はもう終わっている）
            Wait::No => {
                drop(answer);
                ArgumentsThen::Nothing
            }
            // 待ちは、裏で読むファイルを全部読み終えてから始める（開けなかったファイルにはタブがない）
            Wait::UntilClosed => ArgumentsThen::Wait { handoff, answer },
        };
        self.open_arguments_then(&requests, then, window, cx);
        bring_to_front(window, cx);
    }

    /// 開いた頼みのファイルのタブで待ちを始める（1 つもなければ、すぐ開けなかったと返事をする）。頼みのファイルを
    /// 全部読み終えてから呼ぶ（[`Workspace::finish_arguments`]）
    pub(super) fn start_wait(&mut self, handoff: &Handoff, answer: Answer, cx: &mut Context<Self>) {
        let tabs: Vec<TabId> = handoff
            .files
            .iter()
            .filter_map(|file| {
                let (path, _) = self.resolve(&file.path, file.place, cx);
                self.find_file(&path, cx).map(|(id, _)| id)
            })
            .collect();
        self.waiting.last_id += 1;
        let wait = WaitId::new(self.waiting.last_id);
        self.waiting.answers.insert(wait, answer);
        self.send_wait(WaitEvent::Started { wait, tabs });
    }

    /// タブの並びの依頼のうち、閉じたタブを待ちに知らせる（タブの状態機械に渡したら、毎回呼ぶ）
    pub(super) fn notify_waits_of_closed_tabs(&mut self, effects: &[TabsEffect]) {
        for effect in effects {
            if let TabsEffect::Discard(id) = effect {
                self.send_wait(WaitEvent::TabClosed(*id));
            }
        }
    }

    /// ウインドウを閉じた・終了する: 残りの待ちに、全部閉じたと返事をする
    pub(super) fn close_all_waits(&mut self) {
        self.send_wait(WaitEvent::AllClosed);
    }

    /// 待ちに入力を渡し、返事の依頼を当てる。待ちがなければ何もしない（タブを閉じるたびにログを書かない）
    fn send_wait(&mut self, event: WaitEvent) {
        if self.waiting.waits.is_empty() && !matches!(event, WaitEvent::Started { .. }) {
            return;
        }
        let shown = crate::logger::shape_at(log::Level::Debug, &event);
        let effects = self.waiting.waits.handle(event);
        if let Some(shown) = shown {
            log::debug!(
                "handoff.handled {shown} -> {}",
                crate::logger::shape(&effects)
            );
        }
        for WaitEffect::Answer { wait, outcome } in effects {
            if let Some(answer) = self.waiting.answers.remove(&wait) {
                answer.send(outcome);
            }
        }
    }
}

/// ウインドウを前に出す。macOS はアプリも前に出す（Linux で呼ぶと上流が毎回ログを書くだけなので呼ばない）。
/// Wayland では、外から頼まれて前に出る口がなく、出ないことがある（あきらめる）
fn bring_to_front(window: &mut Window, cx: &mut App) {
    window.activate_window();
    if cfg!(target_os = "macos") {
        cx.activate(true);
    }
}
