//! 利用者に出した知らせのログの行（`notice.shown`・`notice.dropped`）。
//!
//! `debug`（エラーは `warn`）の行には文のひな形か Vim の知らせの形だけを書き、差し込んだ値（パス・検索語）を
//! 書かない。全文は `trace` の行にだけ書く。差分のタブを選んでいれば、差分の一覧の画面に出す。見せる先がない
//! （差分を計算している間）ときは、捨てたことを書く。
//!
//! テストのビルドは利用者の文字を見せる（`zz_core::user_text`）ので、Vim の知らせの形は中身つきで出る。伏せた形は
//! 漏れの見張りの場面（`log-canary`）が確かめる。

use std::sync::Arc;

use gpui_kit::TestAppContext;

use super::{act, open_path, open_with, selected_diff, session, set_clipboard, untitled, with_vim};
use crate::actions::{CompareWithClipboard, ReopenClosedTab};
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

/// エラーの知らせは `warn` の行（ウインドウからの知らせも、タブの画面の口が書く）
#[gpui_kit::test]
fn an_error_notice_is_a_warn_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    let lines = capture_log(|| {
        keys(cx, ":e!<enter>");
        act(cx, ReopenClosedTab);
    });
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
            (
                log::Level::Warn,
                r#"notice.shown kind=error template="No closed tab to reopen""#
            ),
            (
                log::Level::Trace,
                r#"notice.shown kind=error text="No closed tab to reopen""#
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

/// 差分のタブを選んでいるときのウインドウからの知らせは、差分の一覧の画面に出す（ログは一覧の画面の口が
/// `notice.shown` を 1 回だけ書く。捨てない）
#[gpui_kit::test]
fn a_notice_while_a_diff_tab_is_selected_is_shown_in_the_listing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    let lines = capture_log(|| act(cx, ReopenClosedTab));
    assert_eq!(
        notice_lines(&lines),
        [
            (
                log::Level::Warn,
                r#"notice.shown kind=error template="No closed tab to reopen""#
            ),
            (
                log::Level::Trace,
                r#"notice.shown kind=error text="No closed tab to reopen""#
            ),
        ]
    );
    assert_eq!(
        listing_notices(&workspace, cx),
        [Some("No closed tab to reopen".to_string())]
    );
}

/// 差分を計算している間（一覧の画面がまだない）のウインドウからの知らせは、見せる先がないので捨て、捨てたことを
/// 書く（計算を進めずに続けて送る）
#[gpui_kit::test]
fn a_notice_while_the_diff_is_computing_is_logged_as_dropped(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    set_clipboard(cx, "abd");
    let dispatch = |cx: &mut gpui_kit::VisualTestContext, action: Box<dyn gpui_kit::Action>| {
        cx.update(|window, cx| window.dispatch_action(action, cx));
    };
    dispatch(cx, Box::new(CompareWithClipboard));
    let computing =
        selected_diff(&workspace, cx).map(|view| view.read_with(cx, |view, _| view.is_computing()));
    assert_eq!(computing, Some(true));
    let lines = capture_log(|| dispatch(cx, Box::new(ReopenClosedTab)));
    assert_eq!(
        notice_lines(&lines),
        [
            (
                log::Level::Warn,
                r#"notice.dropped kind=error template="No closed tab to reopen" reason=no_document"#
            ),
            (
                log::Level::Trace,
                r#"notice.dropped kind=error text="No closed tab to reopen" reason=no_document"#
            ),
        ]
    );
}

/// 選んでいる差分のタブの、一覧の画面ごとの知らせ（上下なら 1 つ、左右なら左・右）
fn listing_notices(
    workspace: &gpui_kit::Entity<crate::workspace::Workspace>,
    cx: &mut gpui_kit::VisualTestContext,
) -> Vec<Option<String>> {
    let Some(view) = selected_diff(workspace, cx) else {
        return Vec::new();
    };
    view.read_with(cx, |view, cx| {
        view.listing_views()
            .iter()
            .map(|listing| listing.read(cx).notice_text().map(str::to_string))
            .collect()
    })
}

/// 深い所（ファイルを読む所）で作った知らせも、ひな形を書く（フォルダつきのパスは `trace` の行にだけ）
#[gpui_kit::test]
fn a_notice_made_deep_inside_logs_its_template(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        with_vim(),
    );
    let lines = capture_log(|| open_path(&workspace, cx, "/w/secret-dir/gone.txt"));
    let notices = notice_lines(&lines);
    assert_eq!(
        notices.first(),
        Some(&(
            log::Level::Warn,
            r#"notice.shown kind=error template="Cannot open {}: {}""#
        )),
        "{notices:#?}"
    );
    assert!(
        notices
            .iter()
            .any(|(level, line)| *level == log::Level::Trace
                && line.starts_with(
                    r#"notice.shown kind=error text="Cannot open /w/secret-dir/gone.txt: "#
                )),
        "{notices:#?}"
    );
    assert_not_logged_above_trace(&lines, "secret-dir");
}
