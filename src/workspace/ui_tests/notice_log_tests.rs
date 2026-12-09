//! 利用者に出した知らせのログの行（`notice.shown`）。
//!
//! `debug`（エラーは `warn`）の行には文のひな形か Vim の知らせの形だけを書き、差し込んだ値（パス・検索語）を
//! 書かない。全文は `trace` の行にだけ書く。
//!
//! テストのビルドは利用者の文字を見せる（`zz_core::user_text`）ので、Vim の知らせの形は中身つきで出る。伏せた形は
//! 漏れの見張りの場面（`log-canary`）が確かめる。

use std::sync::Arc;

use gpui_kit::TestAppContext;

use super::{open_with, session, untitled, with_vim};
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
