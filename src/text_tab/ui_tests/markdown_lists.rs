//! Markdown のリスト: 言語が Markdown のテキストのタブで、Enter が項目を続け（記号だけの項目では終え）、Tab と
//! Shift-Tab が項目の字下げを変える。Vim の Insert モードと Vim を切っているときの両方の、キーからのつなぎを確かめる。
//!
//! 行の置き換えの仕様は `zz_core::transform::lists`、Vim の経路（`.`・マクロ・回数）は Core の `vim::tests::lists`、
//! Vim を切っているときの経路は Core の `vim::headless::list_keys_tests`。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::{summary, text_pane_config};
use super::{mode, open_file, text};
use crate::test_support::{keys, press, primary};

/// Vim を切った設定
fn without_vim() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Plain,
        ..text_pane_config()
    }
}

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    cx.update(|_, cx| tab.read(cx).selected())
}

/// Vim の Insert モードの Enter は、開いた Markdown のファイルの項目を続け、記号だけの項目では終える
#[gpui_kit::test]
fn insert_mode_enter_continues_and_ends_items(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.md", "- cat\n", text_pane_config());
    keys(cx, "A<enter>dog<enter><enter>end<esc>");
    assert_eq!(
        text(&tab, cx),
        "- cat\n- dog\nend\n",
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    // 元に戻す 1 回で、続ける前に戻る
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "- cat\n", "{}", summary(&tab, cx));
}

/// Vim の Insert モードの Tab・Shift-Tab は、項目の字下げを変える
#[gpui_kit::test]
fn insert_mode_tabs_shift_items(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.md", "1. cat\n- dog\n", text_pane_config());
    keys(cx, "jA<tab>!<esc>");
    assert_eq!(
        text(&tab, cx),
        "1. cat\n   - dog!\n",
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "A<s-tab>?<esc>");
    assert_eq!(text(&tab, cx), "1. cat\n- dog!?\n", "{}", summary(&tab, cx));
}

/// Vim を切っているときも、Enter が項目を続け、Tab・Shift-Tab が字下げを変える。元に戻す 1 回で戻る
#[gpui_kit::test]
fn without_vim_enter_and_tabs_work_on_items(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.md", "1. cat\n", without_vim());
    keys(cx, "<end><enter>dog");
    assert_eq!(text(&tab, cx), "1. cat\n2. dog\n", "{}", summary(&tab, cx));
    keys(cx, "<tab>");
    assert_eq!(text(&tab, cx), "1. cat\n   2. dog\n");
    assert_eq!(selected(&tab, cx), 16..16);
    keys(cx, "<s-tab>");
    assert_eq!(text(&tab, cx), "1. cat\n2. dog\n");
    assert_eq!(selected(&tab, cx), 13..13);
    keys(cx, "<enter><enter>");
    assert_eq!(
        text(&tab, cx),
        "1. cat\n2. dog\n\n",
        "{}",
        summary(&tab, cx)
    );
    let (_, _, tab, cx) = open_file(cx, "/w/a.md", "- cat\n", without_vim());
    keys(cx, "<end><enter>");
    assert_eq!(text(&tab, cx), "- cat\n- \n");
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), "- cat\n", "{}", summary(&tab, cx));
}

/// Markdown でないファイルでは、Vim を切っていても Enter は項目を続けない
#[gpui_kit::test]
fn without_vim_other_languages_keep_the_plain_enter(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "- cat\n", without_vim());
    keys(cx, "<end><enter>dog");
    assert_eq!(text(&tab, cx), "- cat\ndog\n", "{}", summary(&tab, cx));
}
