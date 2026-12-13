//! 本物のファイルシステムでの I/O ワーカー。読むと応答しないファイルは、名前付きパイプ（`mkfifo`）で作る: 書く側が
//! 開くまで、読む側の `open` が戻らない。テストの最後に書く側で開いて閉じ、止まったスレッドを起こす。

use std::future::Future;
use std::time::{Duration, Instant};

use zz_core::app::setup::SetupChoice;
use zz_core::app::state_file::StateFile;
use zz_core::config::KeyStyle;
use zz_core::encoding::TextEncoding;
use zz_core::i18n::Message;

use super::*;
use crate::host::file::PathKind;

/// 届くはずの結果を待つ上限（遅い CI の機械でも届く長さ）
const LONG: Duration = Duration::from_secs(10);

/// 届かないはずの結果を待つ時間
const SHORT: Duration = Duration::from_millis(200);

/// テストごとの空のフォルダ
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zz-io-worker-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 名前付きパイプを作る（読むと、[`wake`] するまで応答しないファイル）
fn make_fifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo が失敗した");
}

/// 名前付きパイプを書く側で開いて閉じ、読む側で止まっているスレッドを起こす（読む側は空のファイルを読む）。
/// 読む側がいないと戻らないので、止まった仕事があるときだけ呼ぶ
fn wake(fifo: &Path) {
    drop(std::fs::OpenOptions::new().write(true).open(fifo).unwrap());
}

/// `future` を `limit` まで待つ。届かなければ `None`
fn within<T>(future: impl Future<Output = T>, limit: Duration) -> Option<T> {
    smol::block_on(smol::future::or(async { Some(future.await) }, async {
        smol::Timer::after(limit).await;
        None
    }))
}

/// `done` が成り立つまで `limit` まで待つ。成り立ったか
fn eventually(limit: Duration, done: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

/// 状態ファイルを `dir` の `state.toml` に置く I/O ワーカー
fn worker_in(dir: &Path) -> IoWorker {
    IoWorker::new(
        Places {
            state_file: Some(dir.join("state.toml")),
            ..Places::default()
        },
        Arc::default(),
    )
}

fn read(worker: &IoWorker, path: &Path) -> HostFuture<FileRead> {
    let (reply, answer) = smol::channel::bounded(1);
    worker.submit(FileJob::Read {
        path: path.to_path_buf(),
        how: ReadAs::Detect,
        reply,
    });
    answer_of(answer)
}

fn probe(worker: &IoWorker, path: &Path) -> HostFuture<Probed> {
    let (reply, answer) = smol::channel::bounded(1);
    worker.submit(FileJob::Probe {
        path: path.to_path_buf(),
        reply,
    });
    answer_of(answer)
}

fn save_state(worker: &IoWorker, state: StateFile) -> HostFuture<Answer<Result<(), Message>>> {
    let (reply, answer) = smol::channel::bounded(1);
    worker.submit(FileJob::Data(DataJob::SaveState { state, reply }));
    merged_answer_of(answer)
}

/// 初期設定でキーを選んだ状態
fn state_with(keys: KeyStyle) -> StateFile {
    StateFile::default().finished_setup(&[SetupChoice::Keys(keys)])
}

/// 状態ファイルが、名前付きパイプからふつうのファイルに置き換わったか（読むと止まりうるので、先に種類を見る）
fn replaced_by_a_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// 止まったレーンの後ろの仕事は待ち、ほかのレーンの仕事は終わる。起こすと、止まっていた仕事から順に終わる
#[test]
fn a_stuck_lane_holds_back_its_own_jobs_but_not_other_lanes() {
    let dir = temp_dir("stuck");
    let fifo = dir.join("stuck.txt");
    make_fifo(&fifo);
    let other = dir.join("other.txt");
    std::fs::write(&other, "other").unwrap();
    let worker = worker_in(&dir);

    let stuck = read(&worker, &fifo);
    let behind = probe(&worker, &fifo);
    let elsewhere = within(read(&worker, &other), LONG).expect("ほかのレーンの仕事は終わる");
    assert_eq!(elsewhere.file.unwrap().text, "other");
    assert!(elsewhere.stamp.is_some());
    let mut behind = behind;
    assert!(
        within(&mut behind, SHORT).is_none(),
        "止まったレーンの後ろの仕事は待つ"
    );

    wake(&fifo);
    let stuck = within(stuck, LONG).expect("起こすと止まっていた仕事が終わる");
    assert_eq!(stuck.file.unwrap().text, "");
    let behind = within(behind, LONG).expect("後ろの仕事も続いて終わる");
    assert!(matches!(behind.kind, PathKind::File { .. }));
    assert!(behind.resolved.is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

/// 待つ側がいなくなった読む仕事は、始める前に捨てる。書く仕事は、待つ側がいなくても書く。捨てずに実行すると、
/// 2 つ目の読む仕事が名前付きパイプでまた止まり、後ろの書く仕事まで届かない
#[test]
fn reads_without_a_waiter_are_dropped_but_writes_are_not() {
    let dir = temp_dir("dropped");
    let state_file = dir.join("state.toml");
    make_fifo(&state_file);
    let worker = worker_in(&dir);

    let stuck = read(&worker, &state_file);
    drop(read(&worker, &state_file));
    let state = state_with(KeyStyle::Plain);
    drop(save_state(&worker, state.clone()));

    wake(&state_file);
    assert!(within(stuck, LONG).is_some());
    assert!(
        eventually(LONG, || replaced_by_a_file(&state_file)),
        "待つ側のいない書く仕事も書く"
    );
    assert_eq!(
        std::fs::read_to_string(&state_file).unwrap(),
        state.to_toml()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 中身を丸ごと置き換える書く仕事は、まだ始まっていない同じ仕事の中身を替えて 1 回だけ書く。替えられた側には
/// まとめたことが届く
#[test]
fn whole_replace_writes_are_merged_and_written_once() {
    let dir = temp_dir("merged");
    let state_file = dir.join("state.toml");
    make_fifo(&state_file);
    let worker = worker_in(&dir);

    let stuck = read(&worker, &state_file);
    let first = save_state(&worker, state_with(KeyStyle::Plain));
    let last_state = state_with(KeyStyle::Vim);
    let last = save_state(&worker, last_state.clone());

    assert_eq!(within(first, LONG), Some(Answer::Merged));
    wake(&state_file);
    assert!(within(stuck, LONG).is_some());
    assert_eq!(within(last, LONG), Some(Answer::Done(Ok(()))));
    assert_eq!(
        std::fs::read_to_string(&state_file).unwrap(),
        last_state.to_toml()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 状態ファイルの場所が決まらない（HOME がない）ときは、並べずにすぐ失敗を返す
#[test]
fn a_state_write_without_a_place_fails_at_once() {
    let worker = IoWorker::new(Places::default(), Arc::default());
    let saved = within(save_state(&worker, StateFile::default()), LONG);
    assert!(matches!(saved, Some(Answer::Done(Err(_)))));
}

/// 文字コードの決め方: 指定した文字コードで読めなければ、`Exactly` は読めなかったわけを返し、`Like` は判別して読む
#[test]
fn reads_decide_the_encoding_as_asked() {
    let dir = temp_dir("encoding");
    let path = dir.join("a.txt");
    // Shift_JIS の「あいう」（UTF-8 としては読めない）
    std::fs::write(&path, [0x82, 0xA0, 0x82, 0xA2, 0x82, 0xA4]).unwrap();
    let worker = worker_in(&dir);
    let read_as = |how: ReadAs| {
        let (reply, answer) = smol::channel::bounded(1);
        worker.submit(FileJob::Read {
            path: path.clone(),
            how,
            reply,
        });
        within(answer_of(answer), LONG).unwrap().file
    };
    assert!(matches!(
        read_as(ReadAs::Exactly(TextEncoding::Utf8)),
        Err(LoadError::NotEncoding(TextEncoding::Utf8))
    ));
    let like = read_as(ReadAs::Like(TextEncoding::Utf8)).unwrap();
    assert_eq!(like.text, "あいう");
    assert_eq!(like.encoding, TextEncoding::ShiftJis);
    std::fs::remove_dir_all(dir).unwrap();
}

/// レーンの鍵は、絶対パスにしただけの字面（`..` を解かない。ファイルシステムに触らない）
#[test]
fn lane_keys_are_absolute_paths_as_written() {
    assert_eq!(
        LaneKey::of(Path::new("/w/a.txt")),
        LaneKey::of(Path::new("/w/a.txt"))
    );
    assert_ne!(
        LaneKey::of(Path::new("/w/sub/../a.txt")),
        LaneKey::of(Path::new("/w/a.txt"))
    );
    let relative = LaneKey::of(Path::new("a.txt"));
    assert!(relative.0.is_absolute());
}

fn stamp_job() -> (FileJob, smol::channel::Receiver<Option<DiskStamp>>) {
    let (reply, answer) = smol::channel::bounded(1);
    let job = FileJob::Stamp {
        path: PathBuf::from("/w/a.txt"),
        reply,
    };
    (job, answer)
}

fn state_job(state: StateFile) -> (FileJob, smol::channel::Receiver<Result<(), Message>>) {
    let (reply, answer) = smol::channel::bounded(1);
    (FileJob::Data(DataJob::SaveState { state, reply }), answer)
}

/// 状態ファイルを書く仕事の種類
const SAVE_STATE: JobKind = JobKind::Data(DataKind::SaveState);

fn kinds(queue: &VecDeque<FileJob>) -> Vec<JobKind> {
    queue.iter().map(FileJob::kind).collect()
}

/// 確かめるだけの仕事は、同じ仕事が実行中でも、並んでいても足さない（足さなかった側の返し先は閉じる）
#[test]
fn a_stamp_check_is_not_added_while_the_same_check_runs_or_waits() {
    let mut queue = VecDeque::new();
    let (running_check, answer) = stamp_job();
    enqueue(&mut queue, Some(JobKind::Stamp), running_check);
    assert!(queue.is_empty());
    assert!(answer.is_closed());

    let (first, first_answer) = stamp_job();
    let (second, second_answer) = stamp_job();
    enqueue(&mut queue, Some(JobKind::Read), first);
    enqueue(&mut queue, Some(JobKind::Read), second);
    assert_eq!(kinds(&queue), [JobKind::Stamp]);
    assert!(!first_answer.is_closed());
    assert!(second_answer.is_closed());
}

/// 中身を丸ごと置き換える書く仕事は、まだ始まっていない同じ仕事を、位置を変えずに替える（実行中の仕事は替えない）
#[test]
fn a_whole_replace_write_takes_the_place_of_the_waiting_one() {
    let mut queue = VecDeque::new();
    let (first, first_answer) = state_job(state_with(KeyStyle::Plain));
    enqueue(&mut queue, Some(SAVE_STATE), first);
    let (stamp, _stamp_answer) = stamp_job();
    enqueue(&mut queue, None, stamp);
    let (last, last_answer) = state_job(state_with(KeyStyle::Vim));
    enqueue(&mut queue, None, last);

    assert_eq!(kinds(&queue), [SAVE_STATE, JobKind::Stamp]);
    assert!(first_answer.is_closed());
    assert!(!last_answer.is_closed());
    assert!(
        matches!(queue.front(), Some(FileJob::Data(DataJob::SaveState { state, .. })) if *state == state_with(KeyStyle::Vim)),
        "先頭は、あとで頼んだ中身の状態ファイルを書く仕事"
    );
}
