//! 比べる操作: 選んでいるテキストのタブ（変更後）を、ほかのもの（変更前）と比べて差分のタブを開く。
//!
//! 相手は、保存されているファイル・最後のコミット（HEAD）・クリップボード・ほかのタブ（テキストのタブ）・選んだ
//! ファイル。比べられないときは、選んでいるタブに知らせる。CSV / TSV どうしなら、行の中の変わった所をセルごとに
//! 比べる。git は `MemoryHost` に置いた情報（`with_git_status`）と HEAD の中身（`with_git_head`）を返す。
//!
//! 差分のタブとしての動き（閉じる・セッション・`:q`・知らせ・裏での計算）は、`workspace` の
//! `ui_tests::compare_tests` にある。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::{DiffInput, Listings};
use zz_core::app::document::{Document, DocumentEvent, Location};
use zz_core::app::tab_title::SideTitle;
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::AppConfig;
use zz_core::encoding::{LineEnding, SaveLineEndings, TextEncoding};
use zz_core::git::{Commit, FileStatus, GitInfo, Head};

use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::open_path;
use crate::actions::{
    CompareWithClipboard, CompareWithFile, CompareWithHead, CompareWithSaved, PreviousTab,
    ToggleSearchEverywhere,
};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::registry::Compare;
use crate::test_support::{LogLine, act, capture_log, input, keys, press, set_clipboard};
use crate::workspace::Workspace;

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.into(),
        text: text.into(),
    }
}

/// 版の目印（`version`）を添えた名前の片側
fn versioned(name: &str, version: &str, text: &str) -> DiffInput {
    DiffInput {
        title: SideTitle::versioned(name, version),
        text: text.into(),
    }
}

/// 無題のタブ（`text` を持つ）
fn untitled(id: u128, text: &str) -> SessionTab {
    SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot: Document::untitled().snapshot(),
        text: Some(text.into()),
        cursor: 0,
        top_line: 0,
    }
}

/// 保存済みのファイルのタブ（中身は開き直す）
fn file(id: u128, path: &str) -> SessionTab {
    let mut snapshot = Document::untitled().snapshot();
    snapshot.location = Location::File(PathBuf::from(path));
    SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot,
        text: None,
        cursor: 0,
        top_line: 0,
    }
}

/// 保存しておいたセッション（`selected` を選んでいる）
fn session(tabs: Vec<SessionTab>, selected: u128) -> Session {
    Session {
        tabs,
        selected: Some(TabId::new(selected)),
        save_temporaries: Vec::new(),
    }
}

/// テキストのタブで開くウインドウ
fn open<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_window(cx, host, session, text_pane_config())
}

/// 表で見せずに、CSV / TSV もテキストで開く設定
fn csv_as_text() -> AppConfig {
    let mut config = text_pane_config();
    config.csv.table = false;
    config
}

fn tab_ids(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u128> {
    workspace.read_with(cx, |workspace, _| workspace.tab_ids())
}

fn selected_diff(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<DiffView>> {
    workspace.read_with(cx, |workspace, _| workspace.selected_diff().cloned())
}

/// 選んでいる差分のタブの、変更前と変更後
fn compared(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(DiffInput, DiffInput)> {
    let view = selected_diff(workspace, cx)?;
    Some(view.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    }))
}

/// 選んでいる差分のタブの一覧で、変わった所として強調する文字列（一覧の行の順。差分のタブでなければ空）
fn diff_highlights(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    let Some(view) = selected_diff(workspace, cx) else {
        return Vec::new();
    };
    view.read_with(cx, |view, _| {
        let listings = match view.diff().listings() {
            Some(Listings::Unified(listing)) => vec![listing],
            Some(Listings::Split { left, right }) => vec![left, right],
            None => Vec::new(),
        };
        listings
            .iter()
            .flat_map(|listing| {
                listing
                    .lines()
                    .iter()
                    .flat_map(|line| &line.changed)
                    .map(|range| listing.text()[range.clone()].to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    })
}

/// ウインドウが知らせたこと（古い順。選んでいるタブに出す）
fn notices(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, _| workspace.shown_notices())
}

/// ウインドウが最後に知らせたこと
fn notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    notices(workspace, cx).pop()
}

/// 比べる相手にできるほかのタブ（ID と名前）
fn others(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(u128, String)> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .other_documents(cx)
            .into_iter()
            .map(|(id, title)| (id.get(), title))
            .collect()
    })
}

/// 選んでいるタブの言語を、名前で選んだものにする（ステータスバーの言語のメニューで選ぶのと同じ）
fn set_language(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current()
        .by_name(name)
        .expect("the language is defined");
    let tab = selected_tab(workspace, cx);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 選んでいるタブを、ほかのタブ `id` と比べる（パレットの「タブと比べる」で選んだのと同じ）
fn compare_with_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.compare(Compare::Tab(TabId::new(id)), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 比べる操作を送るだけ（裏の読みは進めない）
fn dispatch(cx: &mut VisualTestContext, action: impl gpui_kit::Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
}

/// 中身が `abc` の無題のタブを、クリップボードの `abd` と比べたところ（タブは 1・2、2 が差分）
fn open_clipboard_diff<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open(cx, host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    (workspace, cx)
}

// ---- 保存されているファイル ----

#[gpui_kit::test]
fn comparing_with_the_saved_file_shows_unsaved_edits_in_a_new_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    keys(cx, "ix<esc>");
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (saved)", "alpha\n"));
    assert_eq!(new, side("a.txt", "xalpha\n"));
}

/// 差分のタブは、比べたタブのすぐ右に開いて選ぶ
#[gpui_kit::test]
fn the_diff_tab_opens_right_after_the_compared_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = session(
        vec![untitled(1, ""), file(2, "/w/a.txt"), untitled(3, "")],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4, 3]);
    assert!(selected_diff(&workspace, cx).is_some());
}

#[gpui_kit::test]
fn an_untitled_tab_cannot_be_compared_with_a_saved_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "memo")], 1)));
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        notice(&workspace, cx).as_deref(),
        Some("Cannot compare: the tab has not been saved")
    );
}

#[gpui_kit::test]
fn a_saved_file_that_is_gone_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    host.remove_file("/w/a.txt");
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    let message = notice(&workspace, cx).unwrap_or_default();
    assert!(message.starts_with("Cannot read /w/a.txt: "), "{message}");
}

/// 保存されているファイルは裏で読み（大きいファイルでも画面を止めない）、読めてから差分のタブを開く
#[gpui_kit::test]
fn the_saved_file_is_read_in_the_background(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    dispatch(cx, CompareWithSaved);
    assert_eq!(
        tab_ids(&workspace, cx),
        [1, 2],
        "読み終えるまでタブは開かない"
    );
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    let (old, _) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (saved)", "alpha\n"));
}

// ---- 最後のコミット（HEAD） ----

fn info(branch: &str, file: FileStatus) -> GitInfo {
    GitInfo {
        root: "/w".into(),
        head: Head::Branch(branch.to_string()),
        file,
        last_commit: Some(Commit {
            hash: "abc1234".to_string(),
            author: "Alice".to_string(),
            when: "2 days ago".to_string(),
            subject: "Fix typo".to_string(),
        }),
    }
}

#[gpui_kit::test]
fn comparing_with_head_opens_the_committed_text_in_a_new_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Modified))
            .with_git_head("/w/a.txt", b"first\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    keys(cx, "ix<esc>");
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (HEAD)", "first\n"));
    assert_eq!(new, side("a.txt", "xalpha\n"));
}

#[gpui_kit::test]
fn an_untitled_tab_cannot_be_compared_with_head(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "memo")], 1)));
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        notice(&workspace, cx).as_deref(),
        Some("Cannot compare: the tab has not been saved")
    );
}

/// git が HEAD を読めなければ（`HEAD` にないファイル）、理由を知らせてタブは開かない
#[gpui_kit::test]
fn a_head_that_git_cannot_read_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    let message = notice(&workspace, cx).unwrap_or_default();
    assert!(
        message.starts_with("Cannot compare with HEAD: "),
        "{message}"
    );
}

/// HEAD の中身も、ファイルを開くときと同じく文字コードを判別し、改行を LF にそろえて比べる
#[gpui_kit::test]
fn head_contents_are_decoded_like_a_file(cx: &mut TestAppContext) {
    let committed = zz_core::encoding::encode(
        "日本語のテキスト\n二行目\n",
        TextEncoding::ShiftJis,
        &SaveLineEndings::Uniform(LineEnding::Crlf),
    )
    .expect("Shift_JIS can encode the text");
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "日本語のテキスト\n")
            .with_git_head("/w/a.txt", &committed),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithHead);
    let (old, _) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(
        old,
        versioned("a.txt", " (HEAD)", "日本語のテキスト\n二行目\n")
    );
}

/// 文字コードが分からない HEAD は、理由を知らせてタブを開かない
#[gpui_kit::test]
fn head_contents_in_an_unknown_encoding_are_reported(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_head("/w/a.txt", &[0x41, 0xFF, 0xFF, 0x41]),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        notice(&workspace, cx).as_deref(),
        Some("Cannot compare with HEAD: Unknown encoding")
    );
}

/// CSV のファイルを HEAD と比べると、変わったセルを丸ごと強調する（HEAD の中身も同じパスの CSV）
#[gpui_kit::test]
fn comparing_a_csv_file_with_head_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.csv", "id,name\n1,alike\n")
            .with_git_status("/w/a.csv", info("main", FileStatus::Modified))
            .with_git_head("/w/a.csv", b"id,name\n1,alice\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.csv");
    act(cx, CompareWithHead);
    assert_eq!(diff_highlights(&workspace, cx), ["alice", "alike"]);
}

/// HEAD も同じファイルの別の版なので、タブの言語で決める: 拡張子が `.txt` でも、タブの言語を CSV にしていればセルごと
#[gpui_kit::test]
fn comparing_a_tab_set_to_csv_with_head_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "id,name\n1,alike\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Modified))
            .with_git_head("/w/a.txt", b"id,name\n1,alice\n"),
    );
    let (workspace, cx) = open_window(cx, &host, None, csv_as_text());
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithHead);
    assert_eq!(diff_highlights(&workspace, cx), ["c", "k"]);
    act(cx, PreviousTab);
    set_language(&workspace, cx, "CSV");
    act(cx, CompareWithHead);
    assert_eq!(diff_highlights(&workspace, cx), ["alice", "alike"]);
}

// ---- クリップボード ----

/// クリップボードの改行（CRLF・CR）は LF にそろえて比べる（テキストは LF で持つので、そろえないと全行が違って見える）
#[gpui_kit::test]
fn comparing_with_the_clipboard_reads_its_text_with_lf_line_endings(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd\r\nx\ry");
    act(cx, CompareWithClipboard);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("Clipboard", "abd\nx\ny"));
    assert_eq!(new, side("abc", "abc"));
}

#[gpui_kit::test]
fn an_empty_clipboard_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        notice(&workspace, cx).as_deref(),
        Some("No text on the clipboard")
    );
}

// ---- ほかのタブ ----

/// パレットの「比べる」からほかのタブ（テキストのタブ）を選ぶと、そのタブの保存していない中身と比べる
#[gpui_kit::test]
fn comparing_with_another_tab_uses_its_unsaved_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, "first memo"), untitled(2, "second memo")],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, ToggleSearchEverywhere);
    input(cx, ">compare with tab");
    press(cx, "enter");
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("first memo", "first memo"));
    assert_eq!(new, side("second memo", "second memo"));
}

/// 比べる相手に並べるのは、選んでいるタブ以外の文書のタブ（差分のタブは並べない）
#[gpui_kit::test]
fn tabs_offered_for_comparison_are_the_other_documents(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, "first memo"), untitled(2, "second memo")],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(others(&workspace, cx), [(1, "first memo".to_string())]);
    set_clipboard(cx, "x");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    // 差分のタブを選んでいるときは、文書のタブがどれも相手になる
    assert_eq!(
        others(&workspace, cx),
        [
            (1, "first memo".to_string()),
            (2, "second memo".to_string())
        ]
    );
    act(cx, PreviousTab);
    act(cx, PreviousTab);
    assert_eq!(others(&workspace, cx), [(2, "second memo".to_string())]);
}

/// まだ作っていないタブと比べると、そのタブを（選ばずに）読み込んで作り、今の中身を変更前にする（選んでいるのは
/// テキストのタブ）
#[gpui_kit::test]
fn comparing_with_a_tab_not_yet_created_reads_it_first(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open(cx, &host, Some(session));
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!((&*old.text, &*new.text), ("beta\n", "alpha\n"));
}

// ---- 選んだファイル ----

/// 比べるファイルを 1 つだけ尋ね、選んだファイルを変更前にして比べる
#[gpui_kit::test]
fn comparing_with_a_chosen_file_asks_for_one_file(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithFile);
    assert!(cx.did_prompt_for_paths());
    let mut asked = None;
    cx.simulate_path_prompt_response(|options| {
        asked = Some((options.files, options.directories, options.multiple));
        Some(vec![PathBuf::from("/w/b.txt")])
    });
    cx.run_until_parked();
    // ファイルを 1 つ（フォルダは選ばせない）
    assert_eq!(asked, Some((true, false, false)));
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("b.txt", "beta\n"));
    assert_eq!(new, side("a.txt", "alpha\n"));
}

#[gpui_kit::test]
fn cancelling_the_file_dialog_compares_nothing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithFile);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(notices(&workspace, cx), Vec::<String>::new());
}

#[gpui_kit::test]
fn a_chosen_file_that_cannot_be_read_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithFile);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/w/missing.txt")]));
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    let message = notice(&workspace, cx).unwrap_or_default();
    assert!(
        message.starts_with("Cannot read /w/missing.txt: "),
        "{message}"
    );
}

// ---- 差分のタブ ----

/// 差分のタブを選んでいるときは、比べる操作は何もしない（比べるのは文書のタブ）
#[gpui_kit::test]
fn nothing_is_compared_while_a_diff_tab_is_selected(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    act(cx, CompareWithClipboard);
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(notices(&workspace, cx), Vec::<String>::new());
}

// ---- CSV / TSV どうしは、行の中の変わった所をセルごとに ----

const OLD_CSV: &str = "id,name,city\n1,alice,tokyo\n";
const NEW_CSV: &str = "id,name,city\n1,alike,tokyo\n";

/// 2 つのファイルを開き、`new`（選んでいるタブ）を `old` のタブと比べたときに強調する文字列
fn highlights_between_tabs(
    cx: &mut TestAppContext,
    (old, old_text): (&str, &str),
    (new, new_text): (&str, &str),
) -> Vec<String> {
    let host = Arc::new(
        MemoryHost::default()
            .with_file(old, old_text)
            .with_file(new, new_text),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, old);
    open_path(&workspace, cx, new);
    compare_with_tab(&workspace, cx, 2);
    diff_highlights(&workspace, cx)
}

/// CSV のタブどうしを比べると、変わったセルを丸ごと強調する
#[gpui_kit::test]
fn comparing_csv_tabs_highlights_whole_cells(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.csv", OLD_CSV), ("/w/new.csv", NEW_CSV)),
        ["alice", "alike"]
    );
}

/// 列を足した行は、足したセルと区切り文字だけを強調する（後ろのセルは強調しない）
#[gpui_kit::test]
fn comparing_csv_tabs_highlights_only_an_added_column(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(
            cx,
            ("/w/old.csv", "id,name,city\n1,alice,tokyo\n"),
            ("/w/new.csv", "id,name,age,city\n1,alice,30,tokyo\n"),
        ),
        ["age,", "30,"]
    );
}

/// TSV のタブどうしも、セル（タブ区切り）ごと
#[gpui_kit::test]
fn comparing_tsv_tabs_highlights_whole_cells(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(
            cx,
            ("/w/old.tsv", "id\tname\n1\talice\n"),
            ("/w/new.tsv", "id\tname\n1\talike\n"),
        ),
        ["alice", "alike"]
    );
}

/// ふつうのテキストどうしは、文字ごと（中身が CSV の形でも）
#[gpui_kit::test]
fn comparing_text_tabs_highlights_characters(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.txt", OLD_CSV), ("/w/new.txt", NEW_CSV)),
        ["c", "k"]
    );
}

/// 片方がふつうのテキストなら、文字ごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_a_text_tab_highlights_characters(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.txt", OLD_CSV), ("/w/new.csv", NEW_CSV)),
        ["c", "k"]
    );
}

/// 区切り文字が違う 2 つも、文字ごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_a_tsv_tab_highlights_characters(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.tsv", OLD_CSV), ("/w/new.csv", NEW_CSV)),
        ["c", "k"]
    );
}

/// 保存されているファイルとの比較: CSV のタブなら、相手も同じファイルなのでセルごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_its_saved_file_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", OLD_CSV));
    let (workspace, cx) = open_window(cx, &host, None, csv_as_text());
    open_path(&workspace, cx, "/w/a.csv");
    keys(cx, "ix<esc>");
    act(cx, CompareWithSaved);
    assert_eq!(diff_highlights(&workspace, cx), ["id", "xid"]);
}

/// 保存されているファイルとの比較は、同じファイルの別の版なので、タブの言語で決める:
/// 拡張子が `.txt` でも、タブの言語を CSV にしていればセルごと
#[gpui_kit::test]
fn comparing_a_tab_set_to_csv_with_its_saved_file_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", OLD_CSV));
    let (workspace, cx) = open_window(cx, &host, None, csv_as_text());
    open_path(&workspace, cx, "/w/a.txt");
    set_language(&workspace, cx, "CSV");
    keys(cx, "ix<esc>");
    act(cx, CompareWithSaved);
    assert_eq!(diff_highlights(&workspace, cx), ["id", "xid"]);
}

/// 逆に、`.csv` のタブの言語をふつうのテキストにしていれば、保存されているファイルとの比較も文字ごと
#[gpui_kit::test]
fn comparing_a_csv_file_set_to_plain_text_with_its_saved_file_highlights_characters(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", OLD_CSV));
    let (workspace, cx) = open_window(cx, &host, None, csv_as_text());
    open_path(&workspace, cx, "/w/a.csv");
    set_language(&workspace, cx, "Plain Text");
    keys(cx, "ix<esc>");
    act(cx, CompareWithSaved);
    assert_eq!(diff_highlights(&workspace, cx), ["x"]);
}

/// 選んだファイルとの比較: どちらも CSV ならセルごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_a_chosen_csv_file_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/old.csv", OLD_CSV)
            .with_file("/w/new.csv", NEW_CSV),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/new.csv");
    act(cx, CompareWithFile);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/w/old.csv")]));
    cx.run_until_parked();
    assert_eq!(diff_highlights(&workspace, cx), ["alice", "alike"]);
}

/// クリップボードには言語がないので、CSV のタブと比べても文字ごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_the_clipboard_highlights_characters(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/new.csv", NEW_CSV));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/new.csv");
    set_clipboard(cx, OLD_CSV);
    act(cx, CompareWithClipboard);
    assert_eq!(diff_highlights(&workspace, cx), ["c", "k"]);
}

// ---- ログ ----

/// 捕まえた行のうち、debug の `diff.` の行
fn diff_lines(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.level == log::Level::Debug && line.text.starts_with("diff."))
        .map(|line| line.text.clone())
        .collect()
}

/// 差分を開いたこと（変更前の種類と、行の中を比べる細かさ）と、計算し終えたこと（増えた行・減った行・変更の
/// まとまりの数・打ち切ったか）を debug の行に書く。名前と中身は書かない
#[gpui_kit::test]
fn opening_and_computing_a_diff_are_logged(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.csv", "id,name\n1,alice\n")
            .with_file("/w/b.txt", "beta\n")
            .with_git_head("/w/a.csv", b"id,name\n1,alike\n2,bob\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.csv");
    let saved = capture_log(|| {
        act(cx, CompareWithSaved);
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&saved),
        [
            "diff.opened old=saved granularity=cells",
            "diff.computed added=0 removed=0 hunks=0 partial_marks=false",
        ]
    );
    act(cx, PreviousTab);
    let head = capture_log(|| {
        act(cx, CompareWithHead);
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&head),
        [
            "diff.opened old=head granularity=cells",
            "diff.computed added=1 removed=2 hunks=1 partial_marks=false",
        ]
    );
    act(cx, PreviousTab);
    set_clipboard(cx, "x");
    let clipboard = capture_log(|| {
        act(cx, CompareWithClipboard);
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&clipboard).first().map(String::as_str),
        Some("diff.opened old=clipboard granularity=characters")
    );
    act(cx, PreviousTab);
    let file = capture_log(|| {
        act(cx, CompareWithFile);
        cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/w/b.txt")]));
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&file).first().map(String::as_str),
        Some("diff.opened old=file granularity=characters")
    );
    act(cx, PreviousTab);
    let tab = capture_log(|| compare_with_tab(&workspace, cx, 1));
    assert_eq!(
        diff_lines(&tab).first().map(String::as_str),
        Some("diff.opened old=tab granularity=characters")
    );
    for line in saved
        .iter()
        .chain(&head)
        .chain(&clipboard)
        .chain(&file)
        .chain(&tab)
    {
        if line.text.starts_with("diff.") {
            assert!(
                !["alice", "beta", "a.csv", "b.txt"]
                    .iter()
                    .any(|text| line.text.contains(text)),
                "{line:?}"
            );
        }
    }
}
