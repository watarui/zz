//! ターミナル版の外界（ファイル）への入口。
//!
//! 解釈器は、外界に触ることをすべてこの trait 越しに頼む。本物は [`OsHost`]。テストは記憶だけの `MemoryHost` を
//! 渡すので、利用者のファイルには触らない。
//!
//! 読んだバイト列の文字コード・改行コードの判別と、書くバイト列にするのは Core（`encoding`）に頼む。ここは
//! バイト列を読み書きするだけ。書くのは開いたファイルへの保存だけ（設定・セッション・最近使ったファイルの
//! フォルダには触らない）。

use std::io;
use std::path::{Path, PathBuf};

use zz_core::app::document::DiskStamp;

/// 解釈器が外界に頼むこと
pub trait Host {
    /// ファイルの中身（バイト列のまま）。ないときは [`io::ErrorKind::NotFound`] の誤り（解釈器は新しいファイルとして
    /// 開く）。読めない・フォルダなら、ほかの種類の誤り
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// ファイルに書く（なければ作る。あれば中身を置き換える）
    fn write_file(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// ディスクの印（ほかで書き換えられたかを比べる）。ない・取れなければ `None`
    fn disk_stamp(&self, path: &Path) -> Option<DiskStamp>;

    /// 今のフォルダから見た絶対パス（相対パスで開いても、保存先がずれないように）。シンボリックリンクはたどらない
    fn absolute(&self, path: &Path) -> PathBuf;

    /// その名前のものがあるか（ファイル・フォルダ・切れたシンボリックリンクも。`:sav` が `!` なしで上書きしない）
    fn exists(&self, path: &Path) -> bool;

    /// ホームフォルダ（`:sav ~/…`）。分からなければ `None`
    fn home_dir(&self) -> Option<PathBuf>;

    /// ふつうのファイルでないもの（フォルダ・FIFO・デバイスなど。シンボリックリンクはたどる）があるか。ない・
    /// 切れたシンボリックリンク・調べられないなら `false`（開かずに断るのは、あると分かったものだけ）
    fn is_special(&self, path: &Path) -> bool;
}

/// 本物の外界。中身は GUI の `file` の読む・書く・印を取る所と同じ（ログと計装は持たない）
pub struct OsHost;

impl Host for OsHost {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    /// 開いているファイルに書くので、シンボリックリンクはそのままでリンク先に書き、アクセス権も変わらない
    fn write_file(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    fn disk_stamp(&self, path: &Path) -> Option<DiskStamp> {
        use std::os::unix::fs::MetadataExt as _;
        let metadata = std::fs::metadata(path).ok()?;
        Some(DiskStamp {
            modified: metadata.modified().ok()?,
            len: metadata.len(),
            inode: Some(metadata.ino()),
        })
    }

    fn absolute(&self, path: &Path) -> PathBuf {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn exists(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    /// GUI と同じく環境変数 `HOME`（空なら使わない）
    fn home_dir(&self) -> Option<PathBuf> {
        std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
    }

    fn is_special(&self, path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|metadata| !metadata.is_file())
    }
}

/// 記憶だけの外界（テスト用）。置いたファイルだけがある。ファイルの印は書くたびに変わる（時刻の代わりに通し番号）
#[cfg(test)]
#[derive(Debug, Default)]
pub struct MemoryHost {
    /// ファイル（パス → 中身と、書いた通し番号）
    files: std::collections::HashMap<PathBuf, (Vec<u8>, u64)>,
    /// 最後に書いた通し番号
    writes: u64,
    /// 書けないパス（書くと誤り。中身は変わらない）
    refused: std::collections::HashSet<PathBuf>,
    /// 書く途中で失敗するパス（ディスクがいっぱい: 中身を空にしてから誤り）
    midway: std::collections::HashSet<PathBuf>,
    /// ふつうのファイルでないもの（FIFO など）のパス
    specials: std::collections::HashSet<PathBuf>,
    /// 印を取られても、まだファイルがないかのように `None` で答える残りの回数（開くときの、印を取ってから読むまでの
    /// 間にファイルができた並び）
    hidden_stamps: std::cell::Cell<usize>,
}

#[cfg(test)]
impl MemoryHost {
    /// ファイルを置く
    #[must_use]
    pub fn with_file(mut self, path: impl AsRef<Path>, bytes: impl Into<Vec<u8>>) -> Self {
        self.put(path.as_ref(), bytes.into());
        self
    }

    /// ファイルを置く（ほかのプログラムが書いたのと同じく、印が変わる）
    pub fn put(&mut self, path: &Path, bytes: Vec<u8>) {
        self.writes += 1;
        self.files.insert(path.to_path_buf(), (bytes, self.writes));
    }

    /// ファイルを消す（ほかのプログラムが消した）
    pub fn remove(&mut self, path: impl AsRef<Path>) {
        self.files.remove(path.as_ref());
    }

    /// 置いてあるファイルの中身
    pub fn file(&self, path: impl AsRef<Path>) -> Option<&[u8]> {
        self.files
            .get(path.as_ref())
            .map(|(bytes, _)| bytes.as_slice())
    }

    /// `path` に書くと誤りにする（書けないファイル）
    pub fn refuse_writes(&mut self, path: impl AsRef<Path>) {
        self.refused.insert(path.as_ref().to_path_buf());
    }

    /// `path` に書くと、中身を空にしてから誤りにする（ディスクがいっぱいで、切り詰めたあとに書けなかった）
    pub fn fail_writes_midway(&mut self, path: impl AsRef<Path>) {
        self.midway.insert(path.as_ref().to_path_buf());
    }

    /// `path` にまた書けるようにする（空きができた・権限を直した）
    pub fn allow_writes(&mut self, path: impl AsRef<Path>) {
        self.refused.remove(path.as_ref());
        self.midway.remove(path.as_ref());
    }

    /// ふつうのファイルでないもの（FIFO など）を置く
    pub fn put_special(&mut self, path: impl AsRef<Path>) {
        self.specials.insert(path.as_ref().to_path_buf());
    }

    /// 次の `count` 回の印を `None` で答える（まだファイルがなかったかのように）
    pub fn hide_stamps(&self, count: usize) {
        self.hidden_stamps.set(count);
    }
}

#[cfg(test)]
impl Host for MemoryHost {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.file(path)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn write_file(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.refused.contains(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        if self.midway.contains(path) {
            self.put(path, Vec::new());
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        self.put(path, bytes.to_vec());
        Ok(())
    }

    fn disk_stamp(&self, path: &Path) -> Option<DiskStamp> {
        if let Some(left) = self.hidden_stamps.get().checked_sub(1) {
            self.hidden_stamps.set(left);
            return None;
        }
        let &(ref bytes, serial) = self.files.get(path)?;
        Some(DiskStamp {
            modified: std::time::UNIX_EPOCH + std::time::Duration::from_secs(serial),
            len: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            inode: None,
        })
    }

    /// 記憶の中のパスは、そのまま
    fn absolute(&self, path: &Path) -> PathBuf {
        path.to_path_buf()
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// 記憶の中のホームフォルダは `/someone`
    fn home_dir(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/someone"))
    }

    fn is_special(&self, path: &Path) -> bool {
        self.specials.contains(path)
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
        assert_eq!(OsHost.disk_stamp(&crate_dir.join("no-such-file.txt")), None);
        let stamp = OsHost.disk_stamp(&crate_dir.join("Cargo.toml")).unwrap();
        assert_eq!(stamp.len, u64::try_from(manifest.len()).unwrap());
        assert!(OsHost.absolute(Path::new("a.txt")).is_absolute());
        // ふつうのファイルでないもの（デバイス・フォルダ）は分かり、ふつうのファイルとないものは違う
        assert!(OsHost.is_special(Path::new("/dev/null")));
        assert!(OsHost.is_special(&crate_dir.join("src")));
        assert!(!OsHost.is_special(&crate_dir.join("Cargo.toml")));
        assert!(!OsHost.is_special(&crate_dir.join("no-such-file.txt")));
    }

    /// テストごとの一時フォルダ（前の回の残りは消す）
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-tui-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 本物の外界の書き方（GUI の保存と同じ）: ないファイルは作り、あるファイルは中身を置き換えて印が変わる。
    /// アクセス権はそのまま、シンボリックリンクはリンクのままリンク先に書く。書けないフォルダ（ない・ファイル）は誤り
    #[test]
    fn the_os_host_writes_in_place() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp_dir("write");
        let mut host = OsHost;
        let path = dir.join("a.txt");
        assert!(!host.exists(&path));
        host.write_file(&path, b"one\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"one\n");
        let written = host.disk_stamp(&path).expect("書いたファイルがある");

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        host.write_file(&path, b"one two\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"one two\n");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        let rewritten = host.disk_stamp(&path).expect("書いたファイルがある");
        assert!(DiskStamp::changed_since(Some(written), Some(rewritten)));

        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        host.write_file(&link, b"linked\n").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"linked\n");
        assert_eq!(host.disk_stamp(&link), host.disk_stamp(&path));

        // 切れたシンボリックリンクも、その名前のものがある
        let dangling = dir.join("dangling.txt");
        std::os::unix::fs::symlink(dir.join("gone.txt"), &dangling).unwrap();
        assert!(host.exists(&dangling));
        assert!(!host.is_special(&dangling));

        assert!(host.write_file(&dir.join("missing/b.txt"), b"x").is_err());
        assert!(host.write_file(&path.join("b.txt"), b"x").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 記憶だけの外界も、本物と同じく、ないファイルを `NotFound` で答える。書くと中身と印が変わる
    #[test]
    fn the_memory_host_answers_like_the_os_host() {
        let mut host = MemoryHost::default().with_file("a.txt", "one\n");
        assert_eq!(host.read_file(Path::new("a.txt")).unwrap(), b"one\n");
        let missing = host.read_file(Path::new("b.txt"));
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        let before = host.disk_stamp(Path::new("a.txt"));
        host.write_file(Path::new("a.txt"), b"one\n").unwrap();
        assert_ne!(host.disk_stamp(Path::new("a.txt")), before);
        assert_eq!(host.disk_stamp(Path::new("b.txt")), None);
        host.refuse_writes("b.txt");
        assert!(host.write_file(Path::new("b.txt"), b"x").is_err());
        assert_eq!(host.file("b.txt"), None);
    }
}
