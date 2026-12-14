//! ガター（行番号の列）の幅と、行番号を描く所。
//!
//! 左から、空き（[`NUMBERS_LEFT`]）・行番号（右にそろえる）・本文との間（[`NUMBERS_GAP`]）の順に並べる。
//! 行番号の桁は、テキストの行の数で決める（[`number_digits`]）。値はエディタコンポーネントのガターと同じ。

use super::as_f32;

/// 行番号の列の左の空き（px）
pub const NUMBERS_LEFT: f32 = 6.0;

/// 行番号と本文の間（px）。エディタコンポーネントの、行番号の右の空き（6 px）と、折りたたみの印の列（18 px。zz は
/// 折りたたみを作らないので、空いたまま）を足した幅で、今のガターと同じに見せる
pub const NUMBERS_GAP: f32 = 24.0;

/// 行番号の桁の数の下限と上限
const MIN_DIGITS: usize = 3;
const MAX_DIGITS: usize = 9;

/// `line_count` 行のテキストの、行番号の桁の数（3 桁から 9 桁）
#[must_use]
pub fn number_digits(line_count: usize) -> usize {
    let digits = line_count.max(1).ilog10() as usize + 1;
    digits.clamp(MIN_DIGITS, MAX_DIGITS)
}

/// ガターの位置（px。本文の画面の左端から）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gutter {
    /// 行番号の右端（行番号は、ここに右端をそろえて描く）
    pub numbers_right: f32,
    /// ガターの幅（本文の左端）
    pub width: f32,
}

/// 行番号を出すか（設定の `[editor] line_numbers` と、タブごとの `:set number`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineNumbers {
    Shown,
    Hidden,
}

impl Gutter {
    /// `line_count` 行のテキストのガター。`digit_width` は数字 1 つの幅（px）。行番号を出さないなら、行番号の
    /// 桁の分を詰め、左の空きと本文との間だけを残す
    #[must_use]
    pub fn of(line_numbers: LineNumbers, line_count: usize, digit_width: f32) -> Self {
        match line_numbers {
            LineNumbers::Shown => Self::new(line_count, digit_width),
            LineNumbers::Hidden => Self {
                numbers_right: NUMBERS_LEFT,
                width: NUMBERS_LEFT + NUMBERS_GAP,
            },
        }
    }

    /// `line_count` 行のテキストの、行番号を出すガター。`digit_width` は数字 1 つの幅（px）
    #[must_use]
    pub fn new(line_count: usize, digit_width: f32) -> Self {
        let numbers = as_f32(super::as_f64(number_digits(line_count))) * digit_width.max(0.0);
        let numbers_right = NUMBERS_LEFT + numbers;
        Self {
            numbers_right,
            width: numbers_right + NUMBERS_GAP,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 桁は 3 桁から、行の数に合わせて 9 桁まで
    #[test]
    fn digits_follow_the_line_count() {
        assert_eq!(number_digits(0), 3);
        assert_eq!(number_digits(999), 3);
        assert_eq!(number_digits(1000), 4);
        assert_eq!(number_digits(usize::MAX), 9);
    }

    /// 空き・行番号・本文との間の順に並ぶ
    #[test]
    fn the_gutter_holds_the_digits_and_the_gaps() {
        assert_eq!(
            Gutter::new(40, 10.0),
            Gutter {
                numbers_right: 36.0,
                width: 60.0
            }
        );
    }

    /// 行番号を出さないなら、空きと本文との間だけ
    #[test]
    fn a_gutter_without_numbers_keeps_only_the_gaps() {
        assert_eq!(
            Gutter::of(LineNumbers::Hidden, 40, 10.0),
            Gutter {
                numbers_right: NUMBERS_LEFT,
                width: NUMBERS_LEFT + NUMBERS_GAP
            }
        );
        assert_eq!(
            Gutter::of(LineNumbers::Shown, 40, 10.0),
            Gutter::new(40, 10.0)
        );
    }
}
