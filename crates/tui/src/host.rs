//! ターミナル版の外界（ファイル）への入口。
//!
//! 解釈器は、外界に触ることをすべてこの trait 越しに頼む。本物は [`OsHost`]。テストは記憶だけの `MemoryHost` を
//! 渡すので、利用者のファイルには触らない。
//!
//! 読んだバイト列の文字コード・改行コードの判別は Core（`encoding::decode`）に頼む。ここは読むだけ。

use std::io;
use std::path::Path;

/// 解釈器が外界に頼むこと
pub trait Host {
    /// ファイルの中身（バイト列のまま）。ないときは [`io::ErrorKind::NotFound`] の誤り（解釈器は新しいファイルとして
    /// 開く）。読めない・フォルダなら、ほかの種類の誤り
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>>;
}

/// 本物の外界。中身は GUI の `file` の読む所と同じ（ログと計装は持たない）
pub struct OsHost;

impl Host for OsHost {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
}

/// 記憶だけの外界（テスト用）。置いたファイルだけがある
#[cfg(test)]
#[derive(Debug, Default)]
pub struct MemoryHost {
    /// ファイル（パス → 中身）
    files: std::collections::HashMap<std::path::PathBuf, Vec<u8>>,
}

#[cfg(test)]
impl MemoryHost {
    /// ファイルを置く
    #[must_use]
    pub fn with_file(mut self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) -> Self {
        self.files.insert(path.as_ref().to_path_buf(), bytes.into());
        self
    }
}

#[cfg(test)]
impl Host for MemoryHost {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 解釈器が頼りにする答え方: あるファイルは中身、ないファイルは `NotFound`、フォルダは `NotFound` でない誤り
    /// （フォルダを新しいファイルとして開かない）
    #[test]
    fn the_os_host_tells_missing_files_from_unreadable_ones() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let manifest = OsHost.read_file(&crate_dir.join("Cargo.toml")).unwrap();
        assert!(manifest.starts_with(b"[package]"));
        let missing = OsHost.read_file(&crate_dir.join("no-such-file.txt"));
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        let folder = OsHost.read_file(&crate_dir.join("src"));
        assert_ne!(folder.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    /// 記憶だけの外界も、本物と同じく、ないファイルを `NotFound` で答える
    #[test]
    fn the_memory_host_answers_like_the_os_host() {
        let host = MemoryHost::default().with_file("a.txt", "one\n");
        assert_eq!(host.read_file(Path::new("a.txt")).unwrap(), b"one\n");
        let missing = host.read_file(Path::new("b.txt"));
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
