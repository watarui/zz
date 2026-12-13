//! あるファイルのレーンを止めたまま（応答しないファイルシステムの代わり: [`MemoryHost::hold_lane`]）、ほかの操作が
//! 進むことを、入口ごとに確かめる。
//!
//! 止めたファイルの仕事を待つのは、そのファイルのタブだけ。ほかのファイルを開く・打つ・パレットを開くのは待たない。
//! `MemoryHost` は止まらないので、画面のスレッドでブロックしないことそのものは、ここでは確かめない（`Host` に同期の
//! 入口がないことと clippy で守る）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::FileWork;

use super::{
    act, file, input, open_path, open_with, palette_open, press, selected, selected_document_text,
    selected_path, session, tab_ids, with_vim,
};
use crate::actions::{SelectTab1, SelectTab2, SelectTab3, ToggleCommandPalette};
use crate::host::JobKind;
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

fn host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    )
}

/// 選んでいるタブの、裏のスレッドでしている読み書き
fn selected_file_work(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<FileWork> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).file_work())
    })
}

/// 止めた `a.txt` を開いている間も、`b.txt` を開いて打て、パレットも開ける。`a.txt` のタブは読み込み中のまま。
/// 離すと `a.txt` の中身が入る
#[gpui_kit::test]
fn opening_a_file_on_a_held_lane_leaves_other_files_working(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));

    open_path(&workspace, cx, "/w/b.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("def\n")
    );
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );
    act(cx, ToggleCommandPalette);
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));

    act(cx, SelectTab2);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe]);

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    assert_eq!(selected_file_work(&workspace, cx), None);
}

/// 別の名前（シンボリックリンク）で、開いているファイルを開くと、パスを解いた結果を見て、読み込み中のタブを閉じて
/// 元のタブを選ぶ。読む仕事は頼まない（同じファイルを読んでから捨てない）
#[gpui_kit::test]
fn opening_a_file_by_another_name_selects_its_tab_without_reading(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
    host.hold_lane("/w/link.txt");
    open_path(&workspace, cx, "/w/link.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3, 4]);
    assert_eq!(host.queued("/w/link.txt"), [JobKind::Probe]);

    assert!(host.release_next("/w/link.txt"));
    cx.run_until_parked();
    assert_eq!(host.queued("/w/link.txt"), Vec::<JobKind>::new());
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
}

/// 一度解いた別の名前は、次からはファイルシステムに触らずに元のタブを選ぶ（解く仕事も頼まない）
#[gpui_kit::test]
fn a_name_resolved_once_selects_its_tab_without_asking_again(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/link.txt");
    open_path(&workspace, cx, "/w/b.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
    host.hold_lane("/w/link.txt");
    open_path(&workspace, cx, "/w/link.txt");
    assert_eq!(host.queued("/w/link.txt"), Vec::<JobKind>::new());
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
    assert_eq!(selected(&workspace, cx), 2);
}

/// 止めた `a.txt` の戻したタブを読んでいる間も、ほかの戻したタブを選んで打てる。離すと `a.txt` の中身が入る
#[gpui_kit::test]
fn reading_a_restored_tab_on_a_held_lane_leaves_other_tabs_working(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/a.txt");
    let restored = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(restored), with_vim());
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));

    act(cx, SelectTab2);
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );

    act(cx, SelectTab1);
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
}

/// タブに戻ったときの確かめ（ディスクの印）が止まっていても、画面は待たずに打て、ほかのタブも使える。離すと、
/// ほかで書き換えられた中身を読み直す
#[gpui_kit::test]
fn checking_a_file_on_a_held_lane_leaves_the_window_working(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    act(cx, SelectTab2);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    act(cx, SelectTab3);
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );

    act(cx, SelectTab2);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
}
