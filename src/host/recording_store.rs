//! 入力の記録のファイル（データフォルダの `recordings/<UTC の日時>/` に、場面の `scene.toml` と、記録を始めたときの
//! タブの本文のファイル）の書き出し。
//!
//! 記録を始めた時に、新しいフォルダを作って本文と始めの `scene.toml` を書く（[`save`]）。そのあとは `scene.toml`
//! だけを書き直す（[`rewrite_scene`]。入力が途切れた時と止めた時）。置き換え書きなので、書いている途中で落ちても、
//! 前か後の `scene.toml` のどちらかが残る。記録を捨てる時（機微なタブが開いた）は、フォルダごと消す（[`remove`]）。
//!
//! フォルダの名前は記録を始めた日時（UTC。[`folder_name`]）。同じ秒に重なったら `-2`・`-3` と続ける。開発のビルド
//! （debug）は別のフォルダ `recordings.dev` に書く（使用回数のファイルと同じく、入れてある zz のものと混ぜない）。
//!
//! 中身は利用者の打った文字と本文そのものなので、ここの型の `Debug` は長さだけを出し、ログにはフォルダの名前
//! （日時だけ）しか書かない。

#![expect(clippy::disallowed_methods, reason = "I/O 層: 入力の記録を書き出す")]

use std::path::{Component, Path, PathBuf};

/// 記録を置くフォルダの名前（データフォルダの中）
pub(super) const DIR_NAME: &str = if cfg!(debug_assertions) {
    "recordings.dev"
} else {
    "recordings"
};

/// 場面のファイルの名前（記録のフォルダの中）
pub const SCENE_FILE: &str = "scene.toml";

/// 同じ秒に重なったときに試す名前の数（`-2` から `-99` まで）
const MAX_SUFFIX: u32 = 99;

/// 1 日の秒数
const SECONDS_PER_DAY: u64 = 86_400;

/// 記録のファイル（呼び名は「記録のファイル」）。`Host::write_recording` に渡す
#[derive(Clone, PartialEq, Eq)]
pub struct RecordingFiles {
    /// フォルダの名前（記録を始めた日時。[`folder_name`]）。重なれば `-2` などを付けて作る
    pub name: String,
    /// 場面（`scene.toml` の中身）
    pub scene: String,
    /// 記録を始めたときのタブの本文（保存と同じ文字コード・改行のバイト列）。中身のない無題のタブなら `None`
    pub body: Option<BodyFile>,
}

/// 本文のファイル（場面の `[[file]] source` が指す）
#[derive(Clone, PartialEq, Eq)]
pub struct BodyFile {
    /// ファイルの名前（フォルダの中。`note.md` など）
    pub name: String,
    /// 中身
    pub bytes: Vec<u8>,
}

/// 記録のファイルは利用者の文字そのものなので、`Debug` は名前（日時）と長さだけを出す
impl std::fmt::Debug for RecordingFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingFiles")
            .field("name", &self.name)
            .field("scene_bytes", &self.scene.len())
            .field(
                "body_bytes",
                &self.body.as_ref().map(|body| body.bytes.len()),
            )
            .finish()
    }
}

/// 1970-01-01 からの日数を、その日の `YYYY-MM-DD`（UTC。先発グレゴリオ暦）にする。時計を読むのは Shell
#[must_use]
fn utc_date(days_since_epoch: u64) -> String {
    // 3 月 1 日始まりの 400 年（146097 日）の周期で数える（0000-03-01 から 719468 日で 1970-01-01）
    let days = u128::from(days_since_epoch) + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // 3 月を 0 とした月
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let (month, year_offset) = if month_from_march < 10 {
        (month_from_march + 3, 0)
    } else {
        (month_from_march - 9, 1)
    };
    let year = era * 400 + year_of_era + year_offset;
    format!("{year:04}-{month:02}-{day:02}")
}

/// 記録を始めた日時（1970-01-01 からの秒。UTC）を、フォルダの名前 `2026-12-10T04-08-33Z` にする
/// （ファイルの名前に使えない `:` は `-` にする）
#[must_use]
pub fn folder_name(unix_seconds: u64) -> String {
    let seconds = unix_seconds % SECONDS_PER_DAY;
    format!(
        "{}T{:02}-{:02}-{:02}Z",
        utc_date(unix_seconds / SECONDS_PER_DAY),
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// 記録のフォルダを新しく作り、本文と `scene.toml` を書いて、作ったフォルダを返す
///
/// # Errors
///
/// データフォルダが決まらない（HOME がない）・フォルダを作れない・書けない
pub fn save(files: &RecordingFiles) -> std::io::Result<PathBuf> {
    save_in(&root()?, files)
}

/// [`save`] で作ったフォルダの `scene.toml` を書き直す（置き換え書き）
///
/// # Errors
///
/// 書けない
pub fn rewrite_scene(folder: &Path, scene: &str) -> std::io::Result<()> {
    crate::host::file::write_replacing(&folder.join(SCENE_FILE), scene.as_bytes())
}

/// [`save`] で作った記録のフォルダを、中のファイルごと消す（記録を捨てる時）。記録を置くフォルダのすぐ下の
/// フォルダしか消さない
///
/// # Errors
///
/// データフォルダが決まらない・記録のフォルダでない・消せない
pub fn remove(folder: &Path) -> std::io::Result<()> {
    remove_in(&root()?, folder)
}

/// 記録を置くフォルダ（データフォルダの `recordings`）
fn root() -> std::io::Result<PathBuf> {
    crate::paths::data_dir()
        .map(|dir| dir.join(DIR_NAME))
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "the data folder is unknown (HOME is not set)",
            )
        })
}

/// `root` の下に記録のフォルダを新しく作って書く
fn save_in(root: &Path, files: &RecordingFiles) -> std::io::Result<PathBuf> {
    let folder = new_folder(root, &files.name)?;
    if let Some(body) = &files.body {
        crate::host::file::write_replacing(&folder.join(file_name(&body.name)?), &body.bytes)?;
    }
    rewrite_scene(&folder, &files.scene)?;
    Ok(folder)
}

/// `root` のすぐ下の記録のフォルダ `folder` を消す（ほかの所を指していれば断る）
fn remove_in(root: &Path, folder: &Path) -> std::io::Result<()> {
    let inside = folder.parent() == Some(root)
        && matches!(folder.components().next_back(), Some(Component::Normal(_)));
    if !inside {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a recording folder",
        ));
    }
    std::fs::remove_dir_all(folder)
}

/// `root` の下に `name`（あれば `name-2`・`name-3`…）のフォルダを作る（ほかの記録を上書きしない）
fn new_folder(root: &Path, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    let name = file_name(name)?;
    for suffix in 1..=MAX_SUFFIX {
        let folder = if suffix == 1 {
            root.join(name)
        } else {
            root.join(format!("{name}-{suffix}"))
        };
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many recordings in the same second",
    ))
}

/// フォルダの中の 1 つの名前か（`..`・`/` を含むもの・空は断る）
fn file_name(name: &str) -> std::io::Result<&str> {
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(name),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a file name",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// テストごとの空のフォルダ
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("zz-recording-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn files(name: &str, body: Option<&[u8]>) -> RecordingFiles {
        RecordingFiles {
            name: name.to_string(),
            scene: "about = \"recorded\"\n".to_string(),
            body: body.map(|bytes| BodyFile {
                name: "note.md".to_string(),
                bytes: bytes.to_vec(),
            }),
        }
    }

    #[test]
    fn folder_names_are_the_utc_time_without_colons() {
        assert_eq!(folder_name(0), "1970-01-01T00-00-00Z");
        // 2026-12-10 04:08:33 UTC
        assert_eq!(folder_name(1_796_875_713), "2026-12-10T04-08-33Z");
        assert_eq!(folder_name(1_796_947_199), "2026-12-10T23-59-59Z");
    }

    /// 本文はバイト列のまま、場面と並べて書く。同じ秒に重なったら `-2`・`-3`。`scene.toml` は書き直せる
    #[test]
    fn saving_makes_a_new_folder_each_time() {
        let root = temp_dir("save");
        let body = b"\x93\xfa\x96\x7b\r\n";
        let first = save_in(&root, &files("2026-12-10T04-08-33Z", Some(body))).unwrap();
        assert_eq!(first, root.join("2026-12-10T04-08-33Z"));
        assert_eq!(std::fs::read(first.join("note.md")).unwrap(), body);
        assert_eq!(
            std::fs::read_to_string(first.join(SCENE_FILE)).unwrap(),
            "about = \"recorded\"\n"
        );
        let second = save_in(&root, &files("2026-12-10T04-08-33Z", None)).unwrap();
        let third = save_in(&root, &files("2026-12-10T04-08-33Z", None)).unwrap();
        assert_eq!(second, root.join("2026-12-10T04-08-33Z-2"));
        assert_eq!(third, root.join("2026-12-10T04-08-33Z-3"));
        assert!(!second.join("note.md").exists());
        rewrite_scene(&first, "about = \"again\"\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(first.join(SCENE_FILE)).unwrap(),
            "about = \"again\"\n"
        );
        // 書き直しで一時ファイルは残らない
        assert_eq!(std::fs::read_dir(&first).unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 捨てる時は、作ったフォルダを中のファイルごと消す。記録を置くフォルダのすぐ下でなければ消さない
    #[test]
    fn removing_deletes_the_whole_folder_and_nothing_else() {
        let root = temp_dir("remove");
        let kept = save_in(&root, &files("2026-12-10T04-08-33Z", None)).unwrap();
        let folder = save_in(&root, &files("2026-12-10T04-08-34Z", Some(b"x"))).unwrap();
        rewrite_scene(&folder, "about = \"again\"\n").unwrap();
        remove_in(&root, &folder).unwrap();
        assert!(!folder.exists());
        assert!(kept.join(SCENE_FILE).exists());
        for outside in [
            root.clone(),
            root.join(".."),
            root.join("2026-12-10T04-08-33Z/.."),
            kept.join(SCENE_FILE),
        ] {
            assert!(remove_in(&root, &outside).is_err(), "{outside:?}");
        }
        assert!(kept.join(SCENE_FILE).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// フォルダの外を指す名前は書かない
    #[test]
    fn names_outside_the_folder_are_refused() {
        let root = temp_dir("names");
        for name in ["../out", "a/b", "", ".."] {
            assert!(save_in(&root, &files(name, None)).is_err(), "{name:?}");
        }
        let mut outside = files("ok", Some(b"x"));
        if let Some(body) = &mut outside.body {
            body.name = "../escape.txt".to_string();
        }
        assert!(save_in(&root, &outside).is_err());
        assert!(!root.join("escape.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 書けないフォルダなら誤りを返す
    #[test]
    fn an_unwritable_folder_is_an_error() {
        use std::os::unix::fs::PermissionsExt as _;

        let root = temp_dir("unwritable");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
        let saved = save_in(&root, &files("2026-12-10T04-08-33Z", None));
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(saved.is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// `Debug` に中身が出ない
    #[test]
    fn debug_shows_only_lengths() {
        let shown = format!("{:?}", files("2026-12-10T04-08-33Z", Some(b"secret")));
        assert!(
            !shown.contains("secret") && !shown.contains("recorded"),
            "{shown}"
        );
        assert!(shown.contains("body_bytes: Some(6)"), "{shown}");
    }

    /// 開発のビルドは、入れてある zz のフォルダと別の所に書く
    #[test]
    fn debug_builds_write_to_another_folder() {
        if cfg!(debug_assertions) {
            assert_eq!(DIR_NAME, "recordings.dev");
        } else {
            assert_eq!(DIR_NAME, "recordings");
        }
    }
}
