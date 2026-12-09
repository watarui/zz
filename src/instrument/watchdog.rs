//! 画面のスレッドの見張り。
//!
//! 画面のスレッドが重い処理で長く止まると、ウインドウが応答しなくなる（Wayland ではコンポジタに切られて
//! 落ちることもある）。止まっている間は画面のスレッドからは何も書けないので、裏のスレッドから見張り、
//! 止まっていればログに `perf.stall` の行を書く（`perf.stall state=started ms=2000 spans=diff.build>diff.listings`）。
//! 場面（`cargo xtask shot`）は、止まり始めの行（`state=started`）を数えて報告する（場面は落とさない）。
//!
//! - 画面のスレッドは [`BEAT`] ごとに、動いている時刻を残す（[`Pulse`]）
//! - 裏のスレッドは [`BEAT`] ごとにその時刻を見て、[`THRESHOLD`] より古ければ止まり始めとして書く。
//!   止まり続けていれば応答のない長さが倍になるごとにもう一度、動き出したら止まっていた長さを書く。
//!   止まっている間の行には、画面のスレッドで走っている途中のスパン（[`super::running`]）の名前を添える
//! - 判断（[`Watch`]）は時刻を受け取るだけ。時刻と待ちは GPUI の executor のものを使う（テストでは時計を進める）
//! - 見張りそのものが [`THRESHOLD`] 以上遅れて起きたとき（プロセスごと止められていた・裏のスレッドが
//!   詰まっていた）は、画面のスレッドのせいにしない
//!
//! 常時の負荷は、画面のスレッドと裏のスレッドで、それぞれ [`BEAT`] ごとに時刻を読んでロックを 1 回取るだけ。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::{App, BackgroundExecutor};

use super::lock;

/// これより長く画面のスレッドから応答がなければ、止まっているとしてログに書く
pub const THRESHOLD: Duration = Duration::from_secs(2);

/// 画面のスレッドが時刻を残す間隔と、裏のスレッドがそれを見る間隔
pub const BEAT: Duration = Duration::from_millis(500);

/// 見張りを始める（画面のスレッドで、起動したときに 1 回）
pub fn start(cx: &mut App) {
    super::mark_ui_thread();
    start_with(cx, |finding| {
        log::warn!(
            "perf.stall state={} ms={}{}",
            finding.state(),
            finding.length().as_millis(),
            spans(finding, &super::running())
        );
    });
}

/// 見張りを始める。見つけたことは `report` に渡す（裏のスレッドで呼ばれる）。画面のスレッドが時刻を残す先を返す
fn start_with(cx: &mut App, report: impl Fn(Finding) + Send + 'static) -> Pulse {
    let executor = cx.background_executor().clone();
    let pulse = Pulse::new(executor.now());
    let beating = pulse.clone();
    let clock = executor.clone();
    cx.foreground_executor()
        .spawn(async move {
            loop {
                beating.beat(clock.now());
                clock.timer(BEAT).await;
            }
        })
        .detach();
    executor
        .spawn(watch(executor.clone(), pulse.clone(), report))
        .detach();
    pulse
}

/// 裏のスレッドで、[`BEAT`] ごとに画面のスレッドが最後に動いた時刻を見る
async fn watch(executor: BackgroundExecutor, pulse: Pulse, report: impl Fn(Finding)) {
    let mut watch = Watch::new(executor.now());
    loop {
        executor.timer(BEAT).await;
        if let Some(finding) = watch.check(executor.now(), pulse.last()) {
            report(finding);
        }
    }
}

/// 画面のスレッドが最後に動いていた時刻（画面のスレッドが書き、見張りが読む）
#[derive(Clone)]
struct Pulse(Arc<Mutex<Instant>>);

impl Pulse {
    fn new(now: Instant) -> Self {
        Self(Arc::new(Mutex::new(now)))
    }

    fn beat(&self, now: Instant) {
        *lock(&self.0) = now;
    }

    fn last(&self) -> Instant {
        *lock(&self.0)
    }
}

/// 見張りが見つけたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finding {
    /// 止まり始めた（応答のない長さ）
    Stalled(Duration),
    /// まだ止まっている（応答のない長さ。前に書いたときの倍になった）
    Still(Duration),
    /// 動き出した（止まる前の最後の応答から、動き出した応答まで。止まっていた長さより最大 [`BEAT`] 長い）
    Resumed(Duration),
}

impl Finding {
    /// ログの `state=` に書く語
    fn state(self) -> &'static str {
        match self {
            Self::Stalled(_) => "started",
            Self::Still(_) => "still",
            Self::Resumed(_) => "resumed",
        }
    }

    /// ログの `ms=` に書く長さ（止まり始め・まだ止まっているは応答のない長さ、動き出したは止まっていた長さ）
    fn length(self) -> Duration {
        match self {
            Self::Stalled(length) | Self::Still(length) | Self::Resumed(length) => length,
        }
    }
}

/// ログの行の終わりに添える、画面のスレッドで走っている途中のスパン（` spans=diff.build>diff.listings`。外側から順に）。
/// 止まっている間の行だけに添え、走っているものがなければ添えない
fn spans(finding: Finding, running: &[&str]) -> String {
    if running.is_empty() || matches!(finding, Finding::Resumed(_)) {
        String::new()
    } else {
        format!(" spans={}", running.join(">"))
    }
}

/// 見張りの判断。時刻を受け取るだけで、時計は読まない
struct Watch {
    /// 前に見た時刻（見張りそのものが遅れて起きたかを見分ける）
    checked: Instant,
    /// 止まっている間: 止まる前の最後の応答の時刻と、次に「まだ止まっている」と書く長さ
    stall: Option<(Instant, Duration)>,
}

impl Watch {
    fn new(now: Instant) -> Self {
        Self {
            checked: now,
            stall: None,
        }
    }

    /// `now` に見たら、画面のスレッドが最後に動いた時刻は `beat` だった
    fn check(&mut self, now: Instant, beat: Instant) -> Option<Finding> {
        let late = now.saturating_duration_since(self.checked);
        self.checked = now;
        let silent = now.saturating_duration_since(beat);
        match &mut self.stall {
            Some((since, _)) if beat > *since => {
                let length = beat.saturating_duration_since(*since);
                self.stall = None;
                Some(Finding::Resumed(length))
            }
            Some((_, next)) => {
                if silent < *next {
                    return None;
                }
                *next = silent * 2;
                Some(Finding::Still(silent))
            }
            None if silent < THRESHOLD || late >= THRESHOLD => None,
            None => {
                self.stall = Some((beat, silent * 2));
                Some(Finding::Stalled(silent))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    const fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    /// `start` から `at` ごとに見張りが見た結果（画面のスレッドの最後の応答は `beats` のうち、そのとき以前で最後のもの）
    fn watched(at: &[u64], beats: &[u64]) -> Vec<(u64, Finding)> {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        at.iter()
            .filter_map(|&now| {
                let beat = beats
                    .iter()
                    .rev()
                    .find(|&&beat| beat <= now)
                    .copied()
                    .unwrap_or(0);
                watch
                    .check(start + ms(now), start + ms(beat))
                    .map(|finding| (now, finding))
            })
            .collect()
    }

    /// 0.5 秒ごとに見た時刻（`to` ミリ秒まで）
    fn every_beat(to: u64) -> Vec<u64> {
        (1..=to / 500).map(|beat| beat * 500).collect()
    }

    #[test]
    fn a_ui_thread_that_keeps_beating_is_never_reported() {
        let checks = every_beat(10_000);
        assert_eq!(watched(&checks, &checks), []);
        // 少し遅れる（2 秒には届かない）ことはある
        assert_eq!(
            watched(&checks, &[0, 1_900, 3_700, 5_500, 7_400, 9_000]),
            []
        );
    }

    #[test]
    fn a_stall_is_reported_when_it_starts_as_it_doubles_and_when_it_ends() {
        // 1 秒に応答したあと、10.3 秒まで止まる（動き出したら、また 0.5 秒ごとに応答する）
        let beats = [500, 1_000, 10_300, 10_800, 11_300, 11_800];
        let findings = watched(&every_beat(12_000), &beats);
        assert_eq!(
            findings,
            [
                (3_000, Finding::Stalled(ms(2_000))),
                (5_000, Finding::Still(ms(4_000))),
                (9_000, Finding::Still(ms(8_000))),
                (10_500, Finding::Resumed(ms(9_300))),
            ]
        );
    }

    #[test]
    fn the_watcher_waking_late_is_not_blamed_on_the_ui_thread() {
        // 見張りも画面のスレッドも 1 秒から 6 秒まで止まっていた（プロセスごと止められていた）
        assert_eq!(
            watched(&[500, 1_000, 6_000, 6_500], &[500, 1_000, 6_200]),
            []
        );
        // 見張りだけが遅れても、画面のスレッドが動いていれば何も書かない
        assert_eq!(watched(&[500, 4_000, 4_500], &every_beat(5_000)), []);
    }

    #[test]
    fn findings_name_the_spans_running_on_the_ui_thread() {
        let line = |finding: Finding, running: &[&str]| {
            format!(
                "perf.stall state={} ms={}{}",
                finding.state(),
                finding.length().as_millis(),
                spans(finding, running)
            )
        };
        // 場面（`cargo xtask shot`）は、止まり始めの行の頭（`perf.stall state=started`）を数える
        assert_eq!(
            line(
                Finding::Stalled(ms(2_000)),
                &["diff.build", "diff.listings"]
            ),
            "perf.stall state=started ms=2000 spans=diff.build>diff.listings"
        );
        assert_eq!(
            line(Finding::Still(ms(4_500)), &[]),
            "perf.stall state=still ms=4500"
        );
        assert_eq!(
            line(Finding::Resumed(ms(41_250)), &["diff.build"]),
            "perf.stall state=resumed ms=41250"
        );
    }

    /// GPUI の時計で、裏のスレッドの見張りが止まり始めと動き出しを書く
    #[gpui_kit::test]
    fn the_watcher_runs_on_the_background_executor(cx: &mut TestAppContext) {
        let executor = cx.executor();
        let pulse = Pulse::new(executor.now());
        let found = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&found);
        executor
            .spawn(watch(executor.clone(), pulse.clone(), move |finding| {
                lock(&sink).push(finding);
            }))
            .detach();
        executor.advance_clock(ms(1_500));
        assert_eq!(*lock(&found), []);
        executor.advance_clock(ms(500));
        assert_eq!(*lock(&found), [Finding::Stalled(ms(2_000))]);
        executor.advance_clock(ms(1_000));
        pulse.beat(executor.now());
        executor.advance_clock(ms(500));
        assert_eq!(
            *lock(&found),
            [Finding::Stalled(ms(2_000)), Finding::Resumed(ms(3_000))]
        );
    }

    /// 起動したときの形（画面のスレッドが時刻を残す）では、動いている間は何も書かない
    #[gpui_kit::test]
    fn a_running_app_is_not_reported(cx: &mut TestAppContext) {
        let found = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&found);
        let pulse = cx.update(|cx| start_with(cx, move |finding| lock(&sink).push(finding)));
        let executor = cx.executor();
        let started = executor.now();
        executor.advance_clock(ms(10_000));
        assert_eq!(*lock(&found), []);
        // 画面のスレッドは時刻を残し続けている（見張りが空回りしているのではない）
        assert!(pulse.last() > started);
        assert!(executor.now().saturating_duration_since(pulse.last()) <= BEAT);
    }
}
