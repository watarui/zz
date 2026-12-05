//! 選んでいるセルの要約（ステータスバーに出す個数・合計・平均）。
//!
//! 数として読めるセルだけを足す。数の読み方は、列を右に寄せる判定や並べ替えと同じ [`number`]。

use super::measure::number;

/// 選んでいるセルの数と、そのうち数として読めたセルの数・合計
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CellSummary {
    /// セルの数（空のセルも数える）
    pub cells: usize,
    /// 数として読めたセルの数
    pub numbers: usize,
    /// 数として読めたセルの合計（大きすぎてあふれると有限でなくなる）
    pub sum: f64,
}

impl CellSummary {
    /// 数として読めたセルの平均（1 つもなければ `None`）
    #[must_use]
    pub fn average(&self) -> Option<f64> {
        #[expect(
            clippy::cast_precision_loss,
            reason = "セルの数は 2^53 よりずっと少ない"
        )]
        let count = self.numbers as f64;
        (self.numbers > 0).then(|| self.sum / count)
    }
}

/// セルの値の並びを要約する
#[must_use]
pub fn summarize<V: AsRef<str>>(values: impl IntoIterator<Item = V>) -> CellSummary {
    values
        .into_iter()
        .fold(CellSummary::default(), |summary, value| {
            let found = number(value.as_ref());
            CellSummary {
                cells: summary.cells + 1,
                numbers: summary.numbers + usize::from(found.is_some()),
                sum: summary.sum + found.unwrap_or(0.),
            }
        })
}

/// 合計・平均として出す値の上限（絶対値がこれ以上なら出さない）。
///
/// これより大きい数は、桁が並ぶだけで読めず（`1e300` は 300 桁）、足し合わせる途中で丸まっていても
/// 正確な数のように見える（`f64` が整数を 1 つずつ表せるのは 2^53 ≒ 9.0e15 まで）
const LIMIT: f64 = 1e15;

/// 合計・平均の表記。整数ならそのまま、小数は小数点以下 6 桁までに丸めて末尾の 0 を落とす
/// （`0.1 + 0.2` は `0.3`）。貼り先で数として使えるよう、桁区切りも指数表記も使わない。
///
/// 有限でない値（あふれ）と、絶対値が 1e15 以上の値は `None`（貼り先で使える正確な数として出せない）
#[must_use]
pub fn format_number(value: f64) -> Option<String> {
    if value.is_nan() || value.abs() >= LIMIT {
        return None;
    }
    let fixed = format!("{value:.6}");
    let trimmed = fixed.trim_end_matches('0').trim_end_matches('.');
    // 0 と、丸めて 0 になった負の数に符号を残さない
    Some(if trimmed == "-0" { "0" } else { trimmed }.to_string())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn summary(values: &[&str]) -> (usize, usize, f64) {
        let CellSummary {
            cells,
            numbers,
            sum,
        } = summarize(values);
        (cells, numbers, sum)
    }

    #[test]
    fn numbers_are_counted_and_added() {
        assert_eq!(summary(&["1", "2", "3.5"]), (3, 3, 6.5));
        assert_eq!(summarize(["1", "2", "3.5"]).average(), Some(6.5 / 3.));
        assert_eq!(summary(&[" -4 ", "1e2"]), (2, 2, 96.));
    }

    #[test]
    fn only_cells_readable_as_numbers_are_added() {
        assert_eq!(summary(&["10", "abc", "20", "12a", "nan"]), (5, 2, 30.));
        assert_eq!(summarize(["10", "abc", "20"]).average(), Some(15.));
    }

    #[test]
    fn cells_without_numbers_have_no_average() {
        assert_eq!(summary(&["a", "b"]), (2, 0, 0.));
        assert_eq!(summarize(["a", "b"]).average(), None);
        assert_eq!(summarize::<&str>([]).average(), None);
    }

    #[test]
    fn empty_cells_are_cells_but_not_numbers() {
        assert_eq!(summary(&["", "5", " ", ""]), (4, 1, 5.));
        assert_eq!(summary(&["", ""]), (2, 0, 0.));
    }

    #[test]
    fn sum_too_large_for_a_number_is_not_finite() {
        let found = summarize(["1e308", "1e308"]);
        assert_eq!(found.numbers, 2);
        assert!(!found.sum.is_finite());
        assert!(found.average().is_some_and(|average| !average.is_finite()));
    }

    fn written(value: f64) -> Option<String> {
        format_number(value)
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_string())
    }

    #[test]
    fn integers_are_written_as_they_are() {
        assert_eq!(written(0.), some("0"));
        assert_eq!(written(42.), some("42"));
        assert_eq!(written(-7.), some("-7"));
        assert_eq!(written(1_234_567.), some("1234567"), "桁区切りは入れない");
        assert_eq!(written(100.), some("100"), "整数の末尾の 0 は落とさない");
    }

    #[test]
    fn decimals_are_rounded_to_six_places_without_trailing_zeros() {
        assert_eq!(written(0.1 + 0.2), some("0.3"));
        assert_eq!(written(1.5), some("1.5"));
        assert_eq!(written(10. / 3.), some("3.333333"));
        assert_eq!(written(2. / 3.), some("0.666667"));
        assert_eq!(written(-0.25), some("-0.25"));
        assert_eq!(written(1.000_000_4), some("1"));
    }

    /// 0 に符号は付けない（`-0` も、丸めて 0 になる負の数も `0`）
    #[test]
    fn zero_has_no_sign() {
        assert_eq!(written(-0.), some("0"));
        assert_eq!(written(-0.000_000_1), some("0"));
        assert_eq!(written(-1e-300), some("0"));
    }

    /// ごく小さい数は指数表記にせず、小数点以下 6 桁に丸める
    #[test]
    fn tiny_numbers_are_rounded_without_an_exponent() {
        assert_eq!(written(0.000_001), some("0.000001"));
        assert_eq!(written(0.000_000_6), some("0.000001"));
        assert_eq!(written(0.000_000_4), some("0"));
        assert_eq!(written(1e-300), some("0"));
        assert_eq!(written(f64::MIN_POSITIVE), some("0"));
    }

    /// 絶対値が 1e15 以上の数は出さない（桁が並ぶだけで、丸まっていても正確そうに見えるため）
    #[test]
    fn numbers_of_1e15_or_more_are_not_written() {
        assert_eq!(written(999_999_999_999_999.), some("999999999999999"));
        assert_eq!(written(999_999_999_999_999.5), some("999999999999999.5"));
        assert_eq!(written(1e15), None);
        assert_eq!(written(1e20), None);
        assert_eq!(written(1e300), None);
        assert_eq!(written(f64::MAX), None);
    }

    #[test]
    fn negative_numbers_have_the_same_limit() {
        assert_eq!(written(-999_999_999_999_999.), some("-999999999999999"));
        assert_eq!(written(-1e15), None);
        assert_eq!(written(-1e300), None);
    }

    #[test]
    fn numbers_that_are_not_finite_are_not_written() {
        assert_eq!(written(f64::INFINITY), None);
        assert_eq!(written(f64::NEG_INFINITY), None);
        assert_eq!(written(f64::NAN), None);
    }

    proptest! {
        /// 数として読めたセルの数は、セルの数を超えない。セルの数は渡した値の数
        #[test]
        fn numbers_never_exceed_cells(
            values in proptest::collection::vec("[0-9a-z.e+ -]{0,6}", 0..30),
        ) {
            let found = summarize(&values);
            prop_assert_eq!(found.cells, values.len());
            prop_assert!(found.numbers <= found.cells);
            prop_assert_eq!(found.average().is_some(), found.numbers > 0);
        }

        /// 整数だけなら合計は厳密で、表記もその整数になる
        #[test]
        fn integers_add_up_exactly(
            values in proptest::collection::vec(-1_000_000_000i64..1_000_000_000, 0..50),
        ) {
            let cells: Vec<String> = values.iter().map(ToString::to_string).collect();
            let found = summarize(&cells);
            let expected: i64 = values.iter().sum();
            prop_assert_eq!(found.numbers, values.len());
            prop_assert_eq!(format_number(found.sum), Some(expected.to_string()));
        }

        /// 表記は数として読み直せて、元の値との差は小数点以下 6 桁目に収まる
        #[test]
        fn formatted_numbers_read_back(value in -1e9f64..1e9) {
            let written = format_number(value).unwrap_or_default();
            let read = number(&written);
            prop_assert!(read.is_some_and(|read| (read - value).abs() < 1e-6), "{}", written);
            prop_assert!(!written.contains(','));
        }
    }
}
