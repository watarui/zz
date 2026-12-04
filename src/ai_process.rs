//! AI の外部コマンド（設定の `[ai] command`、既定は `claude -p`）を動かす。
//!
//! 作業フォルダは zz 専用の空のフォルダにし、開いているファイルのフォルダは見せない。
//! 指示文は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。

use std::path::PathBuf;

/// `command` に `prompt` を渡して実行し、標準出力を返す。失敗したら利用者に見せる文を返す
pub async fn run(command: String, prompt: String) -> Result<String, String> {
    let directory =
        work_directory().map_err(|error| format!("作業フォルダを作れません: {error}"))?;
    crate::shell_command::run(&command, &prompt, &directory).await
}

/// AI のコマンドを動かす空のフォルダ（一時フォルダの下）
fn work_directory() -> std::io::Result<PathBuf> {
    let directory = std::env::temp_dir().join("zz-ai");
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}
