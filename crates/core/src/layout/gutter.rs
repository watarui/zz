//! ガター（行番号の列）の幅と、行番号を描く所。
//!
//! 左から、空き（[`NUMBERS_LEFT`]）・変更箇所の印の帯（[`MARK_WIDTH`]。場所を取るときだけ）と行番号との間
//! （[`MARK_GAP`]）・行番号（右にそろえる）・本文との間（[`NUMBERS_GAP`]）の順に並べる。
//! 行番号の桁は、テキストの行の数で決める（[`number_digits`]）。値はエディタコンポーネントのガターと同じ。
//!
//! 行番号の代わりに行の飾りの欄（[`LineNumbers::Labeled`]。差分の一覧の変更前・変更後の行番号と記号）を出すときは、
//! 数字 1 つの幅を 1 マスにして、[`LabelColumns`] の並びに置く。

use super::as_f32;
use super::row_labels::{LabelColumns, LabelDigits};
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
    /// 行の飾りの欄の位置（[`LineNumbers::Labeled`] のときだけ）
    pub labels: Option<LabelEdges>,
}

/// 行の飾りの欄の位置（px。本文の画面の左端から）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelEdges {
    /// 変更前の行番号の右端
    pub old_right: f32,
    /// 変更後の行番号の右端
    pub new_right: f32,
    /// 記号の左端
    pub sign_left: f32,
}

/// 変更箇所の印の帯の場所を取るか（設定の `[editor] change_marks`。印の有無によらず、設定が ON なら取り続けて、
/// 印が出たり消えたりしても本文が横に動かないようにする）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkStrip {
    Reserved,
    Released,
}

/// 行番号を出すか（設定の `[editor] line_numbers` と、タブごとの `:set number`）。行番号の代わりに、行の飾りの欄
/// （[`super::row_labels::RowLabels`]）を出すこともある
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineNumbers {
    Shown,
    Hidden,
    /// 行番号の代わりに、行の飾りの欄（桁の数）を出す（差分の一覧）
    Labeled(LabelDigits),
}

impl Gutter {
    /// `line_count` 行のテキストのガター。`digit_width` は数字 1 つの幅（px）。行番号を出さないなら、行番号の
    /// 桁の分を詰め、左の空き・印の帯・本文との間だけを残す。行の飾りの欄を出すなら、印の帯（場所を取るときだけ）の
    /// 右に、数字 1 つの幅を 1 マスにして欄を並べ、欄の右端を本文の左端にする（行番号と本文の間は空けない。欄の
    /// 並びが右に空きを持つ）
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
        let cell = digit_width.max(0.0);
        let cells = |count: usize| as_f32(super::as_f64(count)) * cell;
        let numbers = match line_numbers {
            LineNumbers::Shown => cells(number_digits(line_count)),
            LineNumbers::Hidden => 0.0,
            LineNumbers::Labeled(digits) => {
                // 欄の並びは自分で左の空きを持つので、帯がなければ左端から置く
                let left = marks_left.map_or(0.0, |_| numbers_left);
                let columns = LabelColumns::of(digits);
                let edges = LabelEdges {
                    old_right: left + cells(columns.old_right),
                    new_right: left + cells(columns.new_right),
                    sign_left: left + cells(columns.sign),
                };
                return Self {
                    numbers_right: edges.new_right,
                    width: left + cells(columns.width),
                    marks_left,
                    labels: Some(edges),
                };
            }
        };
        let numbers_right = numbers_left + numbers;
        Self {
            numbers_right,
            width: numbers_right + NUMBERS_GAP,
            marks_left,
            labels: None,
        }
    }

    /// `x`（本文の画面の左端からの px）が、変更箇所の印を押せる所か: 帯と、帯と行番号との間（エディタコンポーネントの
    /// 印の列と同じ [`MARK_WIDTH`] + [`MARK_GAP`] の幅）。帯の場所を取らなければ false
    #[must_use]
    pub fn on_strip(&self, x: f32) -> bool {
        self.marks_left
            .is_some_and(|left| (left..left + MARK_WIDTH + MARK_GAP).contains(&x))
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
                labels: None,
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
                labels: None,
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
                labels: None,
            }
        );
        let hidden = Gutter::of(LineNumbers::Hidden, MarkStrip::Reserved, 40, 10.0);
        assert_eq!(hidden.marks_left, Some(NUMBERS_LEFT));
        assert_eq!(
            hidden.width,
            NUMBERS_LEFT + MARK_WIDTH + MARK_GAP + NUMBERS_GAP
        );
    }

    /// 行の飾りの欄は、数字 1 つの幅を 1 マスにして並べ、欄の右端が本文の左端
    #[test]
    fn labeled_gutters_place_the_columns_in_digit_cells() {
        let digits = LabelDigits { old: 2, new: 3 };
        assert_eq!(
            Gutter::of(LineNumbers::Labeled(digits), MarkStrip::Released, 40, 10.0),
            Gutter {
                numbers_right: 70.0,
                width: 100.0,
                marks_left: None,
                labels: Some(LabelEdges {
                    old_right: 30.0,
                    new_right: 70.0,
                    sign_left: 80.0,
                }),
            }
        );
        // 帯の場所を取るなら、帯の右から並べる
        let reserved = Gutter::of(LineNumbers::Labeled(digits), MarkStrip::Reserved, 40, 10.0);
        let left = NUMBERS_LEFT + MARK_WIDTH + MARK_GAP;
        assert_eq!(reserved.width, left + 100.0);
        assert_eq!(
            reserved.labels.map(|edges| edges.old_right),
            Some(left + 30.0)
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

    /// 印を押せるのは、帯と、帯と行番号との間（7 px）。左の空き・行番号の上は押せない。帯がなければどこも押せない
    #[test]
    fn the_strip_and_its_gap_take_presses() {
        let gutter = Gutter::of(LineNumbers::Shown, MarkStrip::Reserved, 40, 10.0);
        let edge = NUMBERS_LEFT + MARK_WIDTH + MARK_GAP;
        assert!(!gutter.on_strip(NUMBERS_LEFT - 0.5));
        assert!(gutter.on_strip(NUMBERS_LEFT));
        assert!(gutter.on_strip(edge - 0.5));
        assert!(!gutter.on_strip(edge));
        let released = Gutter::of(LineNumbers::Shown, MarkStrip::Released, 40, 10.0);
        assert!(!released.on_strip(NUMBERS_LEFT + 1.0));
    }
}
