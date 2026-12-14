//! ガター（行番号の列）の幅と、行番号を描く所。
//!
//! 左から、空き（[`NUMBERS_LEFT`]）・変更箇所の印の帯（[`MARK_WIDTH`]。場所を取るときだけ）と行番号との間
//! （[`MARK_GAP`]）・行番号（右にそろえる）・本文との間（[`NUMBERS_GAP`]）の順に並べる。
//! 行番号の桁は、テキストの行の数で決める（[`number_digits`]）。値はエディタコンポーネントのガターと同じ。

use super::as_f32;
use super::view::{ChangeKind, GutterMark, Rect};

/// 行番号の列の左の空き（px）
pub const NUMBERS_LEFT: f32 = 6.0;

/// 行番号と本文の間（px）。エディタコンポーネントの、行番号の右の空き（6 px）と、折りたたみの印の列（18 px。zz は
/// 折りたたみを作らないので、空いたまま）を足した幅で、今のガターと同じに見せる
pub const NUMBERS_GAP: f32 = 24.0;

/// 変更箇所の印の帯の幅（px。文書の画面の帯と同じ）
pub const MARK_WIDTH: f32 = 3.0;

/// 変更箇所の印の帯と行番号の間（px。エディタコンポーネントと同じ）
pub const MARK_GAP: f32 = 4.0;

/// 消した所の印（行の境目に描く、角の丸い短い印）の高さ（px。エディタコンポーネントと同じ）
pub const BOUNDARY_MARK_HEIGHT: f32 = 8.0;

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
    /// 変更箇所の印の帯の左端（帯の場所を取らなければ `None`）
    pub marks_left: Option<f32>,
}

/// 変更箇所の印の帯の場所を取るか（設定の `[editor] change_marks`。印の有無によらず、設定が ON なら取り続けて、
/// 印が出たり消えたりしても本文が横に動かないようにする）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkStrip {
    Reserved,
    Released,
}

/// 行番号を出すか（設定の `[editor] line_numbers` と、タブごとの `:set number`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineNumbers {
    Shown,
    Hidden,
}

impl Gutter {
    /// `line_count` 行のテキストのガター。`digit_width` は数字 1 つの幅（px）。行番号を出さないなら、行番号の
    /// 桁の分を詰め、左の空き・印の帯・本文との間だけを残す
    #[must_use]
    pub fn of(
        line_numbers: LineNumbers,
        strip: MarkStrip,
        line_count: usize,
        digit_width: f32,
    ) -> Self {
        let (marks_left, numbers_left) = match strip {
            MarkStrip::Reserved => (Some(NUMBERS_LEFT), NUMBERS_LEFT + MARK_WIDTH + MARK_GAP),
            MarkStrip::Released => (None, NUMBERS_LEFT),
        };
        let numbers = match line_numbers {
            LineNumbers::Shown => {
                as_f32(super::as_f64(number_digits(line_count))) * digit_width.max(0.0)
            }
            LineNumbers::Hidden => 0.0,
        };
        let numbers_right = numbers_left + numbers;
        Self {
            numbers_right,
            width: numbers_right + NUMBERS_GAP,
            marks_left,
        }
    }

    /// 変更箇所の印 1 つを描く四角（本文の画面の左端と、本文の上端からの px）。足した・変えた行は帯の幅で行の
    /// 高さ、消した所は境目を真ん中にした [`BOUNDARY_MARK_HEIGHT`] の高さ。帯の場所を取らなければ `None`
    #[must_use]
    pub fn mark(&self, mark: &GutterMark) -> Option<Rect> {
        let x = self.marks_left?;
        let (y, height) = match mark.kind {
            ChangeKind::Added | ChangeKind::Modified => (mark.top, mark.bottom - mark.top),
            ChangeKind::Removed => (mark.top - BOUNDARY_MARK_HEIGHT / 2.0, BOUNDARY_MARK_HEIGHT),
        };
        Some(Rect {
            x,
            y,
            width: MARK_WIDTH,
            height,
        })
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
            Gutter::of(LineNumbers::Shown, MarkStrip::Released, 40, 10.0),
            Gutter {
                numbers_right: 36.0,
                width: 60.0,
                marks_left: None,
            }
        );
    }

    /// 行番号を出さないなら、空きと本文との間だけ
    #[test]
    fn a_gutter_without_numbers_keeps_only_the_gaps() {
        assert_eq!(
            Gutter::of(LineNumbers::Hidden, MarkStrip::Released, 40, 10.0),
            Gutter {
                numbers_right: NUMBERS_LEFT,
                width: NUMBERS_LEFT + NUMBERS_GAP,
                marks_left: None,
            }
        );
    }

    /// 印の帯の場所を取るなら、左の空きのあとに帯と行番号との間が入り、行番号が右へずれる
    #[test]
    fn a_reserved_strip_sits_left_of_the_numbers() {
        let gutter = Gutter::of(LineNumbers::Shown, MarkStrip::Reserved, 40, 10.0);
        assert_eq!(
            gutter,
            Gutter {
                numbers_right: 36.0 + MARK_WIDTH + MARK_GAP,
                width: 60.0 + MARK_WIDTH + MARK_GAP,
                marks_left: Some(NUMBERS_LEFT),
            }
        );
        let hidden = Gutter::of(LineNumbers::Hidden, MarkStrip::Reserved, 40, 10.0);
        assert_eq!(hidden.marks_left, Some(NUMBERS_LEFT));
        assert_eq!(
            hidden.width,
            NUMBERS_LEFT + MARK_WIDTH + MARK_GAP + NUMBERS_GAP
        );
    }

    /// 足した・変えた行は帯の幅で行の高さ、消した所は境目を真ん中にした短い印。帯がなければ描かない
    #[test]
    fn marks_fill_the_strip() {
        let gutter = Gutter::of(LineNumbers::Shown, MarkStrip::Reserved, 40, 10.0);
        let added = GutterMark {
            kind: ChangeKind::Added,
            top: 20.0,
            bottom: 60.0,
        };
        let removed = GutterMark {
            kind: ChangeKind::Removed,
            top: 40.0,
            bottom: 40.0,
        };
        assert_eq!(
            gutter.mark(&added),
            Some(Rect {
                x: NUMBERS_LEFT,
                y: 20.0,
                width: MARK_WIDTH,
                height: 40.0,
            })
        );
        assert_eq!(
            gutter.mark(&removed),
            Some(Rect {
                x: NUMBERS_LEFT,
                y: 40.0 - BOUNDARY_MARK_HEIGHT / 2.0,
                width: MARK_WIDTH,
                height: BOUNDARY_MARK_HEIGHT,
            })
        );
        let released = Gutter::of(LineNumbers::Shown, MarkStrip::Released, 40, 10.0);
        assert_eq!(released.mark(&added), None);
    }
}
