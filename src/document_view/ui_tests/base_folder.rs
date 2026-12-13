//! 基準のフォルダ: 相対パス（`:sav` `:r`）・外部コマンド・保存先を尋ねるダイアログが使うフォルダ。
//!
//! 今のファイルのフォルダ。無題のタブと、フォルダが消えていたときはホームフォルダ、ホームフォルダも
//! 決まっていなければ `/`。ホームフォルダは [`Host`](crate::host::Host) 越しに読むので、テストでは
//! [`MemoryHost`] に置いたものを使う（利用者の `$HOME` には左右されない）。`:sav ~/…` などの `~` も同じホームフォルダ。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{keys, message, open_in, open_untitled, path, text};
use crate::host::memory::MemoryHost;

const HOME: &str = "/home/u";

/// 名前を付けて保存のダイアログを開き、最初に見せたフォルダを返す（ダイアログはやめる）
fn save_dialog_folder(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> PathBuf {
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_as(window, cx)));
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
    let (view, cx) = open_in(cx, &host, "/w/sub/a.txt", |_| {});
    assert_eq!(save_dialog_folder(&view, cx), Path::new("/w/sub"));
}

#[gpui_kit::test]
fn the_save_dialog_starts_in_the_home_folder_for_an_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    assert_eq!(save_dialog_folder(&view, cx), Path::new(HOME));
}

/// ファイルのフォルダが消えていたら、`:pwd` と同じくホームフォルダから選ばせる
#[gpui_kit::test]
fn the_save_dialog_starts_in_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/sub/a.txt", "abc\n")
            .with_home(HOME),
    );
    let (view, cx) = open_in(cx, &host, "/w/sub/a.txt", |_| {});
    host.remove_file("/w/sub/a.txt");
    assert_eq!(save_dialog_folder(&view, cx), Path::new(HOME));
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("~/".to_string(), false));
}

/// ホームフォルダが決まっていなければ `/` を基準にする（`:pwd`・相対パス・ダイアログ）
#[gpui_kit::test]
fn without_a_home_folder_the_root_folder_is_the_base(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("/".to_string(), false));
    assert_eq!(save_dialog_folder(&view, cx), Path::new("/"));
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
    let (view, cx) = open_in(cx, &host, "/w/sub/a.txt", |_| {});
    keys(cx, ":r ~/notes/part.txt<enter>");
    assert_eq!(text(&view, cx), "abc\npart\n");
    keys(cx, ":sav ~/notes/b.txt<enter>");
    assert_eq!(
        host.bytes("/home/u/notes/b.txt"),
        Some(b"abc\npart\n".to_vec())
    );
    assert_eq!(path(&view, cx), Some(PathBuf::from("/home/u/notes/b.txt")));
}

/// ファイルのフォルダがホームフォルダの下なら、`:pwd` は `~/` から見せる
#[gpui_kit::test]
fn pwd_abbreviates_folders_under_the_home_folder(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/home/u/notes/a.txt", "abc\n")
            .with_home(HOME),
    );
    let (view, cx) = open_in(cx, &host, "/home/u/notes/a.txt", |_| {});
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("~/notes".to_string(), false));
}
