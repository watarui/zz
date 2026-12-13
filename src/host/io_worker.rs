//! I/O ワーカー: 画面のスレッドの外で、ファイルとデータフォルダの仕事を実行する。
//!
//! 仕事（[`FileJob`]）は、扱うパスごとのレーン（[`Lane`]。鍵は [`LaneKey`]）に並べる。同じレーンの仕事は頼まれた順に
//! 1 つずつ、違うレーンの仕事は並べて実行する。止まった仕事 1 つで、ほかのファイルの仕事まで止まらないようにするため。
//! 実行するのは smol のブロックする処理のためのスレッドプール（`smol::unblock`）で、GPUI の裏の実行器は使わない
//! （決まった数のスレッドを、止まった仕事が占めると、色付けなどの計算の仕事まで止まる）。
//!
//! 結果は、仕事が持つ一度きりのチャネル（[`Reply`]）で返す。読む・調べる仕事は、始まる前に待つ側がいなくなって
//! いれば捨てる。書く仕事は捨てない。中身を丸ごと置き換える書く仕事は、まだ始まっていない同じ仕事の中身を替え、
//! 確かめるだけの仕事は、同じ仕事がまだ終わっていなければ足さない（[`enqueue`]）。

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use zz_core::app::document::DiskStamp;
use zz_core::encoding::{DecodedFile, FileMode, TextEncoding};

use super::file::{self, LoadError, Probed, Removal, TemporaryFolders};
use super::session::{self, SessionTextRead, TextFile};
use super::usage_store::UsageStore;
use super::{HostFuture, SaveHow, WriteOutcome};

mod data;

pub use data::{DataJob, DataKind, Merging, OpenedSession, SessionWritten, StateChange};

/// 仕事の結果の返し先（容量 1 の一度きりのチャネル）。待つ側がいなくなると閉じる
pub type Reply<T> = smol::channel::Sender<T>;

/// ファイルとデータフォルダの仕事 1 回分: 何をどう扱うかと、結果の返し先
#[derive(Debug)]
pub enum FileJob {
    /// 読む前のディスクの印を取ってから、ファイルを読む
    Read {
        path: PathBuf,
        how: ReadAs,
        reply: Reply<FileRead>,
    },
    /// 書いてよい条件を書く直前に確かめてから、利用者のファイルに保存し、結果を `outcome` に置く
    /// （[`super::Host::save_file`]）
    Save {
        path: PathBuf,
        bytes: Arc<[u8]>,
        how: SaveHow,
        outcome: WriteOutcome,
        reply: Reply<()>,
    },
    /// パスにあるものを調べる
    Probe { path: PathBuf, reply: Reply<Probed> },
    /// ディスクの印だけを取る（確かめるだけの仕事: タブに戻ったときに、ほかで書き換えられたかを見る）
    Stamp {
        path: PathBuf,
        reply: Reply<Option<DiskStamp>>,
    },
    /// ファイルの先頭を `limit` バイトまで読む
    ReadHead {
        path: PathBuf,
        limit: u64,
        reply: Reply<Option<Vec<u8>>>,
    },
    /// フォルダの中のファイルを `limit` 個まで並べる
    List {
        dir: PathBuf,
        limit: usize,
        reply: Reply<Vec<PathBuf>>,
    },
    /// アクセス権を変える
    SetMode {
        path: PathBuf,
        mode: FileMode,
        reply: Reply<std::io::Result<()>>,
    },
    /// フォルダを作る（途中のフォルダも。あれば何もしない）
    CreateDir {
        path: PathBuf,
        reply: Reply<std::io::Result<()>>,
    },
    /// 前の起動が残した保存の一時ファイルを消す（起動のとき、1 つずつ。[`file::remove_temporary`]）
    RemoveTemporary {
        path: PathBuf,
        reply: Reply<Removal>,
    },
    /// セッションに残した本文を読む（戻したタブを選んだとき。壊れていれば移す: [`session::read_text_to_restore`]）
    ReadSessionText {
        file: TextFile,
        reply: Reply<SessionTextRead>,
    },
    /// 設定フォルダ・状態フォルダ・データフォルダの仕事
    Data(DataJob),
}

/// 仕事の種類（テストが、何を頼んだかを確かめる。まとめる仕事を見分ける）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Read,
    Save,
    Probe,
    Stamp,
    ReadHead,
    List,
    SetMode,
    CreateDir,
    RemoveTemporary,
    ReadSessionText,
    Data(DataKind),
}

/// 読むときの文字コードの決め方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadAs {
    /// 判別する
    Detect,
    /// この文字コードとして読む（読めなければ [`LoadError::NotEncoding`]）
    Exactly(TextEncoding),
    /// この文字コードとして読み、読めなければ判別する（タブと同じファイルの別の版。読み直すのは、その文字コードとして
    /// 読めなかったときだけ: [`zz_core::encoding::decode_like`] と同じ決まり）
    Like(TextEncoding),
}

/// 読んだ結果（読んだパスの解いたパスは、読む前に解いたパスの表に覚えてある: [`crate::paths::real_path`]）
#[derive(Debug)]
pub struct FileRead {
    /// 読む前のディスクの印（次の保存は、読んだものと比べる）
    pub stamp: Option<DiskStamp>,
    pub file: Result<DecodedFile, LoadError>,
}

/// まとめられることのある仕事（確かめるだけの仕事・中身を丸ごと置き換える書く仕事）の結果
#[derive(Debug, PartialEq, Eq)]
pub enum Answer<T> {
    /// 実行した
    Done(T),
    /// ほかの同じ仕事にまとめた。結果は、まとめた先の仕事を頼んだ側に届く（確かめるだけの仕事は先に頼んだ側、
    /// 置き換える書く仕事はあとで頼んだ側）
    Merged,
}

/// レーンの鍵: 仕事が扱うパスを絶対パスにしたもの。シンボリックリンクも `..` も解かないので、鍵を作るのに
/// ファイルシステムには触らない（別の名前で同じファイルを指す仕事は、別のレーンに入る）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LaneKey(PathBuf);

impl LaneKey {
    pub fn of(path: &Path) -> Self {
        Self(std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
    }
}

/// データフォルダと設定フォルダのファイルの場所（パスを持たない仕事のレーンと、書く先を決める）。どれも、HOME が
/// なければ `None`
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// 状態ファイル
    pub state_file: Option<PathBuf>,
    /// 設定ファイル
    pub config_file: Option<PathBuf>,
    /// 設定フォルダ（テーマと言語の定義を読む仕事のレーン）
    pub config_dir: Option<PathBuf>,
    /// データフォルダ（セッションの書き出しのレーン。最近使ったものなどのファイルは、この中の名前で決める）
    pub data_dir: Option<PathBuf>,
}

impl Places {
    /// 本物の環境の場所
    pub fn of_environment() -> Self {
        let config_file = crate::paths::config_file();
        Self {
            state_file: super::state_store::path(),
            config_dir: config_file
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            config_file,
            data_dir: crate::paths::data_dir(),
        }
    }
}

impl FileJob {
    pub fn kind(&self) -> JobKind {
        match self {
            Self::Read { .. } => JobKind::Read,
            Self::Save { .. } => JobKind::Save,
            Self::Probe { .. } => JobKind::Probe,
            Self::Stamp { .. } => JobKind::Stamp,
            Self::ReadHead { .. } => JobKind::ReadHead,
            Self::List { .. } => JobKind::List,
            Self::SetMode { .. } => JobKind::SetMode,
            Self::CreateDir { .. } => JobKind::CreateDir,
            Self::RemoveTemporary { .. } => JobKind::RemoveTemporary,
            Self::ReadSessionText { .. } => JobKind::ReadSessionText,
            Self::Data(job) => JobKind::Data(job.kind()),
        }
    }

    /// 並べるレーン。場所の決まらないデータフォルダの仕事（HOME がない）は `None`（並べずに、すぐ失敗を返す）
    pub fn lane(&self, places: &Places) -> Option<LaneKey> {
        match self {
            Self::Read { path, .. }
            | Self::Save { path, .. }
            | Self::Probe { path, .. }
            | Self::Stamp { path, .. }
            | Self::ReadHead { path, .. }
            | Self::SetMode { path, .. }
            | Self::CreateDir { path, .. }
            | Self::RemoveTemporary { path, .. } => Some(LaneKey::of(path)),
            Self::List { dir, .. } => Some(LaneKey::of(dir)),
            // 本文のファイルのフォルダ（持ち分のフォルダ。セッションの書き出しと同じ所を扱う）
            Self::ReadSessionText { file, .. } => {
                Some(LaneKey::of(file.path().parent().unwrap_or(file.path())))
            }
            Self::Data(job) => job.lane(places),
        }
    }

    /// 始める前に捨ててよいか: 読む・調べる仕事で、結果を待つ側がもういない。書く仕事（アクセス権を変える・フォルダを
    /// 作る・保存の一時ファイルを消すも）は捨てない
    pub fn abandoned(&self) -> bool {
        match self {
            Self::Read { reply, .. } => reply.is_closed(),
            Self::Probe { reply, .. } => reply.is_closed(),
            Self::Stamp { reply, .. } => reply.is_closed(),
            Self::ReadHead { reply, .. } => reply.is_closed(),
            Self::List { reply, .. } => reply.is_closed(),
            Self::ReadSessionText { reply, .. } => reply.is_closed(),
            Self::Data(job) => job.abandoned(),
            Self::Save { .. }
            | Self::SetMode { .. }
            | Self::CreateDir { .. }
            | Self::RemoveTemporary { .. } => false,
        }
    }
}

impl JobKind {
    /// 同じレーンに同じ種類の仕事が待っているときのまとめ方
    const fn merging(self) -> Merging {
        match self {
            Self::Stamp => Merging::CheckOnly,
            Self::Data(kind) => kind.merging(),
            Self::Read
            | Self::Save
            | Self::Probe
            | Self::ReadHead
            | Self::List
            | Self::SetMode
            | Self::CreateDir
            | Self::RemoveTemporary
            | Self::ReadSessionText => Merging::Never,
        }
    }
}

/// まだ始まっていない仕事の並び `queue` に `job` を足す（`running` は、そのレーンで今実行している仕事の種類）。
///
/// - 確かめるだけの仕事（[`Merging::CheckOnly`]: 印を取る・設定ファイルの更新日時を取る）は、同じ仕事が実行中か
///   並んでいれば足さない（`job` を捨てるので、頼んだ側には [`Answer::Merged`] が届く）
/// - 中身を丸ごと置き換える書く仕事（[`Merging::Replace`]: 状態・最近使ったもの・セッション）は、まだ始まって
///   いない同じ仕事があれば、それを `job` に替える（替えられた仕事を頼んだ側には [`Answer::Merged`] が届く）。
///   並びの位置は前の仕事のまま
/// - ほかは後ろに足す
pub fn enqueue(queue: &mut VecDeque<FileJob>, running: Option<JobKind>, job: FileJob) {
    let kind = job.kind();
    match kind.merging() {
        Merging::CheckOnly => {
            if running == Some(kind) || queue.iter().any(|queued| queued.kind() == kind) {
                return;
            }
        }
        Merging::Replace => {
            if let Some(queued) = queue.iter_mut().find(|queued| queued.kind() == kind) {
                *queued = job;
                return;
            }
        }
        Merging::Never => {}
    }
    queue.push_back(job);
}

/// 本物の環境で仕事を実行するのに要るもの
struct Context {
    places: Places,
    /// 一時フォルダ（直下のファイルはその場で書く）。初めて保存するときに 1 度だけ調べる
    temporary_folders: Arc<OnceLock<TemporaryFolders>>,
    /// 使用回数のファイルの書き戻し
    usage: UsageStore,
}

/// 本物の I/O ワーカー（[`super::Disk`] が持つ）
pub struct IoWorker {
    shared: Arc<Shared>,
}

/// I/O ワーカーと、レーンを順に実行するスレッドが共に持つもの
struct Shared {
    /// 仕事のあるレーン。レーンを順に実行するスレッドがある間だけ入っている
    lanes: Mutex<HashMap<LaneKey, Lane>>,
    context: Context,
}

/// レーン: まだ始まっていない仕事と、今実行している仕事の種類
#[derive(Default)]
struct Lane {
    queue: VecDeque<FileJob>,
    running: Option<JobKind>,
}

impl IoWorker {
    pub fn new(places: Places, temporary_folders: Arc<OnceLock<TemporaryFolders>>) -> Self {
        Self {
            shared: Arc::new(Shared {
                lanes: Mutex::default(),
                context: Context {
                    places,
                    temporary_folders,
                    usage: UsageStore::default(),
                },
            }),
        }
    }

    /// 仕事を、そのレーンに並べてすぐ戻る。レーンが空いていれば、プールのスレッドを 1 つ使って、そのレーンが空に
    /// なるまで順に実行する
    pub fn submit(&self, job: FileJob) {
        let Some(key) = job.lane(&self.shared.context.places) else {
            // 場所が決まらない: ファイルシステムに触らずに失敗を返す
            run(job, &self.shared.context);
            return;
        };
        let idle = {
            let mut lanes = lock(&self.shared.lanes);
            let idle = !lanes.contains_key(&key);
            let lane = lanes.entry(key.clone()).or_default();
            enqueue(&mut lane.queue, lane.running, job);
            idle
        };
        if idle {
            let shared = Arc::clone(&self.shared);
            smol::unblock(move || drain(&shared, &key)).detach();
        }
    }
}

/// レーン `key` の仕事を、空になるまで順に実行する（プールのスレッドで）。空になったらレーンを消す
fn drain(shared: &Shared, key: &LaneKey) {
    loop {
        let job = {
            let mut lanes = lock(&shared.lanes);
            let Some(lane) = lanes.get_mut(key) else {
                return;
            };
            lane.running = None;
            let Some(job) = lane.queue.pop_front() else {
                lanes.remove(key);
                return;
            };
            lane.running = Some(job.kind());
            job
        };
        if !job.abandoned() {
            run(job, &shared.context);
        }
    }
}

/// 仕事を 1 つ実行して、結果を返す（待つ側がもういなければ、結果は捨てる）
fn run(job: FileJob, context: &Context) {
    match job {
        FileJob::Read { path, how, reply } => {
            let stamp = file::stamp(&path);
            let loaded = match how {
                ReadAs::Detect => file::load(&path).map(|(_, document)| document),
                ReadAs::Exactly(encoding) => file::load_as(&path, encoding),
                ReadAs::Like(encoding) => match file::load_as(&path, encoding) {
                    Err(LoadError::NotEncoding(_)) => {
                        file::load(&path).map(|(_, document)| document)
                    }
                    read => read,
                },
            };
            let _ = reply.try_send(FileRead {
                stamp,
                file: loaded,
            });
        }
        FileJob::Save {
            path,
            bytes,
            how,
            outcome,
            reply,
        } => {
            let folders = context
                .temporary_folders
                .get_or_init(TemporaryFolders::of_environment);
            outcome.put(file::save_if(
                &path,
                &bytes,
                &how,
                folders,
                outcome.phase_mutex(),
            ));
            let _ = reply.try_send(());
        }
        FileJob::Probe { path, reply } => {
            let _ = reply.try_send(file::probe(&path));
        }
        FileJob::Stamp { path, reply } => {
            let _ = reply.try_send(file::stamp(&path));
        }
        FileJob::ReadHead { path, limit, reply } => {
            let _ = reply.try_send(file::read_head(&path, limit));
        }
        FileJob::List { dir, limit, reply } => {
            let _ = reply.try_send(file::list_files(&dir, limit));
        }
        FileJob::SetMode { path, mode, reply } => {
            let _ = reply.try_send(file::set_mode(&path, mode));
        }
        FileJob::CreateDir { path, reply } => {
            let _ = reply.try_send(file::create_dir(&path));
        }
        FileJob::RemoveTemporary { path, reply } => {
            let _ = reply.try_send(file::remove_temporary(&path));
        }
        FileJob::ReadSessionText { file, reply } => {
            let _ = reply.try_send(session::read_text_to_restore(&file));
        }
        FileJob::Data(job) => data::run(job, context),
    }
}

/// 仕事の結果を待つ Future（結果を返さずに返し先が閉じたら、届かない）
pub fn answer_of<T: 'static>(answer: smol::channel::Receiver<T>) -> HostFuture<T> {
    Box::pin(async move {
        match answer.recv().await {
            Ok(value) => value,
            Err(_) => std::future::pending().await,
        }
    })
}

/// まとめられることのある仕事の結果を待つ Future（結果を返さずに返し先が閉じたら、ほかの仕事にまとめた）
pub fn merged_answer_of<T: 'static>(answer: smol::channel::Receiver<T>) -> HostFuture<Answer<T>> {
    Box::pin(async move { answer.recv().await.map_or(Answer::Merged, Answer::Done) })
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
