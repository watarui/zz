//! 外部コマンドを動かす（Vim の `:!` `:r !` `:{範囲}!`）。
//!
//! `$SHELL -c` で動かす（Vim / Neovim と同じ。ログインシェルにしない）。ログインシェルの設定は、終わるときに端末の
//! タイトルを変える制御文字などを標準出力に書くことがあり、本文や結果に混ざるため。`TERM=dumb` も渡して、色や
//! 端末への制御文字を出さないようにする。GUI から起動したときに足りない `PATH` は [`ChildEnv`] が補う。
//! 入力は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。シェルが最後のコマンドを
//! `exec` せずに子プロセスを起こしていても残さないように、新しいプロセスグループで動かし、止めるときはグループの
//! すべてに送る（[`StopGroup`]）。

use crate::login_path::ChildEnv;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Stdio;
use std::time::Instant;

use smol::io::AsyncWriteExt as _;
use zz_core::encoding::LineEnding;
use zz_core::user_text::UserText;

/// 外部コマンドが失敗したこと: 利用者に見せる文（標準エラーの最後の行など。コマンドの文や出力を含むので、
/// `Debug` では伏せる）と、終了コード（動かせなかった・結果を読めなかった・シグナルで止まったなら `None`。
/// 入力を渡しきれなかったときは、コマンドが終わったときのコード）。ログには終了コードだけを書く
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandFailure {
    pub message: UserText,
    pub code: Option<i32>,
}

impl CommandFailure {
    pub fn new(message: impl Into<String>, code: Option<i32>) -> Self {
        Self {
            message: UserText::from(message.into()),
            code,
        }
    }
}

/// 外部コマンドの使い方（ログの `ex.external_started kind=`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum External {
    /// `:!コマンド`（出力をステータスバーに出す）
    Run,
    /// `:r !コマンド`（出力を差し込む）
    Read,
    /// `:{範囲}!コマンド`（範囲を入力に渡し、出力で置き換える）
    Filter,
}

impl External {
    /// ログに書く名前
    pub const fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Read => "read",
            Self::Filter => "filter",
        }
    }
}

/// 外部コマンドが終わった（`started` は動かし始めた時）: 成否・終了コード・かかった時間・出力の大きさをログに書き
/// （成功は debug、失敗は warn。コマンドの文と出力・失敗の文は書かない）、失敗は利用者に見せる文にする
pub fn finished(
    result: Result<String, CommandFailure>,
    started: Instant,
) -> Result<String, String> {
    let ms = started.elapsed().as_millis();
    match result {
        Ok(output) => {
            log::debug!(
                "ex.external_finished ok=true code=0 ms={ms} output_bytes={}",
                output.len()
            );
            Ok(output)
        }
        Err(failure) => {
            log::warn!(
                "ex.external_finished ok=false code={} ms={ms}",
                failure
                    .code
                    .map_or_else(|| "none".to_string(), |code| code.to_string())
            );
            Err(failure.message.into_inner())
        }
    }
}

/// `command` を `directory` で動かし、`input` を標準入力に渡して標準出力を返す。
/// 失敗したら利用者に見せる文（標準エラーの最後の行など）と終了コードを返す
pub async fn run(
    command: &str,
    input: &str,
    directory: &Path,
    env: &ChildEnv,
) -> Result<String, CommandFailure> {
    let shell = std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into());
    let mut process = std::process::Command::new(&shell);
    process
        .arg("-c")
        .arg(command)
        .env("TERM", "dumb")
        .process_group(0);
    if let Some(path) = env.path().await {
        process.env("PATH", path);
    }
    // プロセスグループは smol の Command では決められないので、標準の Command で決めてから渡す
    let mut child = smol::process::Command::from(process)
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| CommandFailure::new(format!("Cannot start {command}: {error}"), None))?;
    // シェルはグループの頭なので、グループの番号はシェルのプロセスの番号
    let mut group = StopGroup(Some(child.id()));
    // 入力を書くのと、結果を読むのを同時に進める。書き終えてから読むと、パイプのバッファ（64 KB ほど）が
    // 埋まったところで、コマンドは出力を書けず、こちらは入力を書けずに、互いに待ち合って止まる
    let stdin = child.stdin.take();
    let write = async move {
        let Some(mut stdin) = stdin else {
            return Ok(());
        };
        let written = stdin.write_all(input.as_bytes()).await;
        // 閉じて入力の終わりを知らせる
        drop(stdin);
        written
    };
    let (written, output) = smol::future::zip(write, child.output()).await;
    // 終わるまで待てた（止められなかった）
    group.0 = None;
    let output = output
        .map_err(|error| CommandFailure::new(format!("Cannot read the result: {error}"), None))?;
    let code = output.status.code();
    match written {
        // 入力を読み切らずに終わるコマンド（`head` など）では、残りを書けない。結果で判断する
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => {
            return Err(CommandFailure::new(
                format!("Cannot pass the input: {error}"),
                code,
            ));
        }
        _ => {}
    }
    if output.status.success() {
        // 改行は LF にそろえて持つ（CR だけの改行も。ファイルを開いたときと同じ）
        let output = String::from_utf8_lossy(&output.stdout);
        return Ok(LineEnding::normalize(&output).into_owned());
    }
    // 理由は標準エラーの最後の行。空なら標準出力の最後の行（`claude -p` はエラーも標準出力に出す）。
    // `git.rs` が最初の行を使うのと逆なのは、シェルのコマンドでは最後の行が最後に起きた誤りであることが多いため
    let last_line = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map(str::to_string)
    };
    let detail = last_line(&output.stderr)
        .or_else(|| last_line(&output.stdout))
        .map_or_else(
            || output.status.to_string(),
            |line| format!("{} ({})", line, output.status),
        );
    Err(CommandFailure::new(detail, code))
}

/// 終わる前に捨てられたら、外部コマンドのプロセスグループ（番号を持っているとき）のすべてを KILL で止める。
/// シェルだけは `kill_on_drop` でも止まるが、シェルが `exec` せずに起こした子プロセスは、シェルを止めても残る。
///
/// `unsafe` なしにグループへシグナルを送る関数が標準にないので、`/bin/sh` の組み込みの `kill` に番号を負にして渡す。
/// `kill -KILL -- -番号` の `--` は、dash（Debian・Ubuntu の `/bin/sh`）が番号の誤りとして断るので付けない
/// （負の番号はシグナルの名前と見分けられるので、`--` がなくても bash・dash・macOS の `sh` で通る）。
/// 送る `sh` の終わりは、捨てた側（画面のスレッドかもしれない）を止めないように別のスレッドで待ち、送れなければ
/// warn を 1 行書く
struct StopGroup(Option<u32>);

impl Drop for StopGroup {
    fn drop(&mut self) {
        let Some(group) = self.0 else {
            return;
        };
        let spawned = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("kill -KILL \"-$1\"")
            .arg("sh")
            .arg(group.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut sender = match spawned {
            Ok(sender) => sender,
            Err(error) => {
                log::warn!("ex.external_stop_failed kind={:?}", error.kind());
                return;
            }
        };
        let waited = std::thread::Builder::new()
            .name("external-stop".to_string())
            .spawn(move || match sender.wait() {
                Ok(status) if status.success() => {}
                Ok(status) => log::warn!(
                    "ex.external_stop_failed code={}",
                    status
                        .code()
                        .map_or_else(|| "none".to_string(), |code| code.to_string())
                ),
                Err(error) => log::warn!("ex.external_stop_failed kind={:?}", error.kind()),
            });
        if let Err(error) = waited {
            log::warn!("ex.external_stop_failed kind={:?}", error.kind());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 親の環境のまま動かす
    async fn run(command: &str, input: &str, directory: &Path) -> Result<String, CommandFailure> {
        super::run(command, input, directory, &ChildEnv::default()).await
    }

    /// 渡した `PATH` と `TERM=dumb` が子プロセスに届く
    #[test]
    fn passes_term_and_the_resolved_path() {
        let output = smol::block_on(run("printf '%s' \"$TERM\"", "", Path::new("/")));
        assert_eq!(output, Ok("dumb".to_string()));
        let env = ChildEnv::with_path("/zz/bin:/usr/bin:/bin");
        let output = smol::block_on(super::run(
            "printf '%s' \"$PATH\"",
            "",
            Path::new("/"),
            &env,
        ));
        assert_eq!(output, Ok("/zz/bin:/usr/bin:/bin".to_string()));
    }

    /// CRLF も CR だけの改行も LF にそろえる（ファイルを開いたときと同じく、テキストに CR を残さない）
    #[test]
    fn line_endings_of_the_output_become_lf() {
        let output = smol::block_on(run("printf 'a\\rb\\r\\nc'", "", Path::new("/")));
        assert_eq!(output, Ok("a\nb\nc".to_string()));
    }

    #[test]
    fn passes_stdin_and_receives_stdout() {
        let output = smol::block_on(run("cat", "入力\n", Path::new("/")));
        assert_eq!(output, Ok("入力\n".to_string()));
    }

    #[test]
    fn failure_returns_last_line_of_stderr() {
        let output = smol::block_on(run(
            "echo one >&2; echo two >&2; exit 3",
            "",
            Path::new("/"),
        ));
        assert_eq!(
            output,
            Err(CommandFailure::new("two (exit status: 3)", Some(3)))
        );
    }

    #[test]
    fn empty_stderr_returns_last_line_of_stdout() {
        let output = smol::block_on(run("echo 'Prompt is too long'; exit 1", "", Path::new("/")));
        assert_eq!(
            output,
            Err(CommandFailure::new(
                "Prompt is too long (exit status: 1)",
                Some(1)
            ))
        );
    }

    /// シグナルで止まったコマンドには終了コードがない
    #[test]
    fn a_command_killed_by_a_signal_has_no_exit_code() {
        let output = smol::block_on(run("kill -KILL $$", "", Path::new("/")));
        assert!(
            matches!(&output, Err(CommandFailure { code: None, .. })),
            "{output:?}"
        );
    }

    #[test]
    fn runs_in_given_directory() {
        let output = smol::block_on(run("pwd", "", Path::new("/")));
        assert_eq!(output, Ok("/\n".to_string()));
    }

    /// `run` に時間切れを付ける（止まったままのときに、テストが待ち続けないように）
    fn run_with_timeout(command: &str, input: &str) -> Result<String, CommandFailure> {
        smol::block_on(smol::future::or(
            run(command, input, Path::new("/")),
            async {
                smol::Timer::after(std::time::Duration::from_secs(20)).await;
                Err(CommandFailure::new("timed out", None))
            },
        ))
    }

    /// 番号 `pid` のプロセスがもうない（終わって片付けを待っているだけのものも、ないとみなす）
    fn gone(pid: &str) -> bool {
        let output = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .expect("ps を動かせない");
        let stat = String::from_utf8_lossy(&output.stdout);
        stat.trim().is_empty() || stat.trim_start().starts_with('Z')
    }

    /// 止めたら、シェルが `exec` せずに起こした子プロセスも終わる
    #[test]
    fn stopping_also_ends_the_children_of_the_shell() {
        let file = std::env::temp_dir().join(format!("zz-external-stop-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        // `sleep` を裏で起こして番号を書き、シェルはそれを待つ（シェルは `sleep` を `exec` しない）
        let command = format!("sleep 300 & echo $! > '{}'; wait", file.display());
        let pid = smol::block_on(smol::future::or(
            async {
                let _ = run(&command, "", Path::new("/")).await;
                None
            },
            async {
                for _ in 0..200 {
                    if let Ok(pid) = std::fs::read_to_string(&file)
                        && pid.ends_with('\n')
                    {
                        return Some(pid.trim().to_string());
                    }
                    smol::Timer::after(std::time::Duration::from_millis(50)).await;
                }
                None
            },
        ));
        let _ = std::fs::remove_file(&file);
        // ここで `run` の Future は捨てられている（止めた）
        let pid = pid.expect("子プロセスの番号が書かれない");
        let ended = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            gone(&pid)
        });
        if !ended {
            let _ = std::process::Command::new("kill").arg(&pid).status();
        }
        assert!(ended, "止めたあとも子プロセス {pid} が残っている");
    }

    /// パイプのバッファ（64 KB ほど）より大きな入力でも、書き込みと読み取りを同時に進めるので止まらない
    #[test]
    fn large_input_does_not_deadlock() {
        let input = "0123456789abcdef\n".repeat(64 * 1024);
        let output = run_with_timeout("cat", &input);
        assert!(
            output.as_ref() == Ok(&input),
            "{:?}",
            output.map(|text| text.len())
        );
    }

    /// 入力を読み切らずに終わるコマンドでも、成功なら結果を返す
    #[test]
    fn command_that_stops_reading_early_still_succeeds() {
        let input = "line\n".repeat(200_000);
        assert_eq!(
            run_with_timeout("head -n 1", &input),
            Ok("line\n".to_string())
        );
    }
}
