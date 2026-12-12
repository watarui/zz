//! ファイルの読み書き（IO はこのファイルに集める）。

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

/// 保存できなかった理由
#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    Encode(EncodeError),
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
        }
    }
}

/// ファイルを読み、文字コード・改行コードを判別して LF にそろえる。パスが機微な定義に当たれば、読む前にログを
/// 切り替える（[`crate::logger::switch_ahead`]。読む・判別する間と、開けなかった知らせの行に、中身もパスも出さない）
pub fn load(path: &Path) -> Result<(PathBuf, DecodedFile), LoadError> {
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

/// 文字コードを指定して読み直す（判別を間違えたとき用。機微な定義に当たるパスは [`load`] と同じく先に切り替える）
pub fn load_as(path: &Path, encoding: TextEncoding) -> Result<DecodedFile, LoadError> {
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
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::metadata(path).ok()?;
    Some(DiskStamp {
        modified: metadata.modified().ok()?,
        len: metadata.len(),
        inode: Some(metadata.ino()),
    })
}

/// 文字コード・改行コードを変えて保存する（UTF-8・LF ならテキストを写さずに書く）。
/// 開いているファイルに書くので、シンボリックリンクはそのままでリンク先に書き、アクセス権も変わらない。
///
/// 保存したことのログは、書き終えて書けてから書く（裏のスレッドで書くので、書く前に書くと、書き終えていない保存を
/// 保存したと読み違える）。名前は `logged_name`（伏せるかは、頼んだときに画面のスレッドで決めたもの。書き終えたときの
/// ログの切り替えでは決めない）。書けなかったことも、ここでログに書く（書いている間にタブを閉じても残る。知らせは
/// 呼び出し元）
pub fn save(path: &Path, bytes: &[u8], logged_name: &str) -> Result<(), SaveError> {
    let _span = crate::instrument::span("file.save");
    if let Err(error) = std::fs::write(path, bytes) {
        log::warn!("file.save_failed kind={:?}", error.kind());
        return Err(SaveError::Io(error));
    }
    log::info!("file.saved name={logged_name} bytes={}", bytes.len());
    Ok(())
}

/// 裏のスレッドで書いている保存の数（[`Writing`]）と、0 になったことを知らせる合図
static WRITES: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

/// 裏のスレッドで書いている保存 1 つ（作ったときに数え、捨てたときに数から引く。[`wait_for_writes`] が待つ）
pub struct Writing(());

impl Writing {
    /// 書き始める（頼んだ時に作る。裏のスレッドが動き出す前に終了しても待つ）
    pub fn start() -> Self {
        *WRITES
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Self(())
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        let mut count = WRITES
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *count = count.saturating_sub(1);
        if *count == 0 {
            WRITES.1.notify_all();
        }
    }
}

/// 裏のスレッドで書いている保存が、すべて終わるまで待つ（終了するとき。書きかけのファイルを残さない）。
/// 待った時間をログに書く（待たなかったら書かない）
pub fn wait_for_writes() {
    let started = std::time::Instant::now();
    let mut count = WRITES
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *count == 0 {
        return;
    }
    let writes = *count;
    while *count > 0 {
        count = WRITES
            .1
            .wait(count)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    log::info!(
        "file.writes_awaited count={writes} ms={}",
        started.elapsed().as_millis()
    );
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

    /// 終了するときは、裏のスレッドで書いている保存が終わるまで待つ（書き終える前に戻らない）
    #[test]
    fn waiting_for_writes_returns_after_the_writes_end() {
        let writing = Writing::start();
        let ended = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread = {
            let ended = ended.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                ended.store(true, std::sync::atomic::Ordering::SeqCst);
                drop(writing);
            })
        };
        wait_for_writes();
        assert!(ended.load(std::sync::atomic::Ordering::SeqCst));
        thread.join().unwrap();
    }

    /// 保存したことのログ（`file.saved`）は、書き終えて書けたときにだけ書く。書けなかった保存では書かない（裏の
    /// スレッドで書くので、書く前に書くと、まだ書き終えていない保存を保存したと読み違える）
    #[test]
    fn the_saved_line_is_written_only_after_a_successful_write() {
        let dir = temp_dir("saved-line");
        let path = dir.join("a.txt");
        let unwritable = dir.join("missing").join("b.txt");
        let lines = crate::test_support::capture_log(|| {
            assert!(save(&unwritable, b"x\n", "b.txt").is_err());
            save(&path, b"abc\n", "a.txt").unwrap();
        });
        let saved: Vec<&str> = lines
            .iter()
            .map(|line| line.text.as_str())
            .filter(|text| text.starts_with("file.saved"))
            .collect();
        assert_eq!(saved, ["file.saved name=a.txt bytes=4"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 書けなかった保存は、ここでログに書く（書いている間にタブを閉じても残る）。名前は書かない
    #[test]
    fn a_failed_write_is_logged_without_the_name() {
        let dir = temp_dir("failed-line");
        let unwritable = dir.join("missing").join("b.txt");
        let lines = crate::test_support::capture_log(|| {
            assert!(save(&unwritable, b"x\n", "b.txt").is_err());
        });
        let failed: Vec<&str> = lines
            .iter()
            .map(|line| line.text.as_str())
            .filter(|text| text.starts_with("file.save_failed"))
            .collect();
        assert_eq!(failed, ["file.save_failed kind=NotFound"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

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
    fn saving_symlink_writes_target_and_keeps_permissions() {
        let dir = temp_dir("link");
        let target = dir.join("target.txt");
        let link = dir.join("link.txt");
        std::fs::write(&target, "old\n").unwrap();
        set_mode(&target, FileMode::from_bits(0o640)).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        save(&link, b"new\n", "link.txt").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
        assert_eq!(mode(&target).unwrap(), FileMode::from_bits(0o640));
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
}
