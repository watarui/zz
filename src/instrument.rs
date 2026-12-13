//! 計装: 処理にかかった時間を測って集める。
//!
//! 手元だけで動くエディタなので、外へ送るテレメトリーは持たない。ここでいう計装は
//! 「あとで速くしたくなったときに、どこが遅いかがすぐ分かるようにしておく」ためのもの。
//!
//! ```ignore
//! let _span = instrument::span("file.load");   // 抜けるときに、かかった時間が記録される
//! ```
//!
//! - 名前ごとに、回数・合計・平均・百分位・最大を覚える（集計は `zz_core::metrics`。1 件ずつは覚えないので軽い）
//! - [`SLOW`] より長くかかったものは、その場でログに 1 行書く（`perf.slow span=file.load ms=45`。何が引っかかったかが
//!   時刻つきで残る）
//! - 終了するときと、ログを開くとき（`Open Log`）に、表をログに書く（`perf.report` の行のあとに表）
//! - 環境変数 `ZZ_SPANS_JSON` にパスを入れておくと、終了するときにそこへ同じ集計を JSON でも書く
//!   （直す前と後を、機械で比べるため）
//! - 起動から最初の描画までを `startup` として 1 回だけ記録する
//! - 画面のスレッドで走っている途中のスパンの名前を覚えておき、画面のスレッドが止まったときに
//!   見張り（[`watchdog`]）が「何の途中で止まっているか」をログに書く（`perf.stall`）
//! - 中にスパンを置けない要素（エディタコンポーネント）の配置と描画は、包む要素（[`element::timed`]）で外から測る
//!
//! 名前は `機能.処理`（`file.load` `vim.key` `table.render`）。測るのは、利用者の操作 1 回に当たるもの
//! （キー 1 つ・ファイルを開く・描き直し）と、大きさに比例して重くなるもの（解析・索引づくり）。
//! 記録は時刻を 2 回読んでロックを 1 回取るだけ（画面のスレッドでは、走っている途中を覚えるのにもう 2 回）なので、
//! キーごと・描画ごとに置いてよい。

pub mod element;
pub mod watchdog;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use zz_core::metrics::{Histogram, report as format_report};

/// これより長くかかった処理は、その場でログに書く（60 fps の 2 コマ分。操作が引っかかって感じられるあたり）
const SLOW: Duration = Duration::from_millis(32);

/// 名前ごとの分布。画面のスレッドのほか、裏で動く処理（ファイルの読み込みなど）からも記録する
static SPANS: Mutex<BTreeMap<&'static str, Histogram>> = Mutex::new(BTreeMap::new());

/// 画面のスレッドで走っている途中のスパンの名前（外側から順に）。見張り（[`watchdog`]）が別のスレッドから読む
static RUNNING: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

thread_local! {
    /// このスレッドが画面のスレッドか（[`mark_ui_thread`] で印をつける）。印のあるスレッドのスパンだけ [`RUNNING`] に載せる
    static ON_UI_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// ロックを取る。記録の途中で落ちたスレッドがあっても、集計は続ける
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(locked) => locked,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// 測っている途中の処理。捨てられるときに記録する
#[must_use = "変数に持っておく（すぐ捨てると何も測らない）"]
pub struct Span {
    name: &'static str,
    started: Instant,
    /// 走っている途中として [`RUNNING`] に載せたか（画面のスレッドで始めたものだけ載せる）
    listed: bool,
}

/// 測り始める
pub fn span(name: &'static str) -> Span {
    let listed = ON_UI_THREAD.with(Cell::get);
    if listed {
        lock(&RUNNING).push(name);
    }
    Span {
        name,
        started: Instant::now(),
        listed,
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if self.listed {
            let mut running = lock(&RUNNING);
            // 同じ名前のどれを外しても残る名前は変わらないので、最後に載せたものを外す
            if let Some(index) = running.iter().rposition(|name| *name == self.name) {
                running.remove(index);
            }
        }
        record(self.name, self.started.elapsed());
    }
}

/// いまのスレッドを画面のスレッドとする（以後ここで始めたスパンは、走っている途中を [`running`] で読める）
pub fn mark_ui_thread() {
    ON_UI_THREAD.with(|on| on.set(true));
}

/// 画面のスレッドで走っている途中のスパンの名前（外側から順に）
pub fn running() -> Vec<&'static str> {
    lock(&RUNNING).clone()
}

/// 時間をマイクロ秒で（収まらなければ最大）
fn micros(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX)
}

/// かかった時間を記録する
pub fn record(name: &'static str, elapsed: Duration) {
    let micros = micros(elapsed);
    if elapsed >= SLOW {
        log::info!("perf.slow span={name} ms={}", elapsed.as_millis());
    }
    lock(&SPANS).entry(name).or_default().record(micros);
}

/// ここまでの集計の表（合計時間の長い順）
pub fn report() -> String {
    let spans = lock(&SPANS);
    format_report(spans.iter().map(|(name, histogram)| (*name, histogram)))
}

/// 集計の表をログに書く（`perf.report` の行のあとに、改行して表）
pub fn log_report() {
    log::info!("perf.report\n{}", report());
}

/// 集計を JSON で書き出す先を指す環境変数（終了するときに書く。AI やスクリプトが前後を比べるため）
pub const REPORT_JSON_ENV: &str = "ZZ_SPANS_JSON";

/// ここまでの集計を、機械が読む形にする。名前ごとに、回数とマイクロ秒の合計・平均・p50・p95・最大
pub fn report_json() -> serde_json::Value {
    let spans = lock(&SPANS);
    to_json(spans.iter().map(|(name, histogram)| (*name, histogram)))
}

fn to_json<'a>(entries: impl IntoIterator<Item = (&'a str, &'a Histogram)>) -> serde_json::Value {
    let spans: serde_json::Map<String, serde_json::Value> = entries
        .into_iter()
        .filter(|(_, histogram)| histogram.count() > 0)
        .map(|(name, histogram)| {
            let row = serde_json::json!({
                "count": histogram.count(),
                "total_us": histogram.total_micros(),
                "mean_us": histogram.mean_micros(),
                "p50_us": histogram.percentile_micros(50),
                "p95_us": histogram.percentile_micros(95),
                "max_us": histogram.max_micros(),
            });
            (name.to_string(), row)
        })
        .collect();
    serde_json::json!({ "spans": spans })
}

/// 環境変数 [`REPORT_JSON_ENV`] があれば、そこへ集計の JSON を書く（書けなければログに残すだけ）
#[expect(
    clippy::disallowed_methods,
    reason = "終了のときに集計の JSON を書く（シナリオと計測のときだけ）"
)]
pub fn write_report_json() {
    let Some(path) = std::env::var_os(REPORT_JSON_ENV) else {
        return;
    };
    let written = serde_json::to_vec_pretty(&report_json())
        .map_err(std::io::Error::other)
        .and_then(|bytes| std::fs::write(&path, bytes));
    if let Err(error) = written {
        // 計装は logger より下の層なので、値の形（logger::value）は使わず、文字列の Debug の形で 1 行に書く
        log::warn!("perf.report_write_failed error={:?}", error.to_string());
    }
}

/// 起動した時刻（[`started`] で覚え、最初の描画で `startup` として記録する）
static STARTED: OnceLock<Instant> = OnceLock::new();
static FIRST_FRAME: Once = Once::new();

/// 起動の始まりを覚える（`main` の最初に 1 回）
pub fn started() {
    let _ = STARTED.set(Instant::now());
}

/// ウインドウを描いた。最初の 1 回だけ、起動からここまでを `startup` として記録する
/// （[`started`] を呼んでいなければ何もしない。テストでは記録しない）
pub fn frame_drawn() {
    if let Some(started) = STARTED.get() {
        FIRST_FRAME.call_once(|| record("startup", started.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_records_its_duration_under_its_name() {
        {
            let _span = span("test.instrument.span");
        }
        record("test.instrument.span", Duration::from_micros(250));
        let text = report();
        let line = text
            .lines()
            .find(|line| line.starts_with("test.instrument.span"))
            .unwrap();
        // 2 件（スパンと、じかに記録したもの）
        assert_eq!(line.split_whitespace().nth(1), Some("2"));
    }

    #[test]
    fn spans_on_the_ui_thread_are_listed_while_they_run() {
        let ours = || -> Vec<&str> {
            running()
                .into_iter()
                .filter(|name| name.starts_with("test.instrument.running"))
                .collect()
        };
        // 画面のスレッドでなければ載せない
        let unmarked = span("test.instrument.running.unmarked");
        assert_eq!(ours(), Vec::<&str>::new());
        drop(unmarked);
        mark_ui_thread();
        let outer = span("test.instrument.running.outer");
        let inner = span("test.instrument.running.inner");
        assert_eq!(
            ours(),
            [
                "test.instrument.running.outer",
                "test.instrument.running.inner"
            ]
        );
        // 外側が先に終わっても（入れ子になっていなくても）、終わったものだけを外す
        drop(outer);
        assert_eq!(ours(), ["test.instrument.running.inner"]);
        drop(inner);
        assert_eq!(ours(), Vec::<&str>::new());
    }

    #[test]
    fn json_report_has_counts_and_micros_by_name() {
        let mut slow = Histogram::new();
        slow.record(1_000);
        slow.record(3_000);
        let unused = Histogram::new();
        let json = to_json([("diff.build", &slow), ("unused", &unused)]);
        assert_eq!(
            json,
            serde_json::json!({
                "spans": {
                    "diff.build": {
                        "count": 2,
                        "total_us": 4_000,
                        "mean_us": 2_000,
                        "p50_us": 1_023,
                        "p95_us": 3_000,
                        "max_us": 3_000,
                    }
                }
            })
        );
    }
}
