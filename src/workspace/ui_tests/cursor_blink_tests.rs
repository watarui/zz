//! カーソルの点滅を、ウインドウやタブに戻ってきたときに始めから数え直す。点滅は GPUI の時計で数える。
//!
//! 点滅の見え方（何回で止めるか）は `zz-core` の `layout::cursor` のテストにある。動かさずにいて点滅が止まっていても、
//! 戻ってきたらまた点滅するように、戻ってきたときに数え始めた時が新しくなることを確かめる。
//! テストの時計は進めたときだけ進むので、テストの機械の速さによらず、時計を進めない限り点滅に入らないことも確かめる。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Background, Entity, TestAppContext, VisualTestContext};

use super::{act, empty_tabs, open_with, render, selected, with_vim};
use crate::actions::{SelectTab1, SelectTab2};
use crate::host::memory::MemoryHost;
use crate::test_support::settle_frames;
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

/// テストの時計を少し進める（数え直したかを時刻の違いで見分ける）
fn wait(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(2));
}

/// 最後に描いたフレームに、本文のカーソル（カーソルの色の四角）があるか
fn cursor_painted(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let caret = Background::from(cx.theme().caret);
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.background == caret)
    })
}

#[gpui_kit::test]
fn returning_to_the_window_restarts_the_blink(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, Some(empty_tabs(1, 1)), with_vim());
    render(cx);
    let started = blink_started(&workspace, cx);
    wait(cx);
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
    wait(cx);
    act(cx, SelectTab2);
    act(cx, SelectTab1);
    assert_eq!(selected(&workspace, cx), 1);
    render(cx);
    assert!(blink_started(&workspace, cx) > started);
}

/// 本物の時間が止めずに見せる間（0.5 秒）を過ぎても、テストの時計を進めない限り点滅に入らない（カーソルを
/// 見せたまま）。時計を進めれば点滅し（消える）、点滅し終えたら見せたままにする
#[gpui_kit::test]
fn the_blink_counts_with_the_gpui_clock(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(cx, &host, Some(empty_tabs(1, 1)), with_vim());
    render(cx);
    std::thread::sleep(Duration::from_millis(600));
    render(cx);
    assert!(cursor_painted(cx), "本物の時間では点滅しない");
    cx.executor().advance_clock(Duration::from_millis(600));
    render(cx);
    assert!(!cursor_painted(cx), "テストの時計を進めると点滅する");
    cx.executor().advance_clock(Duration::from_secs(10));
    settle_frames(cx);
    assert!(cursor_painted(cx), "点滅し終えたら見せたまま");
}
