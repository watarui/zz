//! 行の飾り: 行番号の代わりにガターに出す欄（変更前・変更後の行番号と記号）と、行の背景と、本文の範囲の塗り。
//!
//! 表示の計算は、飾りの中身（差分の一覧の行など）を知らない。読み口（[`RowLabels`]）をここに置き、上の層が
//! 実装する。描くときに読むのは見えている行の分だけなので、100 万行の一覧でも、1 フレームで読むのは画面の行の数だけ。
//!
//! 色は入れない。種類（足した・消したなど）だけを返し、Shell がテーマの色にする。

use std::fmt::Debug;
use std::ops::Range;

/// 行の飾りの読み口。行ごとの欄と背景（[`RowLabel`]）と、本文に塗る範囲（[`RangeFill`]）を答える。
///
/// 表示の計算より上の層（差分の一覧）が実装する。表示の計算は、見えている行の分だけを読む
pub trait RowLabels: Debug {
    /// 飾りのある行の数（テキストの行の数と同じ。これより後ろの行には飾りを付けない）
    fn line_count(&self) -> usize;
    /// 欄ごとの桁の数（ガターの幅を決める。描くたびに読むので、数えておいたものを返す）
    fn digits(&self) -> LabelDigits;
    /// `line` 行目（0 始まり。[`Self::line_count`] より前）の飾り
    fn label(&self, line: usize) -> RowLabel;
    /// 行 `lines`（0 始まり）の中の、本文に塗る範囲（テキストの頭からのバイト。頭の位置の順）
    fn fills(&self, lines: Range<usize>) -> Vec<RangeFill>;
}

/// 欄ごとの桁の数（その欄を出さないなら 0）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LabelDigits {
    /// 変更前の行番号の欄
    pub old: usize,
    /// 変更後の行番号の欄
    pub new: usize,
}

/// 行 1 つの飾り
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowLabel {
    /// 変更前の行番号（1 始まり。なければ出さない）
    pub old: Option<usize>,
    /// 変更後の行番号（1 始まり。なければ出さない）
    pub new: Option<usize>,
    pub sign: RowSign,
    pub background: RowBackground,
}

/// 行番号の欄の右に出す記号
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowSign {
    /// 出さない
    Blank,
    /// 足した行（`+`）
    Plus,
    /// 消した行（`−`）
    Minus,
}

impl RowSign {
    /// 描く文字（出さないなら空）。消した行の印は、ハイフンでなくマイナスの記号
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Blank => "",
            Self::Plus => "+",
            Self::Minus => "−",
        }
    }
}

/// 行の背景の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowBackground {
    /// 塗らない
    Plain,
    /// 足した行
    Added,
    /// 消した行
    Removed,
    /// 印の行（変わっていない行を省いた印・最後の改行がない印）
    Marker,
    /// 左右に並べたとき、相手側にしかない行の場所を空けておく行
    Filler,
}

/// 本文に塗る範囲 1 つ（変わった文字）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeFill {
    /// テキストの頭からのバイトの範囲
    pub range: Range<usize>,
    pub kind: FillKind,
}

/// 塗る範囲の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillKind {
    /// 足した行の中の変わった文字
    Added,
    /// 消した行の中の変わった文字
    Removed,
}

/// ガターの欄の位置（マスの数。1 マスは数字 1 つの幅）。左端に 1 マス、欄の間に 1 マス、記号の左右に 1 マスずつ空ける
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelColumns {
    /// 変更前の行番号の右端
    pub old_right: usize,
    /// 変更後の行番号の右端
    pub new_right: usize,
    /// 記号の左端
    pub sign: usize,
    /// 全体の幅
    pub width: usize,
}

impl LabelColumns {
    /// 桁の数 `digits` の欄の並び。出さない欄（桁が 0）の分は詰める
    #[must_use]
    pub const fn of(digits: LabelDigits) -> Self {
        let old_right = 1 + digits.old;
        let new_right = if digits.new == 0 {
            old_right
        } else if digits.old == 0 {
            1 + digits.new
        } else {
            old_right + 1 + digits.new
        };
        let sign = new_right + 1;
        Self {
            old_right,
            new_right,
            sign,
            width: sign + 2,
        }
    }
}

/// 行番号の列 `numbers`（1 始まりの番号か、ない）の桁の数（どれもなければ 0）
#[must_use]
pub fn digits_of(numbers: impl Iterator<Item = Option<usize>>) -> usize {
    numbers.flatten().max().map_or(0, |most| {
        most.checked_ilog10().map_or(1, |log| log as usize + 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 欄は左から、空き・変更前・間・変更後・間・記号・空きの順
    #[test]
    fn columns_hold_both_numbers_and_the_sign() {
        assert_eq!(
            LabelColumns::of(LabelDigits { old: 2, new: 3 }),
            LabelColumns {
                old_right: 3,
                new_right: 7,
                sign: 8,
                width: 10,
            }
        );
    }

    /// 出さない欄は詰める（左右に並べた片側は、その側の欄だけ）
    #[test]
    fn a_missing_column_takes_no_room() {
        let only_old = LabelColumns::of(LabelDigits { old: 2, new: 0 });
        assert_eq!((only_old.old_right, only_old.new_right), (3, 3));
        let only_new = LabelColumns::of(LabelDigits { old: 0, new: 2 });
        assert_eq!((only_new.old_right, only_new.new_right), (1, 3));
        assert_eq!(only_new.width, 6);
    }

    /// 桁の数は、いちばん大きい番号の桁。番号がなければ 0
    #[test]
    fn digits_count_the_largest_number() {
        assert_eq!(digits_of([Some(9), None, Some(10)].into_iter()), 2);
        assert_eq!(digits_of([Some(1)].into_iter()), 1);
        assert_eq!(digits_of([None, None].into_iter()), 0);
        assert_eq!(digits_of(std::iter::empty()), 0);
    }

    #[test]
    fn signs_are_plus_and_minus() {
        assert_eq!(RowSign::Plus.symbol(), "+");
        assert_eq!(RowSign::Minus.symbol(), "−");
        assert_eq!(RowSign::Blank.symbol(), "");
    }
}
