//! ファイルが git でどう扱われているかを `git` コマンドで調べる（読むだけ。リポジトリは変えない）。
//!
//! 出力の解析は `zz_core::git`。ここは `git` を動かして文字列を受け取るだけ。
//! 画面からは [`Host`](crate::host::Host) の `git_status` / `git_head_contents` 越しに呼ぶ（本物の `Disk` がここを呼ぶ）。
//! `GIT_OPTIONAL_LOCKS=0` で、ほかの git の操作とぶつからないようにする（index のロックを取らない）。

use crate::i18n::{t, tf};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use zz_core::git::{GitInfo, parse_last_commit, parse_status};

/// `path` が git のリポジトリの中なら、その情報。外にある・`git` がないときは `None`
pub async fn read(path: &Path) -> Option<GitInfo> {
    let (directory, name) = split(path)?;
    let root = run(directory, &["rev-parse", "--show-toplevel"])
        .await
        .ok()?;
    let status = run(
        directory,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--ignored=matching",
            "--untracked-files=all",
            "--",
            name,
        ],
    )
    .await
    .ok()?;
    let (head, file) = parse_status(&status);
    let last_commit = if file.is_tracked() {
        run(
            directory,
            &["log", "-1", "--format=%h%x09%an%x09%ar%x09%s", "--", name],
        )
        .await
        .ok()
        .and_then(|output| parse_last_commit(&output))
    } else {
        None
    };
    Some(GitInfo {
        root: PathBuf::from(root.trim_end()),
        head,
        file,
        last_commit,
    })
}

/// 最後のコミットに入っているこのファイルの中身
pub async fn head_contents(path: &Path) -> Result<Vec<u8>, String> {
    let (directory, name) = split(path).ok_or_else(|| t("Cannot locate the file").to_string())?;
    // `./` を付けると、リポジトリの一番上からでなく、今いるフォルダからのパスになる
    let spec = format!("HEAD:./{name}");
    output(directory, &["show", &spec]).await
}

/// フォルダとファイル名に分ける（git はファイルのあるフォルダで動かす）
fn split(path: &Path) -> Option<(&Path, &str)> {
    Some((path.parent()?, path.file_name()?.to_str()?))
}

async fn run(directory: &Path, args: &[&str]) -> Result<String, String> {
    output(directory, args)
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

async fn output(directory: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = smol::process::Command::new("git")
        .args(args)
        .current_dir(directory)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| tf!("Cannot start {}: {}", "git", error))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    // 理由は標準エラーの最初の空でない行。`git` は誤りを最初の行（`fatal:` `error:`）に書き、あとに `hint:` を
    // 続けるため（外部コマンドの `external_command.rs` が最後の行を使うのと逆）
    let detail = String::from_utf8_lossy(&output.stderr)
        .lines()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| output.status.to_string(), str::to_string);
    Err(detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::git::{FileStatus, Head};

    /// `git` が使えるか（ビルドの環境によってはない）
    fn has_git() -> bool {
        std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    /// `dir` で git を動かす（利用者の git の設定を読まない）
    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
            .status;
        assert!(status.success(), "git {args:?}");
    }

    /// 一時フォルダに git のリポジトリを作る（コミットを 1 つ）
    fn repository(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-git-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "first\n").unwrap();
        std::fs::write(dir.join(".gitignore"), "ignored.txt\n").unwrap();
        git(&dir, &["add", "."]);
        git(
            &dir,
            &[
                "-c",
                "user.name=Alice",
                "-c",
                "user.email=alice@example.com",
                "commit",
                "-q",
                "-m",
                "最初のコミット",
            ],
        );
        dir
    }

    #[test]
    fn reads_status_of_file_inside_repository() {
        if !has_git() {
            eprintln!("git がないので飛ばす");
            return;
        }
        let dir = repository("status");
        let read = |name: &str| smol::block_on(read(&dir.join(name))).unwrap();

        let info = read("a.txt");
        assert_eq!(info.head, Head::Branch("main".into()));
        assert_eq!(info.file, FileStatus::Unmodified);
        assert_eq!(
            info.last_commit
                .map(|commit| (commit.author, commit.subject)),
            Some(("Alice".into(), "最初のコミット".into()))
        );
        assert_eq!(
            info.root.canonicalize().unwrap(),
            dir.canonicalize().unwrap()
        );

        std::fs::write(dir.join("a.txt"), "changed\n").unwrap();
        assert_eq!(read("a.txt").file, FileStatus::Modified);
        assert_eq!(
            smol::block_on(head_contents(&dir.join("a.txt"))).unwrap(),
            b"first\n"
        );

        std::fs::write(dir.join("new.txt"), "").unwrap();
        assert_eq!(read("new.txt").file, FileStatus::Untracked);
        git(&dir, &["add", "new.txt"]);
        let added = read("new.txt");
        assert_eq!(added.file, FileStatus::Added);
        assert_eq!(added.last_commit, None, "まだどのコミットにもない");
        std::fs::write(dir.join("ignored.txt"), "").unwrap();
        let ignored = read("ignored.txt");
        assert_eq!(ignored.file, FileStatus::Ignored);
        assert_eq!(ignored.last_commit, None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outside_repository_gives_nothing() {
        let dir = std::env::temp_dir().join(format!("zz-no-git-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "").unwrap();
        // 一時フォルダがたまたまリポジトリの中なら確かめられないので、外のときだけ見る
        let inside = std::process::Command::new("git")
            .args(["rev-parse", "--show-toplevel"])
            .current_dir(&dir)
            .output()
            .is_ok_and(|output| output.status.success());
        if !inside {
            assert_eq!(smol::block_on(read(&dir.join("a.txt"))), None);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
