//! AI の外部コマンド（設定の `[ai] command`、既定は `claude -p`）を動かす。
//!
//! ログインシェルで実行する（GUI から起動すると PATH が足りないことがあるため）。
//! 作業フォルダは zz 専用の空のフォルダにし、開いているファイルのフォルダは見せない。
//! 指示文は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。

use std::path::PathBuf;
use std::process::Stdio;

use smol::io::AsyncWriteExt as _;

/// `command` に `prompt` を渡して実行し、標準出力を返す。失敗したら利用者に見せる文を返す
pub async fn run(command: String, prompt: String) -> Result<String, String> {
    let directory =
        work_directory().map_err(|error| format!("作業フォルダを作れません: {error}"))?;
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut child = smol::process::Command::new(&shell)
        .arg("-l")
        .arg("-c")
        .arg(&command)
        .current_dir(&directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("{command} を起動できません: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|error| format!("指示を渡せません: {error}"))?;
        // 閉じて入力の終わりを知らせる
        drop(stdin);
    }
    let output = child
        .output()
        .await
        .map_err(|error| format!("結果を読めません: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| output.status.to_string(), str::to_string);
    Err(detail)
}

/// AI のコマンドを動かす空のフォルダ（一時フォルダの下）
fn work_directory() -> std::io::Result<PathBuf> {
    let directory = std::env::temp_dir().join("zz-ai");
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 標準入力で渡して標準出力を受け取る() {
        let output = smol::block_on(run("cat".to_string(), "指示\n".to_string()));
        assert_eq!(output, Ok("指示\n".to_string()));
    }

    #[test]
    fn 失敗したら標準エラーの最後の行を返す() {
        let output = smol::block_on(run(
            "echo one >&2; echo two >&2; exit 3".to_string(),
            String::new(),
        ));
        assert_eq!(output, Err("two".to_string()));
    }
}
