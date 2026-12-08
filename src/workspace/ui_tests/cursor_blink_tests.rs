//! カーソルの点滅を、ウインドウやタブに戻ってきたときに始めから数え直す。点滅は GPUI の時計で数える。
//!
//! 点滅の見え方（何回で止めるか）は `zz-core` の `layout::cursor` のテストにある。動かさずにいて点滅が止まっていても、
//! 戻ってきたらまた点滅するように、戻ってきたときに数え始めた時が新しくなることを確かめる。
//! テストの時計は進めたときだけ進むので、テストの機械の速さによらず、時計を進めない限り点滅に入らないことも確かめる。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{Entity, TestAppContext, VisualTestContext, Window};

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

/// 次のフレームの仕事を動かし、いくつあったかを返す（描かない）
fn next_frame_work(cx: &mut VisualTestContext) -> usize {
    cx.update(Window::simulate_next_frame)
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

/// 本物の時間が止めずに見せる間（0.5 秒）を過ぎても、テストの時計を進めない限り点滅に入らず、次のフレームの仕事を
/// 足さない（遅い機械でも、フレームを進めるテストが終わる）。時計を進めれば点滅し（既定の `expand` は毎フレーム
/// 描き直す）、点滅し終えたら描き直しをやめる
#[gpui_kit::test]
fn the_blink_counts_with_the_gpui_clock(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(cx, &host, Some(empty_tabs(1, 1)), with_vim());
    render(cx);
    std::thread::sleep(Duration::from_millis(600));
    render(cx);
    assert_eq!(next_frame_work(cx), 0, "本物の時間では点滅しない");
    cx.executor().advance_clock(Duration::from_millis(600));
    render(cx);
    assert!(next_frame_work(cx) > 0, "テストの時計を進めると点滅する");
    // 時計を進める前に頼んだ描き直しが残るので、なくなるまでフレームを進める（点滅していればなくならない）
    cx.executor().advance_clock(Duration::from_secs(10));
    settle_frames(cx);
}
