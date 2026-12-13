//! テストの環境のレーン: 止めたレーンの仕事は預かり、離すと頼まれた順に実行する。ほかのレーンは止まらない

use std::path::Path;
use std::sync::Arc;

use smol::future::poll_once;
use zz_core::app::document::{KnownDisk, NotWritten, WriteIf};
use zz_core::app::save_method::WritePhase;
use zz_core::app::setup::SetupChoice;
use zz_core::app::state_file::StateFile;
use zz_core::config::KeyStyle;
use zz_core::encoding::TextEncoding;
use zz_core::syntax::Sensitivity;

use super::{MemoryHost, STATE_FILE};
use crate::host::io_worker::{DataKind, JobKind};
use crate::host::{
    Answer, Host as _, HostFuture, NotSaved, ParentFolder, PathKind, ReadAs, SaveHow, WriteOutcome,
};

/// 届いていれば結果（テストのスレッドで 1 度だけ確かめる。待たない）
fn now<T>(future: &mut HostFuture<T>) -> Option<T> {
    smol::block_on(poll_once(future))
}

fn text_of(host: &MemoryHost, path: &str) -> Option<String> {
    host.bytes(path)
        .map(|bytes| String::from_utf8(bytes).unwrap())
}

/// 書いてよい条件が `condition` の、`a.txt` の保存の頼み方
fn how(condition: WriteIf) -> SaveHow {
    SaveHow {
        condition,
        parent: ParentFolder::Existing,
        logged_name: "a.txt".to_string(),
    }
}

fn state_with(keys: KeyStyle) -> StateFile {
    StateFile::default().finished_setup(&[SetupChoice::Keys(keys)])
}

/// 止めていないレーンの仕事は、頼まれたときに実行して結果を返す
#[test]
fn jobs_on_lanes_that_are_not_held_run_at_once() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    let read = now(&mut host.read_file(Path::new("/w/a.txt"), ReadAs::Detect)).unwrap();
    assert_eq!(read.file.unwrap().text, "a");
    assert!(read.stamp.is_some());
    assert_eq!(
        now(&mut host.read_file_head(Path::new("/w/a.txt"), 10)),
        Some(Some(b"a".to_vec()))
    );
    assert_eq!(
        now(&mut host.list_folder(Path::new("/w"), 10)),
        Some(vec![Path::new("/w/a.txt").to_path_buf()])
    );
}

/// 止めたレーンの仕事は、頼まれた順に 1 つずつ実行する（保存してから読めば、保存したものを読む）
#[test]
fn a_held_lane_runs_its_jobs_in_the_order_asked() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    host.hold_lane("/w/a.txt");
    let outcome = WriteOutcome::new(Sensitivity::Ordinary);
    let mut saved = host.save_file(
        Path::new("/w/a.txt"),
        Arc::from(&b"b"[..]),
        how(WriteIf::Always),
        outcome.clone(),
    );
    let mut read = host.read_file(Path::new("/w/a.txt"), ReadAs::Detect);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Save, JobKind::Read]);
    assert!(now(&mut saved).is_none());
    assert!(outcome.is_writing());

    assert!(host.release_next("/w/a.txt"));
    assert_eq!(now(&mut saved), Some(()));
    assert!(matches!(outcome.take(), Some(Ok(written)) if written.disk.is_some()));
    assert_eq!(text_of(&host, "/w/a.txt").as_deref(), Some("b"));
    assert!(now(&mut read).is_none(), "後ろの仕事はまだ実行しない");

    assert!(host.release_next("/w/a.txt"));
    assert_eq!(now(&mut read).unwrap().file.unwrap().text, "b");
    assert!(!host.release_next("/w/a.txt"));
}

/// 止めたレーンのほかは止まらない
#[test]
fn a_held_lane_does_not_hold_other_lanes() {
    let host = MemoryHost::default()
        .with_file("/w/a.txt", "a")
        .with_file("/w/b.txt", "b");
    host.hold_lane("/w/a.txt");
    let mut held = host.read_file(Path::new("/w/a.txt"), ReadAs::Detect);
    let mut other = host.read_file(Path::new("/w/b.txt"), ReadAs::Detect);
    assert_eq!(now(&mut other).unwrap().file.unwrap().text, "b");
    assert!(now(&mut held).is_none());
}

/// 離すと、預かっていた仕事を全部実行し、そのあとの仕事は頼まれたときに実行する
#[test]
fn releasing_a_lane_runs_what_it_kept_and_lets_later_jobs_through() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    host.hold_lane("/w/a.txt");
    let mut first = host.probe(Path::new("/w/a.txt"));
    let mut second = host.read_file(Path::new("/w/a.txt"), ReadAs::Exactly(TextEncoding::Utf8));
    assert_eq!(host.release_lane("/w/a.txt"), 2);
    assert!(matches!(
        now(&mut first).unwrap().kind,
        PathKind::File { .. }
    ));
    assert_eq!(now(&mut second).unwrap().file.unwrap().text, "a");
    let mut later = host.read_file(Path::new("/w/a.txt"), ReadAs::Like(TextEncoding::Utf8));
    assert_eq!(now(&mut later).unwrap().file.unwrap().text, "a");
    assert_eq!(host.queued("/w/a.txt"), []);
}

/// 待つ側がいなくなった読む仕事は、離しても実行しない（読み込み中のタブを閉じた）
#[test]
fn a_kept_read_whose_waiter_is_gone_is_dropped() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    host.hold_lane("/w/a.txt");
    drop(host.read_file(Path::new("/w/a.txt"), ReadAs::Detect));
    let mut head = host.read_file_head(Path::new("/w/a.txt"), 1);
    assert!(host.release_next("/w/a.txt"), "捨てた仕事の次を実行する");
    assert_eq!(now(&mut head), Some(Some(b"a".to_vec())));
    assert_eq!(host.loads(Path::new("/w/a.txt")), 0);
}

/// 待つ側がいなくなっても、書く仕事は書く（タブを閉じても保存は書く）
#[test]
fn a_kept_save_whose_waiter_is_gone_still_writes() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    host.hold_lane("/w/a.txt");
    drop(host.save_file(
        Path::new("/w/a.txt"),
        Arc::from(&b"b"[..]),
        how(WriteIf::Always),
        WriteOutcome::new(Sensitivity::Ordinary),
    ));
    assert_eq!(host.release_lane("/w/a.txt"), 1);
    assert_eq!(text_of(&host, "/w/a.txt").as_deref(), Some("b"));
}

/// 状態ファイルを書く仕事は、まだ始まっていない前の頼みの中身を替えて、1 回だけ書く
#[test]
fn kept_state_writes_are_merged_into_the_last() {
    let host = MemoryHost::default();
    host.hold_lane(STATE_FILE);
    let mut first = host.write_state(state_with(KeyStyle::Plain));
    let mut last = host.write_state(state_with(KeyStyle::Vim));
    assert_eq!(
        host.queued(STATE_FILE),
        [JobKind::Data(DataKind::SaveState)]
    );
    assert_eq!(now(&mut first), Some(Answer::Merged));
    assert_eq!(host.release_lane(STATE_FILE), 1);
    assert_eq!(now(&mut last), Some(Answer::Done(Ok(()))));
    assert_eq!(host.state(), Some(state_with(KeyStyle::Vim)));
    assert_eq!(host.state_write_count(), 1);
}

/// 確かめるだけの仕事は、同じ仕事が終わっていなければ足さない
#[test]
fn a_kept_stamp_check_is_not_added_twice() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    host.hold_lane("/w/a.txt");
    let mut first = host.check_stamp(Path::new("/w/a.txt"));
    let mut second = host.check_stamp(Path::new("/w/a.txt"));
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp]);
    assert_eq!(now(&mut second), Some(Answer::Merged));
    host.release_lane("/w/a.txt");
    assert!(matches!(now(&mut first), Some(Answer::Done(Some(_)))));
}

/// 調べる仕事: 置いたファイルはファイル、置いたファイルのあるフォルダはフォルダ、ほかは何もない。どれも解いたパスを返す
#[test]
fn probing_tells_files_folders_and_missing_paths() {
    let host = MemoryHost::default().with_file("/w/sub/a.txt", "a");
    let file = now(&mut host.probe(Path::new("/w/sub/a.txt"))).unwrap();
    assert!(matches!(file.kind, PathKind::File { stamp: Some(_), .. }));
    assert_eq!(file.resolved.as_deref(), Some(Path::new("/w/sub/a.txt")));
    let folder = now(&mut host.probe(Path::new("/w/sub"))).unwrap();
    assert_eq!(folder.kind, PathKind::Folder);
    let missing = now(&mut host.probe(Path::new("/w/none.txt"))).unwrap();
    assert_eq!(missing.kind, PathKind::Missing);
    // まだ無いファイルも、ある祖先まで解いて残りを継ぎ足す（本物のディスクと同じ）
    assert_eq!(missing.resolved.as_deref(), Some(Path::new("/w/none.txt")));
}

/// 止めたレーンの先頭に来た保存は、書き始めたところで止まる（書き方を決めて、書いている状態を見せる）。後ろの保存は
/// まだ始まらず、前の保存を書き終えてから書き始める
#[test]
fn a_held_lane_starts_the_save_at_its_head_and_keeps_the_rest_waiting() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    host.hold_lane("/w/a.txt");
    let first = WriteOutcome::new(Sensitivity::Ordinary);
    let second = WriteOutcome::new(Sensitivity::Ordinary);
    drop(host.save_file(
        Path::new("/w/a.txt"),
        Arc::from(&b"b"[..]),
        how(WriteIf::Always),
        first.clone(),
    ));
    drop(host.save_file(
        Path::new("/w/a.txt"),
        Arc::from(&b"c"[..]),
        how(WriteIf::Always),
        second.clone(),
    ));
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Save, JobKind::Save]);
    assert!(matches!(first.phase(), WritePhase::ViaTemporary(_)));
    assert_eq!(second.phase(), WritePhase::Preparing);
    assert_eq!(host.held_write_phases().len(), 1);

    assert!(host.release_next("/w/a.txt"));
    assert_eq!(text_of(&host, "/w/a.txt").as_deref(), Some("b"));
    assert!(matches!(second.phase(), WritePhase::ViaTemporary(_)));
    assert!(second.is_writing());
    assert_eq!(host.release_lane("/w/a.txt"), 1);
    assert_eq!(text_of(&host, "/w/a.txt").as_deref(), Some("c"));
}

/// 書いてよい条件は、頼んだときでなく書き始めるときに確かめる: 前の仕事を待っている間にほかで書き換えられたら、
/// 覚えている状態のままなら書く保存は書かない（ファイルは書き換えられたまま）
#[test]
fn the_write_condition_is_checked_when_the_save_starts() {
    let host = MemoryHost::default().with_file("/w/a.txt", "a");
    let known = host.stamp("/w/a.txt");
    host.hold_lane("/w/a.txt");
    let mut ahead = host.probe(Path::new("/w/a.txt"));
    let outcome = WriteOutcome::new(Sensitivity::Ordinary);
    drop(host.save_file(
        Path::new("/w/a.txt"),
        Arc::from(&b"mine"[..]),
        how(WriteIf::Unchanged(KnownDisk::from(known))),
        outcome.clone(),
    ));
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Probe, JobKind::Save]);
    host.write_file("/w/a.txt", "elsewhere");
    assert_eq!(host.release_lane("/w/a.txt"), 2);
    assert!(now(&mut ahead).is_some());
    assert!(matches!(
        outcome.take(),
        Some(Err(NotSaved::Refused {
            reason: NotWritten::ChangedElsewhere,
            now: Some(_),
        }))
    ));
    assert_eq!(text_of(&host, "/w/a.txt").as_deref(), Some("elsewhere"));
    assert_eq!(host.save_methods(), []);
}

/// 何もなければ書く保存も、書き始めるときに確かめる: 前の仕事を待っている間にほかで作られたら書かない
#[test]
fn a_vacant_save_is_not_written_over_a_file_made_while_waiting() {
    let host = MemoryHost::default();
    host.hold_lane("/w/b.txt");
    let mut ahead = host.probe(Path::new("/w/b.txt"));
    let outcome = WriteOutcome::new(Sensitivity::Ordinary);
    drop(host.save_file(
        Path::new("/w/b.txt"),
        Arc::from(&b"mine"[..]),
        how(WriteIf::Vacant),
        outcome.clone(),
    ));
    host.write_file("/w/b.txt", "elsewhere");
    assert_eq!(host.release_lane("/w/b.txt"), 2);
    assert!(now(&mut ahead).is_some());
    assert!(matches!(
        outcome.take(),
        Some(Err(NotSaved::Refused {
            reason: NotWritten::Exists,
            ..
        }))
    ));
    assert_eq!(text_of(&host, "/w/b.txt").as_deref(), Some("elsewhere"));
}
