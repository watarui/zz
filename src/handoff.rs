//! 端末の `zz` の渡し役: 動いている zz がいれば、開くファイルをソケット越しに渡して終わる（ウインドウを作らない）。
//!
//! 頼みの形（1 行のテキスト）は Core の [`zz_core::cli::handoff`]。受ける側（動いている zz の受け口）は [`listen`]。
//!
//! - 受け口のソケットは [`crate::paths::runtime_dir`] の [`SOCKET`]。つながらなければ、動いている zz はいない
//!   （[`NoListener`]。異常終了の残したソケットにも、つながらない）
//! - つながったら 1 行書き、`ok` を [`ACCEPT_LIMIT`] まで待つ。`wait` の頼みは、続けて `closed` か `unopened` の
//!   1 行を期限なしに待つ
//! - 渡し役は、ログ・計装・設定・セッション（`lock` も）・使用回数に触れる前に終わる。ログを始めると、動いている
//!   zz のログを送ってしまうため。端末に出す文は英語だけ（設定を読まないので、言語が分からない）
//!
//! このファイルが使うのは std と `zz_core::cli` と `crate::paths` だけ（GPUI・smol・ログを使わない。テストが
//! ソースを読んで見張る）。あとで軽い実行ファイルに分けるときは、このファイルと `paths` を移す。

pub mod listen;
#[cfg(test)]
mod tests;

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use zz_core::cli::Wait;
use zz_core::cli::handoff::{self, Handoff, Reply, WaitOutcome};

/// 受け口のソケットの名前（[`crate::paths::runtime_dir`] の中）。開発のビルドは別の名前にして、`cargo run` の zz と
/// 入れてある zz が頼みを取り合わないようにする
pub const SOCKET: &str = if cfg!(debug_assertions) {
    "zz.dev.sock"
} else {
    "zz.sock"
};

/// `ok` の返事を待つ時間（書くのもこの時間まで）
pub const ACCEPT_LIMIT: Duration = Duration::from_secs(5);

/// 受け口の持ち主になれなかった（同時に起動したほかの zz が `lock` をつかんだ）とき、その zz が受け口を開くのを
/// 待って渡し直す時間
pub const RACE_LIMIT: Duration = Duration::from_secs(3);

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
            // タブを閉じるまで（期限なし）
            if stream.set_read_timeout(None).is_err() {
                return Given::Failed(Failure::Cut);
            }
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
