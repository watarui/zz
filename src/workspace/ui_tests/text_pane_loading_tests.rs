//! テキストのタブで開くときの、ファイルを開く途中と、戻したタブ（後回しのタブ）を読む途中。
//!
//! 読んでいる間は読み込み中の表示（`LoadingView`）を出して、打ったキーを受けず（アプリのコマンドはウインドウが
//! 受ける）、読み終えたらテキストのタブになることと、読んでいる間の閉じる・`:wa`・終了・セッション・タブバー・
//! ファイルの検索のプレビュー・比べると、読み終えた直後の元に戻すを確かめる。`:wa` と比べる相手にしたときは、
//! 読み終えたテキストのタブで書く・比べる。読むのを待たせるのは [`MemoryHost::hold_lane`]（読むファイルのレーンと、
//! セッションの本文のファイルのフォルダ `/s` のレーン）。戻したタブを裏で読む流れ（選ぶ・読めないとき・起動の
//! 知らせ）は `deferred_loading_tests` と `held_lane_tests` にある。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Changes, FileWork, KnownDisk, Location};
use zz_core::app::tabs::TabId;
use zz_core::vim::ModeKind;

use super::deferred_loading_tests::{
    compare_with_tab, edited, host, persist_now, release_reads, run_command, saved_text, titles,
};
use super::{
    act, file, input, last_notice, open_arguments, open_path, open_with, palette_open, press,
    primary, save_skipped_lines, select_tab, selected, selected_diff, session, tab_ids, untitled,
};
use crate::actions::{CloseTab, CompareWithClipboard, GoToFile, Quit, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::host::{JobKind, Session, SessionText};
use crate::tab_content::TabContent;
use crate::test_support::capture_log;
use crate::text_tab::testing::{selected_tab, text_pane_config};
use crate::workspace::tab_slot::TabSlot;
use crate::workspace::{StillReading, Workspace};

/// タブに載せているものの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// テキストのタブ
    Text,
    /// 読み込み中の表示
    Loading,
    /// 文書の画面
    Document,
    /// 差分のタブ
    Diff,
    /// まだ画面を作っていない後回しのタブ
    NotYetCreated,
}

/// タブ `id` に載せているものの種類
fn kind(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> Option<Kind> {
    workspace.read_with(cx, |workspace, _| {
        let slot = workspace.slots.get(&TabId::new(id))?;
        Some(match slot {
            TabSlot::Deferred(_) => Kind::NotYetCreated,
            TabSlot::Shown { content, .. } | TabSlot::Loading { content, .. } => match content {
                TabContent::Text(_) => Kind::Text,
                TabContent::Loading(_) => Kind::Loading,
                TabContent::Document(_) => Kind::Document,
                TabContent::Diff(_) => Kind::Diff,
            },
        })
    })
}

/// 選んでいるタブに載せているものの種類
fn selected_kind(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Kind> {
    let id = selected(workspace, cx);
    kind(workspace, cx, id)
}

/// タブ `id` のテキストのタブの中身
fn text_of(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        match workspace.content(TabId::new(id))? {
            TabContent::Text(tab) => Some(tab.read(cx).text()),
            TabContent::Loading(_) | TabContent::Document(_) | TabContent::Diff(_) => None,
        }
    })
}

/// 選んでいるテキストのタブの中身
fn selected_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    let id = selected(workspace, cx);
    text_of(workspace, cx, id)
}

/// 選んでいる読み込み中の表示の、裏のスレッドでしている読み書きと、下のバーに出している知らせ
fn selected_loading(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(Option<FileWork>, Option<String>)> {
    workspace.read_with(cx, |workspace, cx| match workspace.selected_content()? {
        TabContent::Loading(view) => {
            let view = view.read(cx);
            let notice = view.shown_notice().map(|(text, _)| text.to_string());
            Some((view.file_work(), notice))
        }
        TabContent::Text(_) | TabContent::Document(_) | TabContent::Diff(_) => None,
    })
}

/// タブバーに出す名前（並びの順。40 桁に切り詰めたもの）
fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .map(|(_, slot)| slot.label(cx))
            .collect()
    })
}

/// まだ読んでいるもの
fn still_reading(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<StillReading> {
    workspace.read_with(cx, Workspace::still_reading)
}

/// テキストのタブで開くウインドウ（Vim のキー）を、セッション `session` から開く
fn open_text_pane<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_with(cx, host, session, text_pane_config())
}

/// `/w/a.txt`（3 行）と `/w/b.txt` のある外界
fn lines_host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "one\ntwo\nthree\n")
            .with_file("/w/b.txt", "beta\n"),
    )
}

// MARK: ファイルを開く途中

/// ファイルを開く間は、読み込み中の表示のタブをすぐ出し（タブバーにはファイルの名前。まだ読んでいるものに入る）、
/// 読み終えたら同じタブをテキストのタブにする
#[gpui_kit::test]
fn a_file_being_opened_shows_the_loading_view_and_becomes_a_text_tab(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    open_arguments(&workspace, cx, &[]);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    assert_eq!(
        selected_loading(&workspace, cx),
        Some((Some(FileWork::Reading), None))
    );
    assert_eq!(labels(&workspace, cx), ["Untitled", "a.txt"]);
    assert_eq!(
        still_reading(&workspace, cx),
        [StillReading::Tab(Some(PathBuf::from("/w/a.txt")))]
    );

    release_reads(&host, &["/w/a.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Text));
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("alpha\n"));
    assert_eq!(still_reading(&workspace, cx), []);
    // 読み終えたテキストのタブにフォーカスがあり、打てる
    input(cx, "x");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("lpha\n"));
}

/// 読み込み中に打ったキーは受けない（Vim の Insert に入って打つ・`dd`・打ちかけの `d`・`/` の検索・`:` のパレット）。
/// 読み終えたテキストのタブは、Normal モードで、中身は読んだまま、検索バーも閉じている
#[gpui_kit::test]
fn keys_typed_while_a_file_is_opened_are_not_received(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    input(cx, "ix");
    press(cx, "escape");
    input(cx, "dd");
    input(cx, "d");
    press(cx, "/");
    input(cx, "lph");
    press(cx, ":");
    assert!(!palette_open(&workspace, cx));

    release_reads(&host, &["/w/a.txt"], cx);
    let tab = selected_tab(&workspace, cx);
    let (text, mode, find_open, message) = tab.read_with(cx, |tab, _| {
        (tab.text(), tab.mode(), tab.find().is_open(), tab.message())
    });
    assert_eq!(text, "alpha\n");
    assert_eq!(mode, ModeKind::Normal);
    assert!(!find_open, "検索バーは開いていない");
    assert_eq!(message, None, "打ちかけのキーもコマンドラインもない");
}

/// 読み込み中も、アプリのコマンドのキー（新しいタブ・タブを閉じる）とパレットは、ウインドウに届く。読み込み中のタブは
/// 尋ねずに閉じ、読み終えても何も開かない
#[gpui_kit::test]
fn app_commands_reach_the_window_while_a_file_is_opened(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    press(cx, &primary("t"));
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    select_tab(&workspace, cx, 2);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    press(cx, &primary("w"));
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);

    release_reads(&host, &["/w/a.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    assert_eq!(last_notice(&workspace, cx), None);
}

/// 開けなかったファイルは、読み込み中の表示のタブを閉じて前に選んでいたタブに戻り、そこで知らせる
#[gpui_kit::test]
fn a_file_that_cannot_be_opened_closes_its_loading_view_and_tells(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/gone.txt");
    open_path(&workspace, cx, "/w/gone.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));

    release_reads(&host, &["/w/gone.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Text));
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot open /w/gone.txt: "), "{notice}");
    let message = selected_tab(&workspace, cx).read_with(cx, |tab, _| tab.message());
    assert_eq!(message, Some(notice));
}

/// 読み込み中の保存のキーは、書かずに読み込み中と知らせる。知らせは、読み終えて差し替えたテキストのタブでも出し続ける
#[gpui_kit::test]
fn saving_while_a_file_is_opened_says_it_is_loading(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    press(cx, &primary("s"));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
    assert_eq!(
        selected_loading(&workspace, cx),
        Some((
            Some(FileWork::Reading),
            Some("The file is still loading".to_string())
        ))
    );

    release_reads(&host, &["/w/a.txt"], cx);
    let message = selected_tab(&workspace, cx).read_with(cx, |tab, _| tab.message());
    assert_eq!(message.as_deref(), Some("The file is still loading"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"alpha\n"[..]));
}

/// パレットを出している間に読み終えても、キーはパレットに届いたまま。閉じると、読み終えたテキストのタブに届く
#[gpui_kit::test]
fn a_file_read_while_the_palette_is_open_leaves_the_keys_in_the_palette(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, ToggleSearchEverywhere);
    release_reads(&host, &["/w/a.txt"], cx);
    input(cx, "x");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("alpha\n"));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    input(cx, "x");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("lpha\n"));
}

/// 読み込み中に書き出したセッションには、開いているファイルを保存済みのファイルのタブとして残す（中身は書かない。
/// 次に戻すときに読み直す）
#[gpui_kit::test]
fn the_session_keeps_a_file_being_opened_as_a_saved_file_tab(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    let written = persist_now(&workspace, &host, cx);
    let kept = written
        .tabs
        .iter()
        .find(|tab| tab.tab.id == TabId::new(2))
        .expect("the tab being opened is kept");
    assert_eq!(
        kept.snapshot.location,
        Location::File(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(kept.snapshot.changes, Changes::Saved);
    assert_eq!(kept.text, None);
}

/// 読み込み中にウインドウを閉じても、尋ねずに閉じ、開いているファイルはセッションに残す
#[gpui_kit::test]
fn closing_the_window_while_a_file_is_opened_closes_it_without_asking(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    drop(workspace);
    assert!(super::exit_writes_tests::close_window(cx));
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(cx.windows(), Vec::<gpui_kit::AnyWindowHandle>::new());
    let session = host.last_session().expect("the session is written");
    assert!(
        session
            .tabs
            .iter()
            .any(|tab| tab.snapshot.location == Location::File(PathBuf::from("/w/a.txt"))),
        "{:?}",
        session.tabs
    );
}

/// 読み込み中に終了のコマンドを送っても、尋ねない（読み込み中のタブに失うものはない）
#[gpui_kit::test]
fn quitting_while_a_file_is_opened_does_not_ask(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    super::exit_writes_tests::quit_through_the_app(cx);
    act(cx, Quit);
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
}

/// ファイルの検索のプレビューは、読み込み中の表示のタブを、ディスクを読まずに空の中身で見せる
#[gpui_kit::test]
fn go_to_file_previews_a_file_being_opened_as_empty(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, GoToFile);
    input(cx, "a.txt");
    let rows = super::held_lane_tests::palette_rows(&workspace, cx);
    assert_eq!(rows.first().map(String::as_str), Some("[a.txt] | /w/"));
    assert_eq!(
        super::held_lane_tests::preview(&workspace, cx).as_deref(),
        Some("")
    );
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe]);
}

/// ほかのタブと比べるとき、相手がファイルを開いている途中のタブなら、比べずに読み込み中と知らせる
#[gpui_kit::test]
fn comparing_with_a_file_being_opened_says_it_is_loading(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    open_path(&workspace, cx, "/w/b.txt");
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    select_tab(&workspace, cx, 2);
    compare_with_tab(&workspace, cx, 3);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
}

/// 読み込み中の表示のタブを比べようとしても、比べずに読み込み中と知らせる（中身はまだない）
#[gpui_kit::test]
fn comparing_a_file_being_opened_says_it_is_loading(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    super::set_clipboard(cx, "alpha\n");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
}

// MARK: 戻したタブを読む途中

/// 起動のときに選んでいた戻したタブは、読み込み中の表示をすぐ出し（タブバーには残した名前）、打ったキーは受けない。
/// 読み終えたら同じタブをテキストのタブにし、打てる
#[gpui_kit::test]
fn a_restored_tab_shows_the_loading_view_and_becomes_a_text_tab(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/a.txt");
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(kind(&workspace, cx, 1), Some(Kind::Loading));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::NotYetCreated));
    assert_eq!(titles(&workspace, cx), ["a.txt", "b.txt"]);
    assert_eq!(labels(&workspace, cx), ["a.txt", "b.txt"]);
    input(cx, "ix");
    press(cx, "escape");

    release_reads(&host, &["/w/a.txt"], cx);
    assert_eq!(kind(&workspace, cx, 1), Some(Kind::Text));
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("alpha\n"));
    input(cx, "x");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("lpha\n"));
}

/// 読み込み中の表示で読んでいる間に閉じると、失うもの（無題のタブの中身）があれば確かめる（空の中身で答えない）
#[gpui_kit::test]
fn closing_a_restored_tab_in_the_loading_view_asks_if_its_text_would_be_lost(
    cx: &mut TestAppContext,
) {
    let host = host();
    host.hold_lane("/s");
    let mut memo = untitled(1, "");
    memo.text = Some(saved_text(&host, 1, "memo"));
    let session = session(vec![memo, file(2, "/w/a.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    act(cx, CloseTab);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    release_reads(&host, &["/s"], cx);
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("memo"));
}

/// 読み込み中の表示で読んでいる間に閉じたら、読み終えても開かない
#[gpui_kit::test]
fn closing_a_restored_tab_in_the_loading_view_opens_nothing_once_read(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/b.txt");
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 2);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    release_reads(&host, &["/w/b.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("alpha\n"));
}

/// 読めなかった戻したタブは、読み込み中の表示のタブを閉じて隣のタブを選び、知らせる
#[gpui_kit::test]
fn a_restored_file_that_is_gone_closes_its_loading_view_once_read(cx: &mut TestAppContext) {
    let host = host();
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/gone.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/w/gone.txt");
    select_tab(&workspace, cx, 2);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    release_reads(&host, &["/w/gone.txt"], cx);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Text));
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        notice.starts_with("Cannot restore the tab for /w/gone.txt: "),
        "{notice}"
    );
}

/// 読み込み中の表示で読んでいる間も、セッションには保存しておいた本文をそのまま書く（空の中身で、保存していない本文
/// を消さない）
#[gpui_kit::test]
fn the_session_keeps_the_saved_text_of_a_restored_tab_in_the_loading_view(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/s");
    let session = session(vec![edited(&host, 1, "/w/a.txt", "unsaved\n")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    let written = persist_now(&workspace, &host, cx);
    let kept = &written.tabs[0];
    assert_eq!(kept.snapshot.changes, Changes::Unsaved);
    assert!(
        matches!(&kept.text, Some(SessionText::File(_))),
        "{:?}",
        kept.text
    );
    release_reads(&host, &["/s"], cx);
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("unsaved\n"));
}

/// 読み込み中の表示で、保存していない変更のある戻したタブを読んでいる間にウインドウを閉じても、尋ねずに閉じ
/// （ふつうの起動では、保存していない変更はセッションに残る）、セッションには保存しておいた本文をそのまま書く
#[gpui_kit::test]
fn closing_the_window_while_a_restored_tab_is_read_keeps_its_saved_text(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/s");
    let session = session(vec![edited(&host, 1, "/w/a.txt", "unsaved\n")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    drop(workspace);
    assert!(super::exit_writes_tests::close_window(cx));
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    let written = host.last_session().expect("the session is written");
    let kept = &written.tabs[0];
    assert_eq!(kept.snapshot.changes, Changes::Unsaved);
    assert!(
        matches!(&kept.text, Some(SessionText::File(_))),
        "{:?}",
        kept.text
    );
}

/// `:wa` は、読み込み中の表示で読んでいる戻したタブを飛ばし、まだ読んでいない戻したタブは読み終えてから書く。
/// 飛ばしたタブは、書くタブを全部書き終えてから、まとめて知らせる
#[gpui_kit::test]
fn write_all_skips_a_restored_tab_in_the_loading_view(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            edited(&host, 1, "/w/a.txt", "unsaved\n"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
            untitled(3, ""),
        ],
        3,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/s");
    select_tab(&workspace, cx, 1);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    select_tab(&workspace, cx, 3);
    run_command(cx, "wa");
    assert_eq!(last_notice(&workspace, cx), None);
    release_reads(&host, &["/s"], cx);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tabs still loading were not saved: a.txt")
    );
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"changed\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"alpha\n"[..]));
    assert_eq!(kind(&workspace, cx, 1), Some(Kind::Text));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
}

/// 比べる相手が読み込み中の表示で読んでいる戻したタブなら、比べずに読み込み中と知らせる
#[gpui_kit::test]
fn comparing_with_a_restored_tab_in_the_loading_view_says_it_is_loading(cx: &mut TestAppContext) {
    let host = host();
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/w/b.txt");
    select_tab(&workspace, cx, 2);
    select_tab(&workspace, cx, 1);
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Loading));
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("The file is still loading")
    );
}

/// 起動の引数の `ファイル:行` で、読み込み中の表示で読んでいる戻したタブを選んだら、読み終えてテキストのタブにしたとき
/// にカーソルを置く
#[gpui_kit::test]
fn a_line_argument_for_a_restored_tab_being_read_places_the_cursor_once_read(
    cx: &mut TestAppContext,
) {
    let host = lines_host();
    host.hold_lane("/s");
    let restored = edited(&host, 1, "/w/a.txt", "one\ntwo\nthree\n");
    let session = session(vec![restored, file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    open_arguments(&workspace, cx, &["/w/a.txt:3"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    release_reads(&host, &["/s"], cx);
    let tab = selected_tab(&workspace, cx);
    assert_eq!(tab.read_with(cx, |tab, _| tab.text_cursor()), 8);
}

// MARK: 読み終えてから書く（`:wa`）

/// `:wa` は、まだ読んでいない戻したタブを裏で読み、テキストのタブにしてから書く（選ばない）
#[gpui_kit::test]
fn write_all_writes_a_restored_tab_as_a_text_tab_once_read(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::NotYetCreated));
    host.hold_lane("/s");
    run_command(cx, "wa");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"beta\n"[..]));
    release_reads(&host, &["/s"], cx);
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"changed\n"[..]));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
    assert_eq!(text_of(&workspace, cx, 2).as_deref(), Some("changed\n"));
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(last_notice(&workspace, cx), None);
}

/// `:wa` で読み終えてから書くテキストのタブも、戻したあとにほかで書き換えられていれば書かずに飛ばし、ほかの
/// 飛ばしたタブとまとめて知らせる（ログにも書く）。`:wa!` は上書きする
#[gpui_kit::test]
fn write_all_skips_a_restored_text_tab_whose_file_changed_elsewhere(cx: &mut TestAppContext) {
    let host = host();
    let mut edited = file(2, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.snapshot.disk = KnownDisk::from(host.stamp("/w/a.txt"));
    edited.text = Some("unsaved\n".into());
    let session = session(vec![untitled(1, ""), edited], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.write_file("/w/a.txt", "from vim\n");
    let logged = capture_log(|| run_command(cx, "wa"));
    assert_eq!(
        save_skipped_lines(&logged),
        ["file.save_skipped name=a.txt reason=changed_elsewhere"]
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"from vim\n"[..]));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt")
    );
    run_command(cx, "wa!");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"unsaved\n"[..]));
}

/// `:wqa` で、まだ読んでいない戻したタブに保存していない変更があっても、尋ねずに読み終えてテキストのタブで
/// 書き終えるのを待ち、書けたら閉じる
#[gpui_kit::test]
fn write_quit_all_waits_for_a_restored_text_tab_to_be_read_and_written(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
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

/// `:wqa` で読み終えて書こうとしたテキストのタブが書けなかったら、そこで尋ねる
#[gpui_kit::test]
fn write_quit_all_asks_when_the_restored_text_tab_cannot_be_written(cx: &mut TestAppContext) {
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
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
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
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
}

// MARK: 読み終えてから比べる

/// ほかのタブと比べるとき、相手がまだ読んでいない戻したタブなら、裏で読んでテキストのタブにしてから差分を開く
#[gpui_kit::test]
fn comparing_with_a_restored_tab_opens_the_diff_with_its_text_tab_once_read(
    cx: &mut TestAppContext,
) {
    let host = host();
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/w/b.txt");
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    release_reads(&host, &["/w/b.txt"], cx);
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
    let diff = selected_diff(&workspace, cx).expect("the diff tab is selected");
    let (old, new) = diff.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    });
    assert_eq!((&*old.text, &*new.text), ("beta\n", "alpha\n"));
}

// MARK: 読み終えた直後の元に戻す

/// 選んでいるテキストのタブに、保存していない変更があるか
fn selected_unsaved(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    selected_tab(workspace, cx).read_with(cx, |tab, _| tab.has_unsaved_changes())
}

/// ファイルを開く途中で読み終えた直後の `u` は何もしない（読み込み中の空の中身に戻らない）。ファイルは保存済みのまま
#[gpui_kit::test]
fn undo_right_after_opening_a_file_does_nothing(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_text_pane(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    release_reads(&host, &["/w/a.txt"], cx);
    input(cx, "u");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("alpha\n"));
    assert!(!selected_unsaved(&workspace, cx));
}

/// 戻したタブを読み終えた直後の `u` は何もしない（読み込み中の空の中身に戻らない）。ファイルは保存済みのまま
#[gpui_kit::test]
fn undo_right_after_reading_a_restored_tab_does_nothing(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/w/a.txt");
    let session = session(vec![file(1, "/w/a.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    release_reads(&host, &["/w/a.txt"], cx);
    input(cx, "u");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("alpha\n"));
    assert!(!selected_unsaved(&workspace, cx));
}

/// 保存していない変更を残した戻したタブは、読み終えても保存していない変更のまま。直後の `u` は何もしない
#[gpui_kit::test]
fn a_restored_tab_with_unsaved_changes_stays_unsaved(cx: &mut TestAppContext) {
    let host = host();
    host.hold_lane("/s");
    let session = session(vec![edited(&host, 1, "/w/a.txt", "edited\n")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(selected_kind(&workspace, cx), Some(Kind::Loading));
    release_reads(&host, &["/s"], cx);
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("edited\n"));
    assert!(selected_unsaved(&workspace, cx));
    input(cx, "u");
    assert_eq!(selected_text(&workspace, cx).as_deref(), Some("edited\n"));
    assert!(selected_unsaved(&workspace, cx));
}
