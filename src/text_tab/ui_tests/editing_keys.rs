//! OS の編集のキー（語ごとの移動・行頭まで消すなど）が、テキストの
//! タブで Core に届くこと: Vim を切っているとき・Vim の Insert モード（Vim に渡るキーと渡らないキー）で当て、Normal
//! モードでは当てず、読み取り専用なら止める。キーは動いている OS のもの（macOS と Linux で分ける）。表と当て方の
//! 中身は Core のテスト（`next::editor::editing_keys_tests`）。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::next::ModeKind;
use zz_core::text::TextSource as _;

use super::super::TextTab;
use super::super::testing::summary;
use super::{BLOCKED, cursor, message, mode, open_plain, open_read_only, open_text, text};
use crate::test_support::{keys, press};

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    cx.update(|_, cx| tab.read(cx).selected())
}

/// Vim を切っているとき、Home・End・ページの下（どの OS も同じキー）で動く
#[gpui_kit::test]
fn vim_off_moves_with_home_end_and_pages(cx: &mut TestAppContext) {
    let lines = (0..80)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (tab, cx) = open_plain(cx, &lines);
    press(cx, "end");
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
    press(cx, "pagedown");
    let line = cx.update(|_, cx| {
        let tab = tab.read(cx);
        tab.editor.text().line_of(tab.text_cursor())
    });
    assert!(
        line > 1,
        "ページの下で 1 画面下の行へ動く: {}",
        summary(&tab, cx)
    );
    press(cx, "home");
    let column = cx.update(|_, cx| {
        let tab = tab.read(cx);
        let text = tab.editor.text();
        tab.text_cursor() - text.line_start(text.line_of(tab.text_cursor()))
    });
    assert_eq!(column, 0, "{}", summary(&tab, cx));
}

/// Vim を切っているとき、Shift-Enter は改行し、Shift-Tab は字下げを浅くする
#[gpui_kit::test]
fn vim_off_shift_enter_breaks_the_line_and_shift_tab_outdents(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "    ab");
    press(cx, "end");
    press(cx, "shift-enter");
    keys(cx, "c");
    assert_eq!(text(&tab, cx), "    ab\n    c", "{}", summary(&tab, cx));
    press(cx, "shift-tab");
    assert_eq!(text(&tab, cx), "    ab\nc", "{}", summary(&tab, cx));
}

/// Vim の Insert モードでも、Vim に渡らない Home・End で動き、Insert モードのまま打てる
#[gpui_kit::test]
fn insert_mode_moves_with_home_and_end(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def");
    keys(cx, "li");
    press(cx, "end");
    keys(cx, "X");
    press(cx, "home");
    keys(cx, "Y");
    assert_eq!(text(&tab, cx), "Yabc defX", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// Vim の Insert モードの Shift と矢印は、選択を作って Visual モードに入る。`c` で置き換えて打ち続けられる
#[gpui_kit::test]
fn insert_mode_shift_arrows_extend_the_selection(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcdef");
    keys(cx, "i<s-right><s-right>");
    assert_eq!(selected(&tab, cx), 0..2, "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
    keys(cx, "cX");
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    assert_eq!(text(&tab, cx), "Xcdef", "{}", summary(&tab, cx));
}

/// Vim の Insert モードの Shift-Tab は、リストの項目でない行なら字下げを浅くする
#[gpui_kit::test]
fn insert_mode_shift_tab_outdents_a_plain_line(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "        cat\n");
    keys(cx, "A<s-tab><esc>");
    assert_eq!(text(&tab, cx), "    cat\n", "{}", summary(&tab, cx));
}

/// Normal モードでは、Vim に渡らない編集のキーを当てない（Home・End は Vim のキーではない）
#[gpui_kit::test]
fn normal_mode_leaves_home_and_end_alone(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def");
    keys(cx, "ll");
    press(cx, "end");
    press(cx, "home");
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
}

// ---- macOS のキー ----

/// macOS: Option-←→ で語ごとに動き、Option-Shift-← で語ごとに選び、Cmd-←→ で行頭・行末へ
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn vim_off_moves_by_word_and_line_with_mac_os_keys(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "one two three\nfour");
    press(cx, "alt-right");
    press(cx, "alt-right");
    assert_eq!(cursor(&tab, cx), 7, "{}", summary(&tab, cx));
    press(cx, "alt-shift-left");
    assert_eq!(selected(&tab, cx), 4..7, "{}", summary(&tab, cx));
    press(cx, "cmd-right");
    assert_eq!(cursor(&tab, cx), 13, "{}", summary(&tab, cx));
    press(cx, "cmd-left");
    assert_eq!(cursor(&tab, cx), 0, "{}", summary(&tab, cx));
    press(cx, "cmd-down");
    assert_eq!(cursor(&tab, cx), 18, "{}", summary(&tab, cx));
    press(cx, "cmd-shift-up");
    assert_eq!(selected(&tab, cx), 0..18, "{}", summary(&tab, cx));
}

/// macOS: Option-Backspace で語を、Cmd-Backspace で行頭までを、Ctrl-K で行末までを消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn vim_off_erases_with_mac_os_keys(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "one two three");
    press(cx, "cmd-right");
    press(cx, "alt-backspace");
    assert_eq!(text(&tab, cx), "one two ", "{}", summary(&tab, cx));
    press(cx, "alt-left");
    press(cx, "ctrl-k");
    assert_eq!(text(&tab, cx), "one ", "{}", summary(&tab, cx));
    press(cx, "cmd-backspace");
    assert_eq!(text(&tab, cx), "", "{}", summary(&tab, cx));
}

/// macOS: Ctrl-A・Ctrl-E（Emacs 風）で行頭・行末へ。Cmd-] Cmd-[ で字下げを変える
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn vim_off_emacs_keys_and_indent_keys_work_on_mac_os(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    press(cx, "ctrl-e");
    assert_eq!(cursor(&tab, cx), 3, "{}", summary(&tab, cx));
    press(cx, "ctrl-a");
    assert_eq!(cursor(&tab, cx), 0, "{}", summary(&tab, cx));
    press(cx, "cmd-]");
    assert_eq!(text(&tab, cx), "    abc", "{}", summary(&tab, cx));
    press(cx, "cmd-[");
    assert_eq!(text(&tab, cx), "abc", "{}", summary(&tab, cx));
}

/// macOS: Vim の Insert モードで、Vim が受けない Cmd-← と、Vim に渡らない Option-Backspace を当てる
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn insert_mode_takes_mac_os_editing_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two");
    keys(cx, "A");
    press(cx, "alt-backspace");
    assert_eq!(text(&tab, cx), "one ", "{}", summary(&tab, cx));
    press(cx, "cmd-left");
    keys(cx, "X");
    assert_eq!(text(&tab, cx), "Xone ", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// macOS: Normal モードでは Option-← も Cmd-Backspace も当てない
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn normal_mode_ignores_mac_os_editing_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two");
    keys(cx, "$");
    press(cx, "alt-left");
    press(cx, "cmd-backspace");
    assert_eq!(text(&tab, cx), "one two", "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
}

/// macOS: 読み取り専用なら Option-Backspace を止めて知らせる（Option-← は通す）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn read_only_blocks_mac_os_word_erase(cx: &mut TestAppContext) {
    let (tab, cx) = open_read_only_plain(cx, "one two");
    press(cx, "cmd-right");
    press(cx, "alt-backspace");
    assert_eq!(text(&tab, cx), "one two");
    assert_eq!(message(&tab, cx).as_deref(), Some(BLOCKED));
    press(cx, "alt-left");
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
}

// ---- Linux のキー ----

/// Linux: Ctrl-←→ で語ごとに動き、Ctrl-Shift-→ で語ごとに選び、Ctrl-Home・End でテキストの頭・終わりへ
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn vim_off_moves_by_word_and_text_with_linux_keys(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "one two three\nfour");
    press(cx, "ctrl-right");
    press(cx, "ctrl-right");
    assert_eq!(cursor(&tab, cx), 7, "{}", summary(&tab, cx));
    press(cx, "ctrl-left");
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
    press(cx, "ctrl-shift-right");
    assert_eq!(selected(&tab, cx), 4..7, "{}", summary(&tab, cx));
    press(cx, "ctrl-end");
    assert_eq!(cursor(&tab, cx), 18, "{}", summary(&tab, cx));
    press(cx, "ctrl-shift-home");
    assert_eq!(selected(&tab, cx), 0..18, "{}", summary(&tab, cx));
}

/// Linux: Ctrl-Backspace で前の語を、Ctrl-Delete で後ろの語（空白の並びはそれだけ）を消す
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn vim_off_erases_with_linux_keys(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "one two  three");
    press(cx, "end");
    press(cx, "ctrl-backspace");
    assert_eq!(text(&tab, cx), "one two  ", "{}", summary(&tab, cx));
    press(cx, "home");
    press(cx, "ctrl-delete");
    assert_eq!(text(&tab, cx), " two  ", "{}", summary(&tab, cx));
    press(cx, "ctrl-delete");
    assert_eq!(text(&tab, cx), "two  ", "{}", summary(&tab, cx));
}

/// Linux: Vim の Insert モードで、Vim が受けない Ctrl-← と、Vim に渡らない Ctrl-End を当てる
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn insert_mode_takes_linux_editing_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two\nthree");
    keys(cx, "A");
    press(cx, "ctrl-left");
    keys(cx, "X");
    assert_eq!(text(&tab, cx), "one Xtwo\nthree", "{}", summary(&tab, cx));
    press(cx, "ctrl-end");
    keys(cx, "Y");
    assert_eq!(text(&tab, cx), "one Xtwo\nthreeY", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// Linux: Normal モードでは Ctrl-End も Ctrl-Backspace も当てない
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn normal_mode_ignores_linux_editing_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two");
    keys(cx, "$");
    press(cx, "ctrl-home");
    press(cx, "ctrl-backspace");
    assert_eq!(text(&tab, cx), "one two", "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
}

/// Linux: 読み取り専用なら Ctrl-Backspace を止めて知らせる（Ctrl-← は通す）
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn read_only_blocks_linux_word_erase(cx: &mut TestAppContext) {
    let (tab, cx) = open_read_only_plain(cx, "one two");
    press(cx, "end");
    press(cx, "ctrl-backspace");
    assert_eq!(text(&tab, cx), "one two");
    assert_eq!(message(&tab, cx).as_deref(), Some(BLOCKED));
    press(cx, "ctrl-left");
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
}

/// Vim を切った設定で、読み取り専用の無題のタブを開く
fn open_read_only_plain<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let (tab, cx) = open_read_only(cx, text);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            let mut config = tab.config.clone();
            config.keymap = zz_core::config::KeyStyle::Plain;
            tab.set_config(config, window, cx);
        });
    });
    cx.run_until_parked();
    (tab, cx)
}
