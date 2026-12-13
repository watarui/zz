//! 利用者のファイルへの保存を、本物のファイルシステムで確かめる（両方の OS）

use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zz_core::app::save_method::{self, WritePhase};

use zz_core::app::document::{KnownDisk, NotWritten, WriteIf};

use super::{
    SaveError, TemporaryFolders, remove_temporary, save, save_if, save_with, tally_removals,
};
use crate::host::{NotSaved, ParentFolder, SaveHow};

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

// 拡張属性と作成日

/// パスの拡張属性 `name` の値（ない・読めなければ `None`）
fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
    let size = rustix::fs::getxattr_query(path, name).ok()?;
    let mut value = vec![0; size];
    let len = rustix::fs::getxattr(path, name, &mut value).ok()?;
    value.truncate(len);
    Some(value)
}

/// パスに拡張属性を付ける（付けられないファイルシステムなら `false`）
fn set_attribute(path: &Path, name: &str, value: &[u8]) -> bool {
    rustix::fs::setxattr(path, name, value, rustix::fs::XattrFlags::empty()).is_ok()
}

/// 守らない拡張属性も、写せれば写す（拡張属性を付けられないファイルシステムでは確かめない）
#[test]
fn other_extended_attributes_are_kept() {
    let folder = Folder::new("xattr");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let name = if cfg!(target_os = "macos") {
        "com.example.zz-test"
    } else {
        "user.zz-test"
    };
    if !set_attribute(&path, name, b"kept") {
        return;
    }
    let before = inode(&path);
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(line, "file.saved name=a.txt bytes=4 method=rename");
    assert_ne!(inode(&path), before);
    assert_eq!(attribute(&path, name).as_deref(), Some(&b"kept"[..]));
    assert_eq!(folder.names(), ["a.txt"]);
}

/// Linux の ACL の拡張属性の値（`system.posix_acl_access`・`system.posix_acl_default` の形）。自分（`uid`）に読む権限を
/// 足したもの
#[cfg(target_os = "linux")]
fn acl_with_user(uid: u32) -> Vec<u8> {
    const UNDEFINED: u32 = u32::MAX;
    // 版、続けて（種類, 権限, 番号）。種類の順に並べる
    let entries: [(u16, u16, u32); 5] = [
        (0x01, 6, UNDEFINED), // 持ち主: rw-
        (0x02, 4, uid),       // 名前を付けた利用者: r--
        (0x04, 4, UNDEFINED), // グループ: r--
        (0x10, 4, UNDEFINED), // マスク: r--
        (0x20, 0, UNDEFINED), // ほかの人: ---
    ];
    let mut value = 2_u32.to_le_bytes().to_vec();
    for (tag, permissions, id) in entries {
        value.extend_from_slice(&tag.to_le_bytes());
        value.extend_from_slice(&permissions.to_le_bytes());
        value.extend_from_slice(&id.to_le_bytes());
    }
    value
}

/// ACL（守る拡張属性）は、名前を替えて保存しても残る（ACL を付けられないファイルシステムでは確かめない）
#[cfg(target_os = "linux")]
#[test]
fn an_acl_is_kept_by_a_rename_save() {
    let folder = Folder::new("acl");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let uid = std::fs::metadata(&path).unwrap().uid();
    if !set_attribute(&path, "system.posix_acl_access", &acl_with_user(uid)) {
        return;
    }
    let acl = attribute(&path, "system.posix_acl_access");
    let before = (inode(&path), mode(&path));
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(line, "file.saved name=a.txt bytes=4 method=rename");
    assert_ne!(inode(&path), before.0);
    assert_eq!(mode(&path), before.1);
    assert_eq!(attribute(&path, "system.posix_acl_access"), acl);
}

/// フォルダの既定の ACL で一時ファイルに付いた ACL は、元のファイルになければ外す（保存で ACL が増えない。既定の
/// ACL を付けられないファイルシステムでは確かめない）
#[cfg(target_os = "linux")]
#[test]
fn an_acl_from_the_folder_default_is_not_added_by_a_rename_save() {
    let folder = Folder::new("acl-default");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let uid = std::fs::metadata(&path).unwrap().uid();
    if !set_attribute(&folder.0, "system.posix_acl_default", &acl_with_user(uid)) {
        return;
    }
    let probe = folder.join("probe.txt");
    write(&probe, "");
    if attribute(&probe, "system.posix_acl_access").is_none() {
        return;
    }
    std::fs::remove_file(&probe).unwrap();
    let before = (inode(&path), mode(&path));
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(line, "file.saved name=a.txt bytes=4 method=rename");
    assert_ne!(inode(&path), before.0);
    assert_eq!(attribute(&path, "system.posix_acl_access"), None);
    assert_eq!(mode(&path), before.1);
}

/// macOS: Finder のタグとダウンロードの記録（守る拡張属性）は、名前を替えて保存しても残る
#[cfg(target_os = "macos")]
#[test]
fn finder_tags_and_the_quarantine_are_kept_by_a_rename_save() {
    let folder = Folder::new("finder");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let tags = "com.apple.metadata:_kMDItemUserTags";
    let quarantine = "com.apple.quarantine";
    // 空の配列の bplist
    let tag_value = b"bplist00\xa0\x08\x00\x00\x00\x00\x00\x00\x01\x01\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x09";
    assert!(set_attribute(&path, tags, tag_value));
    assert!(set_attribute(&path, quarantine, b"0081;5f000000;zz;"));
    let before = (
        inode(&path),
        attribute(&path, tags),
        attribute(&path, quarantine),
    );
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(line, "file.saved name=a.txt bytes=4 method=rename");
    assert_ne!(inode(&path), before.0);
    assert_eq!(attribute(&path, tags), before.1);
    assert_eq!(attribute(&path, quarantine), before.2);
}

/// macOS: 作成日は、名前を替えて保存しても元のファイルのもの
#[cfg(target_os = "macos")]
#[test]
fn the_creation_date_is_kept_by_a_rename_save() {
    use std::os::macos::fs::FileTimesExt as _;
    let folder = Folder::new("created");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let created = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_created(created))
        .unwrap();
    let before = inode(&path);
    plain_save(&path, b"new\n").unwrap();
    assert_ne!(inode(&path), before);
    assert_eq!(
        std::fs::metadata(&path).unwrap().created().unwrap(),
        created
    );
}

/// macOS: ファイルのフラグ（`chflags hidden`）のあるファイルはその場で書く
#[cfg(target_os = "macos")]
#[test]
fn a_file_with_flags_is_written_in_place() {
    let folder = Folder::new("flags");
    let path = folder.join("a.txt");
    write(&path, "old\n");
    let status = std::process::Command::new("chflags")
        .arg("hidden")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let before = inode(&path);
    let line = saved_line(&path, b"new\n", &TemporaryFolders::default());
    assert_eq!(
        line,
        "file.saved name=a.txt bytes=4 method=in_place reason=file_flags"
    );
    assert_eq!(inode(&path), before);
}

// MARK: 前の起動が残した一時ファイルを消す

/// 保存の一時ファイルの名前（番号 `serial`）
fn temporary_in(folder: &Folder, serial: u64) -> PathBuf {
    folder.join(
        save_method::temporary_name(
            std::ffi::OsStr::new("a.txt"),
            save_method::TemporaryId { process: 1, serial },
        )
        .to_str()
        .unwrap(),
    )
}

/// `paths` を 1 つずつ消して数える（起動のときに I/O ワーカーが 1 つずつ消し、画面のスレッドが数えるのと同じ）
fn remove_temporaries(paths: &[PathBuf]) -> Vec<PathBuf> {
    tally_removals(
        paths
            .iter()
            .map(|path| (path.clone(), remove_temporary(path)))
            .collect(),
    )
}

/// 保存の一時ファイルを消し、もうないものも消せたものと同じに扱う（どちらも残さない）
#[test]
fn leftover_temporaries_are_removed() {
    let folder = Folder::new("remove-leftover");
    let leftover = temporary_in(&folder, 1);
    write(&leftover, "half");
    let gone = temporary_in(&folder, 2);
    let lines = crate::test_support::capture_log(|| {
        assert_eq!(
            remove_temporaries(&[leftover.clone(), gone.clone()]),
            Vec::<PathBuf>::new()
        );
    });
    assert!(!leftover.exists());
    assert!(
        lines
            .iter()
            .any(|line| line.text == "session.save_temporaries_removed removed=2 skipped=0 kept=0"),
        "{lines:?}"
    );
}

/// 名前が保存の一時ファイルの形でないものと、ふつうのファイルでないもの（シンボリックリンク・フォルダ）は、消さず、
/// 残しもしない（セッションを書き換えられても、利用者のファイルを消さない）
#[test]
fn only_regular_files_named_like_temporaries_are_removed() {
    let folder = Folder::new("remove-only-ours");
    let plain = folder.join("a.txt");
    write(&plain, "keep");
    let link = temporary_in(&folder, 1);
    std::os::unix::fs::symlink(&plain, &link).unwrap();
    let dir = temporary_in(&folder, 2);
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(
        remove_temporaries(&[plain.clone(), link.clone(), dir.clone()]),
        Vec::<PathBuf>::new()
    );
    assert_eq!(std::fs::read(&plain).unwrap(), b"keep");
    assert!(link.symlink_metadata().is_ok());
    assert!(dir.is_dir());
}

/// 消せなかったもの（フォルダに書けない）は返す（次の起動でもう 1 度消す）
#[test]
fn temporaries_that_cannot_be_removed_are_kept() {
    let folder = Folder::new("remove-kept");
    let leftover = temporary_in(&folder, 1);
    write(&leftover, "half");
    set_mode(&folder.0, 0o555).unwrap();
    // root で動かしていて書けてしまうときは確かめない
    if std::fs::File::create(folder.join("probe")).is_ok() {
        return;
    }
    assert_eq!(
        remove_temporaries(std::slice::from_ref(&leftover)),
        std::slice::from_ref(&leftover)
    );
    set_mode(&folder.0, 0o755).unwrap();
    assert!(leftover.exists());
}

// MARK: 書く直前の確かめ（書く仕事）

/// 書いてよい条件が `condition` で、親のフォルダを `parent` にして書く仕事を実行する
fn save_checked(
    path: &Path,
    bytes: &[u8],
    condition: WriteIf,
    parent: ParentFolder,
) -> crate::host::WriteResult {
    let how = SaveHow {
        condition,
        parent,
        logged_name: "a.txt".to_string(),
    };
    save_if(
        path,
        bytes,
        &how,
        &TemporaryFolders::default(),
        &Mutex::default(),
    )
}

/// 覚えている印のあとにほかで書き換えられていたら、書かずに返す（ファイルは書き換えられたまま、一時ファイルも
/// 作らない）。同じ印なら書き、書いたあとの印・アクセス権・解いたパスを返す
#[test]
fn a_file_changed_after_the_known_stamp_is_not_overwritten() {
    let folder = Folder::new("changed-elsewhere");
    let path = folder.join("a.txt");
    std::fs::write(&path, "old\n").unwrap();
    let known = KnownDisk::from(super::super::stamp(&path));
    // 時刻が粗いファイルシステムでも違う印になるよう、大きさも変える
    std::fs::write(&path, "from another app\n").unwrap();
    let refused = save_checked(
        &path,
        b"mine\n",
        WriteIf::Unchanged(known),
        ParentFolder::Existing,
    );
    let Err(NotSaved::Refused { reason, now }) = refused else {
        unreachable!("written over the change: {refused:?}");
    };
    assert_eq!(reason, NotWritten::ChangedElsewhere);
    assert_eq!(now, super::super::stamp(&path));
    assert_eq!(std::fs::read(&path).unwrap(), b"from another app\n");
    assert_eq!(folder.names(), ["a.txt"]);

    let now = KnownDisk::from(super::super::stamp(&path));
    let written = save_checked(
        &path,
        b"mine\n",
        WriteIf::Unchanged(now),
        ParentFolder::Existing,
    )
    .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"mine\n");
    assert_eq!(written.disk, super::super::stamp(&path));
    assert_eq!(written.before, now.stamp());
    assert_eq!(written.mode, super::super::mode(&path).ok());
    assert_eq!(
        crate::paths::real_path(&path),
        crate::paths::RealPath::Resolved(std::fs::canonicalize(&path).unwrap())
    );
}

/// 何もなければ書く保存は、もう何かある名前（ファイル・フォルダ）には書かない
#[test]
fn a_vacant_save_does_not_write_over_something() {
    let folder = Folder::new("vacant");
    let path = folder.join("b.txt");
    std::fs::write(&path, "there\n").unwrap();
    let refused = save_checked(&path, b"mine\n", WriteIf::Vacant, ParentFolder::Existing);
    assert!(matches!(
        refused,
        Err(NotSaved::Refused {
            reason: NotWritten::Exists,
            ..
        })
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"there\n");
    let sub = folder.join("sub");
    std::fs::create_dir(&sub).unwrap();
    assert!(matches!(
        save_checked(&sub, b"mine\n", WriteIf::Vacant, ParentFolder::Existing),
        Err(NotSaved::Refused {
            reason: NotWritten::Exists,
            ..
        })
    ));
    let new = folder.join("new.txt");
    save_checked(&new, b"mine\n", WriteIf::Vacant, ParentFolder::Existing).unwrap();
    assert_eq!(std::fs::read(&new).unwrap(), b"mine\n");
}

/// 新しいファイルのタブの保存は、親のフォルダを作ってから書く。作らない保存は、親がなければ書けずに失敗する
#[test]
fn the_parent_folder_is_made_only_when_asked() {
    let folder = Folder::new("parent");
    let path = folder.join("sub/dir/a.txt");
    let failed = save_checked(
        &path,
        b"new\n",
        WriteIf::Unchanged(KnownDisk::Absent),
        ParentFolder::Existing,
    );
    assert!(matches!(
        failed,
        Err(NotSaved::Failed {
            error: SaveError::Io(_),
            disk: None,
        })
    ));
    save_checked(
        &path,
        b"new\n",
        WriteIf::Unchanged(KnownDisk::Absent),
        ParentFolder::Create,
    )
    .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new\n");
}

/// 新しいファイルのタブは、ほかでファイルが作られていたら書かない（Neovim の W13）
#[test]
fn a_new_file_made_elsewhere_is_not_overwritten() {
    let folder = Folder::new("made-elsewhere");
    let path = folder.join("a.txt");
    std::fs::write(&path, "made elsewhere\n").unwrap();
    let refused = save_checked(
        &path,
        b"mine\n",
        WriteIf::Unchanged(KnownDisk::Absent),
        ParentFolder::Create,
    );
    assert!(matches!(
        refused,
        Err(NotSaved::Refused {
            reason: NotWritten::ChangedElsewhere,
            ..
        })
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"made elsewhere\n");
}
