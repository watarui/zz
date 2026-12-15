//! Vim の Ex コマンドのうち、テキストのタブにつないだもの（`:norm`・`:set`・`:r`・`:!`・`:{範囲}!`）と、Ex コマンドと
//! キーのログの行。
//!
//! 外界は記憶だけの [`MemoryHost`]。外部コマンドは動かさず、結果はテストが渡す。届いた行の当て方と `:norm` の
//! キーの押し方そのものは、Core のテスト（`vim/headless/incoming_tests.rs`・`normal_tests.rs`）が確かめる。
//! テキストを変える入口が読み取り専用のタブで止まることは、入口の表（`read_only_entries`）で確かめる。

mod external;
mod log;
mod normal;
mod read;
mod revert;
mod set;
mod write;

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::status_notice::Severity;
use zz_core::config::AppConfig;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::open_path;
use crate::host::memory::MemoryHost;

/// 外界 `host` のファイル `path` を、設定 `config`（テキストのタブで開く設定に足す）のテキストのタブで開く
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
    config: impl FnOnce(&mut AppConfig),
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let mut settings = text_pane_config();
    config(&mut settings);
    let (workspace, cx) = open_window(cx, host, None, settings);
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// ファイル `/w/a.txt`（中身 `text`）をテキストのタブで開く
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (tab, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    (host, tab, cx)
}

/// ステータスバーに出している文と重さ（コマンドラインを打っていれば、その文字）
fn notice(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<(String, Severity)> {
    cx.update(|_, cx| tab.read(cx).message_text())
}

/// 知らせ（エラーでない）
fn info(text: &str) -> (String, Severity) {
    (text.to_string(), Severity::Info)
}

/// エラーの知らせ
fn error(text: &str) -> (String, Severity) {
    (text.to_string(), Severity::Error)
}

/// 描くカーソルの位置
fn cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).text_cursor())
}

/// 日本語入力で変換している途中か
fn composing(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| tab.read(cx).editor.composition().is_some())
}

/// 待っている間にテキストが変わって、当てなかったときの知らせ
const TEXT_CHANGED: &str = "The text changed while waiting, so the result was not applied";

/// テキストを変える操作を止めたときの知らせ
const BLOCKED: &str = "Cannot edit: the tab is read-only";
