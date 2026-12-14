//! エラーの知らせを OS の通知にも出す設定（`window.os_notifications`）。
//!
//! 出すか・まとめるかの決め方は Core（`app::os_notice`）のテスト。ここは、知らせの口を通った
//! 知らせが、描いたときに [`MemoryHost`] の OS の通知に届くことを確かめる。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::os_notice::{REPEAT_WINDOW, TITLE};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{message, open_with_host};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys};

/// 見つからない検索の知らせ（エラー）
const NOT_FOUND: &str = "E486: Pattern not found: zzz";

fn os_notifications(config: &mut AppConfig) {
    config.window.os_notifications = true;
}

/// `/w/secret.txt`（中身は `abc`）を開く
fn open_file(
    cx: &mut TestAppContext,
    configure: impl FnOnce(&mut AppConfig),
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let (host, view, cx) = open_with_host(cx, "/w/secret.txt", "abc\n", configure);
    draw(cx);
    (host, view, cx)
}

/// 描く（OS の通知は、描くときに出す）
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
}

/// 見つからない語を検索して、描く
fn search_missing(cx: &mut VisualTestContext) {
    keys(cx, "/zzz<enter>");
    draw(cx);
}

fn notified(host: &MemoryHost) -> Vec<(String, String)> {
    host.os_notifications()
}

fn expected(body: &str) -> (String, String) {
    (TITLE.to_string(), body.to_string())
}

/// 設定が ON なら、エラーの知らせを OS の通知にも出す。ステータスバーにも出す
#[gpui_kit::test]
fn errors_are_also_posted_to_the_os(cx: &mut TestAppContext) {
    let (host, view, cx) = open_file(cx, os_notifications);
    search_missing(cx);
    assert_eq!(notified(&host), [expected(NOT_FOUND)]);
    assert_eq!(message(&view, cx), (NOT_FOUND.to_string(), true));
}

/// 情報の知らせは出さない
#[gpui_kit::test]
fn info_notices_are_not_posted(cx: &mut TestAppContext) {
    let (host, view, cx) = open_file(cx, os_notifications);
    act(cx, ToggleReadOnly);
    draw(cx);
    assert_eq!(
        message(&view, cx),
        ("Switched to read-only".to_string(), false)
    );
    assert_eq!(notified(&host), []);
}

/// 設定が OFF（既定）なら出さない
#[gpui_kit::test]
fn nothing_is_posted_by_default(cx: &mut TestAppContext) {
    let (host, view, cx) = open_file(cx, |_| {});
    search_missing(cx);
    assert_eq!(message(&view, cx), (NOT_FOUND.to_string(), true));
    assert_eq!(notified(&host), []);
}

/// 同じ文が 10 秒のうちに続いたら 1 つだけ。10 秒あいたら、また出す
#[gpui_kit::test]
fn the_same_error_is_posted_once_within_ten_seconds(cx: &mut TestAppContext) {
    let (host, _view, cx) = open_file(cx, os_notifications);
    search_missing(cx);
    keys(cx, "n");
    draw(cx);
    assert_eq!(notified(&host), [expected(NOT_FOUND)]);
    cx.executor().advance_clock(REPEAT_WINDOW);
    keys(cx, "n");
    draw(cx);
    assert_eq!(notified(&host), [expected(NOT_FOUND), expected(NOT_FOUND)]);
}
