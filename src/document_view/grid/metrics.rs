//! 表の寸法と、セルに描く文字列（文字の大きさと中身から決める。GPUI の画面には触らない）。

use std::iter;

use gpui_kit::{Pixels, SharedString, px};
use zz_core::sheet::{CellPos, measure};

use super::GridData;

/// セルの左右の余白（入力欄の余白と同じにして、書き始めても文字が動かないようにする）
pub(super) const CELL_PADDING: f32 = 8.;
/// 等幅フォントの半角 1 文字分の幅（文字の大きさに対する割合。少し広めに見積もる）
const CHAR_WIDTH: f32 = 0.62;
/// 列の幅を中身から決めるときに見る行の数
const SAMPLE_ROWS: usize = 200;
/// 列の幅を中身にぴったり合わせるとき（境目のダブルクリック）に見る行の数
const FIT_ROWS: usize = 5000;
/// 中身から決める列の幅の範囲
pub(super) const MIN_COLUMN: f32 = 56.;
const MAX_COLUMN: f32 = 360.;
/// セルに描く文字数の上限（長い値は切って描く）
const SHOWN_CHARS: usize = 300;
/// 行番号の列の、数字の左右に取る余白
const NUMBER_PADDING: f32 = 18.;

/// 行の高さ（文字の大きさから決める）
pub(super) fn row_height(font_size: Pixels) -> Pixels {
    (font_size * 2.).round().max(px(24.))
}

/// 半角 `count` 文字分の幅
pub(super) fn cells(count: usize, font_size: Pixels) -> Pixels {
    #[expect(clippy::cast_precision_loss, reason = "文字数は小さい")]
    let count = count as f32;
    font_size * CHAR_WIDTH * count
}

/// 行番号の桁数（幅がころころ変わらないよう、2 桁分は取る）
pub(super) fn digits(rows: usize) -> usize {
    rows.to_string().len().max(2)
}

/// 行番号の列の幅
pub(super) fn number_column_width(digits: usize, font_size: Pixels) -> Pixels {
    cells(digits, font_size) + px(NUMBER_PADDING)
}

/// 表の列の幅（0 番目は行番号の列）。中身の先頭の何行かから見積もる
pub(super) fn estimate_widths(data: &GridData, font_size: Pixels) -> Vec<Pixels> {
    let number = number_column_width(digits(data.sheet.row_count()), font_size);
    let columns = measure::column_widths(&data.sheet, &data.text, SAMPLE_ROWS)
        .into_iter()
        .map(|width| {
            (cells(width, font_size) + px(CELL_PADDING * 2. + 2.))
                .max(px(MIN_COLUMN))
                .min(px(MAX_COLUMN))
        });
    iter::once(number).chain(columns).collect()
}

/// その列の中身がすべて見える幅（余白を含む）
pub(super) fn fitted_width(data: &GridData, column: usize, font_size: Pixels) -> Pixels {
    let GridData { text, sheet } = data;
    let widest = (0..sheet.row_count().min(FIT_ROWS))
        .map(|row| measure::display_width(&sheet.value(text, CellPos::new(row, column))))
        .max()
        .unwrap_or(0);
    cells(widest.max(2), font_size) + px(CELL_PADDING * 2. + 2.)
}

/// セルに描く文字列。1 行に収めるので、改行とタブは記号にする
pub(super) fn shown(value: &str) -> SharedString {
    let text: String = value
        .chars()
        .take(SHOWN_CHARS)
        .map(|ch| match ch {
            '\n' => '↵',
            '\t' => '→',
            ch => ch,
        })
        .collect();
    SharedString::from(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::sheet::Delimiter;

    #[test]
    fn cells_render_on_single_line() {
        assert_eq!(shown("a\nb\tc").as_ref(), "a↵b→c");
        assert_eq!(shown(&"x".repeat(1000)).len(), SHOWN_CHARS);
    }

    #[test]
    fn row_number_column_keeps_two_digits_at_least() {
        assert_eq!(digits(1), 2);
        assert_eq!(digits(99), 2);
        assert_eq!(digits(100), 3);
    }

    #[test]
    fn estimated_widths_stay_within_range_and_start_with_row_numbers() {
        let text = format!("a,{}\nb,c\n", "x".repeat(500));
        let data = GridData::new(text.into(), Delimiter::Comma);
        let font_size = px(14.);
        let widths = estimate_widths(&data, font_size);
        assert_eq!(widths.len(), 3);
        assert_eq!(widths[0], number_column_width(2, font_size));
        assert_eq!(widths[1], px(MIN_COLUMN));
        assert_eq!(widths[2], px(MAX_COLUMN));
    }

    #[test]
    fn fitted_width_shows_whole_content() {
        let text = format!("a,{}\n", "x".repeat(500));
        let data = GridData::new(text.into(), Delimiter::Comma);
        let font_size = px(14.);
        assert!(fitted_width(&data, 1, font_size) > cells(500, font_size));
        assert!(fitted_width(&data, 0, font_size) > cells(2, font_size));
    }
}
