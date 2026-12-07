//! カーソルの点滅を、ウインドウやタブに戻ってきたときに始めから数え直す。
//!
//! 点滅の見え方（何回で止めるか）は `zz-core` の `layout::cursor` のテストにある。動かさずにいて点滅が止まっていても、
//! 戻ってきたらまた点滅するように、戻ってきたときに数え始めた時が新しくなることを確かめる。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{act, empty_tabs, open_with, render, selected, with_vim};
use crate::actions::{SelectTab1, SelectTab2};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// 選んでいるタブのカーソルの点滅を数え始めた時
fn blink_started(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Instant {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .expect("a tab is selected")
            .read(cx)
            .blink_started()
    })
}

/// 点滅は本当の時計で数えるので、本当に少し待つ（数え直したかを時刻の違いで見分ける）
fn wait() {
    std::thread::sleep(Duration::from_millis(2));
}

#[gpui_kit::test]
fn returning_to_the_window_restarts_the_blink(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, Some(empty_tabs(1, 1)), with_vim());
    render(cx);
    let started = blink_started(&workspace, cx);
    wait();
    render(cx);
    assert_eq!(
        blink_started(&workspace, cx),
        started,
        "drawing again keeps counting"
    );
    cx.deactivate_window();
    render(cx);
    assert_eq!(
        blink_started(&workspace, cx),
        started,
        "leaving the window keeps counting"
    );
    cx.update(|window, _| window.activate_window());
    render(cx);
    assert!(blink_started(&workspace, cx) > started);
}

#[gpui_kit::test]
fn returning_to_a_tab_restarts_the_blink(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, Some(empty_tabs(2, 1)), with_vim());
    render(cx);
    let started = blink_started(&workspace, cx);
    wait();
    act(cx, SelectTab2);
    act(cx, SelectTab1);
    assert_eq!(selected(&workspace, cx), 1);
    render(cx);
    assert!(blink_started(&workspace, cx) > started);
}
