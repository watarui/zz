//! 処理時間の分布（計装の集計）。
//!
//! zz は手元だけで動くエディタなので、外へ送るメトリクスは持たない。代わりに「どの処理に何回・どれだけ
//! かかったか」を動いているあいだ覚えておき、ログに表として書く。遅くなったときに、どこを直すかの手がかりにする。
//!
//! 時刻は読まない（Functional Core）。かかった時間を測るのは Shell で、ここは受け取った数を集計するだけ。
//!
//! 分布は 2 の累乗ごとのバケツで持つ（1 件ずつは覚えない）。記録は足し算だけで、何件記録しても大きさが変わらない。
//! そのぶん百分位は「そのバケツの上限」までしか分からない（本当の値の 2 倍未満）。遅い処理を探すにはそれで足りる。

use std::fmt::Write as _;

/// バケツの数。最後のバケツは 2^30 マイクロ秒（約 18 分）以上をまとめる
const BUCKETS: usize = 32;

/// マイクロ秒で測った処理時間の分布
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    count: u64,
    total_micros: u64,
    max_micros: u64,
    /// `buckets[i]` は、ビット長が `i` の値（`2^(i-1) ..= 2^i - 1`。`i = 0` は 0）の件数
    buckets: [u64; BUCKETS],
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

impl Histogram {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            count: 0,
            total_micros: 0,
            max_micros: 0,
            buckets: [0; BUCKETS],
        }
    }

    /// 1 件記録する（合計はあふれたら上限で止める）
    pub fn record(&mut self, micros: u64) {
        self.count = self.count.saturating_add(1);
        self.total_micros = self.total_micros.saturating_add(micros);
        self.max_micros = self.max_micros.max(micros);
        let bucket = &mut self.buckets[bucket_of(micros)];
        *bucket = bucket.saturating_add(1);
    }

    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }

    #[must_use]
    pub const fn total_micros(&self) -> u64 {
        self.total_micros
    }

    #[must_use]
    pub const fn max_micros(&self) -> u64 {
        self.max_micros
    }

    /// 平均。1 件もなければ `None`
    #[must_use]
    pub fn mean_micros(&self) -> Option<u64> {
        self.total_micros.checked_div(self.count)
    }

    /// 百分位（`percent` は 0〜100。超えた分は 100 として扱う）。1 件もなければ `None`。
    ///
    /// 返すのは、その順位の値が入っているバケツの上限（最大値は超えない）。
    /// 本当の値 `v` に対して `v <= 返す値 <= max(2v - 1, v)` が成り立つ
    #[must_use]
    pub fn percentile_micros(&self, percent: u8) -> Option<u64> {
        if self.count == 0 {
            return None;
        }
        // 小さいほうから数えて何件目か（1 始まり。切り上げ）
        let percent = u128::from(percent.min(100));
        let rank = (u128::from(self.count) * percent).div_ceil(100).max(1);
        let mut seen: u128 = 0;
        for (bucket, &count) in self.buckets.iter().enumerate() {
            seen += u128::from(count);
            if seen >= rank {
                return Some(upper_bound(bucket).min(self.max_micros));
            }
        }
        Some(self.max_micros)
    }
}

/// 値が入るバケツ（ビット長。大きすぎる値は最後のバケツ）
fn bucket_of(micros: u64) -> usize {
    let bits = micros.bit_width();
    usize::try_from(bits).map_or(BUCKETS - 1, |bits| bits.min(BUCKETS - 1))
}

/// バケツに入る最大の値
fn upper_bound(bucket: usize) -> u64 {
    if bucket >= BUCKETS - 1 {
        u64::MAX
    } else {
        (1u64 << bucket) - 1
    }
}

/// 名前ごとの分布を、合計時間の長い順の表にする（ログに書く形）
#[must_use]
pub fn report<'a>(entries: impl IntoIterator<Item = (&'a str, &'a Histogram)>) -> String {
    let mut rows: Vec<(&str, &Histogram)> = entries
        .into_iter()
        .filter(|(_, histogram)| histogram.count() > 0)
        .collect();
    rows.sort_by(|a, b| {
        b.1.total_micros()
            .cmp(&a.1.total_micros())
            .then_with(|| a.0.cmp(b.0))
    });
    let width = rows
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or(0)
        .max("span".len());
    let mut text = format!(
        "{:<width$} {:>8} {:>10} {:>10} {:>10} {:>10} {:>10}\n",
        "span", "count", "total", "mean", "p50", "p95", "max"
    );
    for (name, histogram) in rows {
        let cell = |micros: Option<u64>| micros.map_or_else(|| "-".to_string(), format_micros);
        // String への書き込みは失敗しない
        let _ = writeln!(
            text,
            "{name:<width$} {:>8} {:>10} {:>10} {:>10} {:>10} {:>10}",
            histogram.count(),
            format_micros(histogram.total_micros()),
            cell(histogram.mean_micros()),
            cell(histogram.percentile_micros(50)),
            cell(histogram.percentile_micros(95)),
            format_micros(histogram.max_micros()),
        );
    }
    text
}

/// マイクロ秒を読みやすい単位にする（`850us` `12.3ms` `4.56s`）
#[must_use]
pub fn format_micros(micros: u64) -> String {
    if micros < 1_000 {
        format!("{micros}us")
    } else if micros < 1_000_000 {
        format!("{}.{}ms", micros / 1_000, micros % 1_000 / 100)
    } else {
        format!("{}.{:02}s", micros / 1_000_000, micros % 1_000_000 / 10_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn histogram(values: &[u64]) -> Histogram {
        let mut histogram = Histogram::new();
        for &value in values {
            histogram.record(value);
        }
        histogram
    }

    #[test]
    fn empty_histogram_has_no_statistics() {
        let empty = Histogram::new();
        assert_eq!(empty.count(), 0);
        assert_eq!(empty.mean_micros(), None);
        assert_eq!(empty.percentile_micros(50), None);
    }

    #[test]
    fn summarizes_recorded_durations() {
        let h = histogram(&[100, 200, 300, 10_000]);
        assert_eq!(h.count(), 4);
        assert_eq!(h.total_micros(), 10_600);
        assert_eq!(h.mean_micros(), Some(2_650));
        assert_eq!(h.max_micros(), 10_000);
        // 2 件目（200）は 128..=255 のバケツ
        assert_eq!(h.percentile_micros(50), Some(255));
        // 最大値のバケツの上限は最大値で止める
        assert_eq!(h.percentile_micros(100), Some(10_000));
        assert_eq!(h.percentile_micros(0), Some(127));
    }

    #[test]
    fn zero_and_huge_values_have_buckets() {
        let h = histogram(&[0, u64::MAX]);
        assert_eq!(h.percentile_micros(50), Some(0));
        assert_eq!(h.percentile_micros(100), Some(u64::MAX));
        assert_eq!(h.total_micros(), u64::MAX);
    }

    #[test]
    fn formats_durations_by_magnitude() {
        assert_eq!(format_micros(0), "0us");
        assert_eq!(format_micros(999), "999us");
        assert_eq!(format_micros(12_345), "12.3ms");
        assert_eq!(format_micros(4_567_890), "4.56s");
    }

    #[test]
    fn duration_units_change_exactly_at_thousand_and_million() {
        assert_eq!(format_micros(1_000), "1.0ms");
        assert_eq!(format_micros(999_999), "999.9ms");
        assert_eq!(format_micros(1_000_000), "1.00s");
    }

    #[test]
    fn report_sorts_by_total_and_skips_empty() {
        let fast = histogram(&[10, 20]);
        let slow = histogram(&[5_000]);
        let unused = Histogram::new();
        let text = report([("fast", &fast), ("unused", &unused), ("slow.load", &slow)]);
        let names: Vec<&str> = text
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(names, ["span", "slow.load", "fast"]);
        assert!(text.contains("5.0ms"));
    }

    proptest! {
        /// 件数・合計・最大は記録した値そのもの
        #[test]
        fn count_total_and_max_are_exact(values in proptest::collection::vec(0u64..10_000_000, 0..50)) {
            let h = histogram(&values);
            prop_assert_eq!(h.count(), values.len() as u64);
            prop_assert_eq!(h.total_micros(), values.iter().sum::<u64>());
            prop_assert_eq!(h.max_micros(), values.iter().copied().max().unwrap_or(0));
        }

        /// 百分位は本当の値以上で、その 2 倍未満（バケツの幅のぶんだけ大きく見える）
        #[test]
        fn percentile_bounds_the_true_value(
            values in proptest::collection::vec(0u64..10_000_000, 1..50),
            percent in 0u8..=100,
        ) {
            let h = histogram(&values);
            let mut sorted = values.clone();
            sorted.sort_unstable();
            let rank = (sorted.len() * usize::from(percent)).div_ceil(100).max(1);
            let truth = sorted[rank - 1];
            let estimate = h.percentile_micros(percent).unwrap();
            prop_assert!(estimate >= truth, "{estimate} < {truth}");
            prop_assert!(estimate <= truth.saturating_mul(2).max(truth), "{estimate} > 2 * {truth}");
            prop_assert!(estimate <= h.max_micros());
        }

        /// 百分位は順位について単調
        #[test]
        fn percentiles_are_monotonic(
            values in proptest::collection::vec(0u64..10_000_000, 1..50),
            low in 0u8..=100,
            high in 0u8..=100,
        ) {
            let (low, high) = (low.min(high), low.max(high));
            let h = histogram(&values);
            prop_assert!(h.percentile_micros(low) <= h.percentile_micros(high));
        }

        /// 2 つに分けて記録しても、まとめて記録しても同じ（記録の順序によらない）
        #[test]
        fn recording_order_does_not_matter(values in proptest::collection::vec(0u64..10_000_000, 0..30)) {
            let mut reversed = values.clone();
            reversed.reverse();
            prop_assert_eq!(histogram(&values), histogram(&reversed));
        }
    }
}
