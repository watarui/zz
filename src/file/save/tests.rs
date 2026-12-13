//! 利用者のファイルへの保存を、本物のファイルシステムで確かめる（両方の OS）

use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zz_core::app::save_method::{self, WritePhase};

use super::{SaveError, TemporaryFolders, save, save_with};

/// テストごとの空のフォルダ（落とすと中身ごと消す。書けないようにしたフォルダも、書けるように戻してから消す）
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("zz-save-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// フォルダの中の名前（並べたもの）
    fn names(&self) -> Vec<String> {
        names_in(&self.0)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// 一時フォルダのない環境と、書いている状態の初め
fn plain_save(
    path: &Path,
    bytes: &[u8],
) -> Result<Option<zz_core::app::document::DiskStamp>, SaveError> {
    save(
        path,
        bytes,
        "a.txt",
        &TemporaryFolders::default(),
        &Mutex::default(),
    )
}

/// 保存して、書いたログの `file.saved` の行を返す（書けなければ落ちる）
fn saved_line(path: &Path, bytes: &[u8], folders: &TemporaryFolders) -> String {
    let lines = crate::test_support::capture_log(|| {
        save(path, bytes, "a.txt", folders, &Mutex::default()).unwrap();
    });
    let saved: Vec<String> = lines
        .into_iter()
        .map(|line| line.text)
        .filter(|text| text.starts_with("file.saved"))
        .collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    saved[0].clone()
}

fn inode(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().ino()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().mode() & 0o7777
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

// 名前を替える保存

/// ふつうのファイルは名前を替えて保存する: inode が変わり、アクセス権は残り、一時ファイルは残らない
#[test]
fn a_plain_file_is_renamed_into_place_and_keeps_its_permissions() {
    let folder = Folder::new("plain");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    set_mode(&path, 0o640).unwrap();
    let before = inode(&path);
    let line = saved_line(&path, b"new text\n", &TemporaryFolders::default());
    assert_eq!(line, "file.saved name=a.txt bytes=9 method=rename");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new text\n");
    assert_ne!(inode(&path), before);
    assert_eq!(mode(&path), 0o640);
    assert_eq!(folder.names(), ["a.txt"]);
}

/// 名前を替えて保存したあとのディスクの印は、取り直したものと同じ（自分の保存を外の変更と取り違えない）
#[test]
fn the_stamp_after_a_rename_save_is_the_stamp_of_the_file() {
    let folder = Folder::new("stamp");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let disk = plain_save(&path, b"new\n").unwrap();
    assert!(disk.is_some());
    assert_eq!(disk, super::super::stamp(&path));
}

/// 名前を替える保存の印は、名前を替える前に一時ファイルから取る（替えたすぐあとのほかの書き換えを、自分の書き込みと
/// 取り違えない）
#[test]
fn the_stamp_is_taken_before_the_rename() {
    let folder = Folder::new("stamp-before");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let disk = save_with(
        &path,
        b"new\n",
        "a.txt",
        &TemporaryFolders::default(),
        &Mutex::default(),
        |from, to| {
            std::fs::rename(from, to)?;
            std::fs::write(to, "changed elsewhere right after\n")
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(disk.len, 4);
    let now = super::super::stamp(&path);
    assert!(zz_core::app::document::KnownDisk::Stamp(disk).changed_since(now));
}

/// 新しいファイルも名前を替えて作る。アクセス権は、ふつうに作ったファイルと同じ（umask とフォルダの既定の ACL）
#[test]
fn a_new_file_is_renamed_into_place_with_the_default_permissions() {
    let folder = Folder::new("new");
    let path = folder.join("new.txt");
    let line = saved_line(&path, b"abc\n", &TemporaryFolders::default());
    assert_eq!(line, "file.saved name=a.txt bytes=4 method=rename");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "abc\n");
    let plain = folder.join("plain.txt");
    std::fs::File::create(&plain).unwrap();
    assert_eq!(mode(&path), mode(&plain));
    assert_eq!(folder.names(), ["new.txt", "plain.txt"]);
}

/// シンボリックリンクはリンクのまま残し、リンク先のフォルダで名前を替える（リンク先の inode が変わり、アクセス権は
/// 残る。一時ファイルは、リンクのフォルダにもリンク先のフォルダにも残らない）
#[test]
fn a_symlink_stays_a_link_and_its_target_is_replaced() {
    let folder = Folder::new("link");
    std::fs::create_dir(folder.join("real")).unwrap();
    let target = folder.join("real/target.txt");
    let link = folder.join("link.txt");
    write(&target, "old\n");
    set_mode(&target, 0o640).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let before = inode(&target);
    let saved = saved_line(&link, b"new\n", &TemporaryFolders::default());
    assert_eq!(saved, "file.saved name=a.txt bytes=4 method=rename");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    assert_ne!(inode(&target), before);
    assert_eq!(mode(&target), 0o640);
    assert_eq!(folder.names(), ["link.txt", "real"]);
    assert_eq!(names_in(&folder.join("real")), ["target.txt"]);
}

/// 一時フォルダの下の深い所（`/tmp` に置いたリポジトリ・シナリオの `HOME`）は、名前を替える
#[test]
fn a_file_deeper_under_a_temporary_folder_is_renamed_into_place() {
    let folder = Folder::new("deep");
    std::fs::create_dir(folder.join("sub")).unwrap();
    let path = folder.join("sub/a.txt");
    write(&path, "old\n");
    let before = inode(&path);
    let folders = TemporaryFolders::new([folder.0.clone()]);
    let line = saved_line(&path, b"new\n", &folders);
    assert_eq!(line, "file.saved name=a.txt bytes=4 method=rename");
    assert_ne!(inode(&path), before);
}

/// グループは、元のファイルのものを当てる（利用者が入っているほかのグループに替えられなければ確かめない）
#[test]
fn a_rename_save_keeps_the_group() {
    let folder = Folder::new("group");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let Some(group) = other_group(std::fs::metadata(&path).unwrap().gid()) else {
        return;
    };
    if std::os::unix::fs::chown(&path, None, Some(group)).is_err() {
        return;
    }
    let before = inode(&path);
    plain_save(&path, b"new\n").unwrap();
    assert_ne!(inode(&path), before);
    assert_eq!(std::fs::metadata(&path).unwrap().gid(), group);
}

/// 利用者が入っている、`gid` でないグループ（`id -G`）
fn other_group(gid: u32) -> Option<u32> {
    let output = std::process::Command::new("id").arg("-G").output().ok()?;
    String::from_utf8(output.stdout)
        .ok()?
        .split_whitespace()
        .filter_map(|group| group.parse().ok())
        .find(|&group| group != gid)
}

/// 書いている間は、書いている状態に一時ファイルのパスを添える。一時ファイルは書く先と同じフォルダにあり、名前は保存の
/// 一時ファイルの形で、名前を替える前に、元のファイルのアクセス権と中身がそろっている
#[test]
fn the_phase_holds_the_temporary_while_renaming() {
    let folder = Folder::new("phase");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    set_mode(&path, 0o640).unwrap();
    let phase = Mutex::default();
    let seen = Mutex::new(None);
    save_with(
        &path,
        b"new\n",
        "a.txt",
        &TemporaryFolders::default(),
        &phase,
        |from, to| {
            let WritePhase::ViaTemporary(temporary) = phase.lock().unwrap().clone() else {
                unreachable!("not writing via a temporary");
            };
            assert_eq!(temporary, from);
            assert_eq!(to, std::fs::canonicalize(&path).unwrap());
            *seen.lock().unwrap() = Some((
                temporary.parent().map(Path::to_path_buf),
                save_method::parse_temporary_name(temporary.file_name().unwrap()),
                mode(&temporary),
                std::fs::read_to_string(&temporary).unwrap(),
            ));
            std::fs::rename(from, to)
        },
    )
    .unwrap();
    let (parent, id, temporary_mode, text) = seen.into_inner().unwrap().unwrap();
    assert_eq!(parent, Some(std::fs::canonicalize(&folder.0).unwrap()));
    assert_eq!(
        id.map(|id| id.process),
        Some(std::process::id()),
        "the temporary is named as a save temporary"
    );
    assert_eq!(temporary_mode, 0o640);
    assert_eq!(text, "new\n");
}

// その場で書く保存

/// ハードリンクのあるファイルはその場で書く: inode もほかのリンクも残る
#[test]
fn a_file_with_hard_links_is_written_in_place() {
    let folder = Folder::new("hard");
    let path = folder.join("a.txt");
    let other = folder.join("b.txt");
    write(&path, "old\n");
    std::fs::hard_link(&path, &other).unwrap();
    let before = inode(&path);
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=4 method=in_place reason=hard_links"
    );
    assert_eq!(inode(&path), before);
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "new\n");
    assert_eq!(folder.names(), ["a.txt", "b.txt"]);
}

/// 特殊ビット（setuid）のあるファイルはその場で書く（特殊ビットを付けられない所では確かめない）
#[test]
fn a_setuid_file_is_written_in_place() {
    let folder = Folder::new("setuid");
    let path = folder.join("a.sh");
    write(&path, "old\n");
    if set_mode(&path, 0o4744).is_err() || mode(&path) & 0o4000 == 0 {
        return;
    }
    let before = inode(&path);
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=4 method=in_place reason=special_bits"
    );
    assert_eq!(inode(&path), before);
}

/// ふつうのファイルでないもの（デバイス）はその場で書く
#[test]
fn a_device_is_written_in_place() {
    let line = saved_line(Path::new("/dev/null"), b"x\n", &TemporaryFolders::default());
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=2 method=in_place reason=not_regular"
    );
}

/// 切れたシンボリックリンクはその場で書く（今と同じく、リンク先にファイルを作る。リンクは残る）
#[test]
fn a_dangling_link_is_written_in_place_and_creates_the_target() {
    let folder = Folder::new("dangling");
    let target = folder.join("target.txt");
    let link = folder.join("link.txt");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let saved = saved_line(&link, b"new\n", &TemporaryFolders::default());
    assert_eq!(
        saved,
        "file.saved name=a.txt bytes=4 method=in_place reason=dangling_link"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

/// 一時フォルダの直下のファイルはその場で書く（`crontab -e` のように、開いたまま待つプログラムのため）
#[test]
fn a_file_right_under_a_temporary_folder_is_written_in_place() {
    let folder = Folder::new("top");
    let path = folder.join("crontab.txt");
    write(&path, "old\n");
    let before = inode(&path);
    let folders = TemporaryFolders::new([folder.0.clone()]);
    let line = saved_line(&path, b"new\n", &folders);
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=4 method=in_place reason=temporary_folder"
    );
    assert_eq!(inode(&path), before);
}

/// 一時フォルダは、シンボリックリンクを解いて比べる（macOS の `/tmp` は `/private/tmp` へのリンク）
#[test]
fn a_temporary_folder_is_compared_after_resolving_links() {
    let folder = Folder::new("top-link");
    std::fs::create_dir(folder.join("real")).unwrap();
    std::os::unix::fs::symlink(folder.join("real"), folder.join("tmp")).unwrap();
    let path = folder.join("tmp/a.txt");
    write(&path, "old\n");
    let folders = TemporaryFolders::new([folder.join("tmp")]);
    let line = saved_line(&path, b"new\n", &folders);
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=4 method=in_place reason=temporary_folder"
    );
}

/// 書けないフォルダのファイルは、一時ファイルを作れないので、その場で書く（root で動かしていて書けてしまうときは
/// 確かめない）
#[test]
fn a_file_in_a_folder_that_cannot_be_written_is_written_in_place() {
    let folder = Folder::new("locked");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    set_mode(&folder.0, 0o555).unwrap();
    if std::fs::File::create(folder.join("probe")).is_ok() {
        return;
    }
    let before = inode(&path);
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=4 method=in_place reason=temporary_not_created"
    );
    assert_eq!(inode(&path), before);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
}

/// 書けないファイル（`r--r--r--`）は、フォルダに書けても名前を替えずにその場で書き、今と同じく書けずに止まる（root で
/// 動かしていて書けてしまうときは確かめない）
#[test]
fn a_file_that_cannot_be_written_is_not_replaced() {
    let folder = Folder::new("read-only");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    set_mode(&path, 0o444).unwrap();
    if std::fs::File::options().write(true).open(&path).is_ok() {
        return;
    }
    let before = inode(&path);
    let lines = crate::test_support::capture_log(|| {
        let Err(SaveError::Io(error)) = plain_save(&path, b"new\n") else {
            unreachable!("replaced a file that cannot be written");
        };
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    });
    assert!(
        lines
            .iter()
            .any(|line| line.text == "file.save_failed kind=PermissionDenied"),
        "{lines:?}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(inode(&path), before);
    assert_eq!(folder.names(), ["a.txt"]);
}

/// 書く先を調べられない（途中がフォルダでない）ときは、その場で書く。書けなければ、その場で書いたときのエラーになる
#[test]
fn a_file_that_cannot_be_inspected_is_written_in_place() {
    let folder = Folder::new("uninspected");
    write(&folder.join("a.txt"), "not a folder\n");
    let path = folder.join("a.txt/b.txt");
    let inspected = super::inspect(&path, &TemporaryFolders::default());
    assert_eq!(inspected.facts.file, save_method::FileKind::NotInspected);
    let lines = crate::test_support::capture_log(|| {
        let Err(SaveError::Io(error)) = plain_save(&path, b"x\n") else {
            unreachable!("saved through a file");
        };
        assert_eq!(error.kind(), ErrorKind::NotADirectory);
    });
    assert!(
        lines
            .iter()
            .any(|line| line.text == "file.save_failed kind=NotADirectory"),
        "{lines:?}"
    );
}

/// 名前を替えるのに失敗したら（権限など）、一時ファイルを消して、その場で書き直す
#[test]
fn a_rename_that_is_refused_falls_back_to_writing_in_place() {
    let folder = Folder::new("refused");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let before = inode(&path);
    let lines = crate::test_support::capture_log(|| {
        save_with(
            &path,
            b"new\n",
            "a.txt",
            &TemporaryFolders::default(),
            &Mutex::default(),
            |_, _| Err(std::io::Error::from(ErrorKind::PermissionDenied)),
        )
        .unwrap();
    });
    assert!(
        lines.iter().any(|line| line.text
            == "file.saved name=a.txt bytes=4 method=in_place reason=rename_failed"),
        "{lines:?}"
    );
    assert_eq!(inode(&path), before);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\n");
    assert_eq!(folder.names(), ["a.txt"]);
}

// 失敗と手放し

/// 名前を替えるのが入出力のエラーで失敗したら、保存を失敗にする（元のファイルは前のまま。一時ファイルは残らない）
#[test]
fn a_rename_that_fails_with_an_io_error_fails_the_save() {
    let folder = Folder::new("rename-io");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let lines = crate::test_support::capture_log(|| {
        let saved = save_with(
            &path,
            b"new\n",
            "a.txt",
            &TemporaryFolders::default(),
            &Mutex::default(),
            |_, _| Err(std::io::Error::other("disk")),
        );
        assert!(matches!(saved, Err(SaveError::Io(_))));
    });
    assert!(
        lines
            .iter()
            .any(|line| line.text == "file.save_failed kind=Other"),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|line| line.text.starts_with("file.saved")));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(folder.names(), ["a.txt"]);
}

/// 書けなかった保存は、名前を書かずにログに書く（書いている間にタブを閉じても残る）。保存したことのログは書かない
#[test]
fn a_failed_save_is_logged_without_the_name() {
    let folder = Folder::new("failed-line");
    let unwritable = folder.join("missing/b.txt");
    let lines = crate::test_support::capture_log(|| {
        assert!(plain_save(&unwritable, b"x\n").is_err());
    });
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert!(
        texts.contains(&"file.save_failed kind=NotFound"),
        "{texts:?}"
    );
    assert!(!texts.iter().any(|text| text.starts_with("file.saved")));
}

/// 手放された保存は何も書かない（名前を替える保存も、その場で書く保存も。一時ファイルは残らない）
#[test]
fn an_abandoned_save_writes_nothing() {
    let folder = Folder::new("abandoned");
    let path = folder.join("a.txt");
    let linked = folder.join("linked.txt");
    let other = folder.join("other.txt");
    write(&path, "old\n");
    write(&linked, "old\n");
    std::fs::hard_link(&linked, &other).unwrap();
    for path in [&path, &linked] {
        let phase = Mutex::new(WritePhase::default());
        let _ = phase.lock().unwrap().abandon();
        let saved = save(
            path,
            b"new\n",
            "a.txt",
            &TemporaryFolders::default(),
            &phase,
        );
        assert!(matches!(saved, Err(SaveError::Abandoned)), "{path:?}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "old\n");
    }
    assert_eq!(folder.names(), ["a.txt", "linked.txt", "other.txt"]);
}

/// 名前を替えるのに失敗したときに手放されていたら、その場でも書かない（プロセスの終わりで書きかけを残さない）
#[test]
fn a_save_abandoned_while_renaming_does_not_write_in_place() {
    let folder = Folder::new("abandoned-rename");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let phase = Mutex::new(WritePhase::default());
    let saved = save_with(
        &path,
        b"new\n",
        "a.txt",
        &TemporaryFolders::default(),
        &phase,
        |_, _| {
            let _ = phase.lock().unwrap().abandon();
            Err(std::io::Error::from(ErrorKind::PermissionDenied))
        },
    );
    assert!(matches!(saved, Err(SaveError::Abandoned)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(folder.names(), ["a.txt"]);
}
