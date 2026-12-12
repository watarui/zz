//! git で管理されているファイルを読み取り専用で開く設定（`files.read_only_tracked`）。
//!
//! git の状態は [`MemoryHost`] に置いたものを、開いたときに裏で読む（置いていないファイルはリポジトリの外）。
//! 届く前に打った文字の扱いなど、決め方そのものは Core の付帯情報のテスト。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Access, GIT_WAIT_LIMIT};
use zz_core::config::AppConfig;
use zz_core::git::{FileStatus, GitInfo, Head};

use super::super::DocumentView;
use super::{message, open_in, text, text_cursor, without_vim};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, summary};

/// 開いたときの知らせ
const OPENED: &str = "Opened read-only: the file is tracked by git";

/// git の状態が届く前に編集しようとしたときの知らせ
const CHECKING: &str = "Checking the git status";

fn read_only_tracked(config: &mut AppConfig) {
    config.files.read_only_tracked = true;
}

/// `/w/a.txt` を git の状態 `file`（`None` ならリポジトリの外）にして開き、git の状態を読み終えるまで待つ
fn open_file(
    cx: &mut TestAppContext,
    file: Option<FileStatus>,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let host = host_with(file);
    let (view, cx) = open_in(cx, &host, "/w/a.txt", configure);
    cx.run_until_parked();
    (view, cx)
}

/// `/w/a.txt` を git の状態 `file`（`None` ならリポジトリの外）にして置いたホスト
fn host_with(file: Option<FileStatus>) -> Arc<MemoryHost> {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    if let Some(file) = file {
        let info = GitInfo {
            root: PathBuf::from("/w"),
            head: Head::Branch("main".to_string()),
            file,
            last_commit: None,
        };
        host.set_git_status("/w/a.txt", Some(info));
    }
    host
}

/// 設定を ON にして、管理されている `/w/a.txt` を、git の状態を届けずに開く
fn open_waiting_for_git(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let host = host_with(Some(FileStatus::Unmodified));
    host.hold_git_status();
    let (view, cx) = open_in(cx, &host, "/w/a.txt", read_only_tracked);
    cx.run_until_parked();
    (host, view, cx)
}

fn access(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Access {
    view.read_with(cx, |view, _| view.document.access())
}

/// 設定が ON なら、管理されているファイルは読み取り専用で開き、そう知らせる。読み取り専用を解けば編集できる
#[gpui_kit::test]
fn tracked_files_open_read_only_until_made_editable(cx: &mut TestAppContext) {
    let (view, cx) = open_file(cx, Some(FileStatus::Unmodified), read_only_tracked);
    assert_eq!(
        access(&view, cx),
        Access::ReadOnly,
        "{}",
        summary(&view, cx)
    );
    assert_eq!(message(&view, cx), (OPENED.to_string(), false));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc\n", "{}", summary(&view, cx));
    act(cx, ToggleReadOnly);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\n", "{}", summary(&view, cx));
}

/// 解いたあとでタブを選び直して git の状態を読み直しても、読み取り専用に戻さない
#[gpui_kit::test]
fn tabs_made_editable_stay_editable_when_git_is_read_again(cx: &mut TestAppContext) {
    let (view, cx) = open_file(cx, Some(FileStatus::Modified), read_only_tracked);
    act(cx, ToggleReadOnly);
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        access(&view, cx),
        Access::Editable,
        "{}",
        summary(&view, cx)
    );
}

/// 追加前・無視されている・リポジトリの外のファイルは編集できる。設定が OFF（既定）なら管理されていても
#[gpui_kit::test]
fn other_files_and_the_default_setting_stay_editable(cx: &mut TestAppContext) {
    for file in [Some(FileStatus::Untracked), Some(FileStatus::Ignored), None] {
        let (view, cx) = open_file(cx, file, read_only_tracked);
        assert_eq!(access(&view, cx), Access::Editable, "{file:?}");
        keys(cx, "x");
        assert_eq!(text(&view, cx), "bc\n", "{file:?}");
    }
    let (view, cx) = open_file(cx, Some(FileStatus::Unmodified), |_| {});
    assert_eq!(access(&view, cx), Access::Editable);
}

/// Vim を使わないときも、打った文字は入らない
#[gpui_kit::test]
fn typing_without_vim_is_blocked_in_a_tracked_file(cx: &mut TestAppContext) {
    let (view, cx) = open_file(cx, Some(FileStatus::Unmodified), |config| {
        read_only_tracked(config);
        without_vim(config);
    });
    keys(cx, "xyz<enter>");
    assert_eq!(text(&view, cx), "abc\n", "{}", summary(&view, cx));
    assert_eq!(access(&view, cx), Access::ReadOnly);
}

/// git の状態が届く前は、打った文字を捨てて「確かめている」と知らせる。カーソルは動く。届いて管理されていれば、
/// 読み取り専用にして知らせる
#[gpui_kit::test]
fn edits_before_the_git_status_arrives_are_dropped(cx: &mut TestAppContext) {
    let (host, view, cx) = open_waiting_for_git(cx);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc\n", "{}", summary(&view, cx));
    assert_eq!(message(&view, cx), (CHECKING.to_string(), true));
    keys(cx, "l");
    assert_eq!(text_cursor(&view, cx), 1);
    assert!(host.release_git_status() > 0);
    cx.run_until_parked();
    assert_eq!(access(&view, cx), Access::ReadOnly);
    assert_eq!(message(&view, cx), (OPENED.to_string(), false));
}

/// 上限（2 秒）を過ぎても届かなければ編集できる。そのあとで管理されていると届いたら、打った文字は残したまま
/// 読み取り専用にする
#[gpui_kit::test]
fn edits_go_through_after_the_git_wait_limit(cx: &mut TestAppContext) {
    let (host, view, cx) = open_waiting_for_git(cx);
    cx.executor().advance_clock(GIT_WAIT_LIMIT);
    cx.run_until_parked();
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\n", "{}", summary(&view, cx));
    assert!(host.release_git_status() > 0);
    cx.run_until_parked();
    assert_eq!(access(&view, cx), Access::ReadOnly);
    assert_eq!(text(&view, cx), "bc\n");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// Vim を使わないときも、git の状態が届く前に打った文字は入らない
#[gpui_kit::test]
fn typing_without_vim_waits_for_the_git_status(cx: &mut TestAppContext) {
    let host = host_with(Some(FileStatus::Unmodified));
    host.hold_git_status();
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |config| {
        read_only_tracked(config);
        without_vim(config);
    });
    cx.run_until_parked();
    keys(cx, "xyz");
    assert_eq!(text(&view, cx), "abc\n", "{}", summary(&view, cx));
    assert_eq!(message(&view, cx), (CHECKING.to_string(), true));
}
