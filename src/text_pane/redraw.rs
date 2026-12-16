//! 次に描き直す時の仕掛け: カーソルの点滅とスクロールバーのつまみの出し方（どちらも Core が決める）がまとめて返した
//! 「次に描き直す時」のとおりに、描き直しを頼む。
//!
//! 毎フレームなら次のフレームを、何ミリ秒後ならタイマーを仕掛け、変わらないならタイマーを止める。何もしていない間
//! （点滅し終えた・つまみが消えた）は、タイマーを回さない。

use std::time::{Duration, Instant};

use gpui_kit::{Context, Task, Window};
use zz_core::layout::cursor::Redraw;

use super::TextPane;

/// 同じころに仕掛けたタイマーとみなす幅（これより早く鳴るタイマーが残っていれば、仕掛け直さない）
const TIMER_SLACK: Duration = Duration::from_millis(5);

/// 次に描き直すタイマー
#[derive(Default)]
pub(super) struct RedrawTimer {
    /// 鳴る時刻と、捨てると止まる処理
    timer: Option<(Instant, Task<()>)>,
}

impl RedrawTimer {
    /// 描き直すタイマーを仕掛けているか（テストが読む）
    #[cfg(test)]
    pub(super) fn is_waiting(&self) -> bool {
        self.timer.is_some()
    }
}

impl TextPane {
    /// Core が返した次に描き直す時 `redraw` のとおりに、描き直しを頼む
    pub(super) fn schedule_redraw(
        &mut self,
        redraw: Redraw,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match redraw {
            Redraw::EveryFrame => {
                self.redraw.timer = None;
                window.request_animation_frame();
            }
            Redraw::After(ms) => {
                let due = now + Duration::from_millis(ms);
                // 同じころに鳴るタイマーが残っていれば、それを待つ
                if self
                    .redraw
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
                        this.redraw.timer = None;
                        cx.notify();
                    });
                });
                self.redraw.timer = Some((due, task));
            }
            Redraw::Never => self.redraw.timer = None,
        }
    }
}
