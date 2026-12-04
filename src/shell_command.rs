//! 外部コマンドをログインシェルで動かす（Vim の `:!` `:r !`・利用者のコマンド・AI のコマンド）。
//!
//! ログインシェルで実行する（GUI から起動すると PATH が足りないことがあるため）。
//! 入力は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。

use std::path::Path;
use std::process::Stdio;

use smol::io::AsyncWriteExt as _;

/// `command` を `directory` で動かし、`input` を標準入力に渡して標準出力を返す。
/// 失敗したら利用者に見せる文（標準エラーの最後の行など）を返す
pub async fn run(command: &str, input: &str, directory: &Path) -> Result<String, String> {
    run_with(command, input, directory, &[]).await
}

/// [`run`] に環境変数（`envs`）を足して動かす
pub async fn run_with(
    command: &str,
    input: &str,
    directory: &Path,
    envs: &[(&str, String)],
) -> Result<String, String> {
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut child = smol::process::Command::new(&shell)
        .arg("-l")
        .arg("-c")
        .arg(command)
        .envs(envs.iter().map(|(name, value)| (name, value)))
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
    // 理由は標準エラーの最後の行。空なら標準出力の最後の行（`claude -p` はエラーも標準出力に出す）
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
            |line| format!("{line}（{}）", output.status),
        );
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
        assert_eq!(output, Err("two（exit status: 3）".to_string()));
    }

    #[test]
    fn 標準エラーが空なら標準出力の最後の行を返す() {
        let output = smol::block_on(run("echo 'Prompt is too long'; exit 1", "", Path::new("/")));
        assert_eq!(
            output,
            Err("Prompt is too long（exit status: 1）".to_string())
        );
    }

    #[test]
    fn 環境変数を渡す() {
        let output = smol::block_on(run_with(
            "echo $ZZ_INDEX",
            "",
            Path::new("/"),
            &[("ZZ_INDEX", "3".to_string())],
        ));
        assert_eq!(output, Ok("3\n".to_string()));
    }

    #[test]
    fn 指定したフォルダで動かす() {
        let output = smol::block_on(run("pwd", "", Path::new("/")));
        assert_eq!(output, Ok("/\n".to_string()));
    }
}
