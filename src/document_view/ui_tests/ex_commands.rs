//! Vim の `:` コマンドのうち、ファイル・外部コマンド・エディタの設定に触れるもの
//! （`:sav` `:e!` `:pwd` `:!` `:{範囲}!` `:r !` `:set ts`）。
//!
//! 外界は記憶だけの [`MemoryHost`]。外部コマンドは動かさず、結果はテストが渡す。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::TestAppContext;
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{keys, message, open_in, open_scratch, path, text, text_cursor};
use crate::host::memory::MemoryHost;

/// ホームフォルダ（スクラッチパッドの相対パスと外部コマンドの基準）
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

fn host_with(path: &str, text: &str) -> Arc<MemoryHost> {
    Arc::new(MemoryHost::default().with_file(path, text))
}

// MARK: `:sav`

#[gpui_kit::test]
fn saveas_writes_under_the_new_name_and_keeps_editing_that_file(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x:sav b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/b.txt")));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    // 続けて保存すると、新しい名前のほうに書く
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"c\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
}

#[gpui_kit::test]
fn saveas_that_cannot_write_keeps_the_old_name(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":sav locked.txt<enter>");
    let (shown, error) = message(&view, cx);
    assert!(error && shown.starts_with("Cannot save"), "{shown}");
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/a.txt")));
}

/// スクラッチパッドに名前を付けると、そのファイルのタブになる（相対パスはホームフォルダから。`:pwd` と同じ）
#[gpui_kit::test]
fn saveas_on_a_scratchpad_turns_it_into_that_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "memo\n");
    // ホームフォルダに書くと、本物の git が読みに行くので、絶対パスで確かめる
    keys(cx, ":sav /w/memo.txt<enter>");
    assert_eq!(host.bytes("/w/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/memo.txt")));
    assert_eq!(view.read_with(cx, DocumentView::title), "memo.txt");
}

// MARK: `:e!`

#[gpui_kit::test]
fn revert_on_a_scratchpad_says_there_is_no_file_to_read(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "memo\n");
    keys(cx, "x:e!<enter>");
    assert_eq!(
        message(&view, cx),
        ("The file has not been saved".to_string(), true)
    );
    assert_eq!(text(&view, cx), "emo\n");
}

#[gpui_kit::test]
fn revert_of_a_removed_file_keeps_the_text_and_reports_why(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    host.remove_file("/w/a.txt");
    keys(cx, ":e!<enter>");
    let (shown, error) = message(&view, cx);
    assert!(error && shown.starts_with("Cannot reopen"), "{shown}");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

// MARK: `:pwd`

#[gpui_kit::test]
fn pwd_shows_the_folder_of_the_file(cx: &mut TestAppContext) {
    let host = host_with("/w/sub/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/sub/a.txt", |_| {});
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("/w/sub".to_string(), false));
}

#[gpui_kit::test]
fn pwd_shows_the_home_folder_for_a_scratchpad(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "memo\n");
    keys(cx, ":pwd<enter>");
    assert_eq!(
        message(&view, cx),
        (crate::paths::abbreviate_home(&home()), false)
    );
}

/// ファイルのフォルダが消えていたら、ホームフォルダ（外部コマンドもそこで動かす）
#[gpui_kit::test]
fn pwd_falls_back_to_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let host = host_with("/w/sub/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/sub/a.txt", |_| {});
    host.remove_file("/w/sub/a.txt");
    keys(cx, ":pwd<enter>");
    assert_eq!(
        message(&view, cx),
        (crate::paths::abbreviate_home(&home()), false)
    );
}

// MARK: `:!`

#[gpui_kit::test]
fn bang_runs_the_command_and_shows_its_output_on_one_line(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":!ls<enter>");
    assert_eq!(host.commands(), ["ls"]);
    assert_eq!(message(&view, cx), ("Running: ls".to_string(), false));
    assert!(host.finish_command(0, Ok("a.txt\nb.txt\n".to_string())));
    cx.run_until_parked();
    assert_eq!(message(&view, cx), ("a.txt ⏎ b.txt".to_string(), false));
    assert_eq!(text(&view, cx), "abc\n");
}

#[gpui_kit::test]
fn bang_with_no_output_says_so(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":!true<enter>");
    assert!(host.finish_command(0, Ok(String::new())));
    cx.run_until_parked();
    assert_eq!(message(&view, cx), ("(no output)".to_string(), false));
}

#[gpui_kit::test]
fn bang_reports_a_failed_command_as_an_error(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":!false<enter>");
    assert!(host.finish_command(0, Err("exit status: 1".to_string())));
    cx.run_until_parked();
    assert_eq!(
        message(&view, cx),
        ("false: exit status: 1".to_string(), true)
    );
}

// MARK: `:{範囲}!`

#[gpui_kit::test]
fn filter_replaces_the_lines_with_the_command_output(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "b\na\nc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "G:%!sort<enter>");
    assert_eq!(host.commands(), ["sort"]);
    assert_eq!(host.command_input(0).as_deref(), Some("b\na\nc\n"));
    assert!(host.finish_command(0, Ok("a\nb\nc\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a\nb\nc\n");
    assert_eq!(text_cursor(&view, cx), 0, "置き換えた範囲の先頭へ");
}

#[gpui_kit::test]
fn filter_on_some_lines_leaves_the_other_lines(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "z\nb\na\nc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":2,3!sort<enter>");
    assert_eq!(host.command_input(0).as_deref(), Some("b\na\n"));
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "z\na\nb\nc\n");
    assert_eq!(text_cursor(&view, cx), 2);
}

/// 出力の末尾に改行がなくても、次の行とつながらない
#[gpui_kit::test]
fn filter_output_without_a_final_newline_keeps_the_next_line_apart(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "b\na\nc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":1,2!head -1<enter>");
    assert!(host.finish_command(0, Ok("b".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "b\nc\n");
}

/// 待っている間にその行を書き換えたら、出力は当てない（書いたものを消さない）
#[gpui_kit::test]
fn filter_is_not_applied_when_the_lines_changed_while_waiting(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "b\na\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":%!sort<enter>");
    keys(cx, "x");
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "\na\n");
    assert_eq!(
        message(&view, cx),
        (
            "The text changed while waiting, so the result was not applied".to_string(),
            true
        )
    );
}

// MARK: `:r !`

/// 待っている間に差し込む位置より前を書き換えたら、出力は差し込まない（行の途中に入れない）
#[gpui_kit::test]
fn read_command_output_is_not_inserted_when_the_text_above_changed_while_waiting(
    cx: &mut TestAppContext,
) {
    let host = host_with("/w/a.txt", "one\ntwo\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r !date<enter>");
    keys(cx, "x");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "ne\ntwo\n");
    assert_eq!(
        message(&view, cx),
        (
            "The text changed while waiting, so the result was not applied".to_string(),
            true
        )
    );
}

/// 差し込む位置より後ろを書き換えただけなら、そのまま差し込む
#[gpui_kit::test]
fn read_command_output_is_inserted_when_only_the_text_below_changed(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "one\ntwo\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r !date<enter>");
    keys(cx, "jx");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\ntoday\nwo\n");
}

// MARK: `:set ts`

#[gpui_kit::test]
fn set_tabstop_changes_how_far_tab_indents_in_insert_mode(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":set ts=2<enter>");
    keys(cx, "i<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n");
}

#[gpui_kit::test]
fn set_tabstop_also_changes_the_shift_width(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":set ts=2<enter>>>");
    assert_eq!(text(&view, cx), "  a\n");
}

/// このタブで決めたタブの幅は、設定ファイルを読み直しても保つ（折り返しなどの切り替えと同じ）
#[gpui_kit::test]
fn set_tabstop_survives_a_settings_reload(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\nb\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":set ts=2<enter>");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n  b\n");
}
