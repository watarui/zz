//! 使用回数の書き戻し（貯める所 [`crate::usage`] から、外界の累計 `Host::merge_usage` へ）。
//!
//! 書くのは次の時:
//!
//! - 一定の間隔（[`USAGE_WRITE_INTERVAL`]）ごと。貯めたものがなければ書かない。読む・足す・書くは裏のスレッドで
//! - ウインドウを閉じた時（`Workspace` が消える時）と終了する時。その場で書く（セッションの書き出しと同じ所）
//! - 使用回数の表を開く直前（`Workspace::open_usage`。空でも書く）
//!
//! 数えないことにしていれば、何も書かない（取り出せない）。書いたら debug の行（`usage.saved at= names=`。名前の数で、
//! 名前は書かない）を 1 行書く。書けなければ取り出したものを貯める所へ戻し（次に書く時に入る）、warn を 1 行書く。
//! ここでは利用者に知らせない（間隔ごとに知らせると煩く、閉じる・終了する時は知らせる先がない）。異常終了では、
//! 最後に書いてからの分を失う。2 つの zz が同時に書くと、読んでから書くまでが重なった時に片方の増分が落ちる
//! （ファイルは壊れない）。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Context, Task};

use super::Workspace;
use crate::host::Host;
use crate::usage::TakenUsage;

/// 貯めた使用回数を書き戻す間隔
pub(super) const USAGE_WRITE_INTERVAL: Duration = Duration::from_mins(5);

/// 一定の間隔で、貯めた使用回数を外界の累計に書き戻し続ける（貯めたものがなければ書かない）。
/// 返した `Task` を捨てると止まる
pub(super) fn write_usage_periodically(
    host: Arc<dyn Host>,
    cx: &mut Context<Workspace>,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(USAGE_WRITE_INTERVAL).await;
            let Ok(taken) = this.update(cx, |_, cx| take_usage(cx)) else {
                break;
            };
            let Some(taken) = taken else {
                continue;
            };
            let host = host.clone();
            let failed = cx
                .background_executor()
                .spawn(async move {
                    match host.merge_usage(&taken.delta()) {
                        Ok(_) => {
                            log_saved("interval", &taken);
                            None
                        }
                        Err(error) => Some((taken, error)),
                    }
                })
                .await;
            if let Some((taken, error)) = failed {
                log::warn!("usage.save_failed error={}", crate::logger::value(&error));
                cx.update(|cx| crate::usage::tally(cx).put_back(taken));
            }
        }
    })
}

impl Workspace {
    /// 貯めた使用回数を、その場で書き戻す（`at` はログに書く時の名前。ウインドウを閉じる時は `close`、終了する時は
    /// `quit`）。貯めたものがなければ書かない。書けなければ貯める所へ戻し、ログに残す
    pub(super) fn write_usage_now(&self, at: &'static str, cx: &mut App) {
        let Some(taken) = take_usage(cx) else {
            return;
        };
        match self.host.merge_usage(&taken.delta()) {
            Ok(_) => log_saved(at, &taken),
            Err(error) => {
                log::warn!("usage.save_failed error={}", crate::logger::value(&error));
                crate::usage::tally(cx).put_back(taken);
            }
        }
    }
}

/// 書き戻したことを debug の行に残す（`at` は書いた時: `interval`・`close`・`quit`・`table`。名前の数だけで、
/// 名前は書かない）
pub(super) fn log_saved(at: &'static str, taken: &TakenUsage) {
    log::debug!("usage.saved at={at} names={}", taken.len());
}

/// 貯めたものを取り出す。数えていない・何も貯めていなければ `None`（書かない）
fn take_usage(cx: &mut App) -> Option<TakenUsage> {
    crate::usage::tally(cx)
        .take()
        .filter(|taken| !taken.is_empty())
}
