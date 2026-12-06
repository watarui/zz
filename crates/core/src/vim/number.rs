//! `Ctrl-A` `Ctrl-X`: 行の中の数を探して足す・引く
//!
//! 数の書き方は 10 進数・16 進数（`0x1f`）・2 進数（`0b101`）。Vim の既定（`nrformats=bin,octal,hex`）と違い、
//! 0 で始まる数を 8 進数とはみなさない（`007` に足すと `008`。Neovim の既定と同じ）。
//! 10 進数のすぐ前の `-` は符号。0 で始まる数は桁数を保ち、16 進数と 2 進数はいつも桁数を保つ（足りなければ 0 で埋める）。

use std::ops::Range;

/// 数の書き方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Radix {
    Decimal,
    Hex,
    Binary,
}

/// 行の中で見つけた数。`range` は符号と `0x` を含む
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    range: Range<usize>,
    radix: Radix,
    /// 数字の部分（符号と `0x` を除く）
    digits: Range<usize>,
    negative: bool,
}

/// `line` の `from`（バイト位置）か、その後ろの最初の数（Vim と同じく、カーソルが数の途中にあればその数）
fn find(line: &str, from: usize) -> Option<Found> {
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let found = number_at(line, at);
        match found {
            Some(found) if found.range.end > from => return Some(found),
            Some(found) => at = found.range.end,
            None => at += 1,
        }
    }
    None
}

/// `at` から始まる数（なければ `None`）
fn number_at(line: &str, at: usize) -> Option<Found> {
    let bytes = line.as_bytes();
    let digits_from = |start: usize, accept: fn(u8) -> bool| {
        let end = bytes[start..]
            .iter()
            .position(|&byte| !accept(byte))
            .map_or(bytes.len(), |length| start + length);
        (end > start).then_some(start..end)
    };
    let prefixed = |marks: [u8; 2], accept: fn(u8) -> bool, radix: Radix| {
        let is_prefix = bytes.get(at) == Some(&b'0')
            && bytes.get(at + 1).is_some_and(|mark| marks.contains(mark));
        if !is_prefix {
            return None;
        }
        digits_from(at + 2, accept).map(|digits| Found {
            range: at..digits.end,
            radix,
            digits,
            negative: false,
        })
    };
    if let Some(found) = prefixed(*b"xX", |byte| byte.is_ascii_hexdigit(), Radix::Hex) {
        return Some(found);
    }
    if let Some(found) = prefixed(*b"bB", |byte| matches!(byte, b'0' | b'1'), Radix::Binary) {
        return Some(found);
    }
    match bytes.get(at) {
        Some(b'-') => {
            // 16 進数・2 進数に符号はない（`-0x1f` は `0x1f` に足す。Vim と同じ）
            if number_at(line, at + 1).is_some_and(|found| found.radix != Radix::Decimal) {
                return None;
            }
            let digits = digits_from(at + 1, |byte| byte.is_ascii_digit())?;
            Some(Found {
                range: at..digits.end,
                radix: Radix::Decimal,
                digits,
                negative: true,
            })
        }
        // 数字でなければ `digits_from` が `None` を返す
        Some(_) => {
            let digits = digits_from(at, |byte| byte.is_ascii_digit())?;
            Some(Found {
                range: digits.clone(),
                radix: Radix::Decimal,
                digits,
                negative: false,
            })
        }
        None => None,
    }
}

/// `line` の `from` か、その後ろの最初の数に `delta` を足す。置き換える範囲（`line` の中のバイト位置）と
/// 新しい文字列を返す。数がなければ `None`
#[must_use]
pub fn add(line: &str, from: usize, delta: i64) -> Option<(Range<usize>, String)> {
    let found = find(line, from)?;
    let digits = &line[found.digits.clone()];
    let text = match found.radix {
        Radix::Decimal => add_decimal(digits, found.negative, delta),
        Radix::Hex | Radix::Binary => {
            let prefix = &line[found.range.start..found.digits.start];
            let radix = if found.radix == Radix::Hex { 16 } else { 2 };
            let cased = &line[found.range.start..found.digits.end];
            format!("{prefix}{}", add_unsigned(digits, cased, radix, delta))
        }
    };
    Some((found.range, text))
}

/// 10 進数。桁があふれたら端で止める。0 で始まる数（`007`）は桁数を保つ
fn add_decimal(digits: &str, negative: bool, delta: i64) -> String {
    let magnitude = digits.parse::<i128>().unwrap_or(i128::MAX);
    let value = if negative { -magnitude } else { magnitude };
    let result = value.saturating_add(i128::from(delta));
    // 0 で始まるなら桁数を保つ（`0` だけなら 1 桁で同じ）
    let width = if digits.starts_with('0') {
        digits.len()
    } else {
        1
    };
    let sign = if result < 0 { "-" } else { "" };
    format!("{sign}{:0width$}", result.unsigned_abs())
}

/// 16 進数・2 進数。符号はなく、64 ビットで回る（Vim と同じ）。桁数を保ち、16 進数の英字は元の最後の英字の大小に合わせる
/// （`cased` は前置きを含む数。数に英字がなければ `0X` の `X` の大小。Vim と同じ）
fn add_unsigned(digits: &str, cased: &str, radix: u32, delta: i64) -> String {
    let value = u64::from_str_radix(digits, radix).unwrap_or(u64::MAX);
    let result = value.wrapping_add_signed(delta);
    let width = digits.len();
    let upper = cased
        .chars()
        .rev()
        .find(char::is_ascii_alphabetic)
        .is_some_and(|letter| letter.is_ascii_uppercase());
    match (radix, upper) {
        (2, _) => format!("{result:0width$b}"),
        (_, true) => format!("{result:0width$X}"),
        _ => format!("{result:0width$x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn added(line: &str, from: usize, delta: i64) -> Option<String> {
        add(line, from, delta).map(|(range, text)| {
            let mut line = line.to_string();
            line.replace_range(range, &text);
            line
        })
    }

    #[test]
    fn adds_to_the_number_under_or_after_the_cursor() {
        assert_eq!(added("a 12 b 3", 0, 1).as_deref(), Some("a 13 b 3"));
        assert_eq!(added("a 12 b 3", 3, 1).as_deref(), Some("a 13 b 3"));
        assert_eq!(added("a 12 b 3", 4, 5).as_deref(), Some("a 12 b 8"));
        assert_eq!(added("a 12 b", 5, 1), None);
        assert_eq!(added("", 0, 1), None);
    }

    #[test]
    fn a_minus_right_before_the_digits_is_a_sign() {
        assert_eq!(added("x -1", 0, 1).as_deref(), Some("x 0"));
        assert_eq!(added("x 0", 0, -1).as_deref(), Some("x -1"));
        assert_eq!(added("x -5", 0, 10).as_deref(), Some("x 5"));
        assert_eq!(added("- 1", 0, 1).as_deref(), Some("- 2"));
    }

    #[test]
    fn leading_zeros_keep_the_width_and_are_not_octal() {
        assert_eq!(added("007", 0, 1).as_deref(), Some("008"));
        assert_eq!(added("009", 0, 1).as_deref(), Some("010"));
        assert_eq!(added("099", 0, 1).as_deref(), Some("100"));
        assert_eq!(added("10", 0, -1).as_deref(), Some("9"));
    }

    #[test]
    fn hex_and_binary_keep_the_width_and_the_letter_case() {
        assert_eq!(added("0x0f", 0, 1).as_deref(), Some("0x10"));
        assert_eq!(added("0x10", 0, -1).as_deref(), Some("0x0f"));
        assert_eq!(added("0xfF", 0, 1).as_deref(), Some("0x100"));
        assert_eq!(added("0xFe", 0, 1).as_deref(), Some("0xff"));
        assert_eq!(added("0XAB", 0, 1).as_deref(), Some("0XAC"));
        assert_eq!(added("0x0", 0, -1).as_deref(), Some("0xffffffffffffffff"));
        // 数に英字がなければ `0X` の `X` の大小（Neovim で確かめた）
        assert_eq!(added("0X1", 0, 9).as_deref(), Some("0XA"));
        assert_eq!(added("0x1", 0, 9).as_deref(), Some("0xa"));
        assert_eq!(added("0X1", 0, -2).as_deref(), Some("0XFFFFFFFFFFFFFFFF"));
        assert_eq!(added("0Xa", 0, 20).as_deref(), Some("0X1e"));
        assert_eq!(added("0b011", 0, 1).as_deref(), Some("0b100"));
        assert_eq!(added("0b10", 0, -1).as_deref(), Some("0b01"));
    }

    #[test]
    fn the_cursor_inside_a_hex_number_picks_the_whole_number() {
        assert_eq!(added("0x1f", 1, 1).as_deref(), Some("0x20"));
        assert_eq!(added("0x1f", 3, 1).as_deref(), Some("0x20"));
    }

    #[test]
    fn huge_numbers_stop_at_the_edge() {
        let big = "9".repeat(60);
        assert!(added(&big, 0, 1).is_some());
    }

    proptest! {
        /// 足してから同じだけ引くと元に戻る（10 進数）
        #[test]
        fn adding_then_subtracting_restores_decimal(value in -100_000i64..100_000, delta in -1000i64..1000) {
            let line = format!("n = {value};");
            let once = added(&line, 0, delta).unwrap();
            prop_assert_eq!(added(&once, 0, -delta).unwrap(), line);
        }

        /// 16 進数も、桁数が増えなければ元に戻る
        #[test]
        fn adding_then_subtracting_restores_hex(value in 0x100u64..0xf00, delta in -0xffi64..0xff) {
            let line = format!("0x{value:x}");
            let once = added(&line, 0, delta).unwrap();
            prop_assert_eq!(added(&once, 0, -delta).unwrap(), line);
        }
    }
}
