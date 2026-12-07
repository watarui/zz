//! 表表示の寸法（行の高さ・列の幅）と、セルに描く文字列。
//!
//! 文字の本当の幅はフォントで決まるので、等幅フォントの半角 1 文字を文字の大きさの `CHAR_WIDTH` 倍と見積もり、
//! [`super::measure`] の見た目の幅（半角 1・全角 2）に掛ける。大きさの単位は画面のピクセル（Shell が
//! 画面の型に直す）。大きなファイルでもすぐ開けるよう、列の幅は先頭の何行かだけを見て決める。

use std::iter;

use super::measure::{display_width, display_widths, widest};
use super::{CellPos, Sheet};

/// セルの左右の余白（入力欄の余白と同じにして、書き始めても文字が動かないようにする）
pub const CELL_PADDING: f32 = 8.;
/// 等幅フォントの半角 1 文字分の幅（文字の大きさに対する割合。少し広めに見積もる）
pub(crate) const CHAR_WIDTH: f32 = 0.62;
/// 列の幅を中身から決めるときに見る行の数
const SAMPLE_ROWS: usize = 200;
/// 列の幅を中身にぴったり合わせるとき（境目のダブルクリック）に見る行の数
const FIT_ROWS: usize = 5000;
/// すべての列の幅を中身に合わせるときに読むセルの数の目安（列の多い表では、先頭から見る行を減らす）
const FIT_CELLS: usize = 200_000;
/// 中身に合わせた列の幅の上限（列の境目をドラッグして広げられる幅と同じ）
pub const MAX_FITTED_WIDTH: f32 = 2000.;
/// 中身から決める列の幅の範囲
pub const MIN_COLUMN_WIDTH: f32 = 56.;
pub(crate) const MAX_COLUMN_WIDTH: f32 = 360.;
/// セルに描く文字数の上限（長い値は切って描く）
pub(crate) const CELL_LABEL_CHARS: usize = 300;
/// 行番号の列の、数字の左右に取る余白
const NUMBER_PADDING: f32 = 18.;
/// セルの枠の分
const BORDER: f32 = 2.;

/// 行の高さ（文字の大きさから決める）
#[must_use]
pub fn row_height(font_size: f32) -> f32 {
    (font_size * 2.).round().max(24.)
}

/// 半角 `count` 文字分の幅
#[must_use]
pub(crate) fn chars_width(count: usize, font_size: f32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "文字数は小さい")]
    let count = count as f32;
    font_size * CHAR_WIDTH * count
}

/// 行番号の桁数（幅がころころ変わらないよう、2 桁分は取る）
#[must_use]
pub fn digits(rows: usize) -> usize {
    rows.to_string().len().max(2)
}

/// 行番号の列の幅
#[must_use]
pub fn row_number_column_width(digits: usize, font_size: f32) -> f32 {
    chars_width(digits, font_size) + NUMBER_PADDING
}

/// 半角 `count` 文字が入るセルの幅（余白と枠を含む）
fn cell_width(count: usize, font_size: f32) -> f32 {
    chars_width(count, font_size) + CELL_PADDING * 2. + BORDER
}

/// 表の列の幅（0 番目は行番号の列）。中身の先頭の何行かから見積もり、[`MIN_COLUMN_WIDTH`]〜`MAX_COLUMN_WIDTH` に収める
#[must_use]
pub fn estimate_widths(sheet: &Sheet, text: &str, font_size: f32) -> Vec<f32> {
    let number = row_number_column_width(digits(sheet.row_count()), font_size);
    let columns = display_widths(sheet, text, SAMPLE_ROWS)
        .into_iter()
        .map(|width| cell_width(width, font_size).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH));
    iter::once(number).chain(columns).collect()
}

/// その列の中身がすべて見える幅（余白を含む。上限なし）
#[must_use]
pub fn fitted_width(sheet: &Sheet, text: &str, column: usize, font_size: f32) -> f32 {
    let widest = (0..sheet.row_count().min(FIT_ROWS))
        .map(|row| display_width(&sheet.value(text, CellPos::new(row, column))))
        .max()
        .unwrap_or(0);
    cell_width(widest.max(2), font_size)
}

/// すべての列の幅を中身に合わせるときに、先頭から見る行の数
fn fit_head_rows(sheet: &Sheet) -> usize {
    (FIT_CELLS / sheet.column_count().max(1)).clamp(SAMPLE_ROWS, FIT_ROWS)
}

/// すべての列を、中身が見える幅にする（0 番目は行番号の列。余白を含み、`MAX_FITTED_WIDTH` まで）。
///
/// 見るのは先頭の何行かと、画面に見えている行 `visible` だけ。巨大な表でも手間は表の行数に比例せず、
/// スクロールした先で呼べば、そこに見えている長い値にも合う
#[must_use]
pub fn fit_widths(
    sheet: &Sheet,
    text: &str,
    visible: impl IntoIterator<Item = usize>,
    font_size: f32,
) -> Vec<f32> {
    let head = 0..sheet.row_count().min(fit_head_rows(sheet));
    let seen = visible
        .into_iter()
        .filter(|row| !head.contains(row))
        .take(FIT_ROWS);
    let number = row_number_column_width(digits(sheet.row_count()), font_size);
    let columns = widest(sheet, text, head.clone().chain(seen))
        .into_iter()
        .map(|width| cell_width(width.max(2), font_size).min(MAX_FITTED_WIDTH));
    iter::once(number).chain(columns).collect()
}

/// セルに描く文字列。1 行に収めるので、改行とタブは記号にし、`CELL_LABEL_CHARS` 文字で切る
#[must_use]
pub fn cell_label(value: &str) -> String {
    value
        .chars()
        .take(CELL_LABEL_CHARS)
        .map(|ch| match ch {
            '\n' => '↵',
            '\t' => '→',
            ch => ch,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Delimiter;
    use proptest::prelude::*;

    #[test]
    fn cells_render_on_a_single_line() {
        assert_eq!(cell_label("a\nb\tc"), "a↵b→c");
        assert_eq!(cell_label(&"x".repeat(1000)).len(), CELL_LABEL_CHARS);
    }

    #[test]
    fn the_row_number_column_keeps_two_digits_at_least() {
        assert_eq!(digits(0), 2);
        assert_eq!(digits(1), 2);
        assert_eq!(digits(99), 2);
        assert_eq!(digits(100), 3);
    }

    #[test]
    fn rows_are_twice_the_font_size_but_not_too_low() {
        assert!((row_height(14.) - 28.).abs() < f32::EPSILON);
        assert!((row_height(8.) - 24.).abs() < f32::EPSILON);
    }

    #[test]
    fn estimated_widths_stay_within_range_and_start_with_row_numbers() {
        let text = format!("a,{}\nb,c\n", "x".repeat(500));
        let sheet = Sheet::parse(&text, Delimiter::Comma);
        let widths = estimate_widths(&sheet, &text, 14.);
        assert_eq!(widths.len(), 3);
        assert!((widths[0] - row_number_column_width(2, 14.)).abs() < f32::EPSILON);
        assert!((widths[1] - MIN_COLUMN_WIDTH).abs() < f32::EPSILON);
        assert!((widths[2] - MAX_COLUMN_WIDTH).abs() < f32::EPSILON);
    }

    #[test]
    fn the_fitted_width_shows_the_whole_content() {
        let text = format!("a,{}\n", "x".repeat(500));
        let sheet = Sheet::parse(&text, Delimiter::Comma);
        assert!(fitted_width(&sheet, &text, 1, 14.) > chars_width(500, 14.));
        assert!(fitted_width(&sheet, &text, 0, 14.) > chars_width(2, 14.));
    }

    /// すべての列を合わせる: 先頭の行と見えている行の、いちばん長い値が入る幅。見積もりの上限では切らない
    #[test]
    fn fitting_all_columns_shows_the_head_rows_and_the_visible_rows() {
        let near = |left: f32, right: f32| (left - right).abs() < 0.001;
        let long = "x".repeat(100);
        // 6000 行目（先頭から見る行の外）にだけ長い値がある
        let text = format!("{}b,{long}\n", "a,1\n".repeat(5999));
        let sheet = Sheet::parse(&text, Delimiter::Comma);
        let widths = fit_widths(&sheet, &text, [], 10.);
        assert_eq!(widths.len(), 3);
        assert!(near(widths[0], row_number_column_width(4, 10.)));
        // 2 文字分より狭くはしない
        assert!(near(widths[1], chars_width(2, 10.) + 18.));
        assert!(near(widths[2], chars_width(2, 10.) + 18.));
        // その行が見えていれば、その値に合わせる。表にない行は読まない
        let widths = fit_widths(&sheet, &text, [5999, 6000, usize::MAX], 10.);
        assert!(near(widths[2], chars_width(100, 10.) + 18.));
        assert!(widths[2] > MAX_COLUMN_WIDTH);
    }

    #[test]
    fn fitted_widths_stop_at_the_widest_a_column_can_be_dragged_to() {
        let text = format!("a,{}\n", "x".repeat(5000));
        let sheet = Sheet::parse(&text, Delimiter::Comma);
        let widths = fit_widths(&sheet, &text, [], 14.);
        assert!((widths[2] - MAX_FITTED_WIDTH).abs() < f32::EPSILON);
    }

    /// 列の多い表では先頭から見る行を減らす（読むセルの数を抑える）が、見積もりより少なくはしない
    #[test]
    fn wide_tables_fit_from_fewer_head_rows() {
        let narrow = Sheet::parse("a,b\n", Delimiter::Comma);
        assert_eq!(fit_head_rows(&narrow), FIT_ROWS);
        let row = vec!["x"; 400].join(",");
        let wide = Sheet::parse(&row, Delimiter::Comma);
        assert_eq!(fit_head_rows(&wide), 500);
        let row = vec!["x"; 5000].join(",");
        let wider = Sheet::parse(&row, Delimiter::Comma);
        assert_eq!(fit_head_rows(&wider), SAMPLE_ROWS);
    }

    proptest! {
        /// どの中身・どの行の並びでも落ちず、列ごとの幅は 1 列ずつ合わせた幅（上限つき）と同じで、
        /// 見えている行を足して狭くなることはない
        #[test]
        fn fitting_all_columns_agrees_with_fitting_each(
            text in "[a,あ\n\"]{0,40}",
            visible in proptest::collection::vec(0usize..12, 0..6),
            font_size in 8f32..32.,
        ) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let head = fit_widths(&sheet, &text, [], font_size);
            let widths = fit_widths(&sheet, &text, visible, font_size);
            prop_assert_eq!(widths.len(), sheet.column_count() + 1);
            for (column, (&width, &head)) in widths.iter().zip(&head).enumerate().skip(1) {
                let each = fitted_width(&sheet, &text, column - 1, font_size).min(MAX_FITTED_WIDTH);
                prop_assert!((width - each).abs() < f32::EPSILON);
                prop_assert!(width >= head);
            }
        }

        /// どの中身でも、列の幅は範囲に収まり、ぴったりの幅は見積もりより狭くない（上限で切っていなければ）
        #[test]
        fn column_widths_stay_in_range(text in "[a,あ\n\"]{0,40}", font_size in 8f32..32.) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let widths = estimate_widths(&sheet, &text, font_size);
            prop_assert_eq!(widths.len(), sheet.column_count() + 1);
            for (column, &width) in widths.iter().enumerate().skip(1) {
                prop_assert!((MIN_COLUMN_WIDTH..=MAX_COLUMN_WIDTH).contains(&width));
                let fitted = fitted_width(&sheet, &text, column - 1, font_size);
                prop_assert!(fitted >= width || (width - MIN_COLUMN_WIDTH).abs() < f32::EPSILON);
            }
        }

        /// セルに描く文字列は 1 行で、上限の文字数に収まる
        #[test]
        fn a_shown_cell_is_one_short_line(value in "[a\n\tあ]{0,400}") {
            let shown = cell_label(&value);
            prop_assert!(!shown.contains(['\n', '\t']));
            prop_assert!(shown.chars().count() <= CELL_LABEL_CHARS);
        }
    }

    /// 幅の見積もりの式そのもの: 半角 1 文字は文字の大きさの 0.62 倍、行番号の列は数字 + 余白、
    /// セルは中身 + 左右の余白 + 枠
    #[test]
    fn widths_follow_the_estimate_of_a_monospace_character() {
        let near = |left: f32, right: f32| (left - right).abs() < 0.001;
        assert!(near(chars_width(10, 10.), 62.));
        assert!(near(chars_width(1, 20.), 12.4));
        assert!(near(row_number_column_width(2, 10.), 12.4 + 18.));
        assert!(near(row_number_column_width(3, 20.), 37.2 + 18.));
        let text = "a,xxxxxxxxxx\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        assert!(near(fitted_width(&sheet, text, 1, 10.), 62. + 16. + 2.));
        assert!(near(estimate_widths(&sheet, text, 10.)[2], 62. + 16. + 2.));
        assert!(near(fitted_width(&sheet, text, 1, 20.), 124. + 16. + 2.));
    }
}
