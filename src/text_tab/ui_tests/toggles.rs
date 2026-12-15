//! メニューバー・ショートカットの表示と読み取り専用の切り替え（Action）: パレットから選んだときと同じく、付帯情報に
//! 渡して本文の画面の見せ方を変える

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::layout::gutter::LineNumbers;
use zz_core::layout::scroll::SoftWrap;
use zz_core::layout::view::Invisibles;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::untitled_session;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, input, keys, press, set_clipboard};

fn open(cx: &mut TestAppContext) -> (Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(
        cx,
        &host,
        Some(untitled_session("one\n")),
        text_pane_config(),
    );
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 本文の画面の今の見せ方
fn options(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> crate::text_pane::PaneOptions {
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        super::super::pane_options(&tab.document, &tab.config)
    })
}

#[gpui_kit::test]
fn toggle_soft_wrap_action_flips_wrapping(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).soft_wrap;
    act(cx, crate::actions::ToggleSoftWrap);
    let after = options(&tab, cx).soft_wrap;
    assert_ne!(after, before, "{}", summary(&tab, cx));
    let expected = match before {
        SoftWrap::On => SoftWrap::Off,
        SoftWrap::Off => SoftWrap::On,
    };
    assert_eq!(after, expected);
}

#[gpui_kit::test]
fn toggle_line_numbers_action_flips_line_numbers(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).line_numbers;
    act(cx, crate::actions::ToggleLineNumbers);
    let expected = match before {
        LineNumbers::Shown => LineNumbers::Hidden,
        LineNumbers::Hidden => LineNumbers::Shown,
        LineNumbers::Labeled(_) => unreachable!("ファイルのタブは行の飾りを出さない"),
    };
    assert_eq!(
        options(&tab, cx).line_numbers,
        expected,
        "{}",
        summary(&tab, cx)
    );
}

#[gpui_kit::test]
fn toggle_invisibles_action_flips_invisibles(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = options(&tab, cx).invisibles;
    act(cx, crate::actions::ToggleInvisibles);
    let expected = match before {
        Invisibles::Shown => Invisibles::Hidden,
        Invisibles::Hidden => Invisibles::Shown,
    };
    assert_eq!(
        options(&tab, cx).invisibles,
        expected,
        "{}",
        summary(&tab, cx)
    );
}

#[gpui_kit::test]
fn toggle_highlight_action_flips_highlighting(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let highlights =
        |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).document.highlights());
    let before = highlights(cx);
    act(cx, crate::actions::ToggleHighlight);
    assert_ne!(highlights(cx), before, "{}", summary(&tab, cx));
}

// ---- 色付け ----

/// ファイル `path`（中身 `text`）をテキストのタブで開き、裏の解析を済ませる
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(std::path::Path::new(path), window, cx);
        });
    });
    cx.run_until_parked();
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 本文の画面が 1 行目に付けている色の数（裏の解析を済ませてから数える）
fn colored(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|_, cx| tab.read(cx).pane().read(cx).line_colors(0, cx).len())
}

const RUST: &str = "fn main() {}\n";

/// メニューバー・ショートカットの色付けの切り替えで、本文の画面の色が消え、もう 1 度で戻る
#[gpui_kit::test]
fn toggle_highlight_action_turns_the_colors_off_and_on(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.rs", RUST);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    act(cx, crate::actions::ToggleHighlight);
    assert_eq!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    act(cx, crate::actions::ToggleHighlight);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// パレットの「Toggle Syntax Highlighting」でも、本文の画面の色が消える
#[gpui_kit::test]
fn the_palette_turns_the_colors_off(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.rs", RUST);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    act(cx, crate::actions::ToggleSearchEverywhere);
    input(cx, ">edit: toggle syntax highlighting");
    press(cx, "enter");
    assert_eq!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// 開いたときに大きいテキストは色を付けず、切り替えれば付ける（文書の画面と同じ決まり）
#[gpui_kit::test]
fn a_large_text_is_colored_only_when_turned_on(cx: &mut TestAppContext) {
    let big = RUST.repeat(zz_core::app::document::LARGE_TEXT_BYTES / RUST.len() + 1);
    let (tab, cx) = open_file(cx, "/w/a.rs", &big);
    assert_eq!(colored(&tab, cx), 0);
    act(cx, crate::actions::ToggleHighlight);
    assert_ne!(colored(&tab, cx), 0);
}

/// 色を付けるかは開いたときの大きさで決まり、貼って大きくなっても色は消えない
#[gpui_kit::test]
fn a_text_that_grows_large_keeps_its_colors(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.rs", RUST);
    assert_ne!(colored(&tab, cx), 0);
    let big = "// x\n".repeat(zz_core::app::document::LARGE_TEXT_BYTES / 5 + 1);
    set_clipboard(cx, &big);
    keys(cx, "Gp");
    assert!(
        cx.update(|_, cx| tab.read(cx).text().len()) > zz_core::app::document::LARGE_TEXT_BYTES
    );
    assert_ne!(colored(&tab, cx), 0);
}

#[gpui_kit::test]
fn toggle_read_only_action_makes_the_tab_read_only(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    assert!(!cx.update(|_, cx| tab.read(cx).is_read_only()));
    act(cx, crate::actions::ToggleReadOnly);
    assert!(
        cx.update(|_, cx| tab.read(cx).is_read_only()),
        "{}",
        summary(&tab, cx)
    );
}
