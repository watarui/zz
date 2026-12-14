//! git: ステータスバーの git の表示と、HEAD との比較を、ウインドウで確かめる。
//!
//! git は [`Host`](crate::host::Host) 越しに動かす。テストでは `git` を動かさず、[`MemoryHost`] に置いた
//! 情報（`with_git_status`）と `HEAD` の中身（`with_git_head`）を返す。メニューの中身そのものは
//! `document_view` の `ui_tests::git_menu` にある。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::DiffInput;
use zz_core::app::tab_title::SideTitle;
use zz_core::encoding::{LineEnding, SaveLineEndings, TextEncoding};
use zz_core::git::{Commit, FileStatus, GitInfo, Head};

use super::{
    act, input, last_notice, open, open_path, open_with, select_tab, selected, selected_diff,
    tab_ids, without_vim,
};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;
use crate::workspace::actions::{CompareWithHead, Save};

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

/// ステータスバーの git の表示（ブランチ名）。出ていなければ `None`
fn git_label(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .try_find("git")
            .map(|button| button.label().unwrap_or_default().to_string())
    })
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

// ---- ステータスバーの git の表示 ----

#[gpui_kit::test]
fn the_status_bar_shows_the_branch_of_a_file_in_a_repository(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Unmodified))
            .with_file("/x/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(git_label(cx).as_deref(), Some("main"));
    // リポジトリの外のファイルには出さない
    open_path(&workspace, cx, "/x/b.txt");
    assert_eq!(git_label(cx), None);
}

/// 保存すると読み直す（ほかのところでブランチを替えた・リポジトリから外した）
#[gpui_kit::test]
fn saving_reads_the_git_status_again(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Unmodified)),
    );
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.set_git_status("/w/a.txt", Some(info("topic", FileStatus::Modified)));
    assert_eq!(
        git_label(cx).as_deref(),
        Some("main"),
        "読み直すまでは前の情報"
    );
    input(cx, "x");
    act(cx, Save);
    assert_eq!(git_label(cx).as_deref(), Some("topic"));
    host.set_git_status("/w/a.txt", None);
    act(cx, Save);
    assert_eq!(git_label(cx), None);
}

/// タブを選び直すと読み直す（ほかのところでコミットしたかもしれない）
#[gpui_kit::test]
fn returning_to_a_tab_reads_the_git_status_again(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Modified))
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    host.set_git_status("/w/a.txt", Some(info("topic", FileStatus::Unmodified)));
    select_tab(&workspace, cx, 2);
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(git_label(cx).as_deref(), Some("topic"));
}

// ---- HEAD との比較 ----

#[gpui_kit::test]
fn comparing_with_head_opens_the_committed_text_in_a_new_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Modified))
            .with_git_head("/w/a.txt", b"first\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 3);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (HEAD)", "first\n"));
    assert_eq!(new, side("a.txt", "xalpha\n"));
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
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.csv");
    act(cx, CompareWithHead);
    cx.run_until_parked();
    assert_eq!(super::diff_highlights(&workspace, cx), ["alice", "alike"]);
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
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithHead);
    cx.run_until_parked();
    assert_eq!(super::diff_highlights(&workspace, cx), ["c", "k"]);
    select_tab(&workspace, cx, 2);
    super::set_language(&workspace, cx, "CSV");
    act(cx, CompareWithHead);
    cx.run_until_parked();
    assert_eq!(super::diff_highlights(&workspace, cx), ["alice", "alike"]);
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

/// 文字コードを指定して開き直したタブを HEAD と比べるときは、HEAD の中身もタブの文字コードで読む（判別し直すと
/// 別の文字コードに読み違える）
#[gpui_kit::test]
fn head_contents_are_read_in_the_encoding_the_tab_was_reopened_with(cx: &mut TestAppContext) {
    // EUC-JP の「あい」と判別されるが、Shift_JIS の半角カナ「､｢､､」でもある
    let bytes = [0xA4, 0xA2, 0xA4, 0xA4, b'\n'];
    let host = Arc::new(
        MemoryHost::default()
            .with_bytes("/w/a.txt", &bytes)
            .with_git_head("/w/a.txt", &bytes),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    let view = workspace
        .read_with(cx, |workspace, _| workspace.selected_document().cloned())
        .expect("a document tab");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(
                crate::document_view::FileOp::Reopen(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    act(cx, CompareWithHead);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(new, side("a.txt", "､｢､､\n"));
    assert_eq!(old, versioned("a.txt", " (HEAD)", "､｢､､\n"));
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
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot compare with HEAD: Unknown encoding")
    );
}

/// ステータスバーの git のメニューの「Compare with HEAD」から、差分のタブが開く（メニュー → ウインドウ → git）
#[gpui_kit::test]
fn compare_with_head_in_the_git_menu_opens_the_diff(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status("/w/a.txt", info("main", FileStatus::Unmodified))
            .with_git_head("/w/a.txt", b"first\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    cx.update(|window, cx| window.click("git", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let item = window
            .within("popup-menu")
            .find_by_label("Compare with HEAD");
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (HEAD)", "first\n"));
    assert_eq!(new, side("a.txt", "alpha\n"));
}
