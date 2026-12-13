//! 裏のスレッドで開く・書く・読み直すのと、ウインドウの操作。
//!
//! ファイルを開くと、タブをすぐ出して読み込み中と出し、裏で読み終えたら同じタブの画面を作り直す（読めなければ
//! タブを閉じて知らせる）。終了するとき・ウインドウを閉じるときは書き終えるのを待ち（OS から直に終了を頼まれた
//! ときは上限までブロックして）、`:wa` は書いている途中のタブを書き終えてから保存し直し、読んでいる途中のタブは
//! 飛ばす。1 つのタブの中の決まりは `document_view` の `ui_tests/background_io.rs`。閉じる前に待つ間の覆いと
//! 「待たずに終了」は `exit_writes_tests`。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Changes, FileWork, Location};

use super::sensitive_tests::{choose, sample_secret};
use super::{
    AFTER_PERSIST, act, input, last_notice, open_path, open_with, palette_open, press,
    save_skipped_lines, selected_document_text, selected_path, tab_ids, with_vim,
};
use crate::actions::{CloseTab, ToggleCommandPalette};
use crate::host::memory::MemoryHost;
use crate::host::{JobKind, SessionTab};
use crate::test_support::capture_log;
use crate::workspace::Workspace;
use crate::workspace::close::EXIT_WAIT_LIMIT;

fn run_command(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

fn host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    )
}

/// OS から直に終了を頼まれたときは、裏で書いている保存を上限までブロックして待つ（上限までに書き終えれば、書きかけの
/// ファイルを残さない）
#[gpui_kit::test]
fn quitting_waits_for_the_writes(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
    cx.cx.clone().quit();
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    drop(workspace);
}

/// 書いている間に `:w` し、書き出しを待つ時間をすぎても、書いているタブは前に書き出した中身のまま（本文を書かない）
/// ことを確かめてから書き終える。書き終えたあとに書き出したセッションで本文を書いたタブの ID を返す
fn session_texts_around_a_write(host: &Arc<MemoryHost>, cx: &mut TestAppContext) -> Vec<u128> {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    let before = host.last_session();
    let texts = host.session_text_writes().len();
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST * 4);
    cx.run_until_parked();
    assert_eq!(
        host.session_text_writes().len(),
        texts,
        "書いている間に本文を書き出した"
    );
    // 書いている保存の一時ファイルは足す（次の起動で消すため）
    let tabs = |session: Option<crate::host::Session>| {
        session.map(|session| (session.tabs, session.selected))
    };
    assert_eq!(
        tabs(host.last_session()),
        tabs(before.clone()),
        "書いているタブは前に書き出した中身のまま"
    );
    assert_eq!(host.release_lane("/w/a.txt"), 1);
    cx.run_until_parked();
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_ne!(host.last_session(), before, "書き終えても書き出さない");
    host.session_text_writes()[texts..].to_vec()
}

/// 書いているタブは、書き終えるまで前に書き出した中身のまま書き出す（書きかけの間に、保存と同じ量の本文を書き
/// 出さない）。書き終えたら、保存済みのファイルとして書き出す（本文は書かない）
#[gpui_kit::test]
fn the_session_keeps_the_writing_tab_as_last_written(cx: &mut TestAppContext) {
    let host = host();
    assert_eq!(session_texts_around_a_write(&host, cx), Vec::<u128>::new());
}

/// ほかのタブで書いている間も、書いていないタブは書き出す（書いているタブは前に書き出した中身のまま）
#[gpui_kit::test]
fn other_tabs_are_persisted_while_a_tab_is_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    let before = host.session_text_writes().len();
    let tabs = tab_ids(&workspace, cx);
    // a.txt（ID 2）を選んで打つ
    run_command(cx, "b 2");
    input(cx, "x");
    cx.executor().advance_clock(AFTER_PERSIST * 2);
    cx.run_until_parked();
    assert_eq!(host.session_text_writes()[before..], [2]);
    let b = persisted_tab(&host, "/w/b.txt");
    assert_eq!(b.tab.id.get(), tabs[tabs.len() - 1]);
    assert_eq!(b.snapshot.changes, Changes::Saved, "b.txt は前の中身のまま");
    assert!(b.text.is_none());
    host.release_lane("/w/b.txt");
}

/// 最後に書き出したセッションの、`path` のファイルのタブ
pub(super) fn persisted_tab(host: &MemoryHost, path: &str) -> SessionTab {
    host.last_session()
        .expect("a persisted session")
        .tabs
        .into_iter()
        .find(|tab| tab.snapshot.location == Location::File(PathBuf::from(path)))
        .expect("the file is in the session")
}

/// 書けなかったときも、書き終えたら書き出す（保存していない本文を書く）
#[gpui_kit::test]
fn the_session_is_written_after_a_failed_write(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_unwritable("/w/a.txt"),
    );
    assert_eq!(session_texts_around_a_write(&host, cx), [2]);
}

/// 書いている間に `x` と `:w` をしてから（`typed_after` を打ってから）終了し、終了のときに書き出したセッションで
/// 本文を書いたタブの ID を返す
fn session_texts_on_quit(
    host: &Arc<MemoryHost>,
    cx: &mut TestAppContext,
    typed_after: &str,
) -> Vec<u128> {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    let texts = host.session_text_writes().len();
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    input(cx, typed_after);
    // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
    cx.cx.clone().quit();
    drop(workspace);
    host.session_text_writes()[texts..].to_vec()
}

/// 保存してすぐ（書き終える前に）終了したら、待つ前に、書いているタブを保存していない変更として本文ごと書き出す。
/// 書き終えたら、書けた保存は保存済みとしてセッションに残す（次に開いたとき、保存していない変更としない）
#[gpui_kit::test]
fn quitting_while_writing_keeps_the_saved_file_out_of_the_session_texts(cx: &mut TestAppContext) {
    let host = host();
    assert_eq!(
        session_texts_on_quit(&host, cx, ""),
        [2],
        "待つ前の書き出し"
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Saved);
    assert!(a.text.is_none());
}

/// 書いている間に打ってから終了したら、その編集は保存していない変更としてセッションに残す
#[gpui_kit::test]
fn quitting_after_typing_while_writing_keeps_the_typed_text(cx: &mut TestAppContext) {
    let host = host();
    assert_eq!(session_texts_on_quit(&host, cx, "x"), [2]);
}

/// 書けない保存のあとに終了したら、保存していない変更としてセッションに残す
#[gpui_kit::test]
fn quitting_while_a_failing_write_keeps_the_text(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_unwritable("/w/a.txt"),
    );
    assert_eq!(session_texts_on_quit(&host, cx, ""), [2]);
}

/// ウインドウを閉じるとき（最後のウインドウなら、このあと終了する）も、書き終えるまで待つ
#[gpui_kit::test]
fn closing_the_window_waits_for_the_writes(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert!(host.writes_awaited() >= 1);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

// MARK: 書いている間に閉じる

/// 閉じたときに尋ねる、保存していない変更の説明
const UNSAVED_DETAIL: &str = "Unsaved changes will be lost.";

/// 終了・ウインドウを閉じるときに、機微なタブについて尋ねる説明
const QUIT_DETAIL: &str =
    "Sensitive tabs are not kept for the next launch. Unsaved changes will be lost.";

/// a.txt と b.txt（`host` のファイル）を開き、b.txt で `x` と `:w` をして、書くのを待たせたままにする
fn open_and_write_b<'a>(
    host: &Arc<MemoryHost>,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    (workspace, cx)
}

/// 保存してすぐ `:q` すると（書いている間）、保存していない変更があるとして尋ねずに、書き終えるのを待つ。書けて、
/// ほかに変更がなければ、尋ねずに閉じる（Vim で `:w` のすぐあとに `:q` を打つ）
#[gpui_kit::test]
fn quitting_a_tab_while_writing_closes_it_once_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_and_write_b(&host, cx);
    let tabs = tab_ids(&workspace, cx);
    run_command(cx, "q");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), tabs, "閉じるのは書き終えてから");
    assert_eq!(host.release_lane("/w/b.txt"), 1);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), tabs[..tabs.len() - 1]);
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
}

/// タブを閉じるコマンドも、書いている間は書き終えるのを待ってから決める
#[gpui_kit::test]
fn closing_a_tab_while_writing_closes_it_once_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_and_write_b(&host, cx);
    let tabs = tab_ids(&workspace, cx);
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), tabs);
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), tabs[..tabs.len() - 1]);
}

/// 書いている間に閉じようとして、書けなかったら、今までどおり保存していない変更があるとして尋ねる
#[gpui_kit::test]
fn quitting_a_tab_while_a_failing_write_asks_once_it_fails(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n")
            .with_unwritable("/w/b.txt"),
    );
    let (workspace, cx) = open_and_write_b(&host, cx);
    let tabs = tab_ids(&workspace, cx);
    run_command(cx, "q");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(
        cx.pending_prompt(),
        Some(("Close \"b.txt\"?".to_string(), UNSAVED_DETAIL.to_string()))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), tabs);
}

/// 書いている間に本文をさらに変えてから閉じようとしたら、書き終えるのを待たずに、今までどおりすぐ尋ねる
#[gpui_kit::test]
fn quitting_a_tab_typed_in_while_writing_asks_at_once(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_and_write_b(&host, cx);
    let tabs = tab_ids(&workspace, cx);
    input(cx, "x");
    run_command(cx, "q");
    assert_eq!(
        cx.pending_prompt(),
        Some(("Close \"b.txt\"?".to_string(), UNSAVED_DETAIL.to_string()))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), tabs);
}

/// `:qa` も、書いている途中のタブは書き終えるのを待ってから決める（ほかのタブはすぐ閉じる）。書けたら尋ねずに
/// 閉じ、最後のタブなのでウインドウも閉じる
#[gpui_kit::test]
fn quitting_all_while_writing_closes_the_tab_once_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_and_write_b(&host, cx);
    run_command(cx, "qa");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    assert_eq!(
        selected_path(&workspace, cx).as_deref(),
        Some(Path::new("/w/b.txt"))
    );
    drop(workspace);
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 機微なタブ（セッションに残らない）を `:w` で書いている間にウインドウを閉じようとしても、尋ねずに書き終えるのを
/// 待つ（`write` が書けるなら）。書いた結果で決め直す
fn close_window_while_writing_a_sensitive_tab(
    host: &Arc<MemoryHost>,
    cx: &mut TestAppContext,
) -> Option<(String, String)> {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/b.txt");
    choose(&workspace, cx, &sample_secret());
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    drop(workspace);
    assert!(!cx.simulate_close(), "the window must wait for the write");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(cx.windows().len(), 1);
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    cx.pending_prompt()
}

/// 機微なタブを書いている間にウインドウを閉じようとしたら、書けたあとに尋ねずに閉じる
#[gpui_kit::test]
fn closing_the_window_while_writing_a_sensitive_tab_closes_it_once_written(
    cx: &mut TestAppContext,
) {
    let host = host();
    assert_eq!(close_window_while_writing_a_sensitive_tab(&host, cx), None);
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 機微なタブを書いている間にウインドウを閉じようとして、書けなかったら、今までどおり尋ねる
#[gpui_kit::test]
fn closing_the_window_while_a_failing_write_of_a_sensitive_tab_asks(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/b.txt", "def\n")
            .with_unwritable("/w/b.txt"),
    );
    assert_eq!(
        close_window_while_writing_a_sensitive_tab(&host, cx),
        Some(("Close \"b.txt\"?".to_string(), QUIT_DETAIL.to_string()))
    );
    assert_eq!(cx.windows().len(), 1);
}

/// `:wa` は、書いている途中のタブを、書き終えてから保存し直す（ほかのタブは、書いている途中のタブのレーンが
/// 止まっていてもすぐ書く）
#[gpui_kit::test]
fn write_all_saves_a_tab_being_written_once_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    run_command(cx, "wa");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    // a.txt の最初の保存
    assert!(host.release_save("/w/a.txt"));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    // 預かった a.txt の保存
    assert!(host.release_save("/w/a.txt"));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"c\n"[..]));
}

/// `:wa` は、読んでいる途中のタブを書かずに飛ばし、知らせる（ログにも書く。ほかのタブは書く）
#[gpui_kit::test]
fn write_all_skips_a_tab_being_read(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    // 開いているタブを選ぶ（読まない）
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    host.hold_lane("/w/a.txt");
    // 保存していない変更があっても、`:e!` は確かめずに読み直す（Vim と同じ）
    run_command(cx, "e!");
    let logged = capture_log(|| run_command(cx, "wa"));
    assert_eq!(
        save_skipped_lines(&logged),
        ["file.save_skipped name=a.txt reason=loading"]
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tabs still loading were not saved: a.txt")
    );
}

// MARK: 開く

/// 止めていたレーン `path` を離し、預かっていた仕事（開くときに解く・読む、タブを選んだときのディスクの印）を実行して
/// 結果を渡す（そのあとに頼んだ仕事は、その場で実行する）
fn release_reads(host: &MemoryHost, path: &str, cx: &mut VisualTestContext) {
    host.release_lane(path);
    cx.run_until_parked();
}

/// 最近使ったファイル（新しい順）
fn recent(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<PathBuf> {
    workspace.read_with(cx, |workspace, _| workspace.recent.paths().to_vec())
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

/// 開くとタブをすぐ出し、読み終えるまでは空の中身で読み込み中と出して、編集を止める。最近使ったファイルに載せるのは
/// 読み終えてから。読み終えたら同じタブで中身を見せ、編集を通す
#[gpui_kit::test]
fn opening_shows_the_tab_at_once_and_reads_in_the_background(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));
    assert_eq!(recent(&workspace, cx), Vec::<PathBuf>::new());
    input(cx, "ix");
    press(cx, "escape");
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));

    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    assert_eq!(selected_file_work(&workspace, cx), None);
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );
    assert_eq!(recent(&workspace, cx), [PathBuf::from("/w/a.txt")]);
}

/// パレットを出している間に読み終えても、タブはフォーカスを取らず、キーはパレットに届く。閉じると、読み終えた
/// タブにフォーカスが戻る
#[gpui_kit::test]
fn a_file_read_while_the_palette_is_open_leaves_the_keys_in_the_palette(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, ToggleCommandPalette);
    assert!(palette_open(&workspace, cx));
    release_reads(&host, "/w/a.txt", cx);
    // パレットの検索欄に打つ（タブに届けば、Vim の `x` で 1 文字消える）
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );
}

/// 読んでいる間に同じファイルをまた開いたら、そのタブを選ぶ（読み直さない）
#[gpui_kit::test]
fn opening_a_file_being_read_selects_its_tab(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe]);
    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
}

/// 読んでいる間にタブを閉じたら、読み終えても開かない。パスを解いている間に閉じたら、読む仕事を頼まない
#[gpui_kit::test]
fn closing_the_tab_while_reading_opens_nothing(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe]);
    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_path(&workspace, cx), None);
    assert_eq!(host.loads(Path::new("/w/a.txt")), 0);
}

/// 解き終えて読んでいる間にタブを閉じたら、読み終えても開かない
#[gpui_kit::test]
fn closing_the_tab_while_reading_after_resolving_opens_nothing(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert!(host.release_next("/w/a.txt"));
    cx.run_until_parked();
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Read]);
    act(cx, CloseTab);
    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_path(&workspace, cx), None);
}

/// 読めなかったら、読み込み中のタブを閉じて知らせる（閉じたタブの一覧にも、最近使ったファイルにも入れない）
#[gpui_kit::test]
fn a_file_that_cannot_be_read_closes_its_tab_and_says_so(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/missing.txt");
    open_path(&workspace, cx, "/w/missing.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    release_reads(&host, "/w/missing.txt", cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        notice.starts_with("Cannot open /w/missing.txt: "),
        "{notice}"
    );
    assert_eq!(recent(&workspace, cx), Vec::<PathBuf>::new());
    let reopened = workspace.update(cx, |workspace, _| workspace.closed.pop_unopened(|_| false));
    assert_eq!(reopened, None);
}

/// 読めなかったタブが最後のタブなら、空の無題のタブを開いてから閉じる（ウインドウは残る）
#[gpui_kit::test]
fn the_last_tab_that_cannot_be_read_leaves_an_untitled_tab(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/missing.txt");
    open_path(&workspace, cx, "/w/missing.txt");
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.send(zz_core::app::tabs::TabsEvent::SelectIndex(0), window, cx);
    });
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [2]);
    release_reads(&host, "/w/missing.txt", cx);
    assert_eq!(tab_ids(&workspace, cx), [3]);
    assert_eq!(selected_path(&workspace, cx), None);
}

/// `:e 名前` でないファイルを開くと、読み終えてから新しいファイルのタブにする
#[gpui_kit::test]
fn editing_a_missing_file_opens_a_new_file_once_read(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/new.txt");
    run_command(cx, "e /w/new.txt");
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));
    release_reads(&host, "/w/new.txt", cx);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
    assert_eq!(selected_file_work(&workspace, cx), None);
    assert!(workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).is_new_file())
    }));
}

/// 選んでいるタブのステータスバーに出ている知らせ
fn document_notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).notice_text().map(str::to_string))
    })
}

/// 開いている途中（読み込み中のタブ）の `:e!` は、読み直さずに読み込み中と知らせる（読む仕事を頼まない）。
/// 読み終えてから打った文字は残る
#[gpui_kit::test]
fn reverting_while_opening_keeps_what_is_typed_after_the_file_is_read(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    run_command(cx, "e!");
    assert_eq!(
        document_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe]);
    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(selected_file_work(&workspace, cx), None);
    input(cx, "ix");
    press(cx, "escape");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xabc\n")
    );
}

/// 開いている途中の読み直しが読めなくても、空の中身のまま保存できるようにならない（ファイルを 0 バイトにしない）
#[gpui_kit::test]
fn a_failed_revert_while_opening_does_not_let_the_empty_tab_be_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    // 解いてから、開く読み込みを読める間に済ませる（結果はまだ画面に届かない）
    assert!(host.release_next("/w/a.txt"));
    cx.run_until_parked();
    assert!(host.release_next("/w/a.txt"));
    host.set_readable("/w/a.txt", false);
    run_command(cx, "e!");
    release_reads(&host, "/w/a.txt", cx);
    run_command(cx, "w");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
}

/// 書けないファイル b.txt を開いて `x` と `:w` で書き始め（書くのは待たせる）、`command` でタブを捨てて閉じてから
/// 書かせる。捕まえたログを返す
fn discard_while_a_failing_write<'a>(
    command: &str,
    copy: bool,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Workspace>,
    Vec<crate::test_support::LogLine>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n")
            .with_unwritable("/w/b.txt")
            .with_unwritable("/w/copy.txt"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    let held = if copy { "/w/copy.txt" } else { "/w/b.txt" };
    host.hold_lane(held);
    input(cx, "x");
    run_command(cx, if copy { "w /w/copy.txt" } else { "w" });
    host.release_until_writing(held);
    run_command(cx, command);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    let logged = capture_log(|| {
        assert_eq!(host.release_lane(held), 1);
        cx.run_until_parked();
    });
    (workspace, logged, cx)
}

/// 書いている間に `:q!` でタブを捨てて閉じ、書けなかったら、残ったタブで知らせてログにも書く（書いたつもりで本文を
/// 失わない）
#[gpui_kit::test]
fn a_write_that_fails_after_its_tab_is_discarded_is_reported(cx: &mut TestAppContext) {
    let (workspace, logged, cx) = discard_while_a_failing_write("q!", false, cx);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot save b.txt: "), "{notice}");
    assert!(
        logged
            .iter()
            .any(|line| line.text.starts_with("file.write_failed_after_close")),
        "{logged:?}"
    );
}

/// `:w ファイル` の写しも、書いている間にタブを捨てて閉じ、書けなかったら知らせる
#[gpui_kit::test]
fn a_copy_that_fails_after_its_tab_is_discarded_is_reported(cx: &mut TestAppContext) {
    let (workspace, _, cx) = discard_while_a_failing_write("q!", true, cx);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot save copy.txt: "), "{notice}");
}

/// 中身で機微になったタブを書いている間に `:q!` で閉じても、書けたときの `file.saved` の行に名前を出さない（伏せるか
/// は、頼んだときに決める。閉じたあとはログの切り替えが戻っている）
#[gpui_kit::test]
fn the_saved_line_of_a_sensitive_tab_closed_while_writing_hides_the_name(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    choose(&workspace, cx, &sample_secret());
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    run_command(cx, "q!");
    let logged = capture_log(|| {
        assert_eq!(host.release_lane("/w/b.txt"), 1);
        cx.run_until_parked();
    });
    let saved: Vec<&str> = logged
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("file.saved"))
        .collect();
    assert_eq!(saved, ["file.saved name=<sensitive> bytes=3 method=rename"]);
}

/// マクロの `x:w`（同じ処理の中の編集と保存）は、書いている間に編集したことにしない: そのあと `:q` しても尋ねずに
/// 書き終えるのを待ち、書けたら閉じる
#[gpui_kit::test]
fn quitting_after_a_macro_that_edits_and_writes_closes_once_written(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "qqx");
    run_command(cx, "w");
    input(cx, "q");
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    host.hold_lane("/w/b.txt");
    input(cx, "@q");
    cx.run_until_parked();
    let tabs = tab_ids(&workspace, cx);
    run_command(cx, "q");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.release_lane("/w/b.txt"), 1);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), tabs[..tabs.len() - 1]);
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"f\n"[..]));
}

/// 開いている途中（読み込み中のタブ）は、セッションを書き出しても最近使ったファイルに足さない（中身で機微になる
/// ファイルかは、読み終えるまで分からない）。読み終えたら足す
#[gpui_kit::test]
fn a_file_being_opened_is_not_remembered_as_recent_until_read(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST * 2);
    cx.run_until_parked();
    assert_eq!(recent(&workspace, cx), Vec::<PathBuf>::new());
    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(recent(&workspace, cx), [PathBuf::from("/w/a.txt")]);
}

// MARK: 日本語入力で変換している途中の保存

/// 選んでいるタブの本文で、`marked` を変換している途中にする（変換の途中の文字を入れたエディタコンポーネントを返す）
fn compose_in_selected(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    marked: &str,
) -> Entity<gpui_kit::component::input::EditorState> {
    use gpui_kit::EntityInputHandler as _;
    let editor = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map(|view| view.read(cx).editor().clone())
            .expect("a document tab")
    });
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, marked, None, window, cx);
        });
    });
    cx.run_until_parked();
    editor
}

/// `editor` の変換の途中の文字を `committed` に確定し、変換が終わったかを見直すまで時計を進める
fn commit_in(
    editor: &Entity<gpui_kit::component::input::EditorState>,
    cx: &mut VisualTestContext,
    committed: &str,
) {
    use gpui_kit::EntityInputHandler as _;
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.replace_text_in_range(None, committed, window, cx);
        });
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
}

/// 保存のキー（Cmd-S。Linux は Ctrl-S）とメニューの保存（Action）を変換の途中に頼んだら、確定するまで書かず、
/// 確定した文字で書く
#[gpui_kit::test]
fn the_save_action_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "xA");
    let editor = compose_in_selected(&workspace, cx, "ね");
    act(cx, crate::actions::Save);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    commit_in(&editor, cx, "猫");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some("bc猫\n".as_bytes()));
}

/// `:wa` は、変換している途中のタブ（ほかのタブで打った）を、確定するまで書かず、確定した文字で書く。ほかのタブは
/// すぐ書く
#[gpui_kit::test]
fn write_all_writes_a_composing_tab_once_committed(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    run_command(cx, "b 2");
    input(cx, "xA");
    let editor = compose_in_selected(&workspace, cx, "ね");
    // 変換を残したまま b.txt のタブへ移り（キーは変換に入るので Action で）、`:wa` を打つ
    let b = tab_ids(&workspace, cx)
        .iter()
        .position(|&id| id == 3)
        .expect("b.txt");
    let select: Box<dyn gpui_kit::Action> = match b {
        0 => Box::new(crate::actions::SelectTab1),
        1 => Box::new(crate::actions::SelectTab2),
        _ => Box::new(crate::actions::SelectTab3),
    };
    cx.update(|window, cx| window.dispatch_action(select, cx));
    cx.run_until_parked();
    assert_eq!(
        selected_path(&workspace, cx).as_deref(),
        Some(Path::new("/w/b.txt"))
    );
    run_command(cx, "wa");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    commit_in(&editor, cx, "猫");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some("bc猫\n".as_bytes()));
}

/// 変換の終わりを待っている保存は、書いている保存ではないので、終了するときに待たず、書かない（確定していない文字を
/// 書かない）。変更は保存していない変更としてセッションに残る
#[gpui_kit::test]
fn quitting_while_a_save_waits_for_the_composition_neither_waits_nor_writes(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "xA");
    compose_in_selected(&workspace, cx, "ね");
    act(cx, crate::actions::Save);
    // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
    cx.cx.clone().quit();
    assert_eq!(host.write_waits(), Vec::<std::time::Duration>::new());
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    drop(workspace);
}
