//! セッションから戻したタブ（後回しのタブ）を、選んだときに裏のスレッドで読む。
//!
//! 選ぶとタブをすぐ見せ、読み終えるまでは空の中身で読み込み中と出して、編集と保存を止める。読み終えたら同じタブの
//! 画面を作り直す。読んでいる間も、セッションの書き出し・閉じる前の確認・タブの名前は、保存しておいた中身から答える。
//! 読めなければ、選んだときと同じく閉じて知らせる。`:wa` と、ほかのタブと比べるときは、まだ読んでいないタブを裏で
//! 読んでから書く・比べる。読むのを待たせるのは [`MemoryHost::hold_lane`]（読むファイルのレーンと、セッションの本文の
//! ファイルのフォルダ `/s` のレーン）。読み込み中の表示（`LoadingView`）そのもののふるまいは
//! `text_pane_loading_tests` にある。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Changes, FileWork};
use zz_core::app::tabs::TabId;
use zz_core::cli::Launch;
use zz_core::i18n::Message;

use super::{
    act, file, input, last_notice, notices_shown, open_arguments, open_with, palette_open, press,
    select_tab, selected, selected_diff, selected_document_text, selected_file_work,
    selected_is_loading, selected_notice, session, tab_ids, untitled, with_vim,
};
use crate::actions::{CloseTab, Save, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab, SessionText};
use crate::registry::Compare;
use crate::workspace::{Remembered, Workspace};
use zz_core::config::AppConfig;

pub(super) fn run_command(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

pub(super) fn host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    )
}

/// 保存していない変更 `text` を残したファイルのタブ（本文は、セッションの本文のファイルに置く: [`saved_text`]）
pub(super) fn edited(host: &MemoryHost, id: u128, path: &str, text: &str) -> SessionTab {
    let mut session_tab = file(id, path);
    session_tab.snapshot.changes = Changes::Unsaved;
    session_tab.text = Some(saved_text(host, id, text));
    session_tab
}

/// セッションの本文のファイル `/s/<id>.txt` に置いた本文 `text`（読むのは `/s` のレーン）
pub(super) fn saved_text(host: &MemoryHost, id: u128, text: &str) -> SessionText {
    let path = format!("/s/{id}.txt");
    host.put_session_text(&path, text.as_bytes());
    let len = u64::try_from(text.len()).expect("a short text");
    let reference = crate::host::TextRef::new(path.clone(), len);
    SessionText::File(crate::host::TextFile::new(
        PathBuf::from(path),
        reference,
        text,
    ))
}

/// 止めていたレーン `lanes` を離し、預かっていた仕事を実行して結果を渡す（そのあとに頼んだ仕事は、その場で実行する）
pub(super) fn release_reads(host: &MemoryHost, lanes: &[&str], cx: &mut VisualTestContext) {
    for lane in lanes {
        host.release_lane(lane);
    }
    cx.run_until_parked();
}

/// タブバーに出す名前（並びの順）
pub(super) fn titles(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .map(|(_, slot)| slot.title(cx))
            .collect()
    })
}

/// 終了するときと同じく、すぐに書き出す
pub(super) fn persist_now(
    workspace: &Entity<Workspace>,
    host: &MemoryHost,
    cx: &mut VisualTestContext,
) -> Session {
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.persist_now(cx)));
    host.last_session().expect("the session is written")
}

pub(super) fn compare_with_tab(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: u128,
) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.compare(Compare::Tab(TabId::new(id)), window, cx);
        });
    });
    cx.run_until_parked();
}

// MARK: 読んでいる間

/// 起動のときに選んでいたタブを、パレットを出している間に読み終えても、タブはフォーカスを取らず、キーはパレットに
/// 届く。閉じると、読み終えたタブにフォーカスが戻る
#[gpui_kit::test]
fn a_tab_read_while_the_palette_is_open_leaves_the_keys_in_the_palette(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/a.txt");
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    release_reads(&host, &["/w/a.txt"], cx);
    // パレットの検索欄に打つ（タブに届けば、Vim の `x` で 1 文字消える）
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("lpha\n")
    );
}

/// あとから選んだ戻したタブも、読み込み中の表示ですぐ見せて裏で読む（無題のタブの名前は、読み終える前も本文の
/// 先頭で決まる）
#[gpui_kit::test]
fn selecting_a_restored_tab_shows_it_at_once_and_reads_in_the_background(cx: &mut TestAppContext) {
    let host = host();
    let mut memo = untitled(2, "");
    memo.text = Some(saved_text(&host, 2, "memo\nmore"));
    let session = session(vec![file(1, "/w/a.txt"), memo], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/s");
    select_tab(&workspace, cx, 2);
    assert_eq!(selected(&workspace, cx), 2);
    assert!(selected_is_loading(&workspace, cx));
    assert_eq!(selected_file_work(&workspace, cx), Some(FileWork::Reading));
    assert_eq!(titles(&workspace, cx), ["a.txt", "memo"]);
    release_reads(&host, &["/s"], cx);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("memo\nmore")
    );
    assert_eq!(selected_file_work(&workspace, cx), None);
}

/// 読んでいる間にタブを閉じると、失うもの（無題のタブの中身）があれば確かめる（読み込み中のタブの空の中身で
/// 答えない）
#[gpui_kit::test]
fn closing_a_tab_being_read_asks_if_its_text_would_be_lost(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/s");
    let mut memo = untitled(1, "");
    memo.text = Some(saved_text(&host, 1, "memo"));
    let session = session(vec![memo, file(2, "/w/a.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    act(cx, CloseTab);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    release_reads(&host, &["/s"], cx);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("memo")
    );
}

/// 読んでいる間にタブを閉じたら、読み終えても開かない（閉じたあとに選ばれたタブは、そのタブとして読む）
#[gpui_kit::test]
fn closing_a_tab_being_read_opens_nothing_once_read(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/b.txt");
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 2);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    release_reads(&host, &["/w/b.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
}

/// 読んでいる間の保存は止めて、読み込み中と知らせる（保存していない変更をまだ読んでいない空の中身で書かない）
#[gpui_kit::test]
fn saving_a_tab_being_read_is_refused(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/s");
    let session = session(vec![edited(&host, 1, "/w/a.txt", "unsaved\n")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"alpha\n"[..]));
    assert_eq!(
        selected_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
}

/// `:wqa` で、まだ読んでいない戻したタブに保存していない変更があっても、尋ねずに読み終えて書き終えるのを待ち、
/// 書けたら閉じる（書く予定の変更を「閉じる」で失わない）
#[gpui_kit::test]
fn write_quit_all_waits_for_a_restored_tab_to_be_read_and_written(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/s");
    run_command(cx, "wqa");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [2]);
    drop(workspace);
    release_reads(&host, &["/s"], cx);
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"changed\n"[..]));
    assert_eq!(cx.windows(), Vec::<gpui_kit::AnyWindowHandle>::new());
}

/// `:wqa` で読み終えて書こうとしたタブが書けなかったら、そこで尋ねる
#[gpui_kit::test]
fn write_quit_all_asks_when_the_restored_tab_cannot_be_written(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_unwritable("/w/b.txt"),
    );
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/s");
    run_command(cx, "wqa");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    release_reads(&host, &["/s"], cx);
    assert_eq!(
        cx.pending_prompt().map(|(message, _)| message),
        Some("Close \"b.txt\"?".to_string())
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2]);
}

/// ほかのタブと比べるとき、相手がまだ読んでいない戻したタブなら、裏で読み終えてから差分を開く
#[gpui_kit::test]
fn comparing_with_a_restored_tab_opens_the_diff_once_it_is_read(cx: &mut TestAppContext) {
    let host = host();
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/w/b.txt");
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    release_reads(&host, &["/w/b.txt"], cx);
    let diff = selected_diff(&workspace, cx).expect("the diff tab is selected");
    let (old, new) = diff.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    });
    assert_eq!((&*old.text, &*new.text), ("beta\n", "alpha\n"));
}

/// 読んでいる途中のタブとは比べず、読み込み中と知らせる（空の中身と比べない）
#[gpui_kit::test]
fn comparing_with_a_tab_being_read_says_it_is_loading(cx: &mut TestAppContext) {
    let host = host();
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/w/b.txt");
    select_tab(&workspace, cx, 2);
    select_tab(&workspace, cx, 1);
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
}

// MARK: 読めなかったとき

/// 読んでいる間にほかのタブを選んでも、読めなければそのタブを閉じて、選んでいるタブで知らせる
#[gpui_kit::test]
fn a_tab_left_while_it_is_read_is_closed_when_it_cannot_be_opened(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            file(2, "/w/gone.txt"),
            file(3, "/w/b.txt"),
        ],
        1,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/w/gone.txt");
    select_tab(&workspace, cx, 2);
    select_tab(&workspace, cx, 1);
    release_reads(&host, &["/w/gone.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    assert_eq!(selected(&workspace, cx), 1);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        notice.starts_with("Cannot restore the tab for /w/gone.txt: "),
        "{notice}"
    );
}

/// 起動のときに選んでいたタブを読めなかった知らせは、引数を開き終えても読み終えるまで出さずに待ち、起動のときの
/// 問題・戻せなかったタブ・開けなかった引数の順に、1 度に出す
#[gpui_kit::test]
fn startup_notices_wait_until_the_selected_tab_is_read(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/locked.txt", "locked\n"),
    );
    host.set_readable("/w/locked.txt", false);
    host.hold_lane("/w/gone.txt");
    host.hold_lane("/w/locked.txt");
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let dyn_host: Arc<dyn crate::host::Host> = host.clone();
    let problems = [Message::new("Logging is not available")];
    let tabs = vec![file(1, "/w/gone.txt"), untitled(2, "memo")];
    let config = AppConfig::default();
    let remembered = Remembered::read(Some(session(tabs, 1)), dyn_host.as_ref());
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        Workspace::new(
            config,
            remembered,
            Launch::Normal,
            &problems,
            dyn_host,
            window,
            cx,
        )
    });
    cx.run_until_parked();
    open_arguments(&workspace, cx, &["/w/locked.txt"]);
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
    release_reads(&host, &["/w/gone.txt", "/w/locked.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [2]);
    let shown = notices_shown(&workspace, cx);
    let [notice] = &shown[..] else {
        unreachable!("1 度に出す: {shown:?}");
    };
    // 起動のときの問題・戻せなかったタブ・開けなかった引数の順
    let at = |part: &str| notice.find(part);
    let order = (
        at("Logging is not available"),
        at("/w/gone.txt"),
        at("/w/locked.txt"),
    );
    assert!(
        matches!(order, (Some(problem), Some(gone), Some(locked)) if problem < gone && gone < locked),
        "{notice}"
    );
}
