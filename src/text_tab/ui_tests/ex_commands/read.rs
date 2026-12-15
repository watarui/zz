//! `:r ファイル` `:r !コマンド`: ファイルは I/O ワーカーで読み、外部コマンドは裏で動かし、届いた中身を Core に
//! 差し込んでもらう

use std::sync::Arc;

use gpui_kit::{EntityInputHandler as _, TestAppContext};
use zz_core::app::status_notice::Severity;

use super::super::{ime, text};
use super::{
    ReadOnlyEntry, TEXT_CHANGED, check_read_only, composing, cursor, error, finish_first, notice,
    open, open_in,
};
use crate::external_command::CommandFailure;
use crate::host::memory::MemoryHost;
use crate::test_support::keys;

/// `:r ファイル` は、今のファイルのフォルダから読んだ中身を、カーソルの行の下に差し込む
#[gpui_kit::test]
fn read_file_inserts_its_lines_below_the_cursor_line(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "one\ntwo\n")
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (tab, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r other.txt<enter>");
    assert_eq!(text(&tab, cx), "one\ninserted\ntwo\n");
    assert_eq!(cursor(&tab, cx), 4, "差し込んだ最初の行の頭へ");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "one\ntwo\n");
}

/// 読めないファイルは、そうとエラーで知らせ、テキストは変えない
#[gpui_kit::test]
fn read_file_that_cannot_be_read_says_why(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "one\n");
    keys(cx, ":r missing.txt<enter>");
    assert_eq!(text(&tab, cx), "one\n");
    let (shown, severity) = notice(&tab, cx).expect("a notice");
    assert!(shown.starts_with("Cannot read missing.txt"), "{shown}");
    assert_eq!(severity, Severity::Error);
}

/// `:r !` で外部コマンドを動かし、その結果を差し込む。失敗はエラーとして知らせ、テキストは変えない
#[gpui_kit::test]
fn read_command_inserts_the_command_output(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "one\n");
    keys(cx, ":r !echo hi<enter>");
    assert_eq!(host.commands(), ["echo hi"]);
    assert!(host.finish_command(0, Ok("hi\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\nhi\n");
    keys(cx, ":r !nope<enter>");
    assert!(host.finish_command(1, Err(CommandFailure::new("not found", Some(127)))));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\nhi\n");
    let (shown, severity) = notice(&tab, cx).expect("a notice");
    assert!(shown.contains("not found"), "{shown}");
    assert_eq!(severity, Severity::Error);
}

/// 次のコマンドを動かすと、前のコマンドは止まり、その結果は当たらない
#[gpui_kit::test]
fn a_new_command_replaces_the_running_one(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "one\n");
    keys(cx, ":r !first<enter>");
    keys(cx, ":r !second<enter>");
    // 前のコマンドを待っていた側は、もういない（捨てられて、プロセスも止まる）
    assert!(!host.finish_command(0, Ok("first\n".to_string())));
    assert!(host.finish_command(1, Ok("second\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\nsecond\n");
}

/// Insert モードで打っている途中に出力が届いても、出力は打った分とも、そのあとで打つ分とも別の段。カーソルは
/// 打っている所のまま（差し込んだ最初の行へ動かさない）
#[gpui_kit::test]
fn read_command_output_arriving_while_typing_is_an_undo_step_of_its_own(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "one\ntwo\n");
    keys(cx, ":r !date<enter>jAabc");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\ntoday\ntwoabc\n");
    keys(cx, "x<esc>");
    assert_eq!(text(&tab, cx), "one\ntoday\ntwoabcx\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "one\ntoday\ntwoabc\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "one\ntwoabc\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "one\ntwo\n");
}

/// 待っている間に差し込む位置より前を書き換えたら、出力は差し込まない（行の途中に入れない）
#[gpui_kit::test]
fn read_command_output_is_not_inserted_when_the_text_above_changed_while_waiting(
    cx: &mut TestAppContext,
) {
    let (host, tab, cx) = open(cx, "one\ntwo\n");
    keys(cx, ":r !date<enter>");
    keys(cx, "x");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "ne\ntwo\n");
    assert_eq!(notice(&tab, cx), Some(error(TEXT_CHANGED)));
}

/// 差し込む位置より後ろを書き換えただけなら、そのまま差し込む
#[gpui_kit::test]
fn read_command_output_is_inserted_when_only_the_text_below_changed(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "one\ntwo\n");
    keys(cx, ":r !date<enter>");
    keys(cx, "jx");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\ntoday\nwo\n");
}

// MARK: 日本語入力で変換している途中

/// `:r !` の出力が、日本語入力で変換している途中に届いたら差し込まず、待っている間にテキストが変わったと知らせる
/// （変換中の文字は履歴に入っていないので、差し込むと変換中の文字と入れ替わる）。変換はそのまま続けられる
#[gpui_kit::test]
fn read_bang_output_is_not_inserted_while_composing(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "abc\ndef\n");
    keys(cx, ":r !date<enter>");
    keys(cx, "GA");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "ね", None, window, cx);
    });
    assert!(host.finish_command(0, Ok("X\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "abc\ndefね\n");
    assert!(composing(&tab, cx));
    assert_eq!(notice(&tab, cx), Some(error(TEXT_CHANGED)));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "猫", window, cx);
    });
    keys(cx, "<esc>");
    assert_eq!(text(&tab, cx), "abc\ndef猫\n");
}

// MARK: 読み取り専用

#[gpui_kit::test]
fn read_only_blocks_reading_a_file_in(cx: &mut TestAppContext) {
    check_read_only(
        cx,
        &ReadOnlyEntry {
            before: |_, _| {},
            after: |_, cx| keys(cx, ":r other.txt<enter>"),
        },
    );
}

#[gpui_kit::test]
fn read_only_blocks_reading_a_command_output_in(cx: &mut TestAppContext) {
    check_read_only(
        cx,
        &ReadOnlyEntry {
            before: |_, _| {},
            after: |host, cx| {
                keys(cx, ":r !date<enter>");
                finish_first(host, cx, "today\n");
            },
        },
    );
}

/// 外部コマンドを待っている間に読み取り専用にした: 結果を当てない
#[gpui_kit::test]
fn read_only_blocks_a_command_output_that_arrives_later(cx: &mut TestAppContext) {
    check_read_only(
        cx,
        &ReadOnlyEntry {
            before: |_, cx| keys(cx, ":r !date<enter>"),
            after: |host, cx| finish_first(host, cx, "today\n"),
        },
    );
}
