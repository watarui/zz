//! テキストのタブ（設定 `text_pane`）で開くとき、どの開き方でも文書の画面（`DocumentView`）を作らないこと。
//!
//! 開き方ごとに `#[test]` を 1 つ置く。開いたあとで、選んでいるタブがテキストのタブか差分のタブであることと、
//! ウインドウが文書の画面を 1 つも作っていないこと（読み込み中の途中も。ウインドウが作った数で見る）、どのタブも
//! 文書の画面でなく、差分のタブの一覧もテキストのタブであることを確かめる。読み込み中の表示のふるまいは
//! `text_pane_loading_tests` にある。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::cli::Launch;
use zz_core::layout::HUGE_LINE_BYTES;

use super::deferred_loading_tests::{compare_with_tab, edited, host, run_command};
use super::{
    act, file, open_arguments, open_launched, open_path, open_with, select_tab, session,
    set_clipboard, tab_ids,
};
use crate::actions::{
    CloseTab, CompareWithClipboard, NewTab, OpenRecent, ReopenClosedTab, ShowKeys,
};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::tab_content::TabContent;
use crate::text_tab::testing::text_pane_config;
use crate::workspace::Workspace;

/// 選んでいるタブの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selected {
    Text,
    Diff,
    /// 読み込み中の表示・文書の画面・まだ画面を作っていないタブ
    Other,
}

/// 選んでいるタブが `expected` で、ウインドウが文書の画面を 1 つも作っておらず（作った数・今あるタブ・差分のタブの
/// 一覧のどれも 0）、差分のタブの一覧はテキストのタブか
fn assert_selected(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, expected: Selected) {
    let (selected, made, documents, document_listings, text_listings) =
        workspace.read_with(cx, |workspace, cx| {
            let selected = match workspace.selected_content() {
                Some(TabContent::Text(_)) => Selected::Text,
                Some(TabContent::Diff(_)) => Selected::Diff,
                Some(TabContent::Document(_) | TabContent::Loading(_)) | None => Selected::Other,
            };
            let contents: Vec<_> = workspace
                .contents_in_order()
                .map(|(_, content)| content.clone())
                .collect();
            let documents = contents
                .iter()
                .filter(|content| matches!(content, TabContent::Document(_)))
                .count();
            let diffs = contents.iter().filter_map(|content| match content {
                TabContent::Diff(view) => Some(view.read(cx)),
                TabContent::Document(_) | TabContent::Text(_) | TabContent::Loading(_) => None,
            });
            let (document_listings, text_listings) = diffs.fold((0, 0), |(docs, texts), view| {
                (
                    docs + view.listing_views().len(),
                    texts + view.text_listings().len(),
                )
            });
            (
                selected,
                workspace.document_views_made,
                documents,
                document_listings,
                text_listings,
            )
        });
    assert_eq!(selected, expected);
    assert_eq!(
        (made, documents, document_listings),
        (0, 0, 0),
        "文書の画面を作った数・今ある文書の画面のタブ・差分のタブの文書の画面の一覧"
    );
    if expected == Selected::Diff {
        assert!(text_listings > 0, "差分のタブの一覧はテキストのタブ");
    }
}

/// テキストのタブで開くウインドウ（Vim のキー）を、セッション `session` から開く
fn open_text_pane<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_with(cx, host, session, text_pane_config())
}

// MARK: 起動と戻したタブ

/// 戻すセッションがないときの、はじめの無題のタブ
#[gpui_kit::test]
fn the_first_untitled_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    assert_selected(&workspace, cx, Selected::Text);
}

/// 起動のときに選んでいた戻したタブ
#[gpui_kit::test]
fn a_restored_tab_selected_at_startup(cx: &mut TestAppContext) {
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host(), Some(session));
    assert_selected(&workspace, cx, Selected::Text);
}

/// あとから選んだ戻したタブ
#[gpui_kit::test]
fn a_restored_tab_selected_later(cx: &mut TestAppContext) {
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host(), Some(session));
    select_tab(&workspace, cx, 2);
    assert_selected(&workspace, cx, Selected::Text);
}

/// 戻したタブがどれも開けなかったときに作る無題のタブ
#[gpui_kit::test]
fn the_untitled_tab_made_when_no_restored_tab_opens(cx: &mut TestAppContext) {
    let session = session(vec![file(1, "/w/gone.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host(), Some(session));
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_selected(&workspace, cx, Selected::Text);
}

// MARK: 開く

/// 新しいタブ
#[gpui_kit::test]
fn a_new_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    act(cx, NewTab);
    assert_selected(&workspace, cx, Selected::Text);
}

/// キーの一覧
#[gpui_kit::test]
fn the_key_list(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    act(cx, ShowKeys);
    assert_selected(&workspace, cx, Selected::Text);
}

/// パスで開くファイル（ファイルを開くダイアログ・落とす・設定ファイル・ログと同じ入口）
#[gpui_kit::test]
fn a_file_opened_by_its_path(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    open_path(&workspace, cx, "/w/a.txt");
    assert_selected(&workspace, cx, Selected::Text);
}

/// 最近使ったファイル
#[gpui_kit::test]
fn a_recent_file(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    act(
        cx,
        OpenRecent {
            path: PathBuf::from("/w/a.txt"),
        },
    );
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_selected(&workspace, cx, Selected::Text);
}

/// Vim の `:e ファイル`
#[gpui_kit::test]
fn a_file_opened_with_colon_e(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    run_command(cx, "e /w/b.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_selected(&workspace, cx, Selected::Text);
}

/// Vim の `:e` で、まだない名前を新しいファイルとして開く
#[gpui_kit::test]
fn a_new_file_opened_with_colon_e(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    run_command(cx, "e /w/new.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_selected(&workspace, cx, Selected::Text);
}

/// 閉じたタブを開き直す
#[gpui_kit::test]
fn a_closed_tab_reopened(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    act(cx, ReopenClosedTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    assert_selected(&workspace, cx, Selected::Text);
}

/// いちばん長い行がとても長いファイルを、尋ねてから開く
#[gpui_kit::test]
fn a_file_with_a_huge_line_opened_after_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file(
        "/w/huge.txt",
        &format!("{}\nend\n", "x".repeat(HUGE_LINE_BYTES + 10)),
    ));
    let (workspace, cx) = open_text_pane(cx, &host, None);
    open_path(&workspace, cx, "/w/huge.txt");
    assert!(cx.has_pending_prompt(), "開く前に尋ねる");
    cx.simulate_prompt_answer("Open");
    cx.run_until_parked();
    assert_selected(&workspace, cx, Selected::Text);
}

// MARK: 渡されたファイル

/// 起動の引数
#[gpui_kit::test]
fn a_startup_argument(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    open_arguments(&workspace, cx, &["/w/a.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_selected(&workspace, cx, Selected::Text);
}

/// 起動の引数の `ファイル:行`
#[gpui_kit::test]
fn a_startup_argument_with_a_line(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    open_arguments(&workspace, cx, &["/w/a.txt:1"]);
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_selected(&workspace, cx, Selected::Text);
}

/// OS から渡されたファイル（このアプリで開く。端末の `zz` の頼みも同じ入口で開く）
#[gpui_kit::test]
fn a_file_handed_over_by_the_os(cx: &mut TestAppContext) {
    let (sender, handed) = smol::channel::unbounded::<Vec<String>>();
    sender
        .try_send(vec!["file:///w/a.txt".to_string()])
        .expect("the channel is open");
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_on_launch(&[], handed, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_selected(&workspace, cx, Selected::Text);
}

// MARK: 読み終えてから書く・比べる

/// `:wa` で、まだ読んでいない戻したタブを読んでから書く
#[gpui_kit::test]
fn a_restored_tab_written_by_write_all(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    run_command(cx, "wa");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"changed\n"[..]));
    assert_selected(&workspace, cx, Selected::Text);
}

/// ほかのタブと比べるとき、まだ読んでいない戻したタブを読んでから比べる
#[gpui_kit::test]
fn a_restored_tab_compared_with(cx: &mut TestAppContext) {
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host(), Some(session));
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    assert_selected(&workspace, cx, Selected::Diff);
}

/// クリップボードと比べて開いた差分のタブ
#[gpui_kit::test]
fn a_diff_tab_compared_with_the_clipboard(cx: &mut TestAppContext) {
    let (workspace, cx) = open_text_pane(cx, &host(), None);
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "alpha\nmore\n");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_selected(&workspace, cx, Selected::Diff);
}

/// 起動の引数の `--diff`
#[gpui_kit::test]
fn a_diff_argument(cx: &mut TestAppContext) {
    let (workspace, cx) = open_launched(cx, &host(), None, text_pane_config(), Launch::DiffOnly);
    open_arguments(&workspace, cx, &["--diff", "/w/a.txt", "/w/b.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_selected(&workspace, cx, Selected::Diff);
}
