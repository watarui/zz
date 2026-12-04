//! AI の外部コマンド（設定の `[ai] command`、既定は `claude -p`）を動かす。
//!
//! 作業フォルダは zz 専用の空のフォルダにし、開いているファイルのフォルダは見せない。
//! 指示文は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。

use crate::i18n::tf;
use std::path::PathBuf;

/// `command` に `prompt` を渡して実行し、標準出力を返す。失敗したら利用者に見せる文を返す
pub async fn run(command: String, prompt: String) -> Result<String, String> {
    let directory =
        work_directory().map_err(|error| tf!("Cannot create the working folder: {}", error))?;
    crate::shell_command::run(&command, &prompt, &directory).await
}

/// 大きなテキスト: 毎回新しく作った空のフォルダに `contents` を `file_name` として置き、そこで `command` を実行する。
/// ほかのファイルが見えないので、AI は開いているテキストの写しだけを調べる。終わったらフォルダごと消す
pub async fn run_with_file(
    command: String,
    prompt: String,
    file_name: String,
    contents: String,
) -> Result<String, String> {
    let directory =
        fresh_directory().map_err(|error| tf!("Cannot create the working folder: {}", error))?;
    let result = match std::fs::write(directory.join(&file_name), contents) {
        Ok(()) => crate::shell_command::run(&command, &prompt, &directory).await,
        Err(error) => Err(tf!("Cannot write the text: {}", error)),
    };
    let _ = std::fs::remove_dir_all(&directory);
    result
}

/// 一時フォルダの下に、ほかと重ならない空のフォルダを作る
fn fresh_directory() -> std::io::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir()
        .join("zz-ai-files")
        .join(format!("{}-{serial}", std::process::id()));
    // 前に残ったものがあれば消してから作る（空であることを保つ）
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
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
    fn runs_in_dir_with_copy_only_and_removes_it_after() {
        let output = smol::block_on(run_with_file(
            "ls; wc -l < data.csv; pwd".to_string(),
            String::new(),
            "data.csv".to_string(),
            "a\nb\n".to_string(),
        ));
        let output = output.unwrap_or_default();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines[0], "data.csv", "置いたファイルだけがある");
        assert_eq!(lines[1].trim(), "2");
        assert!(!std::path::Path::new(lines[2]).exists(), "終わったら消す");
    }
}
