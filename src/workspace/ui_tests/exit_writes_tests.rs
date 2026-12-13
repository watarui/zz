//! 終了するとき・ウインドウを閉じるときに、裏で書いている保存を待つ上限と、上限を過ぎたときの問い。
//!
//! 待つのは閉じるウインドウの保存だけで、上限（[`EXIT_WAIT_LIMIT`]）まで。待つ前に 1 度セッションを書き出し（書いて
//! いるタブは、保存していない変更として本文ごと）、上限を過ぎても書き終えなければ「保存がまだ終わっていません」と
//! 尋ねる。保存は、ファイルのレーンを止めて（[`MemoryHost::hold_lane`]）書き始めたところで止め、待たれてから
//! 書き終えるまでの時間を [`MemoryHost::writes_take`] で決める（本物の時間は進めない）。
//!
//! 上限を過ぎて、残りがどれも名前を替える保存なら、尋ねずに手放して閉じる（元のファイルは前のまま、変更と一時
//! ファイルのパスはセッションに残る）。尋ねるのは、その場で書いている保存があるときだけ。そのため、問いを確かめる
//! テストの a.txt はハードリンクのあるファイル（その場で書く）にしてある。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::Changes;
use zz_core::app::save_method::WritePhase;
use zz_core::app::tabs::TabId;

use super::background_io_tests::persisted_tab;
use super::sensitive_tests::{choose, sample_secret};
use super::{AFTER_PERSIST, act, input, open_path, open_with, press, with_vim};
use crate::actions::Quit;
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::test_support::capture_log;
use crate::workspace::Workspace;
use crate::workspace::close::EXIT_WAIT_LIMIT;

/// 上限を過ぎたときの問い（題と説明）
fn unfinished_prompt() -> (String, String) {
    (
        "Saving is not finished".to_string(),
        "If you quit now, a file being saved may be left incomplete.".to_string(),
    )
}

/// 応答しないディスク（待っても書き終えない）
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

/// a.txt もふつうのファイル（名前を替えて保存する）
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

/// a.txt を開いてセッションを書き出してから、`x` と `:w` をし、書くのを待たせたままにする。待たせた保存は、待たれて
/// から `takes` で書き終える
fn write_a<'a>(
    host: &Arc<MemoryHost>,
    cx: &'a mut TestAppContext,
    takes: Duration,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    host.hold_lane("/w/a.txt");
    host.writes_take(takes);
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/a.txt");
    (workspace, cx)
}

/// ウインドウを閉じる（OS の閉じるボタン）。閉じてよいと答えたら、本物のプラットフォームと同じくウインドウを消す。
/// 閉じたかを返す
fn close_window(cx: &mut VisualTestContext) -> bool {
    let closes = cx.simulate_close();
    if closes {
        cx.update(|window, _| window.remove_window());
    }
    cx.run_until_parked();
    closes
}

/// 上限までに書き終えれば、尋ねずに閉じる（待つのは上限まで）
#[gpui_kit::test]
fn closing_the_window_closes_without_asking_when_the_write_ends_within_the_limit(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = write_a(
        &host,
        cx,
        EXIT_WAIT_LIMIT.saturating_sub(Duration::from_secs(1)),
    );
    drop(workspace);
    assert!(close_window(cx));
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 上限を過ぎても書き終えなければ、閉じずに「保存がまだ終わっていません」と尋ねる
#[gpui_kit::test]
fn closing_the_window_asks_when_the_write_outlasts_the_limit(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(
        &host,
        cx,
        EXIT_WAIT_LIMIT.saturating_add(Duration::from_secs(1)),
    );
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
}

/// 待つ前に、書いているタブを保存していない変更として本文ごと書き出す（書き終えずにプロセスが終わっても、本文を
/// 失わない）
#[gpui_kit::test]
fn the_session_is_written_with_the_text_before_waiting(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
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
}

/// 上限までに書き終えても、待つ前に本文ごと書き出している。閉じたあとの書き出しで、保存済みのファイルに戻る
#[gpui_kit::test]
fn the_session_written_before_waiting_is_replaced_once_the_write_ends(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, Duration::from_secs(5));
    drop(workspace);
    let texts = host.session_text_writes().len();
    assert!(close_window(cx));
    assert_eq!(host.session_text_writes()[texts..], [2], "待つ前の書き出し");
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Saved);
    assert!(a.text.is_none());
}

/// 「待つ」を選ぶと、もう 1 度上限まで待ち、書き終えたら閉じる
#[gpui_kit::test]
fn waiting_again_closes_the_window_once_the_write_ends(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(
        &host,
        cx,
        EXIT_WAIT_LIMIT.saturating_add(EXIT_WAIT_LIMIT / 2),
    );
    drop(workspace);
    assert!(!close_window(cx));
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    cx.simulate_prompt_answer("Wait");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT, EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 「待つ」を選んでも書き終えなければ、また尋ねる（閉じない）
#[gpui_kit::test]
fn waiting_again_asks_again_while_the_write_does_not_end(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    assert!(!close_window(cx));
    cx.simulate_prompt_answer("Wait");
    cx.run_until_parked();
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT, EXIT_WAIT_LIMIT]);
    assert_eq!(cx.windows().len(), 1);
}

/// 「終了する」を選ぶと、もう待たずに閉じる（ウインドウが消えるときにも待たない）。書いているタブは、保存して
/// いない変更として本文ごとセッションに残る
#[gpui_kit::test]
fn quitting_without_waiting_closes_the_window_and_keeps_the_text(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    assert!(!close_window(cx));
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    let a = persisted_tab(&host, "/w/a.txt");
    assert_eq!(a.snapshot.changes, Changes::Unsaved);
    assert_eq!(
        a.text.and_then(|text| text.loaded()).as_deref(),
        Some("bc\n")
    );
}

/// 終了のコマンドも、上限を過ぎたら尋ね、「終了する」でウインドウを閉じる
#[gpui_kit::test]
fn the_quit_command_asks_when_the_write_outlasts_the_limit(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    act(cx, Quit);
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(cx.windows().len(), 1);
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 書いているタブを捨てて最後のタブまで閉じたとき（`:qa!`）も、ウインドウを閉じる前に上限まで待ち、過ぎたら尋ねる
#[gpui_kit::test]
fn closing_the_last_tab_while_writing_asks_when_the_write_outlasts_the_limit(
    cx: &mut TestAppContext,
) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    run_command(cx, "qa!");
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(cx.windows().len(), 1);
    cx.simulate_prompt_answer("Quit");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 待つのは閉じるウインドウの保存だけ（ほかのウインドウの保存は、待ち終えても書いている途中のまま）
#[gpui_kit::test]
fn only_the_writes_of_the_closing_window_are_awaited(cx: &mut TestAppContext) {
    let host = host();
    let (first, first_cx) = write_a(&host, cx, Duration::ZERO);
    drop(first);
    let first_window = first_cx.update(|window, _| window.window_handle());
    let (second, second_cx) = open_with(cx, &host, None, with_vim());
    open_path(&second, second_cx, "/w/b.txt");
    host.hold_lane("/w/b.txt");
    input(second_cx, "x");
    run_command(second_cx, "w");
    host.release_until_writing("/w/b.txt");
    drop(second);
    assert!(close_window(second_cx));
    assert!(!second_cx.has_pending_prompt());
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    assert_eq!(second_cx.windows(), [first_window]);
    assert_eq!(
        host.release_lane("/w/a.txt"),
        1,
        "a.txt の保存はまだ書いている途中"
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

// MARK: 名前を替える保存は手放す

/// 上限を過ぎても、残りがどれも名前を替える保存なら、尋ねずに手放して閉じる。元のファイルは前のまま、変更は保存
/// していない変更として本文ごと、一時ファイルのパスと一緒にセッションに残る。手放した保存は、あとで書き終えても
/// 名前を替えない
#[gpui_kit::test]
fn a_rename_save_that_outlasts_the_limit_is_abandoned_without_asking(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    let temporaries = held_temporaries(&host);
    assert_eq!(temporaries.len(), 1, "{:?}", host.held_write_phases());
    let logged = capture_log(|| assert!(close_window(cx)));
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert!(
        logged
            .iter()
            .any(|line| line.text == "file.writes_abandoned count=1"),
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

/// 終了のコマンドも、残りがどれも名前を替える保存なら、尋ねずに手放して終了へ進む（そのあとウインドウが消える
/// ときは、もう待たない）
#[gpui_kit::test]
fn the_quit_command_abandons_rename_saves_without_asking(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    drop(workspace);
    act(cx, Quit);
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert!(
        matches!(
            host.held_write_phases().as_slice(),
            [WritePhase::Abandoned { temporary: Some(_) }]
        ),
        "{:?}",
        host.held_write_phases()
    );
    assert!(close_window(cx));
    assert_eq!(host.write_waits(), [EXIT_WAIT_LIMIT]);
    assert_eq!(session_temporaries(&host).len(), 1);
}

/// 閉じてよいかを確かめずに終了したとき（終了を直に頼まれた）も、上限まで待ったあと、書き終えなかった名前を替える
/// 保存は手放す（尋ねる先はない）
#[gpui_kit::test]
fn quitting_directly_abandons_the_rename_saves_after_waiting(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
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

/// その場で書いている保存が 1 つでもあれば尋ね、「終了する」で名前を替える保存だけを手放す（その場で書いている
/// 保存は手放せない）
#[gpui_kit::test]
fn quitting_abandons_only_the_rename_saves(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    open_path(&workspace, cx, "/w/b.txt");
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    drop(workspace);
    let temporaries = held_temporaries(&host);
    assert_eq!(temporaries.len(), 1, "{:?}", host.held_write_phases());
    assert!(!close_window(cx));
    assert_eq!(cx.pending_prompt(), Some(unfinished_prompt()));
    let logged = capture_log(|| {
        cx.simulate_prompt_answer("Quit");
        cx.run_until_parked();
    });
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert!(
        logged
            .iter()
            .any(|line| line.text == "file.writes_abandoned count=1"),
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

/// 「待つ」を選んだら、名前を替える保存も手放さずに待つ
#[gpui_kit::test]
fn waiting_does_not_abandon_the_rename_saves(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
    open_path(&workspace, cx, "/w/b.txt");
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    drop(workspace);
    assert!(!close_window(cx));
    cx.simulate_prompt_answer("Wait");
    cx.run_until_parked();
    assert!(
        matches!(
            host.held_write_phases().as_slice(),
            [WritePhase::InPlace, WritePhase::ViaTemporary(_)]
        ),
        "{:?}",
        host.held_write_phases()
    );
}

/// 機微なタブの保存の一時ファイルは、セッションに書かない（機微なファイルのパスを残さない）
#[gpui_kit::test]
fn the_temporary_of_a_sensitive_tab_is_not_written_to_the_session(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    choose(&workspace, cx, &sample_secret());
    host.hold_lane("/w/b.txt");
    input(cx, "x");
    run_command(cx, "w");
    host.release_until_writing("/w/b.txt");
    // ほかのタブを変えて、書き出しを起こす
    act(cx, crate::actions::SelectTab2);
    input(cx, "x");
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(held_temporaries(&host).len(), 1);
    assert!(host.last_session().is_some());
    assert_eq!(session_temporaries(&host), Vec::<PathBuf>::new());
    host.release_lane("/w/b.txt");
}

/// 書き出しの合間でも、一時ファイルに書いている保存の一時ファイルはセッションに書く（落ちたときに残ったものを、
/// 次の起動で消す）
#[gpui_kit::test]
fn the_temporary_of_a_save_in_progress_is_written_to_the_session(cx: &mut TestAppContext) {
    let host = renaming_host();
    let (workspace, cx) = write_a(&host, cx, NEVER);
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
        [vec![
            PathBuf::from("/w/.a.txt.zz-1-0.tmp"),
            PathBuf::from("/w/.b.txt.zz-1-0.tmp")
        ]]
    );
    assert_eq!(host.bytes("/w/.a.txt.zz-1-0.tmp"), None);
    assert_eq!(
        session_temporaries(&host),
        [PathBuf::from("/w/.b.txt.zz-1-0.tmp")]
    );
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
    assert_eq!(host.temporary_removals(), Vec::<Vec<PathBuf>>::new());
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
