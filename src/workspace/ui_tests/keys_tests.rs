//! キーの台帳のタブ（パレットの `zz: show keys` と Vim の `:help`）。
//!
//! 台帳の中身（章・行・理由）は Core の `app::key_ledger` のテストにある。ここでは、開くと読み取り専用の
//! Markdown のタブになり、先頭が台帳の見出しであることを確かめる。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::Access;

use super::{
    act, active_text, input, open_with, press, tab_ids, wait_for_persist, with_vim, without_vim,
};
use crate::actions::TogglePalette;
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// 台帳の見出し（テストは英語で動く）
const HEADING: &str = "# zz keys\n";

/// 選んでいるタブが、読み取り専用の Markdown の台帳か。書き出したセッションの最後のタブで確かめる
fn assert_keys_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, host: &MemoryHost) {
    let text = active_text(workspace, cx).unwrap_or_default();
    assert!(text.starts_with(HEADING), "{}", &text[..text.len().min(80)]);
    wait_for_persist(cx);
    let saved = host.last_session().expect("the session is written");
    let keys = saved.tabs.last().expect("the keys tab is saved");
    assert_eq!(keys.snapshot.language.name(), "Markdown");
    assert_eq!(keys.snapshot.access, Access::ReadOnly);
}

/// パレットの `zz: show keys` は、台帳を読み取り専用の Markdown の新しいタブで開く。打っても書き換わらない
#[gpui_kit::test]
fn show_keys_opens_the_key_list_read_only(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    act(cx, TogglePalette);
    input(cx, "zz: show keys");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_keys_tab(&workspace, cx, &host);
    let before = active_text(&workspace, cx);
    input(cx, "typed");
    assert_eq!(active_text(&workspace, cx), before);
}

/// Vim の `:help` と `:h` も同じタブを開く（引数は見ない。開くたびに新しいタブ）
#[gpui_kit::test]
fn colon_help_opens_the_key_list(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    for command in ["help", "h dd"] {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
        cx.run_until_parked();
        assert_keys_tab(&workspace, cx, &host);
    }
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
}
