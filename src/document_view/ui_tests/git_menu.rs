//! ステータスバーの git の表示とメニュー。
//!
//! git の情報は本物の `git` コマンドで読む（[`crate::git::read`]）。画面を出さないテストの実行環境は、ほかの
//! スレッドからの起こし（プロセスの完了の知らせ）を許さないので、テストでは `git` を動かさず、情報をテストから渡す。
//! テストのファイルは記憶の中だけのフォルダ（`/w`）に置くので、開いたときの読み直しは、`git` がそこで動けずに
//! すぐ失敗する（情報なし）。

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::git::{Commit, FileStatus, GitInfo, Head};

use super::super::DocumentView;
use super::{open_in, open_scratch};
use crate::host::memory::MemoryHost;
use crate::workspace::CompareWithHead;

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

fn commit() -> Commit {
    Commit {
        hash: "abc1234".to_string(),
        author: "Alice".to_string(),
        when: "2 days ago".to_string(),
        subject: "Fix typo".to_string(),
    }
}

/// `/w/a.txt` を開く（git の情報はまだない）
fn open_file(cx: &mut TestAppContext) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    open_in(cx, &host, "/w/a.txt", |_| {})
}

fn set_git_info(view: &Entity<DocumentView>, cx: &mut VisualTestContext, info: GitInfo) {
    cx.update(|_, cx| view.update(cx, |view, cx| view.set_git_info(Some(info), cx)));
    cx.run_until_parked();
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

fn shows_git(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find("git").is_some()
    })
}

#[gpui_kit::test]
fn a_file_outside_a_repository_shows_no_git_status(cx: &mut TestAppContext) {
    let (_view, cx) = open_file(cx);
    assert!(!shows_git(cx));
}

#[gpui_kit::test]
fn a_scratchpad_shows_no_git_status(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_view, cx) = open_scratch(cx, &host, "memo\n");
    assert!(!shows_git(cx));
}

#[gpui_kit::test]
fn the_menu_shows_the_repository_branch_status_and_last_commit(cx: &mut TestAppContext) {
    let (view, cx) = open_file(cx);
    set_git_info(
        &view,
        cx,
        info(main_branch(), FileStatus::Modified, Some(commit())),
    );
    assert!(shows_git(cx));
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
    let (view, cx) = open_file(cx);
    let head = Head::Detached("abc1234".to_string());
    set_git_info(
        &view,
        cx,
        info(head, FileStatus::Unmodified, Some(commit())),
    );
    let menu = open_menu(cx);
    assert!(
        menu.contains(&"Commit: abc1234 (detached)".to_string()),
        "{menu:?}"
    );
}

/// まだ git に追加していないファイルは、最後のコミットがなく、HEAD と比べられない
#[gpui_kit::test]
fn an_untracked_file_cannot_be_compared_with_head(cx: &mut TestAppContext) {
    let (view, cx) = open_file(cx);
    set_git_info(&view, cx, info(main_branch(), FileStatus::Untracked, None));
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
    let (view, cx) = open_file(cx);
    set_git_info(&view, cx, info(main_branch(), FileStatus::Staged, None));
    open_menu(cx);
    assert!(!can_compare(cx));
}

/// 「Compare with HEAD」はウインドウ（Workspace）が受けて差分を開く。ここでは送られたことを確かめる
#[gpui_kit::test]
fn compare_with_head_in_the_menu_is_sent_to_the_window(cx: &mut TestAppContext) {
    let (view, cx) = open_file(cx);
    set_git_info(
        &view,
        cx,
        info(main_branch(), FileStatus::Modified, Some(commit())),
    );
    let asked = Rc::new(Cell::new(0));
    let counter = asked.clone();
    cx.update(|_, cx| {
        cx.on_action(move |_: &CompareWithHead, _| counter.set(counter.get() + 1));
    });
    open_menu(cx);
    cx.update(|window, cx| {
        let item = window
            .within("popup-menu")
            .find_by_label("Compare with HEAD");
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
    assert_eq!(asked.get(), 1);
}
