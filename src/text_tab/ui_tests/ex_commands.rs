//! Vim の Ex コマンドのうち、テキストのタブにつないだもの（`:norm`・`:set`・`:r`・`:!`・`:{範囲}!`）。
//!
//! 外界は記憶だけの [`MemoryHost`]。外部コマンドは動かさず、結果はテストが渡す。届いた行の当て方と `:norm` の
//! キーの押し方そのものは、Core のテスト（`vim/headless/incoming_tests.rs`・`normal_tests.rs`）が確かめる。
//! テキストを変える入口は、読み取り専用のタブで止まることも、入口ごとに確かめる（[`check_read_only`]）。

mod external;
mod normal;
mod read;
mod set;

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::status_notice::Severity;
use zz_core::config::AppConfig;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, text};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::test_support::act;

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

/// 0 番目の外部コマンドを `output` で終わらせる。読み取り専用で動かさなかったなら何もしない
fn finish_first(host: &MemoryHost, cx: &mut VisualTestContext, output: &str) {
    let _ = host.finish_command(0, Ok(output.to_string()));
    cx.run_until_parked();
}

// MARK: 読み取り専用

/// テキストを変える操作を止めたときの知らせ
const BLOCKED: &str = "Cannot edit: the tab is read-only";

/// 読み取り専用で確かめる入口 1 つ分（`/w/a.txt` の中身は `cat cat\n`、`/w/other.txt` は `inserted\n`）
struct ReadOnlyEntry {
    /// 読み取り専用にする前にすること（外部コマンドを頼んでおく）
    before: fn(&MemoryHost, &mut VisualTestContext),
    /// 読み取り専用にしたあとですること
    after: fn(&MemoryHost, &mut VisualTestContext),
}

/// 入口 1 つを動かした結果
struct Outcome {
    /// 読み取り専用にする直前のテキスト
    before: String,
    /// 操作のあとのテキスト
    after: String,
    /// 操作のあとのステータスバーの知らせ
    notice: Option<(String, Severity)>,
    /// 落ちたときに出す、操作のあとの状態の要約
    summary: String,
}

/// 読み取り専用にするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Editable,
    ReadOnly,
}

/// 入口 1 つを、新しく開いたタブで動かす
fn run(cx: &mut TestAppContext, entry: &ReadOnlyEntry, access: Access) -> Outcome {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "cat cat\n")
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (tab, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    (entry.before)(&host, cx);
    let before = text(&tab, cx);
    if access == Access::ReadOnly {
        act(cx, ToggleReadOnly);
    }
    (entry.after)(&host, cx);
    Outcome {
        before,
        after: text(&tab, cx),
        notice: notice(&tab, cx),
        summary: summary(&tab, cx),
    }
}

/// テキストを変える入口 1 つを確かめる: 編集できるタブでは変わる（操作そのものが効いていて、確かめる意味がある）。
/// 読み取り専用にしたタブでは変わらず、止めたことを知らせる
fn check_read_only(cx: &mut TestAppContext, entry: &ReadOnlyEntry) {
    let editable = run(cx, entry, Access::Editable);
    assert_ne!(
        editable.before, editable.after,
        "編集できるタブでは変わる（変わらなければ、この入口を確かめられていない）\n{}",
        editable.summary
    );
    let read_only = run(cx, entry, Access::ReadOnly);
    assert_eq!(
        read_only.before, read_only.after,
        "読み取り専用のタブでは変わらない\n{}",
        read_only.summary
    );
    assert_eq!(
        read_only.notice,
        Some(error(BLOCKED)),
        "止めたことを知らせる\n{}",
        read_only.summary
    );
}
