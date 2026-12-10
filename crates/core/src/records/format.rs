//! 項目の値の読める形（定義の `format`）: 項目の案内に、日付や金額を読める形で添える。
//!
//! 読むのは ASCII の数字だけ（符号・ゾーン 10 進は読まない）。前後の半角空白を除いてから読み、空なら「空」、形に
//! 合わなければ「読めない」とする（誤りにしない。案内でそう言うだけ）。
//!
//! 年は決めない。`YDDD` は年の末尾 1 桁しかなく、うるう年かが決まらないので、うるう年でない年とうるう年の月日を
//! 両方返す。`MMDD`・`YYMMDD` の 2 月は、どの年でも 29 日までを読む（世紀が分からず、うるう年かが決まらない）。

use std::fmt;

use super::layout::FieldFormat;

/// 値の読める形（[`FieldFormat::read`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldReading {
    /// `MMDD`
    MonthDay { month: u8, day: u8 },
    /// `YDDD`。`common` はうるう年でない年の月日（366 日目は `None`）、`leap` はうるう年の月日
    YearDay {
        year_digit: u8,
        common: Option<(u8, u8)>,
        leap: (u8, u8),
    },
    /// `YYMMDD`
    Date { year: u8, month: u8, day: u8 },
    /// `decimal2`（`"123.45"`。頭の 0 は落とす。整数部は 1 桁以上）
    Decimal(String),
}

/// 値を読んだ結果（[`FieldFormat::read`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatOutcome {
    /// 空（前後の半角空白を除くと何もない）
    Blank,
    /// 形に合わない（数字でない字がある・桁数が違う・ない月日）
    Invalid,
    Read(FieldReading),
}

impl FieldFormat {
    /// `value`（項目の中身）を、この読み方で読む
    #[must_use]
    pub fn read(self, value: &str) -> FormatOutcome {
        let value = value.trim_matches(' ');
        if value.is_empty() {
            return FormatOutcome::Blank;
        }
        if !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return FormatOutcome::Invalid;
        }
        let reading = match self {
            Self::Mmdd => (value.len() == 4)
                .then(|| month_day(&value[..2], &value[2..]))
                .flatten()
                .map(|(month, day)| FieldReading::MonthDay { month, day }),
            Self::Yddd => (value.len() == 4)
                .then(|| year_day(&value[..1], &value[1..]))
                .flatten(),
            Self::Yymmdd => (value.len() == 6)
                .then(|| {
                    let year = number(&value[..2])?;
                    let (month, day) = month_day(&value[2..4], &value[4..])?;
                    Some(FieldReading::Date { year, month, day })
                })
                .flatten(),
            Self::Decimal2 => (value.len() >= 2).then(|| decimal2(value)),
        };
        reading.map_or(FormatOutcome::Invalid, FormatOutcome::Read)
    }
}

/// 数字だけの、2 桁までの数
fn number(digits: &str) -> Option<u8> {
    digits.parse().ok()
}

/// 月の日数（2 月は 29 日まで読む）。ない月なら `None`
const fn days_in(month: u8, leap: bool) -> Option<u8> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 if leap => Some(29),
        2 => Some(28),
        _ => None,
    }
}

/// 2 桁の月と 2 桁の日。月は 1〜12、日はその月の日数まで（2 月は 29 日まで）
fn month_day(month: &str, day: &str) -> Option<(u8, u8)> {
    let month = number(month)?;
    let day = number(day)?;
    (1..=days_in(month, true)?)
        .contains(&day)
        .then_some((month, day))
}

/// 年の初めからの日（1 から数える）を、月日にする。年の日数を超えれば `None`
fn from_day_of_year(mut day: u16, leap: bool) -> Option<(u8, u8)> {
    if day == 0 {
        return None;
    }
    for month in 1..=12 {
        let days = u16::from(days_in(month, leap)?);
        if day <= days {
            return Some((month, u8::try_from(day).ok()?));
        }
        day -= days;
    }
    None
}

/// `YDDD`: 年の末尾 1 桁と、3 桁の年の初めからの日（1〜366）
fn year_day(year: &str, day: &str) -> Option<FieldReading> {
    let year_digit = number(year)?;
    let day: u16 = day.parse().ok()?;
    Some(FieldReading::YearDay {
        year_digit,
        common: from_day_of_year(day, false),
        leap: from_day_of_year(day, true)?,
    })
}

/// `decimal2`: 末尾 2 桁が小数（2 桁以上の数字だけの値）。整数部の頭の 0 は落とし、整数部が空なら `0`
fn decimal2(digits: &str) -> FieldReading {
    let (whole, fraction) = digits.split_at(digits.len() - 2);
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    FieldReading::Decimal(format!("{whole}.{fraction}"))
}

/// 案内に添える形: `12/07`・`26/12/07`・`123.45`。`YDDD` は、うるう年でない年の月日（366 日目はうるう年の月日）
/// だけ（うるう年で違うことは、案内を作る側が `leap` を見て添える）。数字だけで、画面の言語で変えない
impl fmt::Display for FieldReading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MonthDay { month, day } => write!(f, "{month:02}/{day:02}"),
            Self::YearDay { common, leap, .. } => {
                let (month, day) = common.unwrap_or(*leap);
                write!(f, "{month:02}/{day:02}")
            }
            Self::Date { year, month, day } => write!(f, "{year:02}/{month:02}/{day:02}"),
            Self::Decimal(text) => f.write_str(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn read(format: FieldFormat, value: &str) -> FormatOutcome {
        format.read(value)
    }

    /// 読めた形（読めなければ `None`）
    fn reading(format: FieldFormat, value: &str) -> Option<FieldReading> {
        match read(format, value) {
            FormatOutcome::Read(reading) => Some(reading),
            FormatOutcome::Blank | FormatOutcome::Invalid => None,
        }
    }

    #[test]
    fn blank_and_non_digit_values() {
        for format in FieldFormat::ALL {
            for blank in ["", " ", "      "] {
                assert_eq!(
                    read(format, blank),
                    FormatOutcome::Blank,
                    "{format:?} {blank:?}"
                );
            }
            // 半角空白のほかは除かない。数字でない字・全角の数字・符号は読まない
            for invalid in [
                "12a4",
                "\u{3000}1207",
                "１２０７",
                "-1207",
                "+1207",
                "12.7",
                "\t1207",
            ] {
                assert_eq!(
                    read(format, invalid),
                    FormatOutcome::Invalid,
                    "{format:?} {invalid:?}"
                );
            }
        }
    }

    #[test]
    fn month_day_reads_real_dates_only() {
        let month_day = |month, day| FormatOutcome::Read(FieldReading::MonthDay { month, day });
        assert_eq!(read(FieldFormat::Mmdd, "1207"), month_day(12, 7));
        assert_eq!(read(FieldFormat::Mmdd, " 1207  "), month_day(12, 7));
        assert_eq!(read(FieldFormat::Mmdd, "0101"), month_day(1, 1));
        assert_eq!(read(FieldFormat::Mmdd, "0229"), month_day(2, 29));
        assert_eq!(read(FieldFormat::Mmdd, "0430"), month_day(4, 30));
        assert_eq!(read(FieldFormat::Mmdd, "1231"), month_day(12, 31));
        for invalid in [
            "0230", "0431", "1307", "0000", "0007", "1200", "0132", "120", "12077",
        ] {
            assert_eq!(
                read(FieldFormat::Mmdd, invalid),
                FormatOutcome::Invalid,
                "{invalid}"
            );
        }
    }

    #[test]
    fn year_day_gives_both_common_and_leap_dates() {
        let year_day = |common, leap| {
            Some(FieldReading::YearDay {
                year_digit: 6,
                common,
                leap,
            })
        };
        assert_eq!(
            reading(FieldFormat::Yddd, "6001"),
            year_day(Some((1, 1)), (1, 1))
        );
        assert_eq!(
            reading(FieldFormat::Yddd, "6059"),
            year_day(Some((2, 28)), (2, 28))
        );
        assert_eq!(
            reading(FieldFormat::Yddd, "6060"),
            year_day(Some((3, 1)), (2, 29))
        );
        assert_eq!(
            reading(FieldFormat::Yddd, "6341"),
            year_day(Some((12, 7)), (12, 6))
        );
        assert_eq!(
            reading(FieldFormat::Yddd, "6365"),
            year_day(Some((12, 31)), (12, 30))
        );
        assert_eq!(reading(FieldFormat::Yddd, "6366"), year_day(None, (12, 31)));
        assert_eq!(
            reading(FieldFormat::Yddd, "0032"),
            Some(FieldReading::YearDay {
                year_digit: 0,
                common: Some((2, 1)),
                leap: (2, 1),
            })
        );
        for invalid in ["6000", "6367", "6999", "634", "63410"] {
            assert_eq!(
                read(FieldFormat::Yddd, invalid),
                FormatOutcome::Invalid,
                "{invalid}"
            );
        }
    }

    #[test]
    fn dates_check_the_month_and_day_like_month_day() {
        assert_eq!(
            reading(FieldFormat::Yymmdd, "261207"),
            Some(FieldReading::Date {
                year: 26,
                month: 12,
                day: 7,
            })
        );
        assert_eq!(
            reading(FieldFormat::Yymmdd, "000229"),
            Some(FieldReading::Date {
                year: 0,
                month: 2,
                day: 29,
            })
        );
        for invalid in ["261307", "260230", "260000", "26120", "2612077", "1207"] {
            assert_eq!(
                read(FieldFormat::Yymmdd, invalid),
                FormatOutcome::Invalid,
                "{invalid}"
            );
        }
    }

    #[test]
    fn decimal2_drops_leading_zeros_of_the_whole_part() {
        let cases = [
            ("000000012345", "123.45"),
            ("05", "0.05"),
            ("00", "0.00"),
            ("100", "1.00"),
            ("1000", "10.00"),
            ("  000012  ", "0.12"),
            (
                "987654321098765432109876543210",
                "9876543210987654321098765432.10",
            ),
        ];
        for (value, expected) in cases {
            assert_eq!(
                reading(FieldFormat::Decimal2, value),
                Some(FieldReading::Decimal(expected.to_string())),
                "{value}"
            );
        }
        assert_eq!(read(FieldFormat::Decimal2, "5"), FormatOutcome::Invalid);
        assert_eq!(read(FieldFormat::Decimal2, "1 2"), FormatOutcome::Invalid);
    }

    #[test]
    fn readings_are_shown_as_digits() {
        let shown = |format: FieldFormat, value| {
            reading(format, value).map_or_default(|reading| reading.to_string())
        };
        assert_eq!(shown(FieldFormat::Mmdd, "1207"), "12/07");
        assert_eq!(shown(FieldFormat::Mmdd, "0105"), "01/05");
        assert_eq!(shown(FieldFormat::Yymmdd, "261207"), "26/12/07");
        assert_eq!(shown(FieldFormat::Yymmdd, "050105"), "05/01/05");
        assert_eq!(shown(FieldFormat::Decimal2, "000000012345"), "123.45");
        // YDDD はうるう年でない年の月日だけ。366 日目はうるう年の月日
        assert_eq!(shown(FieldFormat::Yddd, "6341"), "12/07");
        assert_eq!(shown(FieldFormat::Yddd, "6366"), "12/31");
    }

    proptest! {
        /// `decimal2`: 数字だけの値を読んだ結果から `.` を抜いて数にすると、元の値を数にしたものと同じ。小数は 2 桁
        #[test]
        fn decimal2_keeps_the_number(digits in "[0-9]{2,30}") {
            let FormatOutcome::Read(FieldReading::Decimal(text)) = FieldFormat::Decimal2.read(&digits) else {
                return Err(TestCaseError::fail(format!("{digits} が読めない")));
            };
            let (whole, fraction) = text.split_once('.').unwrap();
            prop_assert_eq!(fraction.len(), 2);
            prop_assert!(!whole.is_empty());
            prop_assert!(whole == "0" || !whole.starts_with('0'), "{}", text);
            let number = |text: &str| text.replace('.', "").parse::<u128>().unwrap();
            prop_assert_eq!(number(&text), number(&digits));
        }

        /// 日付の読み方は、読めた月日がどれもある日（月は 1〜12、日はその月の日数まで）
        #[test]
        fn dates_read_only_existing_days(digits in "[0-9]{4}", year in "[0-9]{2}") {
            let valid = |month: u8, day: u8, leap: bool| {
                days_in(month, leap).is_some_and(|days| (1..=days).contains(&day))
            };
            if let FormatOutcome::Read(FieldReading::MonthDay { month, day }) = FieldFormat::Mmdd.read(&digits) {
                prop_assert!(valid(month, day, true));
            }
            if let FormatOutcome::Read(FieldReading::Date { month, day, .. }) =
                FieldFormat::Yymmdd.read(&format!("{year}{digits}"))
            {
                prop_assert!(valid(month, day, true));
            }
            match FieldFormat::Yddd.read(&digits) {
                FormatOutcome::Read(FieldReading::YearDay { common, leap: (month, day), .. }) => {
                    prop_assert!(valid(month, day, true));
                    if let Some((month, day)) = common {
                        prop_assert!(valid(month, day, false));
                    }
                }
                outcome => prop_assert_eq!(outcome, FormatOutcome::Invalid),
            }
        }

        /// どんな文字列でも落ちない
        #[test]
        fn reading_any_value_never_panics(value in "\\PC{0,12}|[ 0-9０-９ｱ見😀]{0,12}") {
            for format in FieldFormat::ALL {
                let outcome = format.read(&value);
                if let FormatOutcome::Read(reading) = outcome {
                    let _ = reading.to_string();
                }
            }
        }
    }
}
