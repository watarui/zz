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

/// 合計・平均の表記。整数ならそのまま、小数は小数点以下 6 桁までに丸めて末尾の 0 を落とす
/// （`0.1 + 0.2` は `0.3`）。貼り先で数として使えるよう、桁区切りは入れない
#[must_use]
pub fn format_number(value: f64) -> String {
    let fixed = format!("{value:.6}");
    let trimmed = fixed.trim_end_matches('0').trim_end_matches('.');
    // 丸めて 0 になった負の数に符号を残さない
    if trimmed == "-0" { "0" } else { trimmed }.to_string()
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

    #[test]
    fn integers_are_written_as_they_are() {
        assert_eq!(format_number(0.), "0");
        assert_eq!(format_number(42.), "42");
        assert_eq!(format_number(-7.), "-7");
        assert_eq!(format_number(1_234_567.), "1234567", "桁区切りは入れない");
        assert_eq!(format_number(1e20), "100000000000000000000");
        assert_eq!(format_number(100.), "100", "整数の末尾の 0 は落とさない");
    }

    #[test]
    fn decimals_are_rounded_to_six_places_without_trailing_zeros() {
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(1.5), "1.5");
        assert_eq!(format_number(10. / 3.), "3.333333");
        assert_eq!(format_number(2. / 3.), "0.666667");
        assert_eq!(format_number(-0.25), "-0.25");
        assert_eq!(format_number(1.000_000_4), "1");
        assert_eq!(format_number(-0.000_000_1), "0", "丸めて 0 になった負の数");
        assert_eq!(format_number(-0.), "0");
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
            prop_assert_eq!(format_number(found.sum), expected.to_string());
        }

        /// 表記は数として読み直せて、元の値との差は小数点以下 6 桁目に収まる
        #[test]
        fn formatted_numbers_read_back(value in -1e9f64..1e9) {
            let written = format_number(value);
            let read = number(&written);
            prop_assert!(read.is_some_and(|read| (read - value).abs() < 1e-6), "{}", written);
            prop_assert!(!written.contains(','));
        }
    }
}
