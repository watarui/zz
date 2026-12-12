//! 裏のスレッドで書いている保存・読んでいる読み込みと、ウインドウの操作: 終了するとき・ウインドウを閉じるときは
//! 書き終えるまで待ち、`:wa` は書いている途中のタブを書き終えてから保存し直し、読んでいる途中のタブは飛ばす。
//! 1 つのタブの中の決まりは `document_view` の `ui_tests/background_io.rs`。

use std::sync::Arc;

use gpui_kit::{TestAppContext, VisualTestContext};

use super::{input, last_notice, open_path, open_with, press, save_skipped_lines, with_vim};
use crate::host::memory::MemoryHost;
use crate::test_support::capture_log;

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

/// 終了するときは、裏で書いている保存を書き終えるまで待つ（書きかけのファイルを残さない）
#[gpui_kit::test]
fn quitting_waits_for_the_writes(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_writes();
    input(cx, "x");
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
    cx.cx.clone().quit();
    assert!(host.writes_awaited() >= 1);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    drop(workspace);
}

/// ウインドウを閉じるとき（最後のウインドウなら、このあと終了する）も、書き終えるまで待つ
#[gpui_kit::test]
fn closing_the_window_waits_for_the_writes(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_writes();
    input(cx, "x");
    run_command(cx, "w");
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert!(host.writes_awaited() >= 1);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

/// `:wa` は、書いている途中のタブを、書き終えてから保存し直す（ほかのタブはすぐ書く）
#[gpui_kit::test]
fn write_all_saves_a_tab_being_written_once_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_writes();
    input(cx, "x");
    run_command(cx, "w");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    run_command(cx, "wa");
    // a.txt の最初の保存と b.txt の保存
    assert_eq!(host.release_writes(), 2);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    // 預かった a.txt の保存
    assert_eq!(host.release_writes(), 1);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"c\n"[..]));
}

/// `:wa` は、読んでいる途中のタブを書かずに飛ばし、知らせる（ログにも書く。ほかのタブは書く）
#[gpui_kit::test]
fn write_all_skips_a_tab_being_read(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    host.hold_background();
    // 保存していない変更があるので、`:e!` は確かめずに読み直す（Vim と同じ）
    run_command(cx, "e!");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    let logged = capture_log(|| run_command(cx, "wa"));
    assert_eq!(
        save_skipped_lines(&logged),
        ["file.save_skipped name=a.txt reason=loading"]
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tabs still loading were not saved: a.txt")
    );
}
