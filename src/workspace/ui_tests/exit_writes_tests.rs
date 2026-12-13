//! 終了するとき・ウインドウを閉じるときに、裏で書いている保存を待つ上限と、上限を過ぎたときの問い。
//!
//! 待つのは閉じるウインドウの保存だけで、上限（[`EXIT_WAIT_LIMIT`]）まで。待つ前に 1 度セッションを書き出し（書いて
//! いるタブは、保存していない変更として本文ごと）、上限を過ぎても書き終えなければ「保存がまだ終わっていません」と
//! 尋ねる。待たせた保存が待たれてから書き終えるまでの時間は [`MemoryHost::writes_take`] で決める（本物の時間は
//! 進めない）。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::Changes;

use super::background_io_tests::persisted_tab;
use super::{AFTER_PERSIST, act, input, open_path, open_with, press, with_vim};
use crate::actions::Quit;
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;
use crate::workspace::close::EXIT_WAIT_LIMIT;

/// 上限を過ぎたときの問い（題と説明）
fn unfinished_prompt() -> (String, String) {
    (
        "Saving is not finished".to_string(),
        "If you quit now, a file being saved may be left incomplete.".to_string(),
    )
}

/// 応答しないディスク（待っても書き終えない）
const NEVER: Duration = Duration::MAX;

fn run_command(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

fn host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    )
}

/// a.txt を開いてセッションを書き出してから、`x` と `:w` をし、書くのを待たせたままにする。待たせた保存は、待たれて
/// から `takes` で書き終える
fn write_a<'a>(
    host: &Arc<MemoryHost>,
    cx: &'a mut TestAppContext,
    takes: Duration,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    host.hold_writes();
    host.writes_take(takes);
    input(cx, "x");
    run_command(cx, "w");
    (workspace, cx)
}

/// ウインドウを閉じる（OS の閉じるボタン）。閉じてよいと答えたら、本物のプラットフォームと同じくウインドウを消す。
/// 閉じたかを返す
fn close_window(cx: &mut VisualTestContext) -> bool {
    let closes = cx.simulate_close();
    if closes {
        cx.update(|window, _| window.remove_window());
    }
    cx.run_until_parked();
    closes
}

/// 上限までに書き終えれば、尋ねずに閉じる（待つのは上限まで）
#[gpui_kit::test]
fn closing_the_window_closes_without_asking_when_the_write_ends_within_the_limit(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = write_a(
        &host,
        cx,
        EXIT_WAIT_LIMIT.saturating_sub(Duration::from_secs(1)),
    );
    drop(workspace);
    assert!(close_window(cx));
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 上限を過ぎても書き終えなければ、閉じずに「保存がまだ終わっていません」と尋ねる
#[gpui_kit::test]
fn closing_the_window_asks_when_the_write_outlasts_the_limit(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(
        &host,
        cx,
        EXIT_WAIT_LIMIT.saturating_add(Duration::from_secs(1)),
    );
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
}

/// 待つ前に、書いているタブを保存していない変更として本文ごと書き出す（書き終えずにプロセスが終わっても、本文を
/// 失わない）
#[gpui_kit::test]
fn the_session_is_written_with_the_text_before_waiting(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    let texts = host.session_text_writes().len();
    assert!(!close_window(cx));
    assert_eq!(host.session_text_writes()[texts..], [2]);
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    assert_eq!(
        a.text.and_then(|text| text.loaded()).as_deref(),
        Some("bc\n")
    );
}

/// 上限までに書き終えても、待つ前に本文ごと書き出している。閉じたあとの書き出しで、保存済みのファイルに戻る
#[gpui_kit::test]
fn the_session_written_before_waiting_is_replaced_once_the_write_ends(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, Duration::from_secs(5));
    drop(workspace);
    let texts = host.session_text_writes().len();
    assert!(close_window(cx));
    assert_eq!(host.session_text_writes()[texts..], [2], "待つ前の書き出し");
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Saved);
    assert!(a.text.is_none());
}

/// 「待つ」を選ぶと、もう 1 度上限まで待ち、書き終えたら閉じる
#[gpui_kit::test]
fn waiting_again_closes_the_window_once_the_write_ends(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(
        &host,
        cx,
        EXIT_WAIT_LIMIT.saturating_add(EXIT_WAIT_LIMIT / 2),
    );
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    cx.simulate_prompt_answer("Wait");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT, EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 「待つ」を選んでも書き終えなければ、また尋ねる（閉じない）
#[gpui_kit::test]
fn waiting_again_asks_again_while_the_write_does_not_end(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    assert!(!close_window(cx));
    cx.simulate_prompt_answer("Wait");
    cx.run_until_parked();
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT, EXIT_WAIT_LIMIT]);
    assert_eq!(cx.windows().len(), 1);
}

/// 「終了する」を選ぶと、もう待たずに閉じる（ウインドウが消えるときにも待たない）。書いているタブは、保存して
/// いない変更として本文ごとセッションに残る
#[gpui_kit::test]
fn quitting_without_waiting_closes_the_window_and_keeps_the_text(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    assert!(!close_window(cx));
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    assert_eq!(
        a.text.and_then(|text| text.loaded()).as_deref(),
        Some("bc\n")
    );
}

/// 終了のコマンドも、上限を過ぎたら尋ね、「終了する」でウインドウを閉じる
#[gpui_kit::test]
fn the_quit_command_asks_when_the_write_outlasts_the_limit(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    act(cx, Quit);
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(cx.windows().len(), 1);
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 書いているタブを捨てて最後のタブまで閉じたとき（`:qa!`）も、ウインドウを閉じる前に上限まで待ち、過ぎたら尋ねる
#[gpui_kit::test]
fn closing_the_last_tab_while_writing_asks_when_the_write_outlasts_the_limit(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    run_command(cx, "qa!");
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(cx.windows().len(), 1);
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 待つのは閉じるウインドウの保存だけ（ほかのウインドウの保存は、待ち終えても書いている途中のまま）
#[gpui_kit::test]
fn only_the_writes_of_the_closing_window_are_awaited(cx: &mut TestAppContext) {
    let host = host();
    let (first, first_cx) = write_a(&host, cx, Duration::ZERO);
    drop(first);
    let first_window = first_cx.update(|window, _| window.window_handle());
    let (second, second_cx) = open_with(cx, &host, None, with_vim());
    open_path(&second, second_cx, "/w/b.txt");
    input(second_cx, "x");
    run_command(second_cx, "w");
    drop(second);
    assert!(close_window(second_cx));
    assert!(!second_cx.has_pending_prompt());
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(second_cx.windows(), [first_window]);
    assert_eq!(host.release_writes(), 1, "a.txt の保存はまだ書いている途中");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}
