//! エラーの知らせを OS の通知にも出す設定（`window.os_notifications`）。
//!
//! 出すか・まとめるかの決め方は Core（`app::os_notice`）のテスト。ここは、テキストのタブに出した知らせが、描いた
//! ときに [`MemoryHost`] の OS の通知に届くことを確かめる（文書の画面と同じ部品 `crate::notices::Notices`）。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::os_notice::{REPEAT_WINDOW, TITLE};
use zz_core::app::status_notice::Severity;
use zz_core::config::AppConfig;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::open_path;
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys};

/// 読み取り専用のタブで編集したときの知らせ（エラー）
const BLOCKED: &str = "Cannot edit: the tab is read-only";

fn os_notifications() -> AppConfig {
    let mut config = text_pane_config();
    config.window.os_notifications = true;
    config
}

/// `/w/secret.txt`（中身は `abc`）を、設定 `config` のテキストのタブで開く
fn open_file(
    cx: &mut TestAppContext,
    config: AppConfig,
) -> (Arc<MemoryHost>, Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/secret.txt", "abc\n"));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, "/w/secret.txt");
    let tab = selected_tab(&workspace, cx);
    draw(cx);
    (host, tab, cx)
}

/// 描く（OS の通知は、描くときに出す）
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
}

/// 読み取り専用にして（情報の知らせ）描き、`x` で編集を止めさせて（エラーの知らせ）描く
fn edit_read_only(cx: &mut VisualTestContext) {
    act(cx, ToggleReadOnly);
    draw(cx);
    keys(cx, "x");
    draw(cx);
}

fn notified(host: &MemoryHost) -> Vec<(String, String)> {
    host.os_notifications()
}

fn expected(body: &str) -> (String, String) {
    (TITLE.to_string(), body.to_string())
}

fn message(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<(String, Severity)> {
    tab.read_with(cx, |tab, _| tab.message_text())
}

/// 設定が ON なら、エラーの知らせを OS の通知にも出す。ステータスバーにも出す
#[gpui_kit::test]
fn errors_are_also_posted_to_the_os(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_file(cx, os_notifications());
    edit_read_only(cx);
    assert_eq!(notified(&host), [expected(BLOCKED)]);
    assert_eq!(
        message(&tab, cx),
        Some((BLOCKED.to_string(), Severity::Error))
    );
}

/// 情報の知らせは出さない
#[gpui_kit::test]
fn info_notices_are_not_posted(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_file(cx, os_notifications());
    act(cx, ToggleReadOnly);
    draw(cx);
    assert_eq!(
        message(&tab, cx),
        Some(("Switched to read-only".to_string(), Severity::Info))
    );
    assert_eq!(notified(&host), []);
}

/// 設定が OFF（既定）なら出さない
#[gpui_kit::test]
fn nothing_is_posted_by_default(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_file(cx, text_pane_config());
    edit_read_only(cx);
    assert_eq!(
        message(&tab, cx),
        Some((BLOCKED.to_string(), Severity::Error))
    );
    assert_eq!(notified(&host), []);
}

/// 同じ文が 10 秒のうちに続いたら 1 つだけ。10 秒あいたら、また出す
#[gpui_kit::test]
fn the_same_error_is_posted_once_within_ten_seconds(cx: &mut TestAppContext) {
    let (host, _tab, cx) = open_file(cx, os_notifications());
    edit_read_only(cx);
    keys(cx, "x");
    draw(cx);
    assert_eq!(notified(&host), [expected(BLOCKED)]);
    cx.executor().advance_clock(REPEAT_WINDOW);
    keys(cx, "x");
    draw(cx);
    assert_eq!(notified(&host), [expected(BLOCKED), expected(BLOCKED)]);
}
