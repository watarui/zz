//! あるファイルのレーンを止めたまま（応答しないファイルシステムの代わり: [`MemoryHost::hold_lane`]）、ほかの操作が
//! 進むことを、入口ごとに確かめる。
//!
//! 止めたファイルの仕事を待つのは、そのファイルのタブだけ。ほかのファイルを開く・打つ・パレットを開くのは待たない。
//! `MemoryHost` は止まらないので、画面のスレッドでブロックしないことそのものは、ここでは確かめない（`Host` に同期の
//! 入口がないことと clippy で守る）。
//!
//! まだ読んでいるもの（[`Workspace::still_reading`]。シナリオの再生が、最初の手順の前に読み終えるのを待つ）も、
//! 読み込み中を作る入口ごとにここで確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::FileWork;
use zz_core::cli::Launch;
use zz_core::encoding::FileMode;

use super::{
    act, file, input, last_notice, open_arguments, open_launched, open_path, open_with,
    palette_open, press, select_tab, selected, selected_diff, selected_document_text,
    selected_path, session, tab_ids, with_vim,
};
use crate::actions::{CloseTab, GoToFile, NewTab, ToggleSearchEverywhere};
use crate::document_view::FileOp;
use crate::host::JobKind;
use crate::host::memory::MemoryHost;
use crate::workspace::{StillReading, Workspace};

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
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));

    select_tab(&workspace, cx, 2);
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

    select_tab(&workspace, cx, 2);
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );

    select_tab(&workspace, cx, 1);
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
    select_tab(&workspace, cx, 2);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    select_tab(&workspace, cx, 3);
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );

    select_tab(&workspace, cx, 2);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
}

/// 止めた `a.txt` を保存している間も、`a.txt` のタブで打て、`b.txt` を開いて打って保存できる。`a.txt` は保存中の
/// まま（ファイルは前のまま）。離すと書き終え、書いている間に打ったものは保存していない変更のまま残る
#[gpui_kit::test]
fn saving_a_file_on_a_held_lane_leaves_other_tabs_working(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    press(cx, ":");
    input(cx, "w");
    press(cx, "enter");
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Writing));
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("c\n")
    );

    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    press(cx, ":");
    input(cx, "w");
    press(cx, "enter");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    assert!(host.queued("/w/a.txt").contains(&JobKind::Save));

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    select_tab(&workspace, cx, 2);
    assert_eq!(selected_file_work(&workspace, cx), None);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("c\n")
    );
    let unsaved = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).has_unsaved_changes())
    });
    assert!(unsaved);
}

/// 自分のファイル（`a.txt`）のレーンが止まっていても、`:w 別の名前` は待たずに書く。保存先が自分のファイルかは、
/// 自分のファイルを解いたパスの表の値（読んだときに覚えた）と、保存先を調べる仕事の結果で比べる（自分のファイルを
/// 調べる仕事は、止まっている自分のレーンに並べない）
#[gpui_kit::test]
fn writing_a_copy_does_not_wait_for_the_lane_of_its_own_file(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    press(cx, ":");
    input(cx, "w /w/copy.txt");
    press(cx, "enter");
    assert_eq!(host.bytes("/w/copy.txt").as_deref(), Some(&b"abc\n"[..]));
    // 自分のレーンに並ぶのは、タブに戻ったときの確かめ（ディスクの印）だけ
    assert!(
        !host.queued("/w/a.txt").contains(&JobKind::Probe),
        "{:?}",
        host.queued("/w/a.txt")
    );
    assert_eq!(selected_file_work(&workspace, cx), None);
}

/// 自分のファイルのレーンが止まっていても、シンボリックリンク越しに自分のファイルを指す `:w 名前` は、待たずに
/// 自分のファイルと分かり、`:w` と同じ段取りで書き始める（自分のレーンに調べる仕事を並べない）
#[gpui_kit::test]
fn writing_to_a_link_to_its_own_file_is_told_without_waiting_for_its_lane(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    press(cx, ":");
    input(cx, "w /w/link.txt");
    press(cx, "enter");
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Writing));
    let queued = host.queued("/w/a.txt");
    assert!(queued.contains(&JobKind::Save), "{queued:?}");
    assert!(!queued.contains(&JobKind::Probe), "{queued:?}");
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(selected_file_work(&workspace, cx), None);
}

/// 選んでいるタブのステータスバーに出ている知らせ
fn document_notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).notice_text().map(str::to_string))
    })
}

/// Vim の `:` のコマンドを打って実行する
fn ex(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

/// `:sav` は、新しい名前のレーンが止まっている間は何も起こさない（タブの名前も変えず、書かない）。その間もほかの
/// タブで打てる。離すと保存して、そのファイルのタブにする
#[gpui_kit::test]
fn save_as_on_a_held_lane_waits_and_leaves_other_tabs_working(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    select_tab(&workspace, cx, 2);
    host.hold_lane("/w/new.txt");
    ex(cx, "sav new.txt");
    assert_eq!(host.queued("/w/new.txt"), [JobKind::Probe]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(host.bytes("/w/new.txt"), None);

    select_tab(&workspace, cx, 3);
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );

    select_tab(&workspace, cx, 2);
    host.release_lane("/w/new.txt");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/new.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
}

/// 相対パスの名前は、基準のフォルダ（今のファイルのフォルダ）があるかを調べてから決める: そのレーンが止まっている
/// 間は、`:sav` も待つ。絶対パスの名前は基準のフォルダを調べないので、`:w ファイル` はすぐ書く
#[gpui_kit::test]
fn a_relative_name_waits_for_the_base_folder_but_an_absolute_one_does_not(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w");
    ex(cx, "sav new.txt");
    assert_eq!(host.queued("/w"), [JobKind::Probe]);
    assert_eq!(host.queued("/w/new.txt"), Vec::<JobKind>::new());
    ex(cx, "w /w/copy.txt");
    assert_eq!(host.bytes("/w/copy.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(host.bytes("/w/new.txt"), None);

    host.release_lane("/w");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/new.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
}

/// `:r ファイル` は、読むファイルのレーンが止まっている間は何も差し込まず、その間も打てる。離すと差し込む
#[gpui_kit::test]
fn reading_a_file_into_the_text_waits_on_its_lane(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/b.txt");
    ex(cx, "r b.txt");
    assert_eq!(host.queued("/w/b.txt"), [JobKind::Read]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    act(cx, NewTab);
    input(cx, "imemo");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("memo")
    );

    select_tab(&workspace, cx, 2);
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\ndef\n")
    );
}

/// `:r ファイル` を待っている間に、差し込む所より前のテキストが変わったら、届いても差し込まずに知らせる
/// （`:r !コマンド` と同じ）
#[gpui_kit::test]
fn a_file_read_after_the_text_moved_is_not_inserted(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/b.txt");
    ex(cx, "r b.txt");
    input(cx, "O");
    input(cx, "new line");
    press(cx, "escape");
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("new line\nabc\n")
    );
    assert_eq!(
        document_notice(&workspace, cx).as_deref(),
        Some("The text changed while waiting, so the result was not applied")
    );
}

/// アクセス権のメニューは、ファイルのレーンが止まっている間は何も変えず、その間も打てる。離すと変えて知らせる
#[gpui_kit::test]
fn changing_permissions_on_a_held_lane_waits_for_its_answer(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    cx.update(|window, cx| {
        let view = workspace
            .read(cx)
            .selected_document()
            .cloned()
            .expect("a document is selected");
        view.update(cx, |view, cx| {
            view.file_op(FileOp::SetMode(FileMode::from_bits(0o600)), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(host.queued("/w/a.txt"), [JobKind::SetMode]);
    assert_eq!(
        host.file_mode(Path::new("/w/a.txt")).ok(),
        Some(FileMode::from_bits(0o644))
    );
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(
        host.file_mode(Path::new("/w/a.txt")).ok(),
        Some(FileMode::from_bits(0o600))
    );
    assert_eq!(
        document_notice(&workspace, cx).as_deref(),
        Some("Permissions set to 600 (-rw-------)")
    );
}

/// 同じフォルダのファイルを並べる仕事と、候補の中身を読む仕事を見るための、3 つのファイル
fn three_files() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/abc.txt", "abc\n")
            .with_file("/w/b.txt", "def\n")
            .with_file("/w/c.txt", "ghi\n"),
    )
}

/// 開いているパレットの行の文字（並べる順）
fn palette_rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map_or_else(Vec::new, |open| open.view.read(cx).marked_rows())
    })
}

/// 開いているファイルの検索のプレビューに出している文字
fn preview(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.palette.as_ref()?.view.read(cx).preview_text(cx)
    })
}

/// 同じフォルダのレーンが止まっていても、すべてを検索もファイルの検索も開き、ファイルの検索はタブの候補を出す。
/// 同じフォルダのファイルの候補は、離してから後ろに足す
#[gpui_kit::test]
fn go_to_file_on_a_held_folder_shows_the_tabs_and_adds_the_folder_later(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/abc.txt");
    host.hold_lane("/w");
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    act(cx, GoToFile);
    assert!(palette_open(&workspace, cx));
    assert_eq!(host.queued("/w"), [JobKind::List]);
    let tabs = palette_rows(&workspace, cx);
    assert!(tabs.contains(&"abc.txt | /w/".to_string()), "{tabs:?}");
    assert!(!tabs.iter().any(|row| row.starts_with("b.txt")), "{tabs:?}");

    host.release_lane("/w");
    cx.run_until_parked();
    let all = palette_rows(&workspace, cx);
    assert_eq!(
        all,
        [
            tabs,
            vec!["b.txt | /w/".to_string(), "c.txt | /w/".to_string()]
        ]
        .concat()
    );
}

/// 同じフォルダのファイルが届いて並べ直しても、選んでいた候補を選んだまま（届く前に選んで Enter を押そうとして
/// いた候補が、ほかのファイルに替わらない）
#[gpui_kit::test]
fn the_folder_arriving_keeps_the_selected_candidate(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/abc.txt", "abc\n")
            .with_file("/w/bc.txt", "bc\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/abc.txt");
    host.hold_lane("/w");
    act(cx, GoToFile);
    input(cx, "bc");
    assert_eq!(palette_rows(&workspace, cx), ["a[bc].txt | /w/"]);
    assert_eq!(preview(&workspace, cx).as_deref(), Some("abc"));

    host.release_lane("/w");
    cx.run_until_parked();
    // 名前が `bc` で始まる `bc.txt` が上に来る
    assert_eq!(
        palette_rows(&workspace, cx),
        ["[bc].txt | /w/", "a[bc].txt | /w/"]
    );
    assert_eq!(preview(&workspace, cx).as_deref(), Some("abc"));
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/abc.txt"))
    );
}

/// 選んだ候補のファイルのレーンが止まっていると、プレビューは届くまで空のまま（前の候補の中身も残さない）。
/// その間もほかの候補を選べる。離すと、まだ選んでいれば中身を出す
#[gpui_kit::test]
fn the_preview_of_a_file_on_a_held_lane_stays_empty_until_it_arrives(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/abc.txt");
    host.hold_lane("/w/b.txt");
    act(cx, GoToFile);
    assert_eq!(preview(&workspace, cx).as_deref(), Some(""));
    press(cx, "down");
    assert_eq!(preview(&workspace, cx).as_deref(), Some("abc"));
    press(cx, "down");
    assert_eq!(
        palette_rows(&workspace, cx).get(2).map(String::as_str),
        Some("b.txt | /w/")
    );
    assert_eq!(preview(&workspace, cx).as_deref(), Some(""));
    assert_eq!(host.queued("/w/b.txt"), [JobKind::ReadHead]);

    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(preview(&workspace, cx).as_deref(), Some("def"));
}

/// `--diff` は、比べるファイルのレーンが止まっていても、読み込み中の差分のタブを先に出す。離すと、そのタブで比べる
#[gpui_kit::test]
fn a_diff_argument_on_a_held_lane_opens_a_loading_tab_first(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_launched(cx, &host, None, with_vim(), Launch::DiffOnly);
    host.hold_lane("/w/b.txt");
    open_arguments(&workspace, cx, &["--diff", "/w/a.txt", "/w/b.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
    let diff = selected_diff(&workspace, cx).expect("the diff tab is selected");
    assert!(diff.read_with(cx, |diff, _| diff.is_reading()));
    assert_eq!(host.queued("/w/b.txt"), [JobKind::Read]);

    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    // 開けたので、始めの空の無題のタブを閉じた
    assert_eq!(tab_ids(&workspace, cx), [2]);
    let (old, new) = diff.read_with(cx, |diff, _| {
        (
            diff.diff().old().text.to_string(),
            diff.diff().new_side().text.to_string(),
        )
    });
    assert_eq!((old.as_str(), new.as_str()), ("abc\n", "def\n"));
    assert!(!diff.read_with(cx, |diff, _| diff.is_reading()));
}

/// 読み込み中の差分のタブを閉じたら、離しても比べず、知らせもしない（開けなかった扱い。始めの無題のタブは残す）
#[gpui_kit::test]
fn closing_a_loading_diff_tab_drops_the_comparison(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_launched(cx, &host, None, with_vim(), Launch::DiffOnly);
    host.hold_lane("/w/b.txt");
    open_arguments(&workspace, cx, &["--diff", "/w/a.txt", "/w/b.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1]);

    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(last_notice(&workspace, cx), None);
}

/// `ファイル:行` の形の名前は、どの読み方のファイルがあるかを調べ終えるまで開かない（渡された順を保つため、ほかの
/// 引数も待つ）。離すと、渡された順に開き、位置付きの名前は名前から位置を取って開く
#[gpui_kit::test]
fn a_name_with_a_line_opens_after_its_probe(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_arguments(&workspace, cx, &["/w/b.txt", "/w/a.txt:1"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe]);

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    select_tab(&workspace, cx, 1);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
}

/// まだ読んでいるもの
fn still_reading(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<StillReading> {
    workspace.read_with(cx, Workspace::still_reading)
}

/// 起動の引数のファイルを読んでいる間は、そのタブがまだ読んでいるもの（パス付き）。読み終えれば何もない
#[gpui_kit::test]
fn an_argument_file_being_read_is_still_reading_until_it_arrives(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_arguments(&workspace, cx, &["/w/a.txt", "/w/b.txt"]);
    assert_eq!(
        still_reading(&workspace, cx),
        [StillReading::Tab(Some(PathBuf::from("/w/a.txt")))]
    );

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(still_reading(&workspace, cx), []);
}

/// 起動のときに選んでいた戻したタブを読んでいる間は、そのタブがまだ読んでいるもの。選んでいない戻したタブ（まだ
/// 読まない）は入らない。読み終えれば何もない
#[gpui_kit::test]
fn a_restored_tab_being_read_is_still_reading_until_it_arrives(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/a.txt");
    let restored = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(restored), with_vim());
    open_arguments(&workspace, cx, &[]);
    assert_eq!(
        still_reading(&workspace, cx),
        [StillReading::Tab(Some(PathBuf::from("/w/a.txt")))]
    );

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(still_reading(&workspace, cx), []);
}

/// `--diff` の比べるファイルを読んでいる間は、差分のタブがまだ読んでいるもの（パスなし）。読み終えれば何もない
#[gpui_kit::test]
fn a_diff_argument_being_read_is_still_reading_until_it_arrives(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_launched(cx, &host, None, with_vim(), Launch::DiffOnly);
    host.hold_lane("/w/b.txt");
    open_arguments(&workspace, cx, &["--diff", "/w/a.txt", "/w/b.txt"]);
    assert_eq!(still_reading(&workspace, cx), [StillReading::Tab(None)]);

    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(still_reading(&workspace, cx), []);
}

/// 起動の引数を開き始める前と、`ファイル:行` の形の名前を調べている間（まだタブがない）は、起動の引数がまだ読んで
/// いるもの。調べ終えてタブに出し、読み終えれば何もない
#[gpui_kit::test]
fn startup_arguments_being_probed_are_still_reading_until_they_arrive(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    assert_eq!(still_reading(&workspace, cx), [StillReading::Arguments]);
    host.hold_lane("/w/a.txt");
    open_arguments(&workspace, cx, &["/w/b.txt", "/w/a.txt:1"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(still_reading(&workspace, cx), [StillReading::Arguments]);

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(still_reading(&workspace, cx), []);
}
