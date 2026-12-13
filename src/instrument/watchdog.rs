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
//! - 場面の再生（`scene-player` の feature）は時計が試験用で、裏の仕事も同じスレッドで流すので、上の形では
//!   止まりが見えない。本物の時計と本物のスレッドで見張る（`start_for_scene`。判断は同じ [`Watch`]）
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
    start_with(cx, log_finding);
}

/// 見つけたことをログに書く（裏のスレッドで呼ばれる）
fn log_finding(finding: Finding) {
    log::warn!(
        "perf.stall state={} ms={}{}",
        finding.state(),
        finding.length().as_millis(),
        spans(finding, &super::running())
    );
}

/// 場面の再生で見張りを始める（画面のスレッドで、ウインドウを作る前に 1 回）。
///
/// 場面の再生は時計が試験用（進めた分だけ進む）で、裏の仕事も画面のスレッドで流す。GPUI の時計と executor で
/// 見張ると、どれだけ本物の時間がかかっても止まりに見えないので、本物の時計と本物のスレッドで見る。
/// 画面のスレッドが動いていることは、場面を流す側が、仕事の切れ目ごとに返り値の [`Heartbeat`] に残す
/// （試験用の時計が [`BEAT`] 進むごとにも残す。長く時計を進める手順の途中の切れ目）。
/// 書く行はふつうの起動と同じ（`perf.stall`）。
///
/// 製品が裏のスレッドで流す仕事（[`OFF_UI_SPANS`]）が走っている間は、止まりに数えない。場面の再生では画面の
/// スレッドで走るが、実物の画面は止まらないので、数えると場面のたびに実物にない止まりが出て、数が当てにならなくなる
#[cfg(feature = "scene-player")]
pub fn start_for_scene(cx: &mut App) -> Heartbeat {
    super::mark_ui_thread();
    let heartbeat = Heartbeat::new();
    let beating = heartbeat.clone();
    let clock = cx.background_executor().clone();
    cx.foreground_executor()
        .spawn(async move {
            loop {
                beating.touch();
                clock.timer(BEAT).await;
            }
        })
        .detach();
    let watched = heartbeat.clone();
    // 起こせなければ見張らないだけ（場面は流す）
    let _ = std::thread::Builder::new()
        .name("zz-scene-watchdog".to_string())
        .spawn(move || {
            watch_wall_clock(
                &watched,
                BEAT,
                || runs_off_ui_work(&super::running()),
                log_finding,
            );
        });
    heartbeat
}

/// 製品では裏のスレッドで流すスパン（I/O ワーカーで書く、セッションの書き出し。テストの環境は画面のスレッドで
/// 書く）。場面の再生では、これが走っている間を止まりに数えない。製品で画面のスレッドに移したら、ここから外す。
/// 終了するとき・ウインドウを閉じるときに、頼んだ書き出しを画面のスレッドで待つ間は、別の名前
/// （`app.exit_wait`）で測るので、ここに入れず、遅ければ止まりに数える
#[cfg(any(test, feature = "scene-player"))]
const OFF_UI_SPANS: [&str; 1] = ["session.persist"];

/// 走っている途中のスパンに、製品では裏のスレッドで流すものがあるか
#[cfg(any(test, feature = "scene-player"))]
pub(crate) fn runs_off_ui_work(running: &[&str]) -> bool {
    running.iter().any(|name| OFF_UI_SPANS.contains(name))
}

/// 本物の時計で、`interval` ごとに [`Heartbeat`] を見る（見張りのスレッドの中身）。ほかに持ち主がいなくなったら終わる。
/// `excused` が真の間（数えない仕事が走っている）は、今動いたものとして印を進める（終わったあとは、そこから数え直す）
#[cfg(any(test, feature = "scene-player"))]
fn watch_wall_clock(
    heartbeat: &Heartbeat,
    interval: Duration,
    excused: impl Fn() -> bool,
    report: impl Fn(Finding),
) {
    let mut watch = Watch::new(Instant::now());
    while Arc::strong_count(&heartbeat.0) > 1 {
        std::thread::sleep(interval);
        if excused() {
            heartbeat.touch();
        }
        let now = Instant::now();
        if let Some(finding) = watch.check(now, heartbeat.last(now)) {
            report(finding);
        }
    }
}

/// 場面の再生で、画面のスレッドが最後に動いていた本物の時刻（場面を流す側が書き、見張りのスレッドが読む）。
/// 休んでいる間（`None`）は、見張りは「今動いた」と見る
#[cfg(any(test, feature = "scene-player"))]
#[derive(Clone)]
pub struct Heartbeat(Arc<Mutex<Option<Instant>>>);

#[cfg(any(test, feature = "scene-player"))]
impl Heartbeat {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Some(Instant::now()))))
    }

    /// 今動いている（休んでいたら、見張りに戻る）
    pub fn beat(&self) {
        *lock(&self.0) = Some(Instant::now());
    }

    /// 見張りを休ませる（次の [`Self::beat`] まで）。場面を流す道具そのものの仕事（絵を撮って書く・後始末）を、
    /// 画面のスレッドが止まったと数えないため
    pub fn rest(&self) {
        *lock(&self.0) = None;
    }

    /// 今動いている（休んでいる間は、休んだまま）
    fn touch(&self) {
        if let Some(last) = lock(&self.0).as_mut() {
            *last = Instant::now();
        }
    }

    /// 最後に動いていた時刻（休んでいる間は `now`）
    fn last(&self, now: Instant) -> Instant {
        lock(&self.0).unwrap_or(now)
    }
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

    /// 場面の再生の見張り（本物の時計と本物のスレッド）は、時刻が残らなくなって [`THRESHOLD`] たつと止まり始めを、
    /// また残ると動き出しを知らせ、持ち主がいなくなると終わる（本物の時間を [`THRESHOLD`] より少し長く待つ）
    #[test]
    fn the_wall_clock_watcher_reports_a_silent_heartbeat() {
        let heartbeat = Heartbeat::new();
        let silent = heartbeat.clone();
        let (sender, found) = std::sync::mpsc::channel();
        let watcher = std::thread::spawn(move || {
            watch_wall_clock(
                &silent,
                ms(50),
                || false,
                |finding| {
                    let _ = sender.send(finding);
                },
            );
        });
        let silent_since = Instant::now();
        // 混んだ機械でも待てるように、上限は長めに取る（ふつうは THRESHOLD のすぐあとに届く）
        let limit = THRESHOLD * 10;
        let stalled = found.recv_timeout(limit);
        assert!(
            matches!(stalled, Ok(Finding::Stalled(length)) if length >= THRESHOLD),
            "{stalled:?}"
        );
        assert!(silent_since.elapsed() >= THRESHOLD);
        heartbeat.beat();
        let resumed = found.recv_timeout(limit);
        assert!(
            matches!(resumed, Ok(Finding::Resumed(length)) if length >= THRESHOLD),
            "{resumed:?}"
        );
        drop(heartbeat);
        watcher.join().unwrap();
    }

    /// 数えない仕事が走っている間は、時刻が残らなくても止まりと言わない。終わると、そこから数え直す
    #[test]
    fn the_wall_clock_watcher_does_not_blame_excused_work() {
        let heartbeat = Heartbeat::new();
        let silent = heartbeat.clone();
        let excused = Arc::new(Mutex::new(true));
        let asked = Arc::clone(&excused);
        let (sender, found) = std::sync::mpsc::channel();
        let watcher = std::thread::spawn(move || {
            watch_wall_clock(
                &silent,
                ms(50),
                move || *lock(&asked),
                |finding| {
                    let _ = sender.send((Instant::now(), finding));
                },
            );
        });
        // 止まりと言う長さより長く、何も届かない
        assert!(found.recv_timeout(THRESHOLD + ms(500)).is_err());
        *lock(&excused) = false;
        // 数えない仕事の間に見張りが最後に残した時刻。見張りは `interval` おきにしか残さず、負荷で休みが延びると
        // 仕事が終わった時刻よりずっと前になるので、テストの側の時計でなくこれから測る（このあとに残ると、遅くなるだけ）
        let last_touch = heartbeat.last(Instant::now());
        // 数えない仕事の間は数え直し続けるので、届くのは最後に残した時刻から THRESHOLD たったあと
        let stalled = found.recv_timeout(THRESHOLD * 10);
        assert!(
            matches!(stalled, Ok((at, Finding::Stalled(_))) if at.duration_since(last_touch) >= THRESHOLD),
            "{stalled:?}"
        );
        drop(heartbeat);
        watcher.join().unwrap();
    }

    /// 数えないのは、製品が裏のスレッドで流すスパンが走っている間だけ
    #[test]
    fn only_off_ui_spans_excuse_a_stall() {
        assert!(runs_off_ui_work(&["session.persist"]));
        assert!(runs_off_ui_work(&["frame", "session.persist"]));
        assert!(!runs_off_ui_work(&["vim.key", "session.restore"]));
        assert!(!runs_off_ui_work(&["app.exit_wait"]));
        assert!(!runs_off_ui_work(&[]));
    }

    /// 休んでいる間は「今動いた」と見せ、試験用の時計からの印（`touch`）では休みが明けない
    #[test]
    fn a_resting_heartbeat_looks_alive_until_the_next_beat() {
        let heartbeat = Heartbeat::new();
        let later = Instant::now() + ms(60_000);
        assert!(heartbeat.last(later) < later);
        heartbeat.rest();
        assert_eq!(heartbeat.last(later), later);
        heartbeat.touch();
        assert_eq!(heartbeat.last(later), later);
        heartbeat.beat();
        assert!(heartbeat.last(later) < later);
        // 動いている間の印は、時刻を新しくする
        let before = heartbeat.last(later);
        std::thread::sleep(ms(2));
        heartbeat.touch();
        assert!(heartbeat.last(later) > before);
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
