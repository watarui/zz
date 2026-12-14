//! 読んだあとにほかのアプリが書き換えたファイルを、黙って上書き保存しない: ウインドウの道。
//!
//! Vim を使わないときの保存のキー（Cmd-S。Linux は Ctrl-S）とメニュー（Action）、パレットの「保存（ほかの変更を
//! 上書き）」と「ファイルを読み直す」、Vim の `:wa`、セッションから戻したタブ（選んで画面を作る前に書き換えられた
//! ものも・閉じている間に書き換えられたものも）。タブに戻ったときに気づく道（ウインドウにフォーカスが戻る・
//! タブを選ぶ）と、確かめない差分のタブ。
//! 1 つのタブの中の決まりは `document_view` の `ui_tests/external_change.rs`。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Changes, KnownDisk};

use super::{
    act, diff_highlights, file, input, last_notice, open_path, open_with, press, primary,
    save_skipped_lines, select_last_tab, select_tab, selected_diff, selected_document_text,
    session, untitled, with_vim, without_vim,
};
use crate::actions::{CompareWithSaved, ReloadFile, Save, SaveOverwriting, ToggleSearchEverywhere};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::test_support::capture_log;
use crate::workspace::Workspace;

/// Vim を使わないときに止めた知らせ
const CHANGED_ELSEWHERE_PLAIN: &str = "This file was changed elsewhere after it was opened. To overwrite: \"Save (Overwrite Other Changes)\", to reload: \"Reload File\" in the palette";

/// Vim を使うときに止めた知らせ
const CHANGED_ELSEWHERE_VIM: &str =
    "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!";

/// ほかのアプリが書いた中身
const ELSEWHERE: &[u8] = b"from vim\n";

/// 選んでいるタブのステータスバーに出ている知らせ
fn notice_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).notice_text().map(str::to_string))
    })
}

/// すべてを検索を開き、`>` に続けて `command` を打って実行する
fn run_from_palette(cx: &mut VisualTestContext, command: &str) {
    act(cx, ToggleSearchEverywhere);
    input(cx, &format!(">{command}"));
    press(cx, "enter");
}

fn host() -> Arc<MemoryHost> {
    Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"))
}

/// Vim の Ex コマンドを打って実行する
fn run_command(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

/// Vim を使わないとき: 保存のキーもメニュー（Action）も止まり、パレットの項目を添えて知らせる。
/// パレットの「保存（ほかの変更を上書き）」は上書きし、そのあとは保存のキーで続けて保存できる
#[gpui_kit::test]
fn without_vim_the_save_key_and_the_menu_stop_and_the_palette_overwrites(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");

    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_PLAIN)
    );
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));

    run_from_palette(cx, "Save (Overwrite Other Changes)");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xabc\n"[..]));
    input(cx, "y");
    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xyabc\n"[..]));
}

/// パレットの「ファイルを読み直す」は、保存していない変更があれば確かめてから、ほかのアプリの中身を読む。
/// 読み直したあとは保存できる。カーソルは読み直す前の行と列に残る（`:e!` と同じ）
#[gpui_kit::test]
fn the_palette_reloads_the_file_after_asking(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    act(cx, Save);

    run_from_palette(cx, "Reload File");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Reopen");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
    input(cx, "x");
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"fxrom vim\n"[..]));
}

/// Action を直に送っても同じ（メニューやキーに割り当てたとき）。変更がなければ確かめずに読み直す
#[gpui_kit::test]
fn the_actions_work_without_the_palette(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.write_file("/w/a.txt", "from vim\n");
    act(cx, ReloadFile);
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
    input(cx, "x");
    host.write_file("/w/a.txt", "again\n");
    act(cx, SaveOverwriting);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xfrom vim\n"[..]));
}

/// `:wa` は、ほかで書き換えられたファイルのタブを書かずに飛ばし、飛ばしたタブを知らせる（ログにも書く。ほかの
/// タブは書く）。`:wa!` は上書きする
#[gpui_kit::test]
fn write_all_skips_files_changed_elsewhere(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    let logged = capture_log(|| run_command(cx, "wa"));
    assert_eq!(
        save_skipped_lines(&logged),
        ["file.save_skipped name=a.txt reason=changed_elsewhere"]
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt")
    );
    run_command(cx, "wa!");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

/// `:wqa` でほかで書き換えられたファイルのタブは、書く仕事が書かずに返すので、閉じる前に尋ねる（ほかのタブは書いて
/// 閉じる。書かなかったことは `:wa` と同じくまとめて知らせる）
#[gpui_kit::test]
fn write_quit_all_asks_about_a_file_changed_elsewhere(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    run_command(cx, "wqa");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(
        cx.pending_prompt().map(|(message, _)| message),
        Some("Close \"a.txt\"?".to_string())
    );
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt")
    );
}

/// セッションから戻したタブは、戻したときの印と比べる（戻したあとにほかで書き換えられたら止める）
#[gpui_kit::test]
fn a_restored_tab_blocks_saves_from_when_it_was_restored(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![file(7, "/w/a.txt")], 7)),
        with_vim(),
    );
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}

/// 選んでいる空の無題のタブと、保存していない変更を残した `a.txt` のタブ（選んでいないので、画面はまだ作らない。
/// ディスクの印は、前の起動で読んだときのものとして今の `a.txt` のものを残す）
fn unsaved_tab_not_selected(host: &MemoryHost) -> Session {
    let mut edited = file(2, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.snapshot.disk = KnownDisk::from(host.stamp("/w/a.txt"));
    edited.text = Some("unsaved\n".into());
    session(vec![untitled(1, ""), edited], 1)
}

/// 保存していない変更を残して戻したタブは、選ぶ前（画面を作る前）にほかで書き換えられても、セッションに残した印と
/// 比べて止める（選んだときのファイルを、読んだものとみなさない）
#[gpui_kit::test]
fn a_restored_tab_with_unsaved_changes_blocks_saves_before_it_is_selected(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, Some(unsaved_tab_not_selected(&host)), with_vim());
    host.write_file("/w/a.txt", "from vim\n");
    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("unsaved\n")
    );
    // 選んだときに気づいて知らせる（読み直さない）
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}

/// `:wa` は、まだ画面を作っていないタブも、戻したあとにほかで書き換えられていれば書かずに飛ばし、飛ばしたタブを
/// 知らせる。`:wa!` は上書きする
#[gpui_kit::test]
fn write_all_skips_tabs_not_yet_created_whose_files_changed_elsewhere(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, Some(unsaved_tab_not_selected(&host)), with_vim());
    host.write_file("/w/a.txt", "from vim\n");
    run_command(cx, "wa");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt")
    );
    run_command(cx, "wa!");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"unsaved\n"[..]));
}

/// 保存していない変更を残して閉じ、閉じている間にほかで書き換えられたら、次の起動で気づく（セッションに残した、
/// 前の起動で読んだときの印と比べる）。選んでいるタブは起動したときに、選んでいないタブは選んだときに知らせ、
/// どちらも保存（`:wa` も）は止める
#[gpui_kit::test]
fn a_file_changed_while_zz_was_closed_is_noticed_at_the_next_start(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.persist_now(cx)));
    let at_quit = host.last_session().expect("the session is written");
    host.write_file("/w/a.txt", "a from vim\n");
    host.write_file("/w/b.txt", "b from vim\n");

    let (workspace, cx) = open_with(cx, &host, Some(at_quit), with_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
    run_command(cx, "wa");
    assert_eq!(
        host.bytes("/w/a.txt").as_deref(),
        Some(&b"a from vim\n"[..])
    );
    assert_eq!(
        host.bytes("/w/b.txt").as_deref(),
        Some(&b"b from vim\n"[..])
    );
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt, b.txt")
    );
    input(cx, "gT");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}

/// 保存済みのまま閉じ、閉じている間にほかで書き換えられたら、次の起動では黙って新しい中身を読む（知らせない。
/// 選んでいるタブは起動したときに、選んでいないタブは選んだときに読む）。読んだものと比べるので、保存も止めない
#[gpui_kit::test]
fn a_saved_file_changed_while_zz_was_closed_is_read_silently_at_the_next_start(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.persist_now(cx)));
    let at_quit = host.last_session().expect("the session is written");
    host.write_file("/w/a.txt", "a from vim\n");
    host.write_file("/w/b.txt", "b from vim\n");

    let (workspace, cx) = open_with(cx, &host, Some(at_quit), with_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("b from vim\n")
    );
    assert_eq!(notice_text(&workspace, cx), None);
    input(cx, "x");
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b" from vim\n"[..]));
    input(cx, "gT");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("a from vim\n")
    );
    assert_eq!(notice_text(&workspace, cx), None);
    input(cx, "x");
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b" from vim\n"[..]));
}

/// 保存済みのまま戻したタブは、選んだときにファイルを読み直す。それまでのほかの変更も読んだものに入るので、
/// 止めずに保存する
#[gpui_kit::test]
fn a_restored_tab_without_unsaved_changes_reads_the_changes_made_before_it_is_selected(
    cx: &mut TestAppContext,
) {
    let host = host();
    let session = session(vec![untitled(1, ""), file(2, "/w/a.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.write_file("/w/a.txt", "from vim\n");
    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
    input(cx, "x");
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"rom vim\n"[..]));
}

/// ウインドウから離れて戻る
fn leave_and_return(cx: &mut VisualTestContext, elsewhere: impl FnOnce()) {
    cx.deactivate_window();
    cx.run_until_parked();
    elsewhere();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
}

/// ウインドウにフォーカスが戻ったら、選んでいるタブを確かめる（変更がなければ読み直す）。選んでいないタブは
/// 読まず、選んだときに確かめる（変更があれば知らせる）
#[gpui_kit::test]
fn returning_to_the_window_checks_the_selected_tab_and_selecting_checks_the_others(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    let a_loads = host.loads(Path::new("/w/a.txt"));
    leave_and_return(cx, || {
        host.write_file("/w/a.txt", "a from vim\n");
        host.write_file("/w/b.txt", "b from vim\n");
    });
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("b from vim\n")
    );
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("Reloaded: the file was changed elsewhere")
    );
    assert_eq!(host.loads(Path::new("/w/a.txt")), a_loads);

    input(cx, "gT");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}

/// `:` を閉じると、Ex のコマンドより先に戻ったときの確かめを始める（印は裏で取る）。`:w` の書く仕事は、同じ
/// レーンでその確かめのあとに並び、書く直前に今の印で確かめるので、ほかの書き換えを上書きしない（画面のスレッドでは
/// 印を取らない）
#[gpui_kit::test]
fn write_from_the_command_line_does_not_overwrite_a_change_found_right_before_writing(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    let stamps = host.stamps(Path::new("/w/a.txt"));
    run_command(cx, "w");
    assert_eq!(
        host.queued("/w/a.txt"),
        [crate::host::JobKind::Stamp, crate::host::JobKind::Save]
    );
    assert_eq!(host.stamps(Path::new("/w/a.txt")), stamps);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}

/// 差分のタブはファイルではない一覧なので確かめない（ウインドウに戻っても、ディスクの印を取らず、比べたときの
/// 一覧のまま）。ファイルのタブは、選んだときに確かめる
#[gpui_kit::test]
fn a_diff_tab_is_not_checked(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    act(cx, CompareWithSaved);
    assert!(selected_diff(&workspace, cx).is_some());
    let listing = diff_highlights(&workspace, cx);
    let stamps = host.stamps(Path::new("/w/a.txt"));
    leave_and_return(cx, || host.write_file("/w/a.txt", "from vim\n"));
    assert_eq!(host.stamps(Path::new("/w/a.txt")), stamps);
    assert_eq!(diff_highlights(&workspace, cx), listing);

    input(cx, "gT");
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}

// ---- 同じファイルを 2 つのタブで開いている ----

/// `abc` の `/w/a.txt` のタブ（2 つ目）を開いて `before` を打ち、新しい無題のタブ（3 つ目）に `new` と書いて
/// `:sav!` で同じファイルへ保存した（名前を付けて保存で、同じファイルのタブが 2 つになる）。3 つ目を選んだまま
fn two_tabs_of_the_same_file<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    before: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, before);
    act(cx, crate::actions::NewTab);
    input(cx, "inew");
    press(cx, "escape");
    run_command(cx, "sav! /w/a.txt");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"new"[..]));
    // 名前を替える保存（ファイルの番号が新しくなる）にも、もう 1 つのタブが気づく
    assert_eq!(
        host.save_methods(),
        [zz_core::app::save_method::SaveMethod::Rename]
    );
    (workspace, cx)
}

/// 同じファイルのもう 1 つのタブが保存したら、保存していない変更のあるタブは、選んだときに知らせ、保存は止める
/// （もう 1 つのタブが書いたものを黙って上書きしない）。保存したタブは、そのまま続けて保存できる
#[gpui_kit::test]
fn a_save_in_the_other_tab_of_the_same_file_stops_the_save_with_changes(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = two_tabs_of_the_same_file(cx, &host, "x");

    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"new"[..]));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );

    select_last_tab(&workspace, cx);
    input(cx, "x");
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"ne"[..]));
}

/// 同じファイルのもう 1 つのタブが保存したら、保存していない変更のないタブは、選んだときに読み直す。読み直した
/// ものと比べるので、そのあとは保存できる（行き来しても同じ）
#[gpui_kit::test]
fn a_save_in_the_other_tab_of_the_same_file_reloads_the_tab_without_changes(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = two_tabs_of_the_same_file(cx, &host, "");

    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("new")
    );
    input(cx, "0x");
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"ew"[..]));

    select_last_tab(&workspace, cx);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ew")
    );
    input(cx, "0x");
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"w"[..]));
}

/// ほかのアプリが書き換えたら、同じファイルのどちらのタブの保存も止める
#[gpui_kit::test]
fn a_change_elsewhere_stops_both_tabs_of_the_same_file(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = two_tabs_of_the_same_file(cx, &host, "");
    select_tab(&workspace, cx, 2);
    input(cx, "x");
    select_last_tab(&workspace, cx);
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");

    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
    select_tab(&workspace, cx, 2);
    run_command(cx, "w");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}
