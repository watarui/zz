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
use crate::test_support::act;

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
