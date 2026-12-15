//! 終了するとき・ウインドウを閉じるときに、裏で書いている保存と、終わる前の設定・データのフォルダの書き出しを待つ。
//!
//! 閉じるウインドウは、画面のスレッドを止めずに、そのウインドウの保存と書き出しを書き終えるまで待ってから閉じる
//! （時間の上限はない）。待つ前に 1 度セッションを書き出す（書いているタブは、保存していない変更として本文ごと）。
//! 待つ間は覆いが編集を止め、少し待ってから（[`SHOW_DELAY`]）「保存の終わりを待っています」と「待たずに終了」の
//! ボタンを出す。その場で書いている保存があれば、ボタンのそばに書きかけになりうると出す。ほかのウインドウは動く。
//! OS から直に終了を頼まれたときだけは、[`EXIT_WAIT_LIMIT`] までブロックして待つ。
//!
//! 保存は、ファイルのレーンを止めて（[`MemoryHost::hold_lane`]）書き始めたところで止め、離して
//! （[`MemoryHost::release_lane`]）書き終える。ブロックして待つときに書き終えるまでの時間は
//! [`MemoryHost::writes_take`] で決める（本物の時間は進めない）。
//!
//! [`host`] の a.txt はハードリンクのあるファイル（その場で書く）、[`renaming_host`] の a.txt はふつうのファイル
//! （名前を替えて保存する）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, Modifiers, TestAppContext, VisualTestContext};
use zz_core::app::document::Changes;
use zz_core::app::save_method::WritePhase;
use zz_core::app::tabs::TabId;

use super::background_io_tests::persisted_tab;
use super::{
    AFTER_PERSIST, act, input, open_path, open_with, palette_open, press, selected_document_text,
    tab_ids, with_vim,
};
use crate::actions::{NewTab, Quit};
use crate::host::memory::MemoryHost;
use crate::host::{DataKind, JobKind, Session};
use crate::test_support::{capture_log, click, render};
use crate::workspace::Workspace;
use crate::workspace::close::EXIT_WAIT_LIMIT;
use crate::workspace::exit_wait::SHOW_DELAY;

/// 応答しないディスク（ブロックして待っても書き終えない）
const NEVER: Duration = Duration::MAX;

fn run_command(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

/// a.txt はハードリンクのあるファイル（その場で書く）、b.txt はふつうのファイル（名前を替えて保存する）
fn host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_hard_link("/w/a.txt")
            .with_file("/w/b.txt", "def\n"),
    )
}

/// a.txt・b.txt のある、名前を替えて保存する外界
fn renaming_host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    )
}

/// 待たせている保存の一時ファイルのパス（頼まれた順。名前を替える保存だけ）
fn held_temporaries(host: &MemoryHost) -> Vec<PathBuf> {
    host.held_write_phases()
        .into_iter()
        .filter_map(|phase| match phase {
            WritePhase::ViaTemporary(temporary) => Some(temporary),
            _ => None,
        })
        .collect()
}

/// 最後に書き出したセッションの、保存の一時ファイル
fn session_temporaries(host: &MemoryHost) -> Vec<PathBuf> {
    host.last_session()
        .map_or_else(Vec::new, |session| session.save_temporaries)
}

/// a.txt を開いてセッションを書き出してから、`x` と `:w` をし、書くのを待たせたままにする
fn write_a<'a>(
    host: &Arc<MemoryHost>,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    (workspace, cx)
}

/// 開いているタブで `x` と `:w` をし、書くのを待たせたままにする
fn write_selected(host: &MemoryHost, cx: &mut VisualTestContext, path: &str) {
    host.hold_lane(path);
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing(path);
}

/// ウインドウを閉じる（OS の閉じるボタン）。閉じてよいと答えたら、本物のプラットフォームと同じくウインドウを消す。
/// 閉じたかを返す
pub(super) fn close_window(cx: &mut VisualTestContext) -> bool {
    let closes = cx.simulate_close();
    if closes {
        cx.update(|window, _| window.remove_window());
    }
    cx.run_until_parked();
    closes
}

/// 本物のアプリと同じく、アプリ全体の終了の受け口を付ける（Workspace の終了は、閉じてよければここに渡す）
pub(super) fn quit_through_the_app(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        cx.on_action(|_: &Quit, cx| Workspace::quit(cx));
    });
}

/// 待つ間の覆いに、題とボタンが出ているか（描いてから見る）
fn wait_shown(cx: &mut VisualTestContext) -> bool {
    shows(cx, "exit-wait-panel")
}

/// 「待たずに終了」のそばに、書きかけになりうると出ているか
fn in_place_noted(cx: &mut VisualTestContext) -> bool {
    shows(cx, "exit-wait-in-place")
}

fn shows(cx: &mut VisualTestContext, id: &'static str) -> bool {
    render(cx);
    cx.update(|window, _| window.try_find(id).is_some())
}

/// 覆いを出すまでの時間を過ぎる
fn pass_the_show_delay(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(SHOW_DELAY);
    cx.run_until_parked();
}

// MARK: 入口ごとに、画面を止めずに待ってから閉じる

/// OS の閉じるボタン: ブロックして待たずに閉じないと答え、保存を書き終えたらウインドウを閉じる。待つ間、名前を
/// 替える保存も手放さない
#[gpui_kit::test]
fn closing_the_window_waits_for_the_write_and_then_closes(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(host.write_waits(), Vec::<Duration>::new());
    assert_eq!(cx.windows().len(), 1);
    assert!(
        matches!(
            host.held_write_phases().as_slice(),
            [WritePhase::ViaTemporary(_)]
        ),
        "{:?}",
        host.held_write_phases()
    );
    assert_eq!(host.release_lane("/w/a.txt"), 1);
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

/// 終了のコマンド: ブロックして待たず、保存を書き終えたらウインドウを閉じる
#[gpui_kit::test]
fn the_quit_command_waits_for_the_write_and_then_closes(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    quit_through_the_app(cx);
    act(cx, Quit);
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.write_waits(), Vec::<Duration>::new());
    assert_eq!(cx.windows().len(), 1);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 書いているタブを捨てて最後のタブまで閉じたとき（`:qa!`）: ブロックして待たず、保存を書き終えたらウインドウを
/// 閉じる
#[gpui_kit::test]
fn closing_the_last_tab_while_writing_waits_for_the_write_and_then_closes(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    run_command(cx, "qa!");
    assert_eq!(host.write_waits(), Vec::<Duration>::new());
    assert_eq!(cx.windows().len(), 1);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 終了のコマンドは、どのウインドウも閉じる: 待つものがないウインドウはすぐ閉じ、書いているウインドウは書き終えて
/// から閉じる
#[gpui_kit::test]
fn the_quit_command_closes_each_window_once_its_writes_end(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (idle, idle_cx) = open_with(cx, &host, None, with_vim());
    drop(idle);
    idle_cx.run_until_parked();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    let writing = cx.update(|window, _| window.window_handle());
    quit_through_the_app(cx);
    act(cx, Quit);
    assert_eq!(cx.windows(), [writing]);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

// MARK: 待つ間

/// 「保存の終わりを待っています」は、少し待ってから出す。名前を替える保存だけなら、書きかけになりうるとは出さない
#[gpui_kit::test]
fn the_wait_is_shown_only_after_a_short_delay(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    assert!(!close_window(cx));
    assert!(!wait_shown(cx));
    cx.executor()
        .advance_clock(SHOW_DELAY.saturating_sub(Duration::from_millis(1)));
    cx.run_until_parked();
    assert!(!wait_shown(cx));
    let logged = capture_log(|| {
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.run_until_parked();
    });
    assert!(wait_shown(cx));
    assert!(!in_place_noted(cx));
    assert!(
        logged.iter().any(|line| line.text == "app.exit_wait_shown"),
        "{logged:?}"
    );
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// すぐ書き終える保存なら、覆いの題もボタンも出さずに閉じる
#[gpui_kit::test]
fn a_write_that_ends_soon_closes_the_window_without_showing_the_wait(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    let logged = capture_log(|| {
        assert!(!close_window(cx));
        cx.executor().advance_clock(SHOW_DELAY / 2);
        host.release_lane("/w/a.txt");
        cx.run_until_parked();
        cx.executor().advance_clock(SHOW_DELAY);
        cx.run_until_parked();
    });
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert!(
        !logged.iter().any(|line| line.text == "app.exit_wait_shown"),
        "{logged:?}"
    );
}

/// その場で書いている保存があれば、「待たずに終了」のそばに書きかけになりうると出す
#[gpui_kit::test]
fn an_in_place_save_is_noted_beside_the_button(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    assert_eq!(host.held_write_phases(), [WritePhase::InPlace]);
    assert!(!close_window(cx));
    pass_the_show_delay(cx);
    assert!(wait_shown(cx));
    assert!(in_place_noted(cx));
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 書きかけになりうるという注記は、描くたびに見る（覆いを出したあとでその場で書き始めた保存も、描き直せば出す）
#[gpui_kit::test]
fn an_in_place_save_that_starts_after_the_wait_is_shown_is_noted_when_redrawn(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    drop(workspace);
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    assert_eq!(host.held_write_phases(), Vec::<WritePhase>::new());
    assert!(!close_window(cx));
    pass_the_show_delay(cx);
    assert!(wait_shown(cx));
    assert!(!in_place_noted(cx));
    host.release_until_writing("/w/a.txt");
    assert_eq!(host.held_write_phases(), [WritePhase::InPlace]);
    assert!(in_place_noted(cx));
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 待つ間、閉じるウインドウは編集を受けない（打った字も、タブを足す操作も届かない）
#[gpui_kit::test]
fn the_closing_window_takes_no_edits_while_waiting(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    assert!(!close_window(cx));
    let text = selected_document_text(&workspace, cx);
    let tabs = tab_ids(&workspace, cx);
    input(cx, "x");
    press(cx, "i");
    input(cx, "typed");
    act(cx, NewTab);
    pass_the_show_delay(cx);
    input(cx, "x");
    assert_eq!(selected_document_text(&workspace, cx), text);
    assert_eq!(tab_ids(&workspace, cx), tabs);
    drop(workspace);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 待つ間、Shift を 2 回押しても、閉じるウインドウにすべてを検索を開かない
#[gpui_kit::test]
fn shift_twice_opens_nothing_while_waiting(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    assert!(!close_window(cx));
    for _ in 0..2 {
        cx.simulate_modifiers_change(Modifiers::shift());
        cx.simulate_modifiers_change(Modifiers::none());
    }
    assert!(!palette_open(&workspace, cx));
    drop(workspace);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 待つのは閉じるウインドウだけ。ほかのウインドウは、待つ間も編集でき、閉じない
#[gpui_kit::test]
fn other_windows_keep_working_while_a_window_waits(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (first, first_cx) = write_a(&host, cx);
    drop(first);
    assert!(!close_window(first_cx));
    let (second, second_cx) = open_with(cx, &host, None, with_vim());
    let second_window = second_cx.update(|window, _| window.window_handle());
    open_path(&second, second_cx, "/w/b.txt");
    input(second_cx, "x");
    assert_eq!(
        selected_document_text(&second, second_cx).as_deref(),
        Some("ef\n")
    );
    host.release_lane("/w/a.txt");
    second_cx.run_until_parked();
    assert_eq!(second_cx.windows(), [second_window]);
    drop(second);
}

/// 待つ前に、書いているタブを保存していない変更として本文ごと書き出す（書き終えずにプロセスが終わっても、本文を
/// 失わない）
#[gpui_kit::test]
fn the_session_is_written_with_the_text_before_waiting(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    let texts = host.session_text_writes().len();
    assert!(!close_window(cx));
    assert_eq!(host.session_text_writes()[texts..], [2]);
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    assert_eq!(
        a.text.and_then(|text| text.loaded()).as_deref(),
        Some("bc\n")
    );
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
}

/// 書き終えたら、閉じる前にもう 1 度書き出す（保存済みのファイルに戻る）
#[gpui_kit::test]
fn the_session_is_written_again_once_the_write_ends(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    assert!(!close_window(cx));
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Saved);
    assert!(a.text.is_none());
}

/// 終わる前の書き出し（セッション）も、ブロックせずに書き終えるまで待ってから閉じる（データのレーンを止めたまま
/// 閉じても、画面は止まらない）
#[gpui_kit::test]
fn closing_the_window_waits_for_the_session_write_without_blocking(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    drop(workspace);
    let lane = host.data_lane(DataKind::PersistSession);
    host.hold_lane(&lane);
    let written = host.sessions().len();
    assert!(!close_window(cx));
    assert_eq!(cx.windows().len(), 1);
    pass_the_show_delay(cx);
    assert!(wait_shown(cx));
    assert!(!in_place_noted(cx));
    assert_eq!(host.sessions().len(), written);
    host.release_lane(&lane);
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.sessions().len(), written + 1);
}

// MARK: 待たずに終了

/// 「待たずに終了」: 名前を替える保存を手放して、すぐ閉じる。元のファイルは前のまま、変更は保存していない変更として
/// 本文ごと、一時ファイルのパスと一緒にセッションに残る。手放した保存は、あとで書き終えても名前を替えない
#[gpui_kit::test]
fn quitting_without_waiting_abandons_the_rename_save_and_closes(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    let temporaries = held_temporaries(&host);
    assert_eq!(temporaries.len(), 1, "{:?}", host.held_write_phases());
    assert!(!close_window(cx));
    pass_the_show_delay(cx);
    let logged = capture_log(|| click(cx, "exit-wait-quit"));
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert!(
        logged
            .iter()
            .any(|line| line.text == "file.writes_abandoned count=1"),
        "{logged:?}"
    );
    assert!(
        logged
            .iter()
            .any(|line| line.text == "app.exit_wait_abandoned saves=1 in_place=0"),
        "{logged:?}"
    );
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    assert_eq!(
        a.text.and_then(|text| text.loaded()).as_deref(),
        Some("bc\n")
    );
    assert_eq!(session_temporaries(&host), temporaries);
    assert_eq!(
        host.held_write_phases(),
        [WritePhase::Abandoned {
            temporary: temporaries.first().cloned()
        }]
    );
    assert_eq!(host.release_lane("/w/a.txt"), 1);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(host.save_methods(), []);
}

/// その場で書いている保存は手放せない: 「待たずに終了」は名前を替える保存だけを手放して閉じる
#[gpui_kit::test]
fn quitting_without_waiting_abandons_only_the_rename_saves(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx);
    open_path(&workspace, cx, "/w/b.txt");
    write_selected(&host, cx, "/w/b.txt");
    drop(workspace);
    let temporaries = held_temporaries(&host);
    assert_eq!(temporaries.len(), 1, "{:?}", host.held_write_phases());
    assert!(!close_window(cx));
    pass_the_show_delay(cx);
    assert!(in_place_noted(cx));
    let logged = capture_log(|| click(cx, "exit-wait-quit"));
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert!(
        logged
            .iter()
            .any(|line| line.text == "app.exit_wait_abandoned saves=2 in_place=1"),
        "{logged:?}"
    );
    assert_eq!(
        host.held_write_phases(),
        [
            WritePhase::InPlace,
            WritePhase::Abandoned {
                temporary: temporaries.first().cloned()
            }
        ]
    );
    assert_eq!(session_temporaries(&host), temporaries);
}

/// 終わる前の書き出しを待っている間の「待たずに終了」は、書き終えるのを待たずに閉じる
#[gpui_kit::test]
fn quitting_without_waiting_does_not_wait_for_the_session_write(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    drop(workspace);
    let lane = host.data_lane(DataKind::PersistSession);
    host.hold_lane(&lane);
    assert!(!close_window(cx));
    pass_the_show_delay(cx);
    click(cx, "exit-wait-quit");
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    host.release_lane(&lane);
}

// MARK: OS から直に終了を頼まれたとき

/// 閉じてよいかを確かめずに終了したとき（OS から直に終了を頼まれた）は、上限まで待ったあと、書き終えなかった名前を
/// 替える保存を手放す（尋ねる先はない）
#[gpui_kit::test]
fn quitting_directly_abandons_the_rename_saves_after_waiting(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    host.writes_take(NEVER);
    // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
    cx.cx.clone().quit();
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert!(
        matches!(
            host.held_write_phases().as_slice(),
            [WritePhase::Abandoned { temporary: Some(_) }]
        ),
        "{:?}",
        host.held_write_phases()
    );
    assert_eq!(session_temporaries(&host).len(), 1);
    drop(workspace);
}

/// 閉じるウインドウが待っている間に OS から直に終了を頼まれたら、そこから上限までブロックして待ち、書き終え
/// なかった名前を替える保存を手放す
#[gpui_kit::test]
fn quitting_directly_while_a_window_waits_waits_up_to_the_limit(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    host.writes_take(NEVER);
    assert!(!close_window(cx));
    cx.cx.clone().quit();
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert!(
        matches!(
            host.held_write_phases().as_slice(),
            [WritePhase::Abandoned { temporary: Some(_) }]
        ),
        "{:?}",
        host.held_write_phases()
    );
    assert_eq!(session_temporaries(&host).len(), 1);
    drop(workspace);
}

// MARK: 保存の一時ファイル

/// 書き出しの合間でも、一時ファイルに書いている保存の一時ファイルはセッションに書く（落ちたときに残ったものを、
/// 次の起動で消す）
#[gpui_kit::test]
fn the_temporary_of_a_save_in_progress_is_written_to_the_session(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx);
    drop(workspace);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(session_temporaries(&host), held_temporaries(&host));
    assert_eq!(session_temporaries(&host).len(), 1);
}

// MARK: 前の起動が残した一時ファイルを消す

/// 保存の一時ファイルを `paths` に持つ、空のセッション
fn session_with_temporaries(paths: &[&str]) -> Session {
    Session {
        tabs: Vec::new(),
        selected: Some(TabId::new(1)),
        save_temporaries: paths.iter().map(PathBuf::from).collect(),
    }
}

/// 起動のとき、セッションに残った保存の一時ファイルを消すよう頼み、消せずに残ったものだけを次の書き出しに残す
#[gpui_kit::test]
fn leftover_temporaries_are_removed_on_startup_and_only_the_kept_ones_stay(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/.a.txt.zz-1-0.tmp", "half")
            .with_unremovable("/w/.b.txt.zz-1-0.tmp"),
    );
    let session = session_with_temporaries(&["/w/.a.txt.zz-1-0.tmp", "/w/.b.txt.zz-1-0.tmp"]);
    let (_workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(
        host.temporary_removals(),
        [
            PathBuf::from("/w/.a.txt.zz-1-0.tmp"),
            PathBuf::from("/w/.b.txt.zz-1-0.tmp")
        ]
    );
    assert_eq!(host.bytes("/w/.a.txt.zz-1-0.tmp"), None);
    assert_eq!(
        session_temporaries(&host),
        [PathBuf::from("/w/.b.txt.zz-1-0.tmp")]
    );
}

/// 一時ファイルは、それぞれのパスのレーンで消す: 応答しないフォルダの一時ファイルがあっても、ほかの一時ファイルは
/// 消える。全部消し終えるまでは、セッションに読んだ一覧をそのまま残す
#[gpui_kit::test]
fn a_stuck_temporary_does_not_keep_the_others_from_being_removed(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/.a.txt.zz-1-0.tmp", "half")
            .with_file("/far/.b.txt.zz-1-0.tmp", "half"),
    );
    host.hold_lane("/far/.b.txt.zz-1-0.tmp");
    let session = session_with_temporaries(&["/w/.a.txt.zz-1-0.tmp", "/far/.b.txt.zz-1-0.tmp"]);
    let (_workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/.a.txt.zz-1-0.tmp"), None);
    assert_eq!(
        host.queued("/far/.b.txt.zz-1-0.tmp"),
        [JobKind::RemoveTemporary]
    );
    host.release_lane("/far/.b.txt.zz-1-0.tmp");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(host.bytes("/far/.b.txt.zz-1-0.tmp"), None);
    assert_eq!(session_temporaries(&host), Vec::<PathBuf>::new());
}

/// セッションを持たないウインドウ（ほかの zz がセッションを使っている）は、一時ファイルを消さない（持ち主の zz が
/// 書いている途中かもしれない）
#[gpui_kit::test]
fn a_window_without_the_session_does_not_remove_temporaries(cx: &mut TestAppContext) {
    let host = renaming_host();
    let session = session_with_temporaries(&["/w/.a.txt.zz-1-0.tmp"]);
    let (_workspace, cx) = super::open_launched(
        cx,
        &host,
        Some(session),
        with_vim(),
        zz_core::cli::Launch::SessionHeld,
    );
    cx.run_until_parked();
    assert_eq!(host.temporary_removals(), Vec::<PathBuf>::new());
}

/// セッションに残す一時ファイルは、新しいほうから 100 個まで（消せないものが増え続けない）
#[gpui_kit::test]
fn at_most_a_hundred_temporaries_are_kept_in_the_session(cx: &mut TestAppContext) {
    let paths: Vec<String> = (0..100)
        .map(|n| format!("/w/.a.txt.zz-1-{n}.tmp"))
        .collect();
    let mut host = MemoryHost::default().with_file("/w/a.txt", "abc\n");
    for path in &paths {
        host = host.with_unremovable(path);
    }
    let host = Arc::new(host);
    let names: Vec<&str> = paths.iter().map(String::as_str).collect();
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session_with_temporaries(&names)),
        with_vim(),
    );
    open_path(&workspace, cx, "/w/a.txt");
    host.hold_lane("/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    let kept = session_temporaries(&host);
    assert_eq!(kept.len(), 100);
    assert_eq!(kept.first(), Some(&PathBuf::from("/w/.a.txt.zz-1-1.tmp")));
    assert_eq!(kept.last(), held_temporaries(&host).first());
    host.release_lane("/w/a.txt");
}

// MARK: テキストのタブ

/// a.txt をテキストのタブで開いてセッションを書き出してから、`typed` を打って `command` を打ち、`held` のレーンの
/// 保存を書き始めたところで待たせたままにする
fn write_in_text_tab<'a>(
    host: &Arc<MemoryHost>,
    cx: &'a mut TestAppContext,
    typed: &str,
    command: &str,
    held: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let config = crate::text_tab::testing::text_pane_config();
    let (workspace, cx) = open_with(cx, host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    host.hold_lane(held);
    input(cx, typed);
    run_command(cx, command);
    host.release_until_writing(held);
    (workspace, cx)
}

/// テキストのタブで書いている `:w ファイル` の写しも、ウインドウを閉じるときに書き終えるまで待つ
#[gpui_kit::test]
fn closing_the_window_waits_for_a_copy_written_from_a_text_tab(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_in_text_tab(&host, cx, "x", "w /w/copy.txt", "/w/copy.txt");
    // 別の名前への `:w ファイル` は、書く前に、保存先が自分のファイルかを調べる（止めているレーンでは、調べる仕事
    // だけが進んだ）。その答えを受け取って、写しを書き始めるまで進める
    cx.run_until_parked();
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(host.release_lane("/w/copy.txt"), 1);
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.bytes("/w/copy.txt").as_deref(), Some(&b"bc\n"[..]));
}

/// テキストのタブで書いている間に預かった保存（書いている間の `:w`）も、ウインドウを閉じる前に書き終える（書き
/// 終えた処理が次の保存を始めるのを待ってから、まだ書いている保存を見直す）
#[gpui_kit::test]
fn closing_the_window_waits_for_a_save_queued_in_a_text_tab(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_in_text_tab(&host, cx, "x", "w", "/w/a.txt");
    input(cx, "x");
    run_command(cx, "w");
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(host.release_lane("/w/a.txt"), 1);
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"c\n"[..]));
}

/// 書いているテキストのタブを捨てて最後のタブまで閉じたとき（`:qa!`）も、保存を書き終えてからウインドウを閉じる
#[gpui_kit::test]
fn closing_the_last_text_tab_while_writing_waits_for_the_write(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_in_text_tab(&host, cx, "x", "w", "/w/a.txt");
    drop(workspace);
    run_command(cx, "qa!");
    assert_eq!(cx.windows().len(), 1);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

/// 書いているテキストのタブは、保存していない変更がなくても（変えずに `:w`）、待つ前の書き出しでは保存していない
/// 変更として本文ごと書き出す（書き終えずにプロセスが終わっても、本文を失わない）
#[gpui_kit::test]
fn the_session_keeps_the_text_of_a_text_tab_written_without_changes(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_in_text_tab(&host, cx, "", "w", "/w/a.txt");
    drop(workspace);
    assert!(!close_window(cx));
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    assert_eq!(
        a.text.and_then(|text| text.loaded()).as_deref(),
        Some("abc\n")
    );
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Saved);
    assert!(a.text.is_none());
}

/// 書いているテキストのタブは、書き終えるまで前に書き出した中身のまま書き出す（書きかけの間に、保存と同じ量の
/// 本文を書き出さない）
#[gpui_kit::test]
fn the_session_keeps_a_text_tab_being_written_as_last_written(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_in_text_tab(&host, cx, "x", "w", "/w/a.txt");
    let texts = host.session_text_writes().len();
    cx.executor().advance_clock(AFTER_PERSIST * 4);
    cx.run_until_parked();
    assert_eq!(
        host.session_text_writes().len(),
        texts,
        "書いている間に本文を書き出した"
    );
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Saved, "前の中身のまま");
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    drop(workspace);
}
