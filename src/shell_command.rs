//! 外部コマンドをログインシェルで動かす（Vim の `:!` `:r !` と AI のコマンド）。
//!
//! ログインシェルで実行する（GUI から起動すると PATH が足りないことがあるため）。
//! 入力は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。

use std::path::Path;
use std::process::Stdio;

use smol::io::AsyncWriteExt as _;

/// `command` を `directory` で動かし、`input` を標準入力に渡して標準出力を返す。
/// 失敗したら利用者に見せる文（標準エラーの最後の行など）を返す
pub async fn run(command: &str, input: &str, directory: &Path) -> Result<String, String> {
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut child = smol::process::Command::new(&shell)
        .arg("-l")
        .arg("-c")
        .arg(command)
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("{command} を起動できません: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .await
            .map_err(|error| format!("入力を渡せません: {error}"))?;
        // 閉じて入力の終わりを知らせる
        drop(stdin);
    }
    let output = child
        .output()
        .await
        .map_err(|error| format!("結果を読めません: {error}"))?;
    if output.status.success() {
        // 改行は LF にそろえて持つ
        return Ok(String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| output.status.to_string(), str::to_string);
    Err(detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 標準入力で渡して標準出力を受け取る() {
        let output = smol::block_on(run("cat", "入力\n", Path::new("/")));
        assert_eq!(output, Ok("入力\n".to_string()));
    }

    #[test]
    fn 失敗したら標準エラーの最後の行を返す() {
        let output = smol::block_on(run(
            "echo one >&2; echo two >&2; exit 3",
            "",
            Path::new("/"),
        ));
        assert_eq!(output, Err("two".to_string()));
    }

    #[test]
    fn 指定したフォルダで動かす() {
        let output = smol::block_on(run("pwd", "", Path::new("/")));
        assert_eq!(output, Ok("/\n".to_string()));
    }
}
