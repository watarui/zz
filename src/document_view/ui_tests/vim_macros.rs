//! Vim のマクロ（`q` で記録、`@` で再生）を、本物のエディタコンポーネントで動かす（`:norm`・`:g/…/norm` は Core の
//! `vim/headless/normal_tests.rs`）。
//! Insert モードで打った文字はエディタが入れるので、記録がそれを拾えるか、再生の依頼が当たるかを確かめる。

use std::sync::Arc;

use gpui_kit::TestAppContext;

use super::{keys, open_untitled, text};
use crate::host::memory::MemoryHost;

#[gpui_kit::test]
fn a_macro_replays_typed_text_on_each_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "foo\nbar\nbaz\n");
    keys(cx, "qaI- <esc>jq");
    // 記録している間は、ステータスバーに出す
    keys(cx, "qb");
    let status = view.read_with(cx, super::super::DocumentView::status);
    assert!(status.starts_with("Recording @b"), "{status}");
    keys(cx, "q");
    let status = view.read_with(cx, super::super::DocumentView::status);
    assert!(!status.contains("Recording"), "{status}");
    // 2 回目で最後の行の下へ動けずに止まる
    keys(cx, "5@a");
    assert_eq!(text(&view, cx), "- foo\n- bar\n- baz\n");
}

#[gpui_kit::test]
fn a_macro_with_a_command_line_replays_without_opening_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "a,b\nc,d\ne,f\n");
    keys(cx, "qa:s/,/;/<enter>jq@a@@");
    assert_eq!(text(&view, cx), "a;b\nc;d\ne;f\n");
    let line = view.read_with(cx, |view, _| view.vim.machine.command_line().is_none());
    assert!(line, "the command line stays closed");
}
