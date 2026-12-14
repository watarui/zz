//! カーソルの点滅: いつから数えるかと、次に描き直す時の仕掛け。
//!
//! 見え方（経過時間ごとの濃さと高さ・次に描き直す時）は Core の `layout::cursor::frame` が決め、Core の `view` が
//! 描くものの列に入れる。ここは数え始めた時を覚え、Core が返した「次に描き直す時」のとおりに描き直しを頼む。
//! 何もしていない間（点滅しない種類・点滅し終えた・フォーカスがない）は、タイマーを回さない。
//!
//! 時刻は GPUI の時計（`BackgroundExecutor::now`。描き直すタイマーと同じ時計）で数える。テストでは、進めたときだけ
//! 進む。

use std::time::{Duration, Instant};

use gpui_kit::{Context, Task, Window};
use zz_core::layout::cursor::Redraw;

use super::{Reach, TextPane};

/// 同じころに仕掛けたタイマーとみなす幅（これより早く鳴るタイマーが残っていれば、仕掛け直さない）
const TIMER_SLACK: Duration = Duration::from_millis(5);

/// 点滅させているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Animating {
    /// フォーカスがあり、ウインドウが前にある
    Yes,
    /// 点滅させない（見せたまま）
    No,
}

/// カーソルの点滅の状態
pub(super) struct Blink {
    /// 点滅を数え始めた時（打鍵やカーソルの移動のあと、ウインドウやタブに戻ってきたとき）
    since: Instant,
    /// 最後に描いたときに点滅させていたか（させていなかったなら、次に点滅させるときに数え直す）
    animating: Animating,
    /// 次に描き直すタイマー（鳴る時刻と、捨てると止まる処理）
    timer: Option<(Instant, Task<()>)>,
}

impl Blink {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            since: now,
            animating: Animating::No,
            timer: None,
        }
    }

    /// 打鍵やカーソルの移動のあと: 点滅を始めから数え直す
    pub(super) fn restart(&mut self, now: Instant) {
        self.since = now;
    }

    /// 描くとき: 点滅させるかを合わせ、数え始めてからのミリ秒を返す。点滅させないなら `None`（見せたまま）。
    /// 点滅させていなかったのに点滅させるなら、数え直す（ウインドウやタブに戻ってきたとき）
    pub(super) fn elapsed(&mut self, animating: Animating, now: Instant) -> Option<u64> {
        if animating == Animating::Yes && self.animating == Animating::No {
            self.since = now;
        }
        self.animating = animating;
        match animating {
            Animating::Yes => {
                let since = now.saturating_duration_since(self.since).as_millis();
                Some(u64::try_from(since).unwrap_or(u64::MAX))
            }
            Animating::No => None,
        }
    }

    /// 点滅を数え始めた時（テストが読む）
    #[cfg(test)]
    pub(super) fn started(&self) -> Instant {
        self.since
    }

    /// 描き直すタイマーを仕掛けているか（テストが読む）
    #[cfg(test)]
    pub(super) fn is_waiting(&self) -> bool {
        self.timer.is_some()
    }
}

impl TextPane {
    /// 点滅させるか: 編集するタブの画面で、フォーカスがあり、ウインドウが前にあるとき
    pub(super) fn animating(&self, window: &Window) -> Animating {
        let focused = self
            .focus_handle()
            .is_some_and(|focus| focus.is_focused(window));
        if self.input.reach() == Reach::Editing && focused && window.is_window_active() {
            Animating::Yes
        } else {
            Animating::No
        }
    }

    /// Core が返した次に描き直す時 `redraw` のとおりに、描き直しを頼む。毎フレームなら次のフレームを、何ミリ秒後
    /// ならタイマーを仕掛け、変わらないならタイマーを止める
    pub(super) fn schedule_redraw(
        &mut self,
        redraw: Redraw,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match redraw {
            Redraw::EveryFrame => {
                self.blink.timer = None;
                window.request_animation_frame();
            }
            Redraw::After(ms) => {
                let due = now + Duration::from_millis(ms);
                // 同じころに鳴るタイマーが残っていれば、それを待つ
                if self
                    .blink
                    .timer
                    .as_ref()
                    .is_some_and(|(at, _)| *at <= due + TIMER_SLACK)
                {
                    return;
                }
                let timer = cx.background_executor().timer(Duration::from_millis(ms));
                let task = cx.spawn(async move |this, cx| {
                    timer.await;
                    // 画面が閉じていれば、描き直すものはない
                    let _ = this.update(cx, |this, cx| {
                        this.blink.timer = None;
                        cx.notify();
                    });
                });
                self.blink.timer = Some((due, task));
            }
            Redraw::Never => self.blink.timer = None,
        }
    }
}
