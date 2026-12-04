//! 計装: 処理にかかった時間を測って集める。
//!
//! 手元だけで動くエディタなので、外へ送るテレメトリーは持たない。ここでいう計装は
//! 「あとで速くしたくなったときに、どこが遅いかがすぐ分かるようにしておく」ためのもの。
//!
//! ```ignore
//! let _span = telemetry::span("file.load");   // 抜けるときに、かかった時間が記録される
//! ```
//!
//! - 名前ごとに、回数・合計・平均・百分位・最大を覚える（集計は `zz_core::metrics`。1 件ずつは覚えないので軽い）
//! - [`SLOW`] より長くかかったものは、その場でログに 1 行書く（何が引っかかったかが時刻つきで残る）
//! - 終了するときと、パレットの「Show Performance Report」で、表をログに書く
//!
//! 名前は `機能.処理`（`file.load` `vim.key` `grid.render`）。測るのは、利用者の操作 1 回に当たるもの
//! （キー 1 つ・ファイルを開く・描き直し）と、大きさに比例して重くなるもの（解析・索引づくり）。
//! 記録は時刻を 2 回読んでロックを 1 回取るだけなので、キーごと・描画ごとに置いてよい。

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use zz_core::metrics::{Histogram, format_micros, report as format_report};

/// これより長くかかった処理は、その場でログに書く（60 fps の 2 コマ分。操作が引っかかって感じられるあたり）
const SLOW: Duration = Duration::from_millis(32);

/// 名前ごとの分布。画面のスレッドのほか、裏で動く処理（ファイルの読み込みなど）からも記録する
static SPANS: Mutex<BTreeMap<&'static str, Histogram>> = Mutex::new(BTreeMap::new());

/// 測っている途中の処理。捨てられるときに記録する
#[must_use = "変数に持っておく（すぐ捨てると何も測らない）"]
pub struct Span {
    name: &'static str,
    started: Instant,
}

/// 測り始める
pub fn span(name: &'static str) -> Span {
    Span {
        name,
        started: Instant::now(),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        record(self.name, self.started.elapsed());
    }
}

/// かかった時間を記録する
pub fn record(name: &'static str, elapsed: Duration) {
    let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
    if elapsed >= SLOW {
        log::info!("slow: {name} took {}", format_micros(micros));
    }
    // 記録の途中で落ちたスレッドがあっても、集計は続ける
    let mut spans = match SPANS.lock() {
        Ok(spans) => spans,
        Err(poisoned) => poisoned.into_inner(),
    };
    spans.entry(name).or_default().record(micros);
}

/// ここまでの集計の表（合計時間の長い順）
pub fn report() -> String {
    let spans = match SPANS.lock() {
        Ok(spans) => spans,
        Err(poisoned) => poisoned.into_inner(),
    };
    format_report(spans.iter().map(|(name, histogram)| (*name, histogram)))
}

/// 集計の表をログに書く
pub fn log_report() {
    log::info!("performance report\n{}", report());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_records_its_duration_under_its_name() {
        {
            let _span = span("test.telemetry.span");
        }
        record("test.telemetry.span", Duration::from_micros(250));
        let text = report();
        let line = text
            .lines()
            .find(|line| line.starts_with("test.telemetry.span"))
            .unwrap();
        // 2 件（スパンと、じかに記録したもの）
        assert_eq!(line.split_whitespace().nth(1), Some("2"));
    }
}
