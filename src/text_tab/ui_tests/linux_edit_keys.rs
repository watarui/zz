//! Linux の、本文のコピー・切り取り・貼り付け・すべてを選ぶ・やり直すのキー（`Ctrl-C`・`Ctrl-X`・`Ctrl-V`・`Ctrl-A`・
//! `Ctrl-Y`）。文書の画面ではエディタコンポーネントが受けていたキーで、テキストのタブでは、Vim を切っている間だけ
//! アプリのコマンドの割り当て（Vim を切っている本文の文脈）で受ける。Vim を使っている間は、どれも Vim のキーのまま
//! （矩形選択・数を増やす・減らす・スクロール・取り消し）。ただし、Vim が受けない Insert モードの `Ctrl-V` は、
//! 貼り付けの割り当て（Insert モードの本文の文脈）で受ける。
//!
//! キーは Linux のものなので、このモジュールは Linux でだけ動く。入口ごとに 1 本のテストにする。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::summary;
use super::{mode, open_plain, open_text, text};
use crate::test_support::{clipboard, keys, press, set_clipboard};

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    cx.update(|_, cx| tab.read(cx).selected())
}

// ---- Vim を切っているとき ----

#[gpui_kit::test]
fn vim_off_ctrl_c_copies_the_selection(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    keys(cx, "<s-right><s-right>");
    press(cx, "ctrl-c");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("ab"),
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(text(&tab, cx), "abc");
}

#[gpui_kit::test]
fn vim_off_ctrl_x_cuts_the_selection(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    keys(cx, "<s-right><s-right>");
    press(cx, "ctrl-x");
    assert_eq!(text(&tab, cx), "c", "{}", summary(&tab, cx));
    assert_eq!(clipboard(cx).as_deref(), Some("ab"));
}

#[gpui_kit::test]
fn vim_off_ctrl_v_pastes(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    set_clipboard(cx, "Z");
    press(cx, "ctrl-v");
    assert_eq!(text(&tab, cx), "Zabc", "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn vim_off_ctrl_a_selects_all(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    press(cx, "ctrl-a");
    assert_eq!(selected(&tab, cx), 0..3, "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn vim_off_ctrl_y_redoes(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    keys(cx, "x");
    press(cx, "ctrl-z");
    assert_eq!(text(&tab, cx), "abc", "{}", summary(&tab, cx));
    press(cx, "ctrl-y");
    assert_eq!(text(&tab, cx), "xabc", "{}", summary(&tab, cx));
}

// ---- Vim を使っているときは、どれも Vim のキーのまま ----

#[gpui_kit::test]
fn with_vim_ctrl_c_does_not_copy(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    set_clipboard(cx, "kept");
    keys(cx, "vl");
    press(cx, "ctrl-c");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("kept"),
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "Visual モードを抜ける");
}

#[gpui_kit::test]
fn with_vim_ctrl_x_decrements_a_number(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "5");
    press(cx, "ctrl-x");
    assert_eq!(text(&tab, cx), "4", "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn with_vim_ctrl_v_starts_a_block_selection(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    set_clipboard(cx, "Z");
    press(cx, "ctrl-v");
    assert_eq!(
        mode(&tab, cx),
        ModeKind::VisualBlock,
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(text(&tab, cx), "abc");
}

#[gpui_kit::test]
fn with_vim_ctrl_a_increments_a_number(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "5");
    press(cx, "ctrl-a");
    assert_eq!(text(&tab, cx), "6", "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn with_vim_ctrl_y_does_not_redo(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "xu");
    assert_eq!(text(&tab, cx), "abc");
    press(cx, "ctrl-y");
    assert_eq!(text(&tab, cx), "abc", "{}", summary(&tab, cx));
}

// ---- Vim の Insert モードの Ctrl-V は、貼り付け ----

#[gpui_kit::test]
fn with_vim_ctrl_v_pastes_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\n  efgh\nij\nklmn\n");
    set_clipboard(cx, "XY");
    keys(cx, "i");
    press(cx, "ctrl-v");
    assert_eq!(
        text(&tab, cx),
        "XYabcd\n  efgh\nij\nklmn\n",
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}
