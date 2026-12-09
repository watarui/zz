//! 本物のアプリと同じく、`Workspace` を gpui-component の `Root` で包んだウインドウで、コピー・カット・貼り付けの
//! キーを押す（`Root` も自分の文脈で Cmd-C を受けるので、包まないテストでは同じ道を通らない）。

use std::sync::Arc;

use gpui_kit::TestAppContext;

use super::{open_in_root, open_path, selected_document_text, with_vim};
use crate::host::memory::MemoryHost;
use crate::test_support::{clipboard, clipboard_key, input, press, set_clipboard};

#[gpui_kit::test]
fn copy_key_copies_the_visual_selection_in_the_app_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc def\n"));
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "old");
    input(cx, "v");
    input(cx, "l");
    input(cx, "l");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc def\n")
    );
}

#[gpui_kit::test]
fn copy_key_copies_the_visual_line_selection_in_the_app_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\ndef\n"));
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "old");
    input(cx, "j");
    input(cx, "V");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

#[gpui_kit::test]
fn cut_key_cuts_the_visual_selection_in_the_app_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc def\n"));
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "old");
    input(cx, "v");
    input(cx, "l");
    input(cx, "l");
    press(cx, &clipboard_key("x"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(" def\n")
    );
}

/// 切り取ったあとは Normal に戻っている（続けて打った `$p` は Normal の `p`）
#[gpui_kit::test]
fn cut_key_in_visual_returns_to_normal_in_the_app_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc def\n"));
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "old");
    input(cx, "v");
    input(cx, "l");
    input(cx, "l");
    press(cx, &clipboard_key("x"));
    input(cx, "$");
    input(cx, "p");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(" defabc\n")
    );
}

#[gpui_kit::test]
fn paste_key_pastes_once_in_the_app_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "xy");
    press(cx, &clipboard_key("v"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xyabc\n")
    );
    input(cx, "A");
    press(cx, &clipboard_key("v"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xyabcxy\n")
    );
}
