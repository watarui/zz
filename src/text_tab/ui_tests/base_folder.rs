//! 基準のフォルダ: 相対パス（`:e` `:sav` `:w ファイル` `:r`）・外部コマンド・保存先を尋ねるダイアログが使うフォルダ。
//!
//! 今のファイルのフォルダ。無題のタブと、フォルダが消えていたときはホームフォルダ、ホームフォルダも
//! 決まっていなければ `/`（文書の画面と同じ。どの入口も [`crate::host::base_directory`] で決める）。ホームフォルダは
//! [`Host`](crate::host::Host) 越しに読むので、テストでは [`MemoryHost`] に置いたものを使う（利用者の `$HOME` には
//! 左右されない）。`:sav ~/…` などの `~` も同じホームフォルダ。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::{open_path, untitled_session};
use crate::host::memory::MemoryHost;
use crate::test_support::keys;
use crate::workspace::Workspace;

const HOME: &str = "/home/u";

/// 外界 `host` の `path` をテキストのタブで開く
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
) -> (
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let (workspace, cx) = open_window(cx, host, None, text_pane_config());
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (workspace, tab, cx)
}

/// 外界 `host` で、中身 `text` の無題のテキストのタブを開く
fn open_untitled<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_window(cx, host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn path(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    tab.read_with(cx, |tab, _| tab.path().map(Path::to_path_buf))
}

/// `/w/sub/a.txt`（中身 `abc`）をテキストのタブで開き、フォルダごと消したところ
fn open_in_a_gone_folder(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    Entity<TextTab>,
    &mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/sub/a.txt", "abc\n")
            .with_home(HOME),
    );
    let (workspace, tab, cx) = open_in(cx, &host, "/w/sub/a.txt");
    host.remove_file("/w/sub/a.txt");
    (host, workspace, tab, cx)
}

/// 名前を付けて保存のダイアログを開き、最初に見せたフォルダを返す（ダイアログはやめる）
fn save_dialog_folder(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> PathBuf {
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save_as(window, cx)));
    // ダイアログは、基準のフォルダが届いてから出る
    cx.run_until_parked();
    let shown = Rc::new(RefCell::new(None));
    let record = shown.clone();
    cx.simulate_new_path_selection(move |folder| {
        *record.borrow_mut() = Some(folder.to_path_buf());
        None
    });
    cx.run_until_parked();
    shown.take().expect("the save dialog was opened")
}

#[gpui_kit::test]
fn the_save_dialog_starts_in_the_folder_of_the_file(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/sub/a.txt", "abc\n")
            .with_home(HOME),
    );
    let (_, tab, cx) = open_in(cx, &host, "/w/sub/a.txt");
    assert_eq!(save_dialog_folder(&tab, cx), Path::new("/w/sub"));
}

#[gpui_kit::test]
fn the_save_dialog_starts_in_the_home_folder_for_an_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    assert_eq!(save_dialog_folder(&tab, cx), Path::new(HOME));
}

/// ファイルのフォルダが消えていたら、ホームフォルダから選ばせる
#[gpui_kit::test]
fn the_save_dialog_starts_in_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_in_a_gone_folder(cx);
    assert_eq!(save_dialog_folder(&tab, cx), Path::new(HOME));
}

/// ホームフォルダが決まっていなければ `/` を基準にする（相対パス・ダイアログ）
#[gpui_kit::test]
fn without_a_home_folder_the_root_folder_is_the_base(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    assert_eq!(save_dialog_folder(&tab, cx), Path::new("/"));
    keys(cx, ":sav memo.txt<enter>");
    assert_eq!(host.bytes("/memo.txt"), Some(b"memo\n".to_vec()));
}

/// `:sav ~/…` `:r ~/…` の `~` はホームフォルダ（今のファイルのフォルダではない）
#[gpui_kit::test]
fn the_tilde_in_a_file_name_is_the_home_folder(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/sub/a.txt", "abc\n")
            .with_file("/home/u/notes/part.txt", "part\n")
            .with_home(HOME),
    );
    let (_, tab, cx) = open_in(cx, &host, "/w/sub/a.txt");
    keys(cx, ":r ~/notes/part.txt<enter>");
    assert_eq!(text(&tab, cx), "abc\npart\n");
    keys(cx, ":sav ~/notes/b.txt<enter>");
    assert_eq!(
        host.bytes("/home/u/notes/b.txt"),
        Some(b"abc\npart\n".to_vec())
    );
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/home/u/notes/b.txt")));
}

// ---- 相対パスの入口ごとに、フォルダが消えていたらホームフォルダから（`:r` と同じ） ----

#[gpui_kit::test]
fn save_as_a_relative_name_uses_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_in_a_gone_folder(cx);
    keys(cx, ":sav b.txt<enter>");
    assert_eq!(host.bytes("/home/u/b.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/home/u/b.txt")));
}

#[gpui_kit::test]
fn write_to_a_relative_name_uses_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_in_a_gone_folder(cx);
    keys(cx, ":w b.txt<enter>");
    assert_eq!(host.bytes("/home/u/b.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/sub/a.txt")));
}

#[gpui_kit::test]
fn editing_a_relative_name_uses_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let (host, workspace, _, cx) = open_in_a_gone_folder(cx);
    host.write_file("/home/u/b.txt", "home\n");
    keys(cx, ":e b.txt<enter>");
    let opened = selected_tab(&workspace, cx);
    assert_eq!(path(&opened, cx), Some(PathBuf::from("/home/u/b.txt")));
    assert_eq!(text(&opened, cx), "home\n");
}

#[gpui_kit::test]
fn reading_a_relative_name_uses_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_in_a_gone_folder(cx);
    host.write_file("/home/u/b.txt", "home\n");
    keys(cx, ":r b.txt<enter>");
    assert_eq!(text(&tab, cx), "abc\nhome\n");
}
