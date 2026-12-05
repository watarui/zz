//! 本物のアプリと同じく、ワークスペースを gpui-component の `Root` で包んだウインドウで、コピー・カット・貼り付けの
//! キーを押す（`Root` も自分の文脈で Cmd-C を受けるので、包まないテストでは同じ道を通らない）。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::Workspace;
use super::{active_text, open_path, with_vim};
use crate::host::memory::MemoryHost;
use crate::test_support::{clipboard, clipboard_key, input, press, set_clipboard};

/// 本物のアプリ（`gpui_kit::open_window`）と同じく、ワークスペースを `Root` で包んで見えない画面に出す
fn open_in_root<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    config: AppConfig,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let workspace = cx.new(|cx| {
            Workspace::new(
                config,
                None,
                zz_core::cli::Launch::Normal,
                &[],
                host,
                window,
                cx,
            )
        });
        *slot.borrow_mut() = Some(workspace.clone());
        gpui_kit::base::Root::new(workspace, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let workspace = built
        .borrow_mut()
        .take()
        .expect("the window built the workspace");
    (workspace, cx)
}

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
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("abc def\n"));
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
    assert_eq!(active_text(&workspace, cx).as_deref(), Some(" def\n"));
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
    assert_eq!(active_text(&workspace, cx).as_deref(), Some(" defabc\n"));
}

#[gpui_kit::test]
fn paste_key_pastes_once_in_the_app_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "xy");
    press(cx, &clipboard_key("v"));
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("xyabc\n"));
    input(cx, "A");
    press(cx, &clipboard_key("v"));
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("xyabcxy\n"));
}
