//! git の出力を読んで、ファイルが git でどう扱われているかの型にする。
//!
//! `git` を動かすのは Shell。ここは出力の文字列を解析するだけ（Parse, Don't Validate）。
//! 読むのは次の 2 つ:
//! - `git status --porcelain=v2 --branch --ignored=matching --untracked-files=all -- <ファイル>`
//! - `git log -1 --format=%h%x09%an%x09%ar%x09%s -- <ファイル>`

use std::path::PathBuf;

/// git で管理されているファイルの情報（ステータスバーとそのメニューに出す）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitInfo {
    /// リポジトリの一番上のフォルダ
    pub root: PathBuf,
    pub head: Head,
    pub file: FileStatus,
    /// このファイルを最後に変えたコミット。まだコミットされていなければ `None`
    /// （追加しただけ・名前を変えただけのファイルも。`None` なら `HEAD` にこの名前のファイルはない）
    pub last_commit: Option<Commit>,
}

/// 今いる場所（ブランチ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    /// ブランチにいない（コミットを直接見ている）。短いハッシュ
    Detached(String),
}

impl Head {
    /// ステータスバーに出す名前
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Branch(name) | Self::Detached(name) => name,
        }
    }
}

/// ファイルの状態
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    /// 最後のコミットから変わっていない
    Unmodified,
    /// まだステージしていない変更がある
    Modified,
    /// 変更をすべてステージした（コミット待ち）
    Staged,
    /// `git add` した新しいファイル（まだどのコミットにもない）
    Added,
    /// まだ git に追加していない
    Untracked,
    /// `.gitignore` などで無視されている
    Ignored,
    /// マージの競合がある
    Conflicted,
}

impl FileStatus {
    /// 画面に出す名前（英語。Shell が今の言語に訳す）
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Unmodified => crate::text!("Unmodified"),
            Self::Modified => crate::text!("Modified"),
            Self::Staged => crate::text!("Staged"),
            Self::Added => crate::text!("Added"),
            Self::Untracked => crate::text!("Untracked"),
            Self::Ignored => crate::text!("Ignored"),
            Self::Conflicted => crate::text!("Conflicted"),
        }
    }

    /// git が管理しているか（index にあるか）。追加前・無視されたファイルは管理の外
    #[must_use]
    pub fn is_tracked(self) -> bool {
        !matches!(self, Self::Untracked | Self::Ignored)
    }
}

/// コミットの要約
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// 短いハッシュ
    pub hash: String,
    pub author: String,
    /// いつか（「3 days ago」など。git の言葉のまま）
    pub when: String,
    /// 1 行目
    pub subject: String,
}

/// `git status --porcelain=v2 --branch` の出力を読む。ファイル 1 つに絞って動かした前提で、
/// 出てきた最初の項目をそのファイルの状態にする（無視されたフォルダの中なら、フォルダが出る）。
/// 項目がなければ変更なし（total function）
#[must_use]
pub fn parse_status(output: &str) -> (Head, FileStatus) {
    let mut oid = None;
    let mut branch = None;
    let mut file = FileStatus::Unmodified;
    let mut found = false;
    for line in output.lines() {
        if let Some(value) = line.strip_prefix("# branch.oid ") {
            oid = Some(value);
        } else if let Some(value) = line.strip_prefix("# branch.head ") {
            branch = Some(value);
        } else if !found && let Some(status) = entry_status(line) {
            file = status;
            found = true;
        }
    }
    let head = match (branch, oid) {
        (Some(name), _) if name != "(detached)" => Head::Branch(name.to_string()),
        (_, Some(oid)) if oid != "(initial)" => Head::Detached(oid.chars().take(7).collect()),
        _ => Head::Detached("HEAD".to_string()),
    };
    (head, file)
}

/// 項目の行の状態。項目でない行は `None`
fn entry_status(line: &str) -> Option<FileStatus> {
    let mut fields = line.split(' ');
    match fields.next()? {
        "?" => Some(FileStatus::Untracked),
        "!" => Some(FileStatus::Ignored),
        "u" => Some(FileStatus::Conflicted),
        // 変更（1）と名前の変更・写し（2）。XY の X がステージ、Y が作業中のファイル（`.` は変わっていない）
        "1" | "2" => {
            let xy = fields.next()?;
            let mut chars = xy.chars();
            let (staged, worktree) = (chars.next()?, chars.next()?);
            Some(match (staged, worktree) {
                // 追加したあとに書き換えていても、まだどのコミットにもないことのほうを見せる
                ('A', _) => FileStatus::Added,
                (_, worktree) if worktree != '.' => FileStatus::Modified,
                ('.', '.') => FileStatus::Unmodified,
                _ => FileStatus::Staged,
            })
        }
        _ => None,
    }
}

/// `git log -1 --format=%h%x09%an%x09%ar%x09%s` の出力を読む。空なら `None`
#[must_use]
pub fn parse_last_commit(output: &str) -> Option<Commit> {
    let line = output.lines().next()?;
    let mut fields = line.splitn(4, '\t');
    let hash = fields.next()?.to_string();
    if hash.is_empty() {
        return None;
    }
    Some(Commit {
        hash,
        author: fields.next()?.to_string(),
        when: fields.next()?.to_string(),
        subject: fields.next().unwrap_or_default().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(entries: &str) -> (Head, FileStatus) {
        parse_status(&format!(
            "# branch.oid 0123456789abcdef\n# branch.head main\n{entries}"
        ))
    }

    #[test]
    fn no_entries_means_unmodified() {
        assert_eq!(
            status(""),
            (Head::Branch("main".into()), FileStatus::Unmodified)
        );
    }

    #[test]
    fn distinguishes_worktree_changes_from_staged() {
        let line = |xy: &str| format!("1 {xy} N... 100644 100644 100644 abc abc src/a.rs\n");
        assert_eq!(status(&line(".M")).1, FileStatus::Modified);
        assert_eq!(status(&line("MM")).1, FileStatus::Modified);
        assert_eq!(status(&line("M.")).1, FileStatus::Staged);
        assert_eq!(
            status("2 R. N... 100644 100644 100644 abc abc R100 b.rs\ta.rs\n").1,
            FileStatus::Staged
        );
    }

    /// `git add` しただけのファイルは、追加したあとに書き換えていても「追加済み」
    #[test]
    fn newly_added_files_are_added_even_if_changed_again() {
        let line = |xy: &str| format!("1 {xy} N... 000000 100644 100644 000 abc new.rs\n");
        assert_eq!(status(&line("A.")).1, FileStatus::Added);
        assert_eq!(status(&line("AM")).1, FileStatus::Added);
        assert!(FileStatus::Added.is_tracked());
        assert!(!FileStatus::Untracked.is_tracked());
        assert!(!FileStatus::Ignored.is_tracked());
    }

    #[test]
    fn untracked_ignored_and_conflicted() {
        assert_eq!(status("? new.txt\n").1, FileStatus::Untracked);
        assert_eq!(status("! target/\n").1, FileStatus::Ignored);
        assert_eq!(
            status("u UU N... 100644 100644 100644 100644 a b c a.rs\n").1,
            FileStatus::Conflicted
        );
    }

    #[test]
    fn detached_head_shows_short_hash() {
        let (head, _) = parse_status("# branch.oid 0123456789abcdef\n# branch.head (detached)\n");
        assert_eq!(head, Head::Detached("0123456".into()));
        // まだコミットのないリポジトリでもブランチ名は分かる
        let (head, _) = parse_status("# branch.oid (initial)\n# branch.head main\n");
        assert_eq!(head, Head::Branch("main".into()));
        // コミットのないまま切り離されたら、ハッシュの代わりに HEAD
        let (head, _) = parse_status("# branch.oid (initial)\n# branch.head (detached)\n");
        assert_eq!(head, Head::Detached("HEAD".into()));
    }

    #[test]
    fn labels_for_the_status_bar() {
        assert_eq!(Head::Branch("main".into()).label(), "main");
        assert_eq!(Head::Detached("0123456".into()).label(), "0123456");
        assert_eq!(FileStatus::Modified.label(), "Modified");
        assert_eq!(FileStatus::Unmodified.label(), "Unmodified");
    }

    #[test]
    fn unchanged_entry_is_unmodified() {
        let entry = "1 .. N... 100644 100644 100644 abc abc a.rs\n";
        assert_eq!(status(entry).1, FileStatus::Unmodified);
    }

    #[test]
    fn parses_last_commit() {
        assert_eq!(
            parse_last_commit("abc1234\tAlice\t3 days ago\tfix: タブの色\tと区切り\n"),
            Some(Commit {
                hash: "abc1234".into(),
                author: "Alice".into(),
                when: "3 days ago".into(),
                subject: "fix: タブの色\tと区切り".into(),
            })
        );
        assert_eq!(parse_last_commit(""), None);
    }
}
