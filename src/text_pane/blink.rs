//! カーソルの点滅: いつから数えるか。
//!
//! 見え方（経過時間ごとの濃さと高さ・次に描き直す時）は Core の `layout::cursor::frame` が決め、Core の `view` が
//! 描くものの列に入れる。ここは数え始めた時を覚える。Core が返した「次に描き直す時」のとおりに描き直しを頼むのは
//! [`super::redraw`]。
//!
//! 時刻は GPUI の時計（`BackgroundExecutor::now`。描き直すタイマーと同じ時計）で数える。テストでは、進めたときだけ
//! 進む。

use std::time::Instant;

use gpui_kit::Window;

use super::{Reach, TextPane};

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
}

impl Blink {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            since: now,
            animating: Animating::No,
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
}
