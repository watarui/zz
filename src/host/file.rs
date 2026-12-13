//! ファイルの読み書き（IO はこのファイルと、利用者のファイルへの保存 [`save_if`] に集める）。

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: 利用者のファイルを読み書きする"
)]

mod attributes;
mod save;

pub use save::{Removal, TemporaryFolders, remove_temporary, save_if, tally_removals};

use crate::i18n::{t, tf};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use zz_core::app::document::DiskStamp;
use zz_core::encoding::{DecodedFile, EncodeError, FileMode, TextEncoding};

/// 読めなかった理由。文面は [`std::fmt::Display`]
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    UnknownEncoding,
    /// 指定した文字コードとして読めない
    NotEncoding(TextEncoding),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::UnknownEncoding => f.write_str(t("Unknown encoding")),
            Self::NotEncoding(encoding) => {
                f.write_str(&tf!("Cannot read as {}", encoding.display_name()))
            }
        }
    }
}

/// 調べた結果（[`probe`]）: パスにあるものの種類と、解いたパス
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probed {
    pub kind: PathKind,
    /// 解いたパス（[`resolve`]。同じファイルかを比べる）。解けなければ `None`
    pub resolved: Option<PathBuf>,
}

impl Probed {
    /// ファイルのディスクの印（ない・フォルダ・調べられない・印が取れなければ `None`）
    pub const fn stamp(&self) -> Option<DiskStamp> {
        match self.kind {
            PathKind::File { stamp, .. } => stamp,
            PathKind::Missing | PathKind::Folder | PathKind::Unknown(_) => None,
        }
    }

    /// フォルダか（シンボリックリンクはたどる）
    pub const fn is_folder(&self) -> bool {
        matches!(self.kind, PathKind::Folder)
    }

    /// ファイルのアクセス権（ない・フォルダ・調べられなければ `None`）
    pub const fn mode(&self) -> Option<FileMode> {
        match self.kind {
            PathKind::File { mode, .. } => Some(mode),
            PathKind::Missing | PathKind::Folder | PathKind::Unknown(_) => None,
        }
    }
}

/// パスにあるものの種類（シンボリックリンクはたどる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathKind {
    /// 何もない（切れたシンボリックリンクも）
    Missing,
    Folder,
    /// フォルダでないもの（ふつうのファイルのほか、名前付きパイプなども）と、そのディスクの印とアクセス権
    File {
        stamp: Option<DiskStamp>,
        mode: FileMode,
    },
    /// 調べられない（アクセス権がないなど）
    Unknown(std::io::ErrorKind),
}

/// 保存できなかった理由
#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    Encode(EncodeError),
    /// 終了のとき・ウインドウを閉じるときに、書き終える前に手放した（ファイルは前のまま）
    Abandoned,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Encode(EncodeError::Unrepresentable {
                character,
                encoding,
                ..
            }) => f.write_str(&tf!(
                "\"{}\" cannot be represented in {}",
                character,
                encoding.display_name()
            )),
            Self::Abandoned => f.write_str(t("Stopped when closing")),
        }
    }
}

/// ファイルを読み、文字コード・改行コードを判別して LF にそろえる。読む前にパスを解いて表に覚え（[`resolve`]）、
/// パスが機微な定義に当たれば、ログを切り替える（[`crate::logger::switch_ahead`]。読む・判別する間と、開けなかった
/// 知らせの行に、中身もパスも出さない）
pub fn load(path: &Path) -> Result<(PathBuf, DecodedFile), LoadError> {
    resolve(path);
    crate::logger::switch_ahead(path);
    let _span = crate::instrument::span("file.load");
    log::info!("file.opened name={}", crate::logger::file_value(path));
    let bytes = std::fs::read(path).map_err(LoadError::Io)?;
    // 読んだバイト列ごと渡す（UTF-8 ならそのまま文字列にして、全文を写さない）
    let document = zz_core::encoding::decode(bytes).map_err(|_| LoadError::UnknownEncoding)?;
    log_original_bytes(&document);
    // 相対パスで開いても、保存先がずれないように絶対パスにしておく
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Ok((path, document))
}

/// 読んだときの符号の記録ができたら、その大きさを書く（Shift_JIS・EUC-JP で、書き直すと変わる行が
/// あるファイルだけ。数だけで、パスも本文も字も符号も出さない。かかった時間は `file.load` の区間に入る）
fn log_original_bytes(document: &DecodedFile) {
    if let Some(record) = &document.original_bytes {
        let counts = record.counts();
        log::debug!(
            "file.original_bytes encoding={} lines={} bytes={} codes={}",
            crate::logger::value(document.encoding.display_name()),
            counts.lines,
            counts.bytes,
            counts.codes
        );
    }
}

/// 文字コードを指定して読み直す（判別を間違えたとき用。[`load`] と同じく、先にパスを解いて表に覚え、機微な定義に
/// 当たるパスはログを切り替える）
pub fn load_as(path: &Path, encoding: TextEncoding) -> Result<DecodedFile, LoadError> {
    resolve(path);
    crate::logger::switch_ahead(path);
    let _span = crate::instrument::span("file.load_as");
    let bytes = std::fs::read(path).map_err(LoadError::Io)?;
    let document = zz_core::encoding::decode_as(bytes, encoding)
        .map_err(|_| LoadError::NotEncoding(encoding))?;
    log_original_bytes(&document);
    Ok(document)
}

/// ファイルのアクセス権（シンボリックリンクならリンク先のもの）
pub fn mode(path: &Path) -> std::io::Result<FileMode> {
    use std::os::unix::fs::PermissionsExt as _;
    let metadata = std::fs::metadata(path)?;
    Ok(FileMode::from_bits(metadata.permissions().mode()))
}

/// アクセス権を変える（シンボリックリンクならリンク先を変える）
pub fn set_mode(path: &Path, mode: FileMode) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode.bits()))
}

/// ファイルのディスクの印（更新時刻と大きさと inode。シンボリックリンクならリンク先のもの）。
/// ない・調べられない・更新時刻のないファイルシステムなら `None`（保存の前に確かめない）
pub fn stamp(path: &Path) -> Option<DiskStamp> {
    stamp_of(&std::fs::metadata(path).ok()?)
}

/// 解いたパス（シンボリックリンクと `.` `..` を解いた絶対パス）を取り、解いたパスの表に覚える
/// （[`crate::paths::remember_real_path`]。解けなかったことも覚える）。まだ無いファイルは、あるところまでの祖先を
/// 解いて残りの成分を継ぎ足す（[`zz_core::real_path::resolved`]。リンクのフォルダの下の、まだ無いファイルも本当の
/// 置き場で機微な定義に当て、同じファイルを指す別の名前と比べるため）。どの祖先も解けなければ `None`。
///
/// ファイルに触る I/O 層の関数（読む・先頭を読む・調べる・書く）が、触ったついでに呼ぶ。画面のスレッドは表を引く
/// だけで、ファイルシステムに問わない
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let real = zz_core::real_path::resolved(path, |path| std::fs::canonicalize(path).ok());
    crate::paths::remember_real_path(path, real.clone());
    real
}

/// I/O 層がログに書くファイルの値（[`crate::logger::file_value`]）。先にパスを解いて表に覚えてから決める
/// （[`resolve`]。表にないパスは、機微な定義が 1 つでもあれば伏せられる。I/O 層は、触ったファイルのパスを解ける）
pub fn logged_name(path: &Path) -> String {
    resolve(path);
    crate::logger::file_value(path)
}

/// ファイルの先頭を `limit` バイトまで読む。読めなければ `None`。読む前にパスを解いて表に覚える（[`resolve`]。
/// 読んだ先頭で言語を決めるときに、リンクの先でも機微な定義に当てる）
pub fn read_head(path: &Path, limit: u64) -> Option<Vec<u8>> {
    use std::io::Read as _;
    resolve(path);
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// フォルダの中のファイル（フォルダは除く。並びは決まっていない）を `limit` 個まで。読めなければ空
pub fn list_files(dir: &Path, limit: usize) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .take(limit)
        .collect()
}

/// パスにあるものを調べ、ついでに解いたパスを取って表に覚える（[`resolve`]）
pub fn probe(path: &Path) -> Probed {
    use std::os::unix::fs::PermissionsExt as _;
    let kind = match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => PathKind::Folder,
        Ok(metadata) => PathKind::File {
            stamp: stamp_of(&metadata),
            mode: FileMode::from_bits(metadata.permissions().mode()),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => PathKind::Missing,
        Err(error) => PathKind::Unknown(error.kind()),
    };
    Probed {
        kind,
        resolved: resolve(path),
    }
}

/// フォルダを作る（途中のフォルダも。あれば何もしない）
pub fn create_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}

/// 調べた `metadata` のディスクの印（更新時刻のないファイルシステムなら `None`）
fn stamp_of(metadata: &std::fs::Metadata) -> Option<DiskStamp> {
    use std::os::unix::fs::MetadataExt as _;
    Some(DiskStamp {
        modified: metadata.modified().ok()?,
        len: metadata.len(),
        inode: Some(metadata.ino()),
    })
}

/// 書き出しごとに違う一時ファイルの名前を作るための通し番号
static TEMPORARY_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// アプリのデータ（セッション・最近使ったファイル）を書き出す。書きかけのファイルを残さないよう、
/// 隣の一時ファイルに書いてから置き換える。
///
/// 一時ファイルの名前は書き出すたびに変える（プロセスの番号と通し番号）。同じ名前だと、裏のスレッドの書き出しと
/// 終了するときの書き出しが重なったとき（ほかの zz と重なったときも）、互いの書きかけを置き換えてしまう
pub fn write_replacing(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_replacing_with(path, |file| file.write_all(bytes))
}

/// [`write_replacing`] と同じく置き換えるが、中身は `write` が一時ファイルに直に書く
/// （大きな中身を、いったんメモリの上に並べずに書き出す）
pub fn write_replacing_with(
    path: &Path,
    write: impl FnOnce(&mut dyn std::io::Write) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let serial = TEMPORARY_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{serial}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let written = std::fs::File::create(&temporary)
        .and_then(|file| {
            let mut file = std::io::BufWriter::new(file);
            write(&mut file)?;
            file.flush()
        })
        .and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2 つのスレッドが同じファイルへ書き出しを繰り返しても、どの書き出しも成功し、最後は片方の中身がそろって残る
    #[test]
    fn overlapping_replacing_writes_do_not_break_each_other() {
        let dir = temp_dir("replace");
        let path = dir.join("session.json");
        let contents = [vec![b'a'; 64 * 1024], vec![b'b'; 64 * 1024]];
        std::thread::scope(|scope| {
            for bytes in &contents {
                let path = &path;
                scope.spawn(move || {
                    for _ in 0..200 {
                        write_replacing(path, bytes).unwrap();
                    }
                });
            }
        });
        let written = std::fs::read(&path).unwrap();
        assert!(contents.contains(&written));
        // 一時ファイルは残らない
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// テストごとの空のフォルダ
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-file-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 書き換えれば印が変わる。アクセス権を変えても変わらない。シンボリックリンクはリンク先の印。ないファイルは `None`
    #[test]
    fn stamp_follows_writes_to_the_file() {
        let dir = temp_dir("stamp");
        let path = dir.join("a.txt");
        let link = dir.join("link.txt");
        assert_eq!(stamp(&path), None);
        std::fs::write(&path, "abc\n").unwrap();
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let read = stamp(&path).expect("the file exists");
        assert_eq!(read.len, 4);
        assert_eq!(stamp(&link), Some(read));
        set_mode(&path, FileMode::from_bits(0o600)).unwrap();
        assert_eq!(stamp(&path), Some(read));
        std::fs::write(&path, "changed elsewhere\n").unwrap();
        let written = stamp(&path).expect("the file exists");
        assert_ne!(written, read);
        assert!(zz_core::app::document::KnownDisk::Stamp(read).changed_since(Some(written)));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(stamp(&path), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 一時ファイルに書いて名前を付け替えたもの（git checkout・多くのエディタ）は、時刻と大きさが同じでも印が変わる
    /// （inode が変わる）
    #[test]
    fn stamp_changes_when_the_file_is_replaced_by_renaming() {
        let dir = temp_dir("rename");
        let path = dir.join("a.txt");
        std::fs::write(&path, "abc\n").unwrap();
        let read = stamp(&path).expect("the file exists");
        let replacement = dir.join("a.txt.tmp");
        std::fs::write(&replacement, "xyz\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_modified(read.modified)
            .unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        let replaced = stamp(&path).expect("the file exists");
        assert_eq!((replaced.modified, replaced.len), (read.modified, read.len));
        assert!(zz_core::app::document::KnownDisk::Stamp(read).changed_since(Some(replaced)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changes_permissions_and_reads_them() {
        let dir = temp_dir("mode");
        let path = dir.join("a.sh");
        std::fs::write(&path, "echo\n").unwrap();
        set_mode(&path, FileMode::from_bits(0o600)).unwrap();
        assert_eq!(mode(&path).unwrap(), FileMode::from_bits(0o600));
        set_mode(&path, FileMode::from_bits(0o755)).unwrap();
        assert_eq!(mode(&path).unwrap(), FileMode::from_bits(0o755));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reloads_with_given_encoding() {
        let dir = temp_dir("reopen");
        let path = dir.join("a.txt");
        // 「あ」の Shift_JIS
        std::fs::write(&path, [0x82, 0xA0]).unwrap();
        let document = load_as(&path, TextEncoding::ShiftJis).unwrap();
        assert_eq!(document.text, "あ");
        assert!(matches!(
            load_as(&path, TextEncoding::Utf8),
            Err(LoadError::NotEncoding(TextEncoding::Utf8))
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 調べる・読む・先頭を読む仕事は、触ったパスを解いて解いたパスの表に覚える（シンボリックリンクの先。まだ無い
    /// ファイルは、ある祖先まで解いて残りを継ぎ足す）。画面のスレッドは、この表を引いて機微かと同じファイルかを
    /// 決める（ファイルシステムに触らない）
    #[cfg(unix)]
    #[test]
    fn touching_a_path_remembers_its_real_path() {
        use crate::paths::RealPath;
        let dir = temp_dir("real-path");
        let real_dir = std::fs::canonicalize(&dir).unwrap();
        std::fs::create_dir_all(dir.join("vault")).unwrap();
        std::fs::write(dir.join("vault/a.txt"), "a").unwrap();
        std::os::unix::fs::symlink(dir.join("vault"), dir.join("link")).unwrap();
        let read = dir.join("link/a.txt");
        let probed = dir.join("link/new.txt");
        let head = dir.join("link/./a.txt");
        assert_eq!(crate::paths::real_path(&read), RealPath::Unknown);
        load(&read).unwrap();
        assert_eq!(
            crate::paths::real_path(&read),
            RealPath::Resolved(real_dir.join("vault/a.txt"))
        );
        assert_eq!(
            probe(&probed).resolved,
            Some(real_dir.join("vault/new.txt"))
        );
        assert_eq!(
            crate::paths::real_path(&probed),
            RealPath::Resolved(real_dir.join("vault/new.txt"))
        );
        read_head(&head, 1);
        assert_eq!(
            crate::paths::real_path(&head),
            RealPath::Resolved(real_dir.join("vault/a.txt"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
