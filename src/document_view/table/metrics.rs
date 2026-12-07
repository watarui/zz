//! 表の寸法と、セルに描く文字列を、画面の型（`Pixels` `SharedString`）で渡す。
//!
//! 見積もりそのもの（文字の大きさと中身から決める）は Core の [`zz_core::sheet::dimensions`] にある。

use gpui_kit::{Pixels, SharedString, px};
use zz_core::sheet::dimensions;

use super::TableData;

pub(super) use dimensions::{CELL_PADDING, MAX_FITTED_WIDTH, MIN_COLUMN_WIDTH, digits};

/// 行の高さ（文字の大きさから決める）
pub(super) fn row_height(font_size: Pixels) -> Pixels {
    px(dimensions::row_height(font_size.into()))
}

/// 行番号の列の幅
pub(super) fn row_number_column_width(digits: usize, font_size: Pixels) -> Pixels {
    px(dimensions::row_number_column_width(
        digits,
        font_size.into(),
    ))
}

/// 表の列の幅（0 番目は行番号の列）。中身の先頭の何行かから見積もる
pub(super) fn estimate_widths(data: &TableData, font_size: Pixels) -> Vec<Pixels> {
    dimensions::estimate_widths(&data.sheet, &data.text, font_size.into())
        .into_iter()
        .map(px)
        .collect()
}

/// その列の中身がすべて見える幅（余白を含む）
pub(super) fn fitted_width(data: &TableData, column: usize, font_size: Pixels) -> Pixels {
    px(dimensions::fitted_width(
        &data.sheet,
        &data.text,
        column,
        font_size.into(),
    ))
}

/// セルに描く文字列（1 行に収める）
pub(super) fn cell_label(value: &str) -> SharedString {
    SharedString::from(dimensions::cell_label(value))
}
