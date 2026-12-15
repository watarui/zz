//! 列の幅をまとめて決め直す: すべての列を中身に合わせる・開いたときの見積もりに戻す（コマンドパレットから）。
//!
//! 1 列だけを合わせるのは、列の境目のダブルクリック（`cells` の `fit_column`）。幅の計算は Core の
//! [`zz_core::sheet::dimensions`] にあり、見るのは先頭の何行かと見えている行だけ（巨大な表でも、手間は
//! 表の行数に比例しない）。テキストは変えないので、読み取り専用のタブでも使える。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Pixels, px};
use zz_core::sheet::dimensions;

use super::TablePane;
use super::metrics::estimate_widths;
use super::render::TableDelegate;

impl TableDelegate {
    /// すべての列を、中身が見える幅にしたときの幅。本体の `visible` 番目の行（見えている行）と、
    /// 固定した見出しの行・先頭の何行かを見る
    fn fitted_widths(&self, visible: std::ops::Range<usize>, font_size: Pixels) -> Vec<Pixels> {
        let seen = visible.filter_map(|index| self.displayed.nth_without(index, self.header_row));
        dimensions::fit_widths(
            &self.data.sheet,
            &self.data.text,
            self.header_row.into_iter().chain(seen),
            font_size.into(),
        )
        .into_iter()
        .map(px)
        .collect()
    }
}

impl TablePane {
    /// すべての列の幅を決め直す（`widths` が今の表から幅を決める）
    fn set_column_widths(
        &self,
        widths: impl FnOnce(&TableDelegate, std::ops::Range<usize>, Pixels) -> Vec<Pixels>,
        cx: &mut App,
    ) {
        let font_size = cx.theme().mono_font_size;
        self.data_table.update(cx, |data_table, cx| {
            let visible = data_table.visible_range().rows().clone();
            let _span = crate::instrument::span("table.widths");
            let widths = widths(data_table.delegate(), visible, font_size);
            data_table.delegate_mut().set_widths(&widths);
            // 表の列を、決め直した幅で作り直す
            data_table.refresh(cx);
            cx.notify();
        });
    }

    /// すべての列を、中身が見える幅にする
    pub(super) fn fit_column_widths(&self, cx: &mut App) {
        self.set_column_widths(TableDelegate::fitted_widths, cx);
    }

    /// すべての列を、表を開いたときの幅（中身の先頭の何行かからの見積もり）に戻す
    pub(super) fn reset_column_widths(&self, cx: &mut App) {
        self.set_column_widths(
            |delegate, _, font_size| estimate_widths(&delegate.data, font_size),
            cx,
        );
    }
}
