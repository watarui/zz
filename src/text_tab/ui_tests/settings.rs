//! 設定の反映: 折り返し・タブの幅・カーソルの上下の余白・行番号を設定から読み、設定を読み直したら開いている
//! タブにも当てる

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::screen::SCROLL_MARGIN;
use zz_core::config::{AppConfig, TabWidth};
use zz_core::layout::gutter::{MARK_GAP, MARK_WIDTH, NUMBERS_GAP, NUMBERS_LEFT};
use zz_core::layout::scroll::SoftWrap;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{cursor, untitled_session};
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, render};

/// 設定 `config`（テキストのタブで開く設定に足す）で、中身 `text` の無題のタブを開く
fn open_with<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    config: impl FnOnce(&mut AppConfig),
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut settings = text_pane_config();
    config(&mut settings);
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), settings);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn screen(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> zz_core::layout::scroll::Screen {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_screen())
        .expect("the pane is drawn")
}

fn gutter_width(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).gutter_width())
        .expect("the pane is drawn")
}

fn shown_rows(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_rows().len())
}

/// 主のカーソルの四角の左端（本文の左端から）
fn cursor_x(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).cursor().1)
        .expect("the cursor is drawn")
        .x
}

/// タブの幅は設定のもの（タブの後ろの字は、空白の幅 × タブの幅の所）
#[gpui_kit::test]
fn the_tab_width_comes_from_the_config(cx: &mut TestAppContext) {
    let width = TabWidth::new(8).expect("8 is a tab width");
    let (tab, cx) = open_with(cx, "\tx", |config| config.editor.tab_width = width);
    keys(cx, "l");
    let screen = screen(&tab, cx);
    assert_eq!(screen.tab_width, width);
    assert_eq!(cursor_x(&tab, cx), 8.0 * screen.space_width);
}

/// 折り返すかは設定のもの（切れば、長い行も画面の行 1 つ）
#[gpui_kit::test]
fn soft_wrap_comes_from_the_config(cx: &mut TestAppContext) {
    let long = "word ".repeat(400);
    let (tab, cx) = open_with(cx, &long, |config| config.editor.soft_wrap = false);
    assert_eq!(screen(&tab, cx).soft_wrap, SoftWrap::Off);
    assert_eq!(shown_rows(&tab, cx), 1);
}

/// 折り返すなら、長い行は画面の行をいくつも使う
#[gpui_kit::test]
fn long_lines_wrap_with_the_default_config(cx: &mut TestAppContext) {
    let long = "word ".repeat(400);
    let (tab, cx) = open_with(cx, &long, |_| {});
    assert_eq!(screen(&tab, cx).soft_wrap, SoftWrap::On);
    assert!(shown_rows(&tab, cx) > 1);
}

/// カーソルを追うとき、カーソルの下にタブの本文と同じ数の行を残す
#[gpui_kit::test]
fn the_view_keeps_lines_below_the_cursor(cx: &mut TestAppContext) {
    let lines = (1..=200)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (tab, cx) = open_with(cx, &lines, |_| {});
    assert_eq!(screen(&tab, cx).scroll_margin, SCROLL_MARGIN);
    keys(cx, "100G");
    let shown = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).full_lines())
        .expect("drawn lines");
    assert_eq!(*shown.end(), 99 + SCROLL_MARGIN, "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), lines.find("line 100").unwrap());
}

/// 行番号を切ると、ガターは左の空き・変更箇所の印の帯・本文との間だけになる
#[gpui_kit::test]
fn line_numbers_can_be_turned_off(cx: &mut TestAppContext) {
    let (tab, cx) = open_with(cx, "one\ntwo", |config| config.editor.line_numbers = false);
    assert_eq!(gutter_width(&tab, cx), WITHOUT_NUMBERS);
}

/// 行番号を出さないガターの幅（変更箇所の印の帯は、設定の既定で場所を取る）
const WITHOUT_NUMBERS: f32 = NUMBERS_LEFT + MARK_WIDTH + MARK_GAP + NUMBERS_GAP;

/// 行番号を出すなら、ガターに行番号の桁の分が足される
#[gpui_kit::test]
fn line_numbers_widen_the_gutter(cx: &mut TestAppContext) {
    let (tab, cx) = open_with(cx, "one\ntwo", |_| {});
    assert!(gutter_width(&tab, cx) > WITHOUT_NUMBERS);
}

/// 設定を読み直したら、開いているタブの折り返し・タブの幅・行番号も替わる
#[gpui_kit::test]
fn a_new_config_reaches_an_open_tab(cx: &mut TestAppContext) {
    let long = format!("\tx{}", " word".repeat(400));
    let (tab, cx) = open_with(cx, &long, |_| {});
    assert!(shown_rows(&tab, cx) > 1);
    let mut config = text_pane_config();
    config.editor.soft_wrap = false;
    config.editor.line_numbers = false;
    config.editor.tab_width = TabWidth::new(2).expect("2 is a tab width");
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    render(cx);
    let screen = screen(&tab, cx);
    assert_eq!(
        (screen.soft_wrap, screen.tab_width.get()),
        (SoftWrap::Off, 2)
    );
    assert_eq!(shown_rows(&tab, cx), 1);
    assert_eq!(gutter_width(&tab, cx), WITHOUT_NUMBERS);
    keys(cx, "l");
    assert_eq!(cursor_x(&tab, cx), 2.0 * screen.space_width);
}
