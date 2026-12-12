//! 端末の `zz` の渡し役: 動いている zz がいれば、開くファイルをソケット越しに渡して終わる（ウインドウを作らない）。
//!
//! 頼みの形（1 行のテキスト）は Core の [`zz_core::cli::handoff`]。受ける側（動いている zz の受け口）は [`listen`]。
//!
//! - 受け口のソケットは [`crate::paths::runtime_dir`] の [`SOCKET`]。つながらなければ、動いている zz はいない
//!   （[`NoListener`]。異常終了の残したソケットにも、つながらない）
//! - つながったら 1 行書き、`ok` を [`ACCEPT_LIMIT`] まで待つ（`ok` は、動いている zz のウインドウが受けたときに
//!   来る）。`wait` の頼みは、続けて `closed` か `unopened` の 1 行を期限なしに待つ
//! - 渡し役は、ログ・計装・設定・セッション（`lock` も）・使用回数に触れる前に終わる。ログを始めると、動いている
//!   zz のログを送ってしまうため。端末に出す文は英語だけ（設定を読まないので、言語が分からない）
//! - 動いている zz がいなくて、Linux の端末から起動したときは、端末から離れた zz を起こし直して（[`detach`]）
//!   プロンプトを返す。`wait` の頼みは、起こした zz に渡し直して待つ（[`follow`]）
//!
//! このファイルが使うのは std と `zz_core::cli` と `crate::paths` だけ（GPUI・smol・ログを使わない。テストが
//! ソースを読んで見張る）。あとで軽い実行ファイルに分けるときは、このファイルと `paths` を移す。

pub mod listen;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, IsTerminal as _, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use zz_core::cli::handoff::{self, Handoff, Reply, WaitOutcome};
use zz_core::cli::{Terminal, Wait};

/// 受け口のソケットの名前（[`crate::paths::runtime_dir`] の中）。開発のビルドは別の名前にして、`cargo run` の zz と
/// 入れてある zz が頼みを取り合わないようにする
pub const SOCKET: &str = if cfg!(debug_assertions) {
    "zz.dev.sock"
} else {
    "zz.sock"
};

/// `ok` の返事を待つ時間（書くのもこの時間まで）。`ok` は動いている zz のウインドウが受けたときに来るので、その zz が
/// 起動の途中なら、ウインドウができるまでの時間も含む
pub const ACCEPT_LIMIT: Duration = Duration::from_secs(5);

/// 受け口の持ち主になれなかった（同時に起動したほかの zz が `lock` をつかんだ）とき、その zz が受け口を開くのを
/// 待って渡し直す時間
pub const RACE_LIMIT: Duration = Duration::from_secs(3);

/// 端末から離して起こした zz が受け口を開くのを待って、`wait` の頼みを渡し直す時間
pub const DETACHED_LIMIT: Duration = Duration::from_secs(10);

/// つなぎ直す間
const RETRY_GAP: Duration = Duration::from_millis(20);

/// 返事の 1 行の長さの上限（バイト）
const REPLY_LIMIT: u64 = 64;

/// 動いている zz がいない（受け口につながらない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoListener;

/// 渡した結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Given {
    /// 受けた（`wait` の頼みなら、タブを全部閉じた）。終了コード 0
    Done,
    /// 渡せなかった・待ちが失敗した。端末にわけを 1 行出して、終了コード 1
    Failed(Failure),
}

/// 渡せなかったわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// 頼みを断った（版が違う）
    Refused,
    /// `ok` の返事が来ない
    NoAnswer,
    /// 渡したファイルを 1 つも開けなかった（`wait`）
    Unopened,
    /// タブを閉じる前に切れた（zz が落ちた・終了の途中だった。`wait`）
    Cut,
    /// 端末から離して起こした zz が、受け口を開かなかった（起動に失敗した。`wait`）
    NotStarted,
    /// 今のフォルダが消えていて、相対パスを解けない（渡さず、ウインドウも出さない）
    NoFolder,
}

impl Failure {
    /// 端末に出す文（英語だけ）
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Refused => "the running zz refused the files (is it another version?)",
            Self::NoAnswer => "the running zz did not answer",
            Self::Unopened => "the running zz could not open the files",
            Self::Cut => "the running zz quit before the tabs were closed",
            Self::NotStarted => {
                "the zz started in the background did not answer (run with --foreground to see why)"
            }
            Self::NoFolder => "the current folder is gone, so relative paths cannot be found",
        }
    }
}

/// 動いている zz に頼みを渡す（`dir` は受け口のフォルダ）。つながらなければ [`NoListener`]
///
/// # Errors
/// 受け口につながらないとき（動いている zz がいない）
pub fn deliver(dir: &Path, handoff: &Handoff) -> Result<Given, NoListener> {
    let stream = UnixStream::connect(dir.join(SOCKET)).map_err(|_| NoListener)?;
    Ok(hand_over(&stream, handoff))
}

/// 受け口が開くのを `limit` まで待って渡す（[`RETRY_GAP`] おきにつなぎ直す）
///
/// # Errors
/// `limit` を過ぎてもつながらないとき
pub fn deliver_within(dir: &Path, handoff: &Handoff, limit: Duration) -> Result<Given, NoListener> {
    let deadline = Instant::now() + limit;
    loop {
        match deliver(dir, handoff) {
            Err(NoListener) if Instant::now() < deadline => std::thread::sleep(RETRY_GAP),
            given => return given,
        }
    }
}

/// 端末から離すか: Linux の入れてある zz を、`--foreground` なしで端末から起動したとき（標準入力が端末）。
/// デスクトップからの起動・開発のビルド・macOS は今までどおり離さない
#[must_use]
pub fn detaches(terminal: Terminal) -> bool {
    cfg!(target_os = "linux")
        && !cfg!(debug_assertions)
        && terminal == Terminal::Detach
        && io::stdin().is_terminal()
}

/// 端末から離れた zz を起こす（自分の実行ファイルを、`--foreground` と元の引数 `arguments` で）。標準入出力は
/// 端末につながず、新しいプロセスグループに入れる（端末の Ctrl-C が届かない）。起こした zz は待たない
///
/// # Errors
/// 自分の実行ファイルが分からない・起こせないとき
pub fn detach(arguments: &[OsString]) -> io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg("--foreground")
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

/// 端末から離れた zz を起こしたあと: 待たない頼みは、それで終わり（ファイルは引数で渡してある。起こした zz が
/// 起動に失敗しても気づかない）。`wait` の頼みは、その zz が受け口を開くのを [`DETACHED_LIMIT`] まで待って同じ
/// 頼みを渡し、タブを閉じるまで待つ（その zz は引数でもう開いているので、タブを選んで待つ）
#[must_use]
pub fn follow(dir: &Path, handoff: &Handoff) -> Given {
    match handoff.wait {
        Wait::No => Given::Done,
        Wait::UntilClosed => deliver_within(dir, handoff, DETACHED_LIMIT)
            .unwrap_or(Given::Failed(Failure::NotStarted)),
    }
}

/// 渡した結果の終了コード。渡せなかったら、わけを端末（標準エラー）に 1 行出す
pub fn finish(given: Given) -> ExitCode {
    match given {
        Given::Done => ExitCode::SUCCESS,
        Given::Failed(failure) => {
            // 書けなくても（端末を閉じたなど）終了コードは返す
            let _ = writeln!(std::io::stderr(), "zz: {}", failure.text());
            ExitCode::FAILURE
        }
    }
}

/// つながった受け口に 1 行書いて、返事を読む
fn hand_over(stream: &UnixStream, handoff: &Handoff) -> Given {
    let timed = stream
        .set_write_timeout(Some(ACCEPT_LIMIT))
        .and_then(|()| stream.set_read_timeout(Some(ACCEPT_LIMIT)));
    let mut writer = stream;
    if timed.is_err() || writer.write_all(&handoff::encode(handoff)).is_err() {
        return Given::Failed(Failure::NoAnswer);
    }
    let mut reader = BufReader::new(stream);
    match read_reply(&mut reader) {
        Some(Reply::Accepted) => {}
        Some(Reply::Refused) => return Given::Failed(Failure::Refused),
        Some(Reply::Done(_)) | None => return Given::Failed(Failure::NoAnswer),
    }
    match handoff.wait {
        Wait::No => Given::Done,
        Wait::UntilClosed => {
            // タブを閉じるまで（期限なし）。期限を外せなくても読む: macOS は、受け口が返事を書いて切ったあとの
            // ソケットには `EINVAL` を返すが、書かれた返事は読める（ほかのわけで外せなければ、今の期限で切れる）
            let _ = stream.set_read_timeout(None);
            match read_reply(&mut reader) {
                Some(Reply::Done(WaitOutcome::Closed)) => Given::Done,
                Some(Reply::Done(WaitOutcome::Unopened)) => Given::Failed(Failure::Unopened),
                Some(Reply::Accepted | Reply::Refused) | None => Given::Failed(Failure::Cut),
            }
        }
    }
}

/// 返事を 1 行読む（[`REPLY_LIMIT`] まで）。読めない・切れた・知らない返事は `None`
fn read_reply(reader: &mut impl BufRead) -> Option<Reply> {
    let mut line = Vec::new();
    reader.take(REPLY_LIMIT).read_until(b'\n', &mut line).ok()?;
    Reply::decode(&line)
}
