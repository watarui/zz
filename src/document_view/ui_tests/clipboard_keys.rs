//! コピー・カット・貼り付けのキー（macOS は Cmd-C / X / V、Linux は Ctrl-Insert / Shift-Delete / Shift-Insert）。
//!
//! Vim の Normal・Visual モードでは、フォーカスはエディタコンポーネントでなく置き場所にあるので、キーはアプリの割り当て
//! （`keymap` の文脈なしの割り当て）から届く。アクションを直に送るテスト（`body_menu`）と違い、キーを押して
//! 割り当てからタブの画面に届くまでの道を確かめる。

use std::sync::Arc;

use gpui_kit::base::input::Copy;
use gpui_kit::{ClipboardItem, TestAppContext};
use zz_core::vim::ModeKind;

use super::{clipboard, keys, mode, open, open_in, press, text, without_vim};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, clipboard_key};

#[gpui_kit::test]
fn copy_key_copies_the_visual_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    assert_eq!(text(&view, cx), "abc def\n");
}

#[gpui_kit::test]
fn copy_key_copies_the_visual_line_selection(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "jV");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

#[gpui_kit::test]
fn cut_key_removes_the_visual_selection_and_copies_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), " def\n");
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
}

#[gpui_kit::test]
fn cut_key_removes_the_visual_line_selection_and_copies_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "jV");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), "abc\nghi\n");
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

/// Visual で写したものを、Normal で貼る（別の所に 1 回だけ入る）
#[gpui_kit::test]
fn copied_visual_selection_pastes_once_elsewhere(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>j0");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), "abc\nabcdef\n");
}

/// Visual でキーで写したものは、書き終えたあとに読み直されて Vim の `p` で貼れる
#[gpui_kit::test]
fn copied_visual_selection_is_put_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>j0P");
    assert_eq!(text(&view, cx), "abc\nabcdef\n");
}

/// Wayland では、書いた直後のクリップボードを読むと、デスクトップから知らせが届くまで書く前の中身が返る。
/// 書いた直後には読まず、次のキーの前に読む（知らせはキーより先に届く）ので、`P` は写したものを貼る
#[gpui_kit::test]
fn copied_visual_selection_is_put_even_if_the_clipboard_lags(cx: &mut TestAppContext) {
    let path = "/nonexistent/zz/a.txt";
    let host = Arc::new(MemoryHost::default().with_file(path, "abc\ndef\n"));
    let (view, cx) = open_in(cx, &host, path, |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    host.lag_clipboard(Some("old"));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    host.lag_clipboard(None);
    keys(cx, "<esc>j0P");
    assert_eq!(text(&view, cx), "abc\nabcdef\n");
}

/// Visual でキーで切り取ったものも、Vim の `P` で貼れる
#[gpui_kit::test]
fn cut_visual_selection_is_put_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("x"));
    keys(cx, "<esc>$p");
    assert_eq!(text(&view, cx), " defabc\n");
}

/// Visual でキーで切り取ると Normal に戻る（Visual の `d` のあとと同じ。カーソルは切り取った範囲の先頭）。
/// 続けて打った `$p` は Normal の `p` になる
#[gpui_kit::test]
fn cut_key_in_visual_returns_to_normal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(super::selected(&view, cx), 0..0);
    keys(cx, "$p");
    assert_eq!(text(&view, cx), " defabc\n");
}

/// 行の終わりまで切り取ったら、カーソルは残った最後の文字の上（改行の上には置かない）
#[gpui_kit::test]
fn cut_key_in_visual_to_the_line_end_puts_the_cursor_on_the_last_character(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "wv$");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    // 改行まで選ぶので、改行も切り取られる
    assert_eq!(text(&view, cx), "abc ");
    assert_eq!(super::selected(&view, cx), 3..3);
}

/// 行単位の Visual でも Normal に戻る（カーソルは切り取った行の所に来た行の先頭）
#[gpui_kit::test]
fn cut_key_in_visual_line_returns_to_normal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "jV");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "abc\nghi\n");
    assert_eq!(super::selected(&view, cx), 4..4);
    keys(cx, "P");
    assert_eq!(text(&view, cx), "abc\ndef\nghi\n");
}

/// 矩形の Visual でも、すべての行の範囲を切り取って Normal に戻る
#[gpui_kit::test]
fn cut_key_in_visual_block_cuts_every_row_and_returns_to_normal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\nijkl\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), "ad\neh\nijkl\n");
    assert_eq!(clipboard(cx).as_deref(), Some("bc\nfg"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(super::selected(&view, cx), 1..1);
}

/// キーで写したあとは Visual のまま（選択も残る）
#[gpui_kit::test]
fn copy_key_in_visual_keeps_the_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(super::selected(&view, cx), 0..3);
}

/// マウスでなぞって選び（Vim は Visual になる）、キーで写す
#[gpui_kit::test]
fn copy_key_copies_a_selection_made_by_dragging(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def ghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    let bounds = view.read_with(cx, |view, cx| view.editor.read(cx).input_bounds());
    let row = bounds.top() + gpui_kit::px(4.);
    let start = gpui_kit::point(bounds.left() + gpui_kit::px(1.), row);
    // 行末より右まで（テストでは文字の幅が本物と違うので、行の途中の位置は決められない）
    let end = gpui_kit::point(bounds.right() - gpui_kit::px(4.), row);
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(start, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_move(end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_up(end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    let chosen = super::selected(&view, cx);
    assert!(!chosen.is_empty(), "{chosen:?}");
    press(cx, &clipboard_key("c"));
    let expected = &"abc def ghi\n"[chosen];
    assert_eq!(clipboard(cx).as_deref(), Some(expected));
}

#[gpui_kit::test]
fn clipboard_keys_work_once_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    keys(cx, "A");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), "abcxy\n");
}

#[gpui_kit::test]
fn clipboard_keys_work_once_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", without_vim);
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "<s-right><s-right><s-right>");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), " def\n");
    keys(cx, "<end>");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), " defabc\n");
}

#[gpui_kit::test]
fn yy_yanked_line_goes_to_clipboard(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jyy");
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

#[gpui_kit::test]
fn p_pastes_text_copied_elsewhere(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    // ウインドウに戻ってきたときに読む
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "axybc\n");
}

#[gpui_kit::test]
fn p_pastes_text_copied_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    // Insert モードで選んでコピー（エディタコンポーネントがクリップボードに書く）
    keys(cx, "i");
    view.update(cx, |view, cx| view.select(1..3, cx));
    act(cx, Copy);
    keys(cx, "<esc>0P");
    assert_eq!(text(&view, cx), "bcabc\n");
}
