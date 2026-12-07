//! 表の列の幅をまとめて決め直す: 「列の幅を中身に合わせる」と「初めの幅に戻す」（パレットのアクション）。
//!
//! 幅の計算（先頭の何行かと見えている行だけを見る・上限）は `zz_core::sheet::dimensions` のテストで確かめている。
//! ここでは画面とのつなぎ込み（表の列が作り直される・見えている行が渡る・テキストは変えない）を確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Pixels, TestAppContext, VisualTestContext, px};

use super::super::table::column_number_id;
use super::{cell, cursor, message, open, table, text, text_view};
use crate::actions::{FitColumnWidths, ResetColumnWidths, ToggleReadOnly};
use crate::palette_entries::{PaletteGroupScope, entries};
use crate::test_support::{act, keys};

/// 1 列目は短い値だけ、2 列目に、開いたときの見積もりの上限より長い値がある
fn long_and_short() -> String {
    format!("id,note\n1,{}\n2,b\n", "x".repeat(120))
}

/// セルの幅
fn width(cx: &mut VisualTestContext, row: usize, column: usize) -> Pixels {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(cell(row, column)).bounds().size.width
    })
}

#[gpui_kit::test]
fn fit_shows_long_values_and_narrows_short_columns_and_reset_goes_back(cx: &mut TestAppContext) {
    let csv = long_and_short();
    let (view, cx) = open(cx, "w.csv", &csv, table);
    let opened = (width(cx, 1, 0), width(cx, 1, 1));
    act(cx, FitColumnWidths);
    let fitted = (width(cx, 1, 0), width(cx, 1, 1));
    assert!(
        fitted.0 < opened.0,
        "短い値だけの列は狭くなる: {fitted:?} {opened:?}"
    );
    assert!(
        fitted.1 > opened.1,
        "長い値のある列は、見積もりの上限を超えて広がる: {fitted:?} {opened:?}"
    );
    // 見出しの段も同じ幅で、縦の線がそろう
    cx.update(|window, _| {
        let number = window.find(column_number_id(1)).bounds();
        let head = window.find(cell(0, 1)).bounds();
        assert_eq!((number.size.width, head.size.width), (fitted.1, fitted.1));
    });
    // テキストもカーソルも変えず、知らせも出さない
    assert_eq!(text(&view, cx), csv);
    assert_eq!(cursor(&view, cx), (0, 0));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    assert_eq!(message(&view, cx).0, "");
    // もう一度合わせても同じ（冪等）
    act(cx, FitColumnWidths);
    assert_eq!((width(cx, 1, 0), width(cx, 1, 1)), fitted);
    act(cx, ResetColumnWidths);
    assert_eq!((width(cx, 1, 0), width(cx, 1, 1)), opened);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0), "キーは表に届く");
}

#[gpui_kit::test]
fn fit_looks_at_the_rows_on_screen_far_down_a_large_table(cx: &mut TestAppContext) {
    // 先頭から見る行（5000 行）の外の 9000 行目にだけ、長い値がある
    let long = "x".repeat(120);
    let csv: String = (0..12_000)
        .map(|row| {
            if row == 8_999 {
                format!("{row},{long}\n")
            } else {
                format!("{row},b\n")
            }
        })
        .collect();
    let (view, cx) = open(cx, "big.csv", &csv, table);
    act(cx, FitColumnWidths);
    let narrow = width(cx, 1, 1);
    assert!(narrow < px(60.), "先頭には短い値しかない: {narrow:?}");
    keys(cx, "9000G");
    assert_eq!(cursor(&view, cx), (8_999, 0));
    act(cx, FitColumnWidths);
    let wide = width(cx, 8_999, 1);
    assert!(wide > px(400.), "見えている行の長い値に合わせる: {wide:?}");
}

#[gpui_kit::test]
fn widths_can_be_fitted_in_a_read_only_tab(cx: &mut TestAppContext) {
    let csv = long_and_short();
    let (view, cx) = open(cx, "w.csv", &csv, table);
    let opened = width(cx, 1, 1);
    act(cx, ToggleReadOnly);
    act(cx, FitColumnWidths);
    assert!(width(cx, 1, 1) > opened);
    assert_eq!(text(&view, cx), csv);
}

#[gpui_kit::test]
fn width_actions_are_only_for_the_table_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "w.csv", &long_and_short(), text_view);
    act(cx, FitColumnWidths);
    assert_eq!(message(&view, cx).0, "Only available in the table view");
    act(cx, ResetColumnWidths);
    assert_eq!(message(&view, cx).0, "Only available in the table view");
}

#[gpui_kit::test]
fn palette_has_the_width_entries_in_both_languages(cx: &mut TestAppContext) {
    let (_view, _cx) = open(cx, "w.csv", &long_and_short(), table);
    let all = entries(PaletteGroupScope::Document { others: &[] });
    for (english, label, japanese) in [
        (
            "table: fit column widths",
            "Table: Fit Column Widths",
            "表: 列の幅を中身に合わせる",
        ),
        (
            "table: reset column widths",
            "Table: Reset Column Widths",
            "表: 列の幅を初めの幅に戻す",
        ),
    ] {
        let entry = all
            .iter()
            .find(|entry| entry.name == english)
            .expect("the palette has the entry");
        assert_eq!(entry.label, label);
        assert!(
            entry.search_terms().any(|term| term == japanese),
            "日本語の名前でも探せる: {japanese}"
        );
    }
}
