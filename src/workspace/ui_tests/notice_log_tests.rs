//! 利用者に出した知らせのログの行（`notice.shown`）。
//!
//! `debug`（エラーは `warn`）の行には文のひな形か Vim の知らせの形だけを書き、差し込んだ値（パス・検索語）を
//! 書かない。全文は `trace` の行にだけ書く。
//!
//! テストのビルドは利用者の文字を見せる（`zz_core::user_text`）ので、Vim の知らせの形は中身つきで出る。伏せた形は
//! 漏れの見張りの場面（`log-canary`）が確かめる。

use std::sync::Arc;

use gpui_kit::TestAppContext;

use super::{open_path, open_with, session, untitled, with_vim};
use crate::host::memory::MemoryHost;
use crate::test_support::{LogLine, capture_log, keys};

/// 知らせの行（`notice.` で始まる行）
fn notice_lines(lines: &[LogLine]) -> Vec<(log::Level, &str)> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("notice."))
        .map(|line| (line.level, line.text.as_str()))
        .collect()
}

/// `trace` でない知らせの行に、`text` が 1 つも出ていない
fn assert_not_logged_above_trace(lines: &[LogLine], text: &str) {
    let leaks: Vec<_> = notice_lines(lines)
        .into_iter()
        .filter(|(level, line)| *level != log::Level::Trace && line.contains(text))
        .collect();
    assert!(leaks.is_empty(), "{text:?} が出た: {leaks:#?}");
}

/// 保存の知らせ: `debug` の行はひな形だけで、ファイルの名前もフォルダの名前も書かない。全文は `trace` の行に
#[gpui_kit::test]
fn a_saved_notice_logs_its_template_and_the_full_text_only_at_trace(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/secret-dir/note.txt", "abc\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    let lines = capture_log(|| {
        open_path(&workspace, cx, "/w/secret-dir/note.txt");
        keys(cx, "x:w<enter>");
    });
    let notices = notice_lines(&lines);
    assert!(
        notices.contains(&(
            log::Level::Debug,
            r#"notice.shown kind=info template="Saved {}""#
        )),
        "{notices:#?}"
    );
    assert!(
        notices.contains(&(
            log::Level::Trace,
            r#"notice.shown kind=info text="Saved /w/secret-dir/note.txt""#
        )),
        "{notices:#?}"
    );
    assert_not_logged_above_trace(&lines, "secret-dir");
    assert_not_logged_above_trace(&lines, "note.txt");
}

/// エラーの知らせは `warn` の行
#[gpui_kit::test]
fn an_error_notice_is_a_warn_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    let lines = capture_log(|| keys(cx, ":e!<enter>"));
    assert_eq!(
        notice_lines(&lines),
        [
            (
                log::Level::Warn,
                r#"notice.shown kind=error template="The file has not been saved""#
            ),
            (
                log::Level::Trace,
                r#"notice.shown kind=error text="The file has not been saved""#
            ),
        ]
    );
}

/// Vim の文の知らせ（E486）は、ひな形と値に割らず、知らせの形（`shape=`）を書く。文は `trace` の行にだけ
#[gpui_kit::test]
fn a_vim_pattern_not_found_logs_the_notice_shape(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    let lines = capture_log(|| keys(cx, "/zzq<enter>"));
    assert_eq!(
        notice_lines(&lines),
        [
            (
                log::Level::Warn,
                r#"notice.shown kind=error shape="PatternNotFound(\"zzq\")""#
            ),
            (
                log::Level::Trace,
                r#"notice.shown kind=error text="E486: Pattern not found: zzq""#
            ),
        ]
    );
}
