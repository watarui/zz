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

/// セルの値の並びを要約する。合計は Neumaier 法で足す（[`CompensatedSum`]。`1e300, 1, -1e300` は 1）
#[must_use]
pub fn summarize<V: AsRef<str>>(values: impl IntoIterator<Item = V>) -> CellSummary {
    let mut cells = 0;
    let mut numbers = 0;
    let mut sum = CompensatedSum::default();
    for value in values {
        cells += 1;
        if let Some(found) = number(value.as_ref()) {
            numbers += 1;
            sum.add(found);
        }
    }
    CellSummary {
        cells,
        numbers,
        sum: sum.total(),
    }
}

/// 足すたびに丸めで落ちた分を別に貯めておく和（Neumaier 法。Kahan 法を、足す値のほうが大きいときにも効くように
/// したもの）。そのまま足すと、`1e300 + 1` で 1 が落ち、`- 1e300` のあとの合計が 0 になる
#[derive(Debug, Clone, Copy, Default)]
struct CompensatedSum {
    sum: f64,
    /// 丸めで落ちた分の合計
    compensation: f64,
}

impl CompensatedSum {
    fn add(&mut self, value: f64) {
        let next = self.sum + value;
        // 大きいほうから引くと、落ちた分がちょうど求まる
        self.compensation += if self.sum.abs() >= value.abs() {
            (self.sum - next) + value
        } else {
            (value - next) + self.sum
        };
        self.sum = next;
    }

    /// 合計。あふれていたら（有限でなければ）、落ちた分は足さない（無限大から無限大を引いて NaN にしない）
    fn total(self) -> f64 {
        if self.sum.is_finite() {
            self.sum + self.compensation
        } else {
            self.sum
        }
    }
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
    use std::ops::Range;

    use proptest::prelude::*;

    use super::super::{CellPos, Delimiter, Sheet};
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

    /// 合計は、途中で丸めて落ちた分も足す（Neumaier 法）。大きな数が打ち消し合っても、小さな数が残る
    #[test]
    fn small_numbers_survive_large_ones_that_cancel_out() {
        assert_eq!(summary(&["1e300", "1", "-1e300"]), (3, 3, 1.));
        assert_eq!(summary(&["1", "1e100", "1", "-1e100"]), (4, 4, 2.));
        assert_eq!(summary(&["1e16", "1", "-1e16"]), (3, 3, 1.));
        assert_eq!(
            format_number(summarize(["1e300", "1", "-1e300"]).sum).as_deref(),
            Some("1")
        );
    }

    #[test]
    fn sum_too_large_for_a_number_is_not_finite() {
        let found = summarize(["1e308", "1e308"]);
        assert_eq!(found.numbers, 2);
        assert!(!found.sum.is_finite());
        assert!(found.average().is_some_and(|average| !average.is_finite()));
    }

    // MARK: 数の読み方（列を右に寄せる判定・並べ替えと同じ `number`。ここでは要約の仕様として固定する）

    /// 数として読めた値（読めなければ `None`）
    fn read(value: &str) -> Option<f64> {
        let found = summarize([value]);
        (found.numbers == 1).then_some(found.sum)
    }

    /// 桁区切り・通貨の記号・パーセント・全角の数字は数に読まない（個数にも合計にも入らない）
    #[test]
    fn decorated_numbers_are_not_read() {
        for value in [
            "1,234",
            "¥100",
            "$100",
            "100円",
            "50%",
            "１２３",
            "1 000",
            "1_000",
            "(5)",
            "0x10",
            "1/2",
            "5-",
            "--5",
            "1e",
            "e5",
            "１",
        ] {
            assert_eq!(read(value), None, "{value}");
        }
        assert_eq!(
            summary(&["1,234", "¥100", "50%", "１２３", "7"]),
            (5, 1, 7.)
        );
    }

    /// 符号・小数点で始まる数・指数表記は読む。前後の空白は無視する
    #[test]
    fn signs_leading_points_and_exponents_are_read() {
        assert_eq!(read("+5"), Some(5.));
        assert_eq!(read("-5"), Some(-5.));
        assert_eq!(read(".5"), Some(0.5));
        assert_eq!(read("-.5"), Some(-0.5));
        assert_eq!(read("5."), Some(5.));
        assert_eq!(read("1e2"), Some(100.));
        assert_eq!(read("1E2"), Some(100.));
        assert_eq!(read("1e-2"), Some(0.01));
        assert_eq!(read("2.5e+3"), Some(2500.));
        assert_eq!(read("007"), Some(7.));
        assert_eq!(read("  12\t"), Some(12.));
        assert_eq!(read("-0"), Some(0.));
    }

    /// 有限でない数は除く（語も、大きすぎて無限大になる数も）
    #[test]
    fn numbers_that_are_not_finite_are_not_read() {
        for value in [
            "inf", "-inf", "+inf", "infinity", "Infinity", "nan", "NaN", "-nan", "1e400", "-1e400",
        ] {
            assert_eq!(read(value), None, "{value}");
        }
        // 小さすぎる数は 0 として読む
        assert_eq!(read("1e-400"), Some(0.));
        assert_eq!(summary(&["inf", "1e400", "nan", "3"]), (4, 1, 3.));
    }

    /// 表から読んだセルの値（`rows` × `columns`）の要約
    fn of_table(text: &str, rows: Range<usize>, columns: Range<usize>) -> (usize, usize, f64) {
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let CellSummary {
            cells,
            numbers,
            sum,
        } = summarize(rows.flat_map(|row| {
            let sheet = &sheet;
            columns
                .clone()
                .map(move |column| sheet.value(text, CellPos::new(row, column)))
        }));
        (cells, numbers, sum)
    }

    /// 引用符で囲んだセルは、囲みを外した値を読む（`"12"` は 12。囲みの中の桁区切りは読まない）
    #[test]
    fn quoted_cells_are_read_without_their_quotes() {
        assert_eq!(of_table("\"12\",3\n", 0..1, 0..2), (2, 2, 15.));
        assert_eq!(of_table("\"1,234\",3\n", 0..1, 0..2), (2, 1, 3.));
        assert_eq!(of_table("\" 4 \",\"\"\n", 0..1, 0..2), (2, 1, 4.));
        // 囲みを外していない値を渡されたら、数には読まない
        assert_eq!(read("\"12\""), None);
    }

    /// 行にない列（短い行）は空のセルとして数える（セルの数には入り、数には入らない）
    #[test]
    fn columns_missing_from_a_row_are_empty_cells() {
        assert_eq!(of_table("1,2,3\n4\n5,6\n", 0..3, 0..3), (9, 6, 21.));
        assert_eq!(of_table("1,2,3\n4\n5,6\n", 1..2, 1..3), (2, 0, 0.));
    }

    /// 表記（出せない値は `None`）
    fn written(value: f64) -> Option<String> {
        format_number(value)
    }

    #[test]
    fn integers_are_written_as_they_are() {
        assert_eq!(written(0.).as_deref(), Some("0"));
        assert_eq!(written(42.).as_deref(), Some("42"));
        assert_eq!(written(-7.).as_deref(), Some("-7"));
        assert_eq!(
            written(1_234_567.).as_deref(),
            Some("1234567"),
            "桁区切りは入れない"
        );
        assert_eq!(
            written(100.).as_deref(),
            Some("100"),
            "整数の末尾の 0 は落とさない"
        );
    }

    #[test]
    fn decimals_are_rounded_to_six_places_without_trailing_zeros() {
        assert_eq!(written(0.1 + 0.2).as_deref(), Some("0.3"));
        assert_eq!(written(1.5).as_deref(), Some("1.5"));
        assert_eq!(written(10. / 3.).as_deref(), Some("3.333333"));
        assert_eq!(written(2. / 3.).as_deref(), Some("0.666667"));
        assert_eq!(written(-0.25).as_deref(), Some("-0.25"));
        assert_eq!(written(1.000_000_4).as_deref(), Some("1"));
    }

    /// 0 に符号は付けない（`-0` も、丸めて 0 になる負の数も `0`）
    #[test]
    fn zero_has_no_sign() {
        assert_eq!(written(-0.).as_deref(), Some("0"));
        assert_eq!(written(-0.000_000_1).as_deref(), Some("0"));
        assert_eq!(written(-1e-300).as_deref(), Some("0"));
    }

    /// ごく小さい数は指数表記にせず、小数点以下 6 桁に丸める
    #[test]
    fn tiny_numbers_are_rounded_without_an_exponent() {
        assert_eq!(written(0.000_001).as_deref(), Some("0.000001"));
        assert_eq!(written(0.000_000_6).as_deref(), Some("0.000001"));
        assert_eq!(written(0.000_000_4).as_deref(), Some("0"));
        assert_eq!(written(1e-300).as_deref(), Some("0"));
        assert_eq!(written(f64::MIN_POSITIVE).as_deref(), Some("0"));
    }

    /// 絶対値が 1e15 以上の数は出さない（桁が並ぶだけで、丸まっていても正確そうに見えるため）
    #[test]
    fn numbers_of_1e15_or_more_are_not_written() {
        assert_eq!(
            written(999_999_999_999_999.).as_deref(),
            Some("999999999999999")
        );
        assert_eq!(
            written(999_999_999_999_999.5).as_deref(),
            Some("999999999999999.5")
        );
        assert_eq!(written(1e15), None);
        assert_eq!(written(1e20), None);
        assert_eq!(written(1e300), None);
        assert_eq!(written(f64::MAX), None);
    }

    #[test]
    fn negative_numbers_have_the_same_limit() {
        assert_eq!(
            written(-999_999_999_999_999.).as_deref(),
            Some("-999999999999999")
        );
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

        /// 大きな数とその符号を替えた数のあいだに整数を挟むと、合計はちょうどその整数になる（そのまま足すと、
        /// 大きな数に足したときに整数が丸めで落ちる）
        #[test]
        fn a_large_number_and_its_negation_leave_the_number_between(
            large in -1e300f64..1e300,
            between in -1_000_000i64..1_000_000,
        ) {
            let cells = [format!("{large:e}"), between.to_string(), format!("{:e}", -large)];
            let found = summarize(&cells);
            prop_assert_eq!(found.numbers, 3);
            prop_assert_eq!(format_number(found.sum), Some(between.to_string()));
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
