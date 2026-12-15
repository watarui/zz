//! git: ステータスバーの git の表示とメニュー、読み直す時（開いた・保存した・タブに戻った・ウインドウに戻った）と、
//! メニューの「Compare with HEAD」。
//!
//! git の情報は [`Host`](crate::host::Host) 越しに読む。テストでは `git` を動かさず、[`MemoryHost`] に置いた
//! 情報（`with_git_status`）と HEAD の中身（`with_git_head`）を返す（置いていないファイルはリポジトリの外）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::DiffInput;
use zz_core::app::tab_title::SideTitle;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};

use super::super::testing::{open_window, text_pane_config};
use super::{open_path, open_text};
use crate::actions::{PreviousTab, Save};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys};
use crate::workspace::Workspace;

fn info(head: Head, file: FileStatus, last_commit: Option<Commit>) -> GitInfo {
    GitInfo {
        root: PathBuf::from("/w"),
        head,
        file,
        last_commit,
    }
}

fn main_branch() -> Head {
    Head::Branch("main".to_string())
}

fn branch(name: &str) -> Head {
    Head::Branch(name.to_string())
}

fn commit() -> Commit {
    Commit {
        hash: "abc1234".to_string(),
        author: "Alice".to_string(),
        when: "2 days ago".to_string(),
        subject: "Fix typo".to_string(),
    }
}

/// `/w/a.txt` をテキストのタブで開き、git の情報を読み終えるまで待つ（`info` が `None` ならリポジトリの外）
fn open_file(
    cx: &mut TestAppContext,
    info: Option<GitInfo>,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = MemoryHost::default().with_file("/w/a.txt", "abc\n");
    let host = Arc::new(match info {
        Some(info) => host.with_git_status("/w/a.txt", info),
        None => host,
    });
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    (workspace, cx)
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

/// ステータスバーの git の表示を押してメニューを開き、項目（見出しを含む）を上から順に返す
fn open_menu(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| window.click("git", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .within("popup-menu")
            .elements()
            .iter()
            .filter_map(|element| element.label().map(str::to_string))
            .collect()
    })
}

/// 開いているメニューの「Compare with HEAD」を選べるか（選べない項目にだけ印が付く）
fn can_compare(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| {
        let item = window
            .within("popup-menu")
            .find_by_label("Compare with HEAD");
        item.disabled() != Some(true)
    })
}

// ---- 表示とメニュー ----

#[gpui_kit::test]
fn a_file_outside_a_repository_shows_no_git_status(cx: &mut TestAppContext) {
    let (_workspace, cx) = open_file(cx, None);
    assert_eq!(git_label(cx), None);
}

#[gpui_kit::test]
fn an_untitled_tab_shows_no_git_status(cx: &mut TestAppContext) {
    let (_workspace, _tab, cx) = open_text(cx, "memo\n");
    assert_eq!(git_label(cx), None);
}

/// リポジトリの中のファイルには、ステータスバーにブランチ名を出す。リポジトリの外のファイルには出さない
#[gpui_kit::test]
fn the_status_bar_shows_the_branch_of_a_file_in_a_repository(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status(
                "/w/a.txt",
                info(main_branch(), FileStatus::Unmodified, Some(commit())),
            )
            .with_file("/x/b.txt", "beta\n"),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(git_label(cx).as_deref(), Some("main"));
    open_path(&workspace, cx, "/x/b.txt");
    assert_eq!(git_label(cx), None);
}

#[gpui_kit::test]
fn the_menu_shows_the_repository_branch_status_and_last_commit(cx: &mut TestAppContext) {
    let (_workspace, cx) = open_file(
        cx,
        Some(info(main_branch(), FileStatus::Modified, Some(commit()))),
    );
    assert_eq!(git_label(cx).as_deref(), Some("main"));
    assert_eq!(
        open_menu(cx),
        [
            "Repository: /w",
            "Branch: main",
            "This file: Modified",
            "Last commit: abc1234 Fix typo",
            "Alice · 2 days ago",
            "Compare with HEAD",
        ]
    );
    assert!(can_compare(cx));
}

#[gpui_kit::test]
fn a_detached_head_shows_the_commit_instead_of_a_branch(cx: &mut TestAppContext) {
    let head = Head::Detached("abc1234".to_string());
    let (_workspace, cx) = open_file(cx, Some(info(head, FileStatus::Unmodified, Some(commit()))));
    let menu = open_menu(cx);
    assert!(
        menu.contains(&"Commit: abc1234 (detached)".to_string()),
        "{menu:?}"
    );
}

/// まだ git に追加していないファイルは、最後のコミットがなく、HEAD と比べられない
#[gpui_kit::test]
fn an_untracked_file_cannot_be_compared_with_head(cx: &mut TestAppContext) {
    let (_workspace, cx) = open_file(cx, Some(info(main_branch(), FileStatus::Untracked, None)));
    assert_eq!(
        open_menu(cx),
        [
            "Repository: /w",
            "Branch: main",
            "This file: Untracked",
            "Compare with HEAD",
        ]
    );
    assert!(!can_compare(cx));
}

/// `git add` しただけのファイルはステージ済みだが、まだどのコミットにもないので HEAD と比べられない
#[gpui_kit::test]
fn a_newly_added_file_cannot_be_compared_with_head(cx: &mut TestAppContext) {
    let (_workspace, cx) = open_file(cx, Some(info(main_branch(), FileStatus::Staged, None)));
    open_menu(cx);
    assert!(!can_compare(cx));
}

/// メニューの「Compare with HEAD」から、差分のタブが開く（メニュー → ウインドウ → git）
#[gpui_kit::test]
fn compare_with_head_in_the_git_menu_opens_the_diff(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status(
                "/w/a.txt",
                info(main_branch(), FileStatus::Unmodified, Some(commit())),
            )
            .with_git_head("/w/a.txt", b"first\n"),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    open_menu(cx);
    cx.update(|window, cx| {
        let item = window
            .within("popup-menu")
            .find_by_label("Compare with HEAD");
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        workspace.read_with(cx, |workspace, _| workspace.tab_ids()),
        [1, 2, 3]
    );
    let view = workspace
        .read_with(cx, |workspace, _| workspace.selected_diff().cloned())
        .expect("the diff tab is selected");
    let (old, new) = view.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    });
    assert_eq!(
        old,
        DiffInput {
            title: SideTitle::versioned("a.txt", " (HEAD)"),
            text: "first\n".into(),
        }
    );
    assert_eq!(
        new,
        DiffInput {
            title: "a.txt".into(),
            text: "alpha\n".into(),
        }
    );
}

// ---- 読み直す時 ----

/// 保存すると読み直す（ほかのところでブランチを替えた・リポジトリから外した）
#[gpui_kit::test]
fn saving_reads_the_git_status_again(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status(
                "/w/a.txt",
                info(main_branch(), FileStatus::Unmodified, Some(commit())),
            ),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    host.set_git_status(
        "/w/a.txt",
        Some(info(branch("topic"), FileStatus::Modified, Some(commit()))),
    );
    assert_eq!(
        git_label(cx).as_deref(),
        Some("main"),
        "読み直すまでは前の情報"
    );
    keys(cx, "ix<esc>");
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
            .with_git_status(
                "/w/a.txt",
                info(main_branch(), FileStatus::Modified, Some(commit())),
            )
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    host.set_git_status(
        "/w/a.txt",
        Some(info(
            branch("topic"),
            FileStatus::Unmodified,
            Some(commit()),
        )),
    );
    act(cx, PreviousTab);
    assert_eq!(git_label(cx).as_deref(), Some("topic"));
}

/// ウインドウにフォーカスが戻ると読み直す（ほかのアプリでブランチを替えたかもしれない）
#[gpui_kit::test]
fn returning_to_the_window_reads_the_git_status_again(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_git_status(
                "/w/a.txt",
                info(main_branch(), FileStatus::Unmodified, Some(commit())),
            ),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    cx.deactivate_window();
    cx.run_until_parked();
    host.set_git_status(
        "/w/a.txt",
        Some(info(
            branch("topic"),
            FileStatus::Unmodified,
            Some(commit()),
        )),
    );
    assert_eq!(git_label(cx).as_deref(), Some("main"));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(git_label(cx).as_deref(), Some("topic"));
}
