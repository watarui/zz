//! 端末の `zz` が動いている zz に渡した頼み: 開く・位置・開いていれば選ぶだけ・起動のときの無題のタブは閉じない・
//! 開けない知らせ・`--wait` の返事（タブを閉じる・2 つ閉じて 1 回・ウインドウを閉じる・開けない）。
//!
//! 本物の受け口（ソケット）は開かず、受け口のスレッドが送るのと同じチャネルに頼みを直に送る。頼みの形と本物の
//! ソケットは `handoff` のテスト、端末の `zz` のプロセスは `tests/giver.rs` が確かめる。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use smol::channel::Sender;
use zz_core::app::tabs::{CloseMode, TabId, TabsEvent};
use zz_core::cli::handoff::{HandedFile, Handoff, Reply, WaitOutcome};
use zz_core::cli::{Launch, Place, Wait};
use zz_core::config::AppConfig;

use super::{
    last_notice, open_launched, open_path, selected, selected_cursor, selected_document_text,
    selected_path, tab_ids, untitled,
};
use crate::actions::CloseTab;
use crate::handoff::listen::{Answer, Arrival};
use crate::host::memory::MemoryHost;
use crate::host::{JobKind, Session};
use crate::test_support::act;
use crate::workspace::Workspace;

const TEXT: &str = "one\ntwo words\nthree\n";

/// 返事を覚える口（`ok` も含めて、書いた順）
type Answers = Arc<Mutex<Vec<Reply>>>;

/// 本物の起動と同じ順で始める: ウインドウを作り、起動の引数（なし）を開いてから、頼みを受け始める。頼みを送る口を返す
fn launch<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    Sender<Arrival>,
) {
    let (workspace, cx) = open_launched(cx, host, session, AppConfig::default(), Launch::Normal);
    let (sender, arrivals) = smol::channel::unbounded();
    let (_finder, handed) = smol::channel::unbounded::<Vec<String>>();
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_on_launch(&[], handed, window, cx);
            Workspace::receive_handoffs(arrivals, window, cx);
        });
    });
    cx.run_until_parked();
    (workspace, cx, sender)
}

fn handoff(wait: Wait, files: &[(&str, Place)]) -> Handoff {
    Handoff {
        wait,
        files: files
            .iter()
            .map(|(path, place)| HandedFile {
                path: PathBuf::from(path).into(),
                place: *place,
            })
            .collect(),
    }
}

/// 頼みを送って、受け終えるまで進める。返事を覚える口を返す
fn hand(sender: &Sender<Arrival>, cx: &mut VisualTestContext, handoff: Handoff) -> Answers {
    let answers = Answers::default();
    let kept = answers.clone();
    let answer = Answer::new(move |reply| {
        kept.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(reply);
        Ok(())
    });
    sender
        .try_send(Arrival::new(handoff, answer))
        .expect("the window receives handoffs");
    cx.run_until_parked();
    answers
}

/// 書いた返事の全部（`ok` も）
fn replies(answers: &Answers) -> Vec<Reply> {
    answers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// `wait` の頼みの返事（受けた `ok` のあとに書いたもの）
fn answered(answers: &Answers) -> Vec<WaitOutcome> {
    let replies = replies(answers);
    let (first, rest) = replies.split_first().expect("the window accepted it");
    assert_eq!(*first, Reply::Accepted, "{replies:?}");
    rest.iter()
        .map(|reply| match reply {
            Reply::Done(outcome) => *outcome,
            Reply::Accepted | Reply::Refused => {
                unreachable!("only one ok comes first: {replies:?}")
            }
        })
        .collect()
}

/// タブの名前（並びの順）
fn titles(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .map(|(_, slot)| slot.title(cx))
            .collect()
    })
}

/// `a.txt` と `b.txt` と、読めない `locked.txt`（開けないファイル。ない名前は新しいファイルとして開くので）
fn host() -> Arc<MemoryHost> {
    let host = MemoryHost::default()
        .with_file("/w/a.txt", TEXT)
        .with_file("/w/b.txt", TEXT)
        .with_file("/w/locked.txt", TEXT);
    host.set_readable("/w/locked.txt", false);
    Arc::new(host)
}

/// 渡されたファイルは新しいタブで開いて選ぶ。起動のときにあった空の無題のタブは閉じない（閉じるかは起動の
/// ときに決め終えている）
#[gpui_kit::test]
fn a_handed_file_opens_in_a_tab_and_the_startup_untitled_tab_stays(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    let answers = hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/a.txt", Place::FromName)]),
    );
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(TEXT)
    );
    // 受けたら `ok` だけを返し、待たない頼みにはそれ以上返事をしない
    assert_eq!(replies(&answers), [Reply::Accepted]);
}

/// ウインドウがもうなければ（終了の途中）、届いた頼みは受けずに捨てる（`ok` を返さないので、渡し役は返事が
/// ないとして 1 で終わる）
#[gpui_kit::test]
fn a_handoff_after_the_window_is_gone_is_not_accepted(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    for wait in [Wait::No, Wait::UntilClosed] {
        let answers = Answers::default();
        let kept = answers.clone();
        let answer = Answer::new(move |reply| {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(reply);
            Ok(())
        });
        // 受け始めた処理がもう止まっていれば、送れずに捨てる（どちらでも `ok` は返らない）
        let _ = sender.try_send(Arrival::new(
            handoff(wait, &[("/w/a.txt", Place::FromName)]),
            answer,
        ));
        cx.run_until_parked();
        assert_eq!(replies(&answers), [], "{wait:?}");
    }
}

/// ウインドウを作る前に届いていた頼みも、受け始めたら開く
#[gpui_kit::test]
fn a_handoff_sent_before_the_window_is_ready_is_opened(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_launched(cx, &host, None, AppConfig::default(), Launch::Normal);
    let (sender, arrivals) = smol::channel::unbounded();
    let early = handoff(Wait::No, &[("/w/a.txt", Place::FromName)]);
    sender
        .try_send(Arrival::new(early, Answer::new(|_| Ok(()))))
        .expect("the channel is open");
    cx.update(|window, cx| {
        workspace.update(cx, |_, cx| {
            Workspace::receive_handoffs(arrivals, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// 位置は引数と同じに読む: 名前の末尾の `:行`（その名前のファイルがなければ）と、`+行`
#[gpui_kit::test]
fn a_handed_position_puts_the_cursor_there(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/a.txt:2:5", Place::FromName)]),
    );
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(selected_cursor(&workspace, cx), Some("one\ntwo ".len()));
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/b.txt", Place::Line(3))]),
    );
    assert_eq!(
        selected_cursor(&workspace, cx),
        Some("one\ntwo words\n".len())
    );
}

/// 開いているファイルなら、読み直さずにそのタブを選ぶだけ（位置があれば動かす）
#[gpui_kit::test]
fn an_open_file_is_selected_without_reading_it_again(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    let ids = tab_ids(&workspace, cx);
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/a.txt", Place::Line(2))]),
    );
    assert_eq!(tab_ids(&workspace, cx), ids);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(selected_cursor(&workspace, cx), Some("one\n".len()));
    assert_eq!(host.loads(std::path::Path::new("/w/a.txt")), 1);
}

/// 開けないファイルは、ウインドウで知らせる（引数と同じ文）
#[gpui_kit::test]
fn a_file_that_cannot_be_opened_is_told_in_the_window(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/locked.txt", Place::FromName)]),
    );
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    assert!(
        last_notice(&workspace, cx)
            .is_some_and(|text| text.starts_with("Cannot open /w/locked.txt: ")),
        "{:?}",
        last_notice(&workspace, cx)
    );
}

/// `wait` の頼みは、渡したファイルのタブを閉じたら `closed` を返す（閉じるまでは返さない）
#[gpui_kit::test]
fn closing_the_handed_tab_answers_the_wait(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    let answers = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/a.txt", Place::FromName)]),
    );
    assert_eq!(answered(&answers), []);
    // ほかのタブを閉じても返さない
    let untitled = TabId::new(tab_ids(&workspace, cx)[0]);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.send(TabsEvent::Close(untitled, CloseMode::Normal), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(answered(&answers), []);
    act(cx, CloseTab);
    assert_eq!(answered(&answers), [WaitOutcome::Closed]);
}

/// 2 つのファイルの待ちは、両方を閉じたときに 1 回だけ返す。開けなかったファイルは待たない
#[gpui_kit::test]
fn a_wait_for_two_files_is_answered_once_after_both_are_closed(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    let answers = hand(
        &sender,
        cx,
        handoff(
            Wait::UntilClosed,
            &[
                ("/w/a.txt", Place::FromName),
                ("/w/locked.txt", Place::FromName),
                ("/w/b.txt", Place::FromName),
            ],
        ),
    );
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt", "b.txt"]);
    act(cx, CloseTab);
    assert_eq!(answered(&answers), []);
    act(cx, CloseTab);
    assert_eq!(answered(&answers), [WaitOutcome::Closed]);
    // 残ったタブを開き直して閉じても、もう返さない
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    assert_eq!(answered(&answers), [WaitOutcome::Closed]);
}

/// 開いていたファイルを待つ頼みは、そのタブを選んで待つ（同じタブを 2 つの頼みが待ってよい）
#[gpui_kit::test]
fn two_waits_for_an_open_file_are_answered_when_its_tab_is_closed(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    let first = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/a.txt", Place::FromName)]),
    );
    let second = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/a.txt", Place::AsIs)]),
    );
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt", "b.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    act(cx, CloseTab);
    assert_eq!(answered(&first), [WaitOutcome::Closed]);
    assert_eq!(answered(&second), [WaitOutcome::Closed]);
}

/// ない名前は、空の新しいタブで開く（端末の `zz new.txt`。起動の引数と同じ）。`--wait` は、保存しなくても、
/// タブを閉じたら `closed` を返す
#[gpui_kit::test]
fn a_missing_name_opens_a_new_file_tab_and_closing_it_answers_the_wait(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    let answers = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/new.txt", Place::FromName)]),
    );
    assert_eq!(titles(&workspace, cx), ["Untitled", "new.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert_eq!(last_notice(&workspace, cx), None);
    assert_eq!(answered(&answers), []);
    act(cx, CloseTab);
    assert_eq!(answered(&answers), [WaitOutcome::Closed]);
    assert_eq!(host.bytes("/w/new.txt"), None);
}

/// 1 つも開けなければ、すぐ `unopened` を返す（理由はウインドウで知らせる）
#[gpui_kit::test]
fn a_wait_for_files_that_cannot_be_opened_is_answered_at_once(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    let answers = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/locked.txt", Place::FromName)]),
    );
    assert_eq!(answered(&answers), [WaitOutcome::Unopened]);
    assert!(last_notice(&workspace, cx).is_some_and(|text| text.contains("/w/locked.txt")));
}

/// 渡されたファイルは裏で読み、待ちは読み終えてから始める: 開けなかったファイルだけなら、読み終えてから
/// `unopened` を返す（読み込み中のタブを閉じたことを `closed` と返さない）
#[gpui_kit::test]
fn a_wait_starts_after_the_handed_files_are_read(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    host.hold_lane("/w/locked.txt");
    let answers = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/locked.txt", Place::FromName)]),
    );
    assert_eq!(answered(&answers), []);
    assert_eq!(titles(&workspace, cx), ["Untitled", "locked.txt"]);
    release_reads(&host, "/w/locked.txt", cx);
    assert_eq!(answered(&answers), [WaitOutcome::Unopened]);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
}

/// 読み終えて開けたファイルは、そのタブを閉じるまで待つ
#[gpui_kit::test]
fn a_wait_for_a_file_read_in_the_background_lasts_until_its_tab_is_closed(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx, sender) = launch(cx, &host, None);
    host.hold_lane("/w/a.txt");
    let answers = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/a.txt", Place::FromName)]),
    );
    release_reads(&host, "/w/a.txt", cx);
    assert_eq!(answered(&answers), []);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(TEXT)
    );
    act(cx, CloseTab);
    assert_eq!(answered(&answers), [WaitOutcome::Closed]);
}

/// 止めていたレーン `path` を離し、預かっていた仕事（開くときに解く・読む）を実行して結果を渡す
fn release_reads(host: &MemoryHost, path: &str, cx: &mut VisualTestContext) {
    host.release_lane(path);
    cx.run_until_parked();
}

/// ウインドウを閉じたら（`Workspace` が消える）、待っている頼みのどれにも `closed` を返す
#[gpui_kit::test]
fn closing_the_window_answers_every_wait(cx: &mut TestAppContext) {
    let host = host();
    let session = Session {
        tabs: vec![untitled(1, "memo")],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let (workspace, cx, sender) = launch(cx, &host, Some(session));
    let first = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/a.txt", Place::FromName)]),
    );
    let second = hand(
        &sender,
        cx,
        handoff(Wait::UntilClosed, &[("/w/b.txt", Place::FromName)]),
    );
    assert_eq!(selected(&workspace, cx), tab_ids(&workspace, cx)[2]);
    // ウインドウを閉じる（`Workspace` が消える）
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(answered(&first), [WaitOutcome::Closed]);
    assert_eq!(answered(&second), [WaitOutcome::Closed]);
}

/// 開いている途中のファイルを、行を指定してもう一度開くと、読み終えてからその行にカーソルを置く
#[gpui_kit::test]
fn a_line_given_while_the_file_is_being_read_is_placed_after_the_read(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx, sender) = launch(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    let tabs = tab_ids(&workspace, cx);
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/a.txt", Place::Line(3))]),
    );
    assert_eq!(tab_ids(&workspace, cx), tabs);

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(TEXT)
    );
    assert_eq!(selected_cursor(&workspace, cx), Some(14));
}

/// `ファイル:行` の形の名前を、開いている途中のファイルを読み終える前に調べ終えても、読み終えてからその行にカーソルを
/// 置く
#[gpui_kit::test]
fn a_name_with_a_line_probed_before_the_read_is_placed_after_the_read(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx, sender) = launch(cx, &host, None);
    host.hold_lane("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/a.txt:3", Place::FromName)]),
    );
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe, JobKind::Probe]);
    for _ in 0..2 {
        host.release_next("/w/a.txt");
        cx.run_until_parked();
    }
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Read]);

    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(selected_cursor(&workspace, cx), Some(14));
}

/// 開いている途中のファイルが、別の名前で開いているファイルと同じと分かったら、待っていた行には、そのタブのカーソルを
/// 置く
#[gpui_kit::test]
fn a_line_given_while_opening_another_name_goes_to_the_open_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (workspace, cx, sender) = launch(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    let tabs = tab_ids(&workspace, cx);
    host.hold_lane("/w/link.txt");
    open_path(&workspace, cx, "/w/link.txt");
    hand(
        &sender,
        cx,
        handoff(Wait::No, &[("/w/link.txt", Place::Line(3))]),
    );
    host.release_lane("/w/link.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), tabs);
    assert_eq!(selected_cursor(&workspace, cx), Some(14));
}
