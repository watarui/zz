//! 受け口: 動いている zz が、端末の `zz`（渡し役）からの頼みを受ける所。
//!
//! - 持ち主（[`Claim`]）は、受け口のフォルダの `zz.sock.lock` を `File::try_lock` でつかんだプロセス（セッションの
//!   持ち主の `session.lock` と同じ口）。つかめたら、前の持ち主が落ちて残したソケットを消して bind し、0600 にする。
//!   つかめなければ、同時に起動したほかの zz が持ち主になる（[`Listening::Held`]。その zz に渡し直す）
//! - 待つスレッドが 1 行読み（[`LINE_LIMIT`]・[`READ_LIMIT`] まで）、`ok` か `refused` をすぐ返して（画面のスレッドを
//!   待たない）、受けた頼みを [`Arrival`] にして渡す。壊れた行・読めない相手を断っても、次の頼みを待ち続ける
//! - `wait` の頼みの返事は [`Answer`]（あとで画面のスレッドから 1 行だけ、[`WRITE_LIMIT`] の期限つきで書く）
//! - 終了するときにソケットを消す（[`Claim::release`]）。`lock` はプロセスが終われば OS が放す
//!
//! 受け口を開くのは `main` の通常の起動だけ（差分ビューア・場面の再生・画面を出さないテストは開かない）。
//! テストはフォルダを引数で渡す。結果のログ（[`Listening::logged`]）は、ログを始めてから書く。

use std::fs::{DirBuilder, File, Permissions, TryLockError};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use zz_core::cli::Wait;
use zz_core::cli::handoff::{self, Handoff, Refusal, Reply, WaitOutcome};

use super::SOCKET;
use crate::logger;

/// 受け口の持ち主がつかむファイルの名前（ソケットの隣）
const LOCK: &str = if cfg!(debug_assertions) {
    "zz.dev.sock.lock"
} else {
    "zz.sock.lock"
};

/// 頼みの 1 行の長さの上限（バイト）
pub const LINE_LIMIT: usize = 1024 * 1024;

/// 頼みの 1 行を読み終えるまでの時間
pub const READ_LIMIT: Duration = Duration::from_secs(1);

/// 返事を書く時間の上限（画面のスレッドから書く `wait` の返事も）
pub const WRITE_LIMIT: Duration = Duration::from_secs(1);

/// accept が失敗したとき（開けるファイルの数が尽きたなど）に、次を待つまで休む時間（回り続けないため）
const ACCEPT_PAUSE: Duration = Duration::from_millis(20);

/// 受け口の持ち主。`lock` を持ち続け、終了するときにソケットを消す
pub struct Claim {
    socket: PathBuf,
    /// 受け口のフォルダが `XDG_RUNTIME_DIR` か、データフォルダか（ログに書く）
    place: &'static str,
    /// つかんでいる `lock`（プロセスが終わると放す）
    _lock: File,
}

/// 受け口を開いた結果（[`Claim::take`]）
pub enum Listening {
    /// 持ち主になって、受け口を開いた
    Open(Claim),
    /// ほかの zz が `lock` をつかんでいる（その zz に渡し直す）
    Held,
    /// 開けなかった（`lock` を使えない・bind できない）。受け口なしで、今までどおり動く
    Failed { at: FailedAt, error: std::io::Error },
    /// 開かない起動（差分ビューア・受け口のフォルダが決まらない・今のフォルダが分からない）
    Skipped,
}

/// どこで開けなかったか（ログの `reason=`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedAt {
    /// フォルダ・`lock` を作れない・つかめない
    Lock,
    /// ソケットを作れない（パスが長すぎる。macOS は 104 バイトまで）・0600 にできない
    Bind,
    /// 待つスレッドを起こせない
    Thread,
}

/// 受けた頼みと、その返事の口（`wait` の頼みのとき使う。使わずに捨てると、渡し役には切れたと見える）
pub struct Arrival {
    pub handoff: Handoff,
    pub answer: Answer,
}

/// `wait` の頼みに返事を 1 行書く口（本物はソケットに書く。テストは返事を覚えるものを作る）
pub struct Answer(Box<dyn FnOnce(WaitOutcome) + Send>);

impl Answer {
    pub fn new(send: impl FnOnce(WaitOutcome) + Send + 'static) -> Self {
        Self(Box::new(send))
    }

    /// 返事を書く（書けなければ debug の行に残す。渡し役が Ctrl-C で消えたなど）
    pub fn send(self, outcome: WaitOutcome) {
        (self.0)(outcome);
    }

    /// 渡し役につながったストリームに書く口
    fn to(stream: UnixStream) -> Self {
        Self::new(move |outcome| {
            if let Err(error) = write_reply(&stream, Reply::Done(outcome)) {
                log::debug!("handoff.answer_failed error={}", logger::value(&error));
            }
        })
    }
}

impl Claim {
    /// `dir`（なければ 0700 で作る）の受け口の持ち主になり、ソケットを開いて、待つスレッドを起こす。受けた頼みは
    /// 待つスレッドから `deliver` に渡す
    pub fn take(dir: &Path, deliver: impl Fn(Arrival) + Send + 'static) -> Listening {
        let lock = match lock_in(dir) {
            Ok(lock) => lock,
            Err(LockProblem::Held) => return Listening::Held,
            Err(LockProblem::Failed(error)) => {
                return Listening::Failed {
                    at: FailedAt::Lock,
                    error,
                };
            }
        };
        let socket = dir.join(SOCKET);
        let listener = match bind(&socket) {
            Ok(listener) => listener,
            Err(error) => {
                return Listening::Failed {
                    at: FailedAt::Bind,
                    error,
                };
            }
        };
        let spawned = std::thread::Builder::new()
            .name("zz-handoff".to_string())
            .spawn(move || serve(&listener, &deliver));
        if let Err(error) = spawned {
            let _ = std::fs::remove_file(&socket);
            return Listening::Failed {
                at: FailedAt::Thread,
                error,
            };
        }
        let place = if crate::paths::data_dir().as_deref() == Some(dir) {
            "data"
        } else {
            "runtime"
        };
        Listening::Open(Self {
            socket,
            place,
            _lock: lock,
        })
    }

    /// 終了するときに、ソケットを消す（次の起動が古いソケットにつながろうとしない）
    pub fn release(self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

impl Listening {
    /// 結果をログに書いて、持ち主なら [`Claim`] を返す（ログを始めてから呼ぶ）
    pub fn logged(self) -> Option<Claim> {
        match self {
            Self::Open(claim) => {
                log::info!("handoff.listening where={}", claim.place);
                Some(claim)
            }
            Self::Held => {
                log::warn!("handoff.listen_failed reason=held");
                None
            }
            Self::Failed { at, error } => {
                let reason = match at {
                    FailedAt::Lock => "lock",
                    FailedAt::Bind => "bind",
                    FailedAt::Thread => "thread",
                };
                log::warn!(
                    "handoff.listen_failed reason={reason} error={}",
                    logger::value(&error)
                );
                None
            }
            Self::Skipped => None,
        }
    }
}

/// `lock` をつかめなかったわけ
enum LockProblem {
    /// ほかの zz がつかんでいる
    Held,
    Failed(std::io::Error),
}

/// `dir` を（なければ 0700 で）作り、`lock` を開いてつかむ
fn lock_in(dir: &Path) -> Result<File, LockProblem> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(LockProblem::Failed)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK))
        .map_err(LockProblem::Failed)?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(LockProblem::Held),
        Err(TryLockError::Error(error)) => Err(LockProblem::Failed(error)),
    }
}

/// 前の持ち主が落ちて残したソケットを消して bind し、本人だけがつなげるようにする
fn bind(socket: &Path) -> std::io::Result<UnixListener> {
    match std::fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    if let Err(error) = std::fs::set_permissions(socket, Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(socket);
        return Err(error);
    }
    Ok(listener)
}

/// 待つスレッド: 頼みを 1 つずつ受ける（プロセスが終わるまで）
fn serve(listener: &UnixListener, deliver: &impl Fn(Arrival)) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if let Some(arrival) = receive(stream) {
                    deliver(arrival);
                }
            }
            Err(_) => std::thread::sleep(ACCEPT_PAUSE),
        }
    }
}

/// 1 行読んで、受けたら `ok`、読めなければ `refused` を返す
fn receive(stream: UnixStream) -> Option<Arrival> {
    let decoded = read_line(&stream).map_or(Err(Refusal::Broken), |line| handoff::decode(&line));
    match decoded {
        Ok(handoff) => {
            if let Err(error) = write_reply(&stream, Reply::Accepted) {
                // `ok` を返せなければ、渡し役は受けなかったと見るので開かない
                log::debug!("handoff.answer_failed error={}", logger::value(&error));
                return None;
            }
            let wait = match handoff.wait {
                Wait::No => "no",
                Wait::UntilClosed => "yes",
            };
            log::info!("handoff.received files={} wait={wait}", handoff.files.len());
            Some(Arrival {
                handoff,
                answer: Answer::to(stream),
            })
        }
        Err(refusal) => {
            let reason = match refusal {
                Refusal::OtherVersion => "version",
                Refusal::Broken => "broken",
            };
            log::warn!("handoff.refused reason={reason}");
            if let Err(error) = write_reply(&stream, Reply::Refused) {
                log::debug!("handoff.answer_failed error={}", logger::value(&error));
            }
            None
        }
    }
}

/// 頼みの 1 行（改行まで。改行のあとは読まない）。[`READ_LIMIT`] を過ぎた・[`LINE_LIMIT`] を超えた・読めない
/// ときは `None`。改行の前に相手が書き終えたら、そこまでを 1 行とする
fn read_line(stream: &UnixStream) -> Option<Vec<u8>> {
    let deadline = Instant::now() + READ_LIMIT;
    let mut line = Vec::new();
    let mut chunk = [0; 8 * 1024];
    let mut reader = stream;
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let read = reader.read(&mut chunk).ok()?;
        let Some(chunk) = chunk.get(..read).filter(|chunk| !chunk.is_empty()) else {
            return Some(line);
        };
        if let Some(end) = chunk.iter().position(|&byte| byte == b'\n') {
            line.extend_from_slice(&chunk[..=end]);
            return (line.len() <= LINE_LIMIT).then_some(line);
        }
        line.extend_from_slice(chunk);
        if line.len() > LINE_LIMIT {
            return None;
        }
    }
}

/// 返事を 1 行書く（[`WRITE_LIMIT`] まで）
fn write_reply(stream: &UnixStream, reply: Reply) -> std::io::Result<()> {
    stream.set_write_timeout(Some(WRITE_LIMIT))?;
    let mut writer = stream;
    writer.write_all(reply.encode())
}
