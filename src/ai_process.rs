//! AI の外部コマンド（設定の `[ai] command`、既定は `claude -p`）を動かす。
//!
//! 作業フォルダは zz 専用の空のフォルダにし、開いているファイルのフォルダは見せない。
//! 指示文は標準入力で渡し、標準出力を結果にする。返した Future を捨てるとプロセスも止まる。

use crate::i18n::tf;
use crate::login_path::ChildEnv;
use std::path::PathBuf;

/// `command` に `prompt` を渡して実行し、標準出力を返す。失敗したら利用者に見せる文を返す
pub async fn run(command: String, prompt: String, env: ChildEnv) -> Result<String, String> {
    let directory =
        work_directory().map_err(|error| tf!("Cannot create the working folder: {}", error))?;
    crate::shell_command::run(&command, &prompt, &directory, &env).await
}

/// 大きなテキスト: 毎回新しく作った空のフォルダに `contents` を `file_name` として置き、そこで `command` を実行する。
/// ほかのファイルが見えないので、AI は開いているテキストの写しだけを調べる。終わったらフォルダごと消す
/// （待っている間に取り消されて、この Future が途中で捨てられても消す。[`ScratchDir`]）
pub async fn run_with_file(
    command: String,
    prompt: String,
    file_name: String,
    contents: String,
    env: ChildEnv,
) -> Result<String, String> {
    let directory =
        ScratchDir::create().map_err(|error| tf!("Cannot create the working folder: {}", error))?;
    // 大きなテキストなので、画面のスレッドを止めないよう裏のスレッドで書く
    let path = directory.path().join(&file_name);
    smol::unblock(move || std::fs::write(path, contents))
        .await
        .map_err(|error| tf!("Cannot write the text: {}", error))?;
    crate::shell_command::run(&command, &prompt, directory.path(), &env).await
}

/// 一時フォルダの下の、ほかと重ならない空のフォルダ。捨てると中身ごと消える。
///
/// 片付けを `.await` の後ろに書くと、取り消されて Future が途中で捨てられたときに届かない
/// （開いているテキストの写しが一時フォルダに残る）。捨てられたときに必ず走る `Drop` で消す
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn create() -> std::io::Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir()
            .join("zz-ai-files")
            .join(format!("{}-{serial}", std::process::id()));
        // 前に残ったものがあれば消してから作る（空であることを保つ）
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory)?;
        Ok(Self(directory))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            log::warn!("cannot remove {}: {error}", self.0.display());
        }
    }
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
            ChildEnv::default(),
        ));
        let output = output.unwrap_or_default();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines[0], "data.csv", "置いたファイルだけがある");
        assert_eq!(lines[1].trim(), "2");
        assert!(!std::path::Path::new(lines[2]).exists(), "終わったら消す");
    }

    /// 取り消されて Future が途中で捨てられても、写しを置いたフォルダは消える
    #[test]
    fn cancelled_run_removes_the_copy() {
        const MARKER: &str = "cancelled-run-marker.csv";
        let directory = ScratchDir::create().unwrap();
        let path = directory.path().to_path_buf();
        std::fs::write(path.join("data.csv"), "secret").unwrap();
        assert!(path.exists());
        drop(directory);
        assert!(!path.exists());
        // 実行中に捨てる: 待ち続けるコマンドを動かし、少し待ってから Future ごと捨てる
        smol::block_on(smol::future::or(
            async {
                let _ = run_with_file(
                    "sleep 5".to_string(),
                    String::new(),
                    MARKER.to_string(),
                    "secret".to_string(),
                    ChildEnv::default(),
                )
                .await;
            },
            async {
                smol::Timer::after(std::time::Duration::from_millis(300)).await;
            },
        ));
        let left: Vec<_> = leftovers()
            .into_iter()
            .filter(|folder| folder.join(MARKER).exists())
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// このプロセスが作って残っている写しのフォルダ
    fn leftovers() -> Vec<PathBuf> {
        let prefix = format!("{}-", std::process::id());
        let Ok(entries) = std::fs::read_dir(std::env::temp_dir().join("zz-ai-files")) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
            .collect()
    }
}
