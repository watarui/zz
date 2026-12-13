//! 使用回数のファイル（データフォルダの `usage.toml`。1 つの読める TOML）の読み書き。
//!
//! 書き戻しは、読む → 足す（`UsageTotals::merge`）→ 書く（置き換え書き）。ファイルがなければ作り、使用回数のファイル
//! として読めなければ（UTF-8 でない・TOML でない）`usage.broken.toml` へ退けて作り直す（前に退けたものは置き換える）。
//! 開発のビルド（debug）は別のファイル `usage.dev.toml`（退け先は `usage.dev.broken.toml`）に書く。開発中の起動が、
//! 入れてある zz の数を汚さないため。
//!
//! 累計の形（読み方・足し方・書き方）は Core の `app::usage`。ここはファイルと時計だけを扱う。

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: 使用回数のファイルを読み書きする"
)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use zz_core::app::usage::{UsageDelta, UsageTotals, utc_date};

/// 使用回数のファイルの名前（データフォルダの中）
pub(super) const FILE_NAME: &str = if cfg!(debug_assertions) {
    "usage.dev.toml"
} else {
    "usage.toml"
};

/// 読めなかった使用回数のファイルを退ける先（同じフォルダの中）
const BROKEN_NAME: &str = if cfg!(debug_assertions) {
    "usage.dev.broken.toml"
} else {
    "usage.broken.toml"
};

/// 1 日の秒数
const SECONDS_PER_DAY: u64 = 86_400;

/// 累計を読む。ない・読めない・壊れているときは空（読めなければログに残す。壊れたファイルは、次に書き戻すときに
/// 退ける）。書き戻しは置き換え書きなので、書き戻している最中に読んでも、前か後の累計のどちらかが読める
pub fn load() -> UsageTotals {
    path(FILE_NAME).map_or_else(UsageTotals::default, |path| load_at(&path))
}

/// 使用回数のファイルの書き戻し（本物の環境に 1 つ）。読んで足して書き戻すのを 1 つずつ通す（裏のスレッドの書き出しと
/// 終了するときの書き出しが重なっても、片方の増分を落とさない）。
///
/// ほかの zz（別のプロセス）とは錠を分け合わないので、読んでから書くまでの間が重なると片方の増分が落ちる
/// （置き換え書きなのでファイルは壊れない。数え落としが小さいことは受け入れる）
#[derive(Default)]
pub struct UsageStore {
    /// 書き戻している間の錠
    merging: Mutex<()>,
}

impl UsageStore {
    /// 増分を累計に足して書き戻し、足したあとの累計を返す（数え始めた日がまだなければ今日にする）。
    ///
    /// # Errors
    ///
    /// データフォルダが決まらない（HOME がない）・ファイルを読めない（ないのは除く）・壊れたファイルを退けられない・
    /// 書けない
    pub fn merge(&self, delta: &UsageDelta) -> std::io::Result<UsageTotals> {
        let path = path(FILE_NAME).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "the data folder is unknown (HOME is not set)",
            )
        })?;
        self.merge_at(&path, delta, &today())
    }

    /// `path` の累計に `delta` を足して書き戻す（`today` は数え始めた日がまだないときに入れる日）
    fn merge_at(
        &self,
        path: &Path,
        delta: &UsageDelta,
        today: &str,
    ) -> std::io::Result<UsageTotals> {
        let _merging = self.merging.lock().unwrap_or_else(PoisonError::into_inner);
        let mut totals = match stored(path)? {
            Stored::Missing => UsageTotals::default(),
            Stored::Read(totals) => totals,
            Stored::Broken(problem) => {
                // 退けられなければ書かない（読めない中身を上書きして消さない）
                let kept = path.with_file_name(BROKEN_NAME);
                std::fs::rename(path, &kept)?;
                log::warn!(
                    "usage.kept_aside name={} problem={}",
                    crate::logger::file_value(&kept),
                    crate::logger::value(problem)
                );
                UsageTotals::default()
            }
        };
        totals.merge(delta, today);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::host::file::write_replacing(path, totals.to_toml().as_bytes())?;
        Ok(totals)
    }
}

/// データフォルダの `name`
fn path(name: &str) -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(name))
}

/// 今日（時計の UTC の日付 `YYYY-MM-DD`）
fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    utc_date(seconds / SECONDS_PER_DAY)
}

/// 使用回数のファイルを読んだもの
enum Stored {
    /// ファイルがない
    Missing,
    Read(UsageTotals),
    /// 使用回数のファイルとして読めない（UTF-8 でない・TOML でない）。理由
    Broken(String),
}

/// `path` を読む。ないのは [`Stored::Missing`]、読めない（ないのは除く）のは `Err`
fn stored(path: &Path) -> std::io::Result<Stored> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::Missing),
        Err(error) => return Err(error),
    };
    let read = String::from_utf8(bytes)
        .map_err(|error| error.to_string())
        .and_then(|text| UsageTotals::parse(&text).map_err(|problem| problem.to_string()));
    Ok(match read {
        Ok(totals) => Stored::Read(totals),
        Err(problem) => Stored::Broken(problem),
    })
}

/// `path` の累計を読む。ない・読めない・壊れているときは空（読めない・壊れているときはログに残す）
fn load_at(path: &Path) -> UsageTotals {
    match stored(path) {
        Ok(Stored::Read(totals)) => totals,
        Ok(Stored::Missing) => UsageTotals::default(),
        Ok(Stored::Broken(problem)) => {
            log::warn!(
                "usage.read_failed name={} problem={}",
                crate::logger::file_value(path),
                crate::logger::value(problem)
            );
            UsageTotals::default()
        }
        Err(error) => {
            log::warn!(
                "usage.read_failed name={} error={}",
                crate::logger::file_value(path),
                crate::logger::value(error)
            );
            UsageTotals::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use zz_core::app::usage::UsageSection;

    use super::*;

    /// テストごとの空のフォルダ
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-usage-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn delta(adds: &[(UsageSection, &str, u64)]) -> UsageDelta {
        let mut delta = UsageDelta::default();
        for &(section, name, count) in adds {
            delta.add(section, name, count);
        }
        delta
    }

    /// ないファイルは作る（数え始めた日も入る）。あれば足す（数え始めた日は変えない）。書いたものは読み直しても同じ
    #[test]
    fn merging_creates_the_file_and_then_adds_to_it() {
        let dir = temp_dir("merge");
        // データフォルダがまだなくても作る
        let path = dir.join("zz").join(FILE_NAME);
        let store = UsageStore::default();
        assert_eq!(load_at(&path), UsageTotals::default());
        let first = store
            .merge_at(
                &path,
                &delta(&[(UsageSection::App, "file.save", 2)]),
                "2026-12-10",
            )
            .unwrap();
        assert_eq!(first.since(), Some("2026-12-10"));
        assert_eq!(load_at(&path), first);
        let second = store
            .merge_at(
                &path,
                &delta(&[
                    (UsageSection::App, "file.save", 3),
                    (UsageSection::Vim, "N d", 1),
                ]),
                "2026-12-11",
            )
            .unwrap();
        assert_eq!(second.since(), Some("2026-12-10"));
        assert_eq!(second.count(UsageSection::App, "file.save"), 5);
        assert_eq!(second.count(UsageSection::Vim, "N d"), 1);
        assert_eq!(load_at(&path), second);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), second.to_toml());
        // 空の増分でも書く（数え始めた日が入る）
        let empty = dir.join("empty").join(FILE_NAME);
        let totals = store
            .merge_at(&empty, &UsageDelta::default(), "2026-12-12")
            .unwrap();
        assert_eq!(totals.since(), Some("2026-12-12"));
        assert_eq!(load_at(&empty), totals);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 使用回数のファイルとして読めないもの（TOML でない・UTF-8 でない）は、中身を変えずに退けて、増分だけで作り直す。
    /// 読むだけのときは空として読み、ファイルには触らない
    #[test]
    fn a_broken_file_is_kept_aside_and_made_again() {
        let dir = temp_dir("broken");
        let path = dir.join(FILE_NAME);
        let kept = dir.join(BROKEN_NAME);
        let store = UsageStore::default();
        for broken in [&b"[app\n\"file.save\" = 3\n"[..], &[0xff, 0xfe, b'a']] {
            std::fs::write(&path, broken).unwrap();
            assert_eq!(load_at(&path), UsageTotals::default());
            assert_eq!(
                std::fs::read(&path).unwrap(),
                broken,
                "読むだけでは退けない"
            );
            let totals = store
                .merge_at(&path, &delta(&[(UsageSection::Ex, "w", 1)]), "2026-12-10")
                .unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), broken, "中身は元のまま");
            assert_eq!(totals.count(UsageSection::Ex, "w"), 1);
            assert_eq!(totals.count(UsageSection::App, "file.save"), 0);
            assert_eq!(load_at(&path), totals);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 読めないファイル（読む許しがない。ないのは除く）には書かず、退けもしない（中身を消さない）
    #[test]
    fn an_unreadable_file_is_not_written_over() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = temp_dir("unreadable");
        let path = dir.join(FILE_NAME);
        let kept = "[app]\n\"file.save\" = 7\n";
        std::fs::write(&path, kept).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let store = UsageStore::default();
        let merged = store.merge_at(
            &path,
            &delta(&[(UsageSection::App, "file.save", 1)]),
            "2026-12-10",
        );
        assert_eq!(load_at(&path), UsageTotals::default());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(merged.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), kept);
        assert!(!dir.join(BROKEN_NAME).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 2 つのスレッドが同じファイルへ交互に足しても、ファイルは壊れず、数の合計が合う（一時ファイルも残らない）
    #[test]
    fn two_threads_merging_in_turn_keep_every_count() {
        const ROUNDS: u64 = 100;
        let dir = temp_dir("threads");
        let path = dir.join(FILE_NAME);
        let store = UsageStore::default();
        std::thread::scope(|scope| {
            for name in ["file.save", "workspace.new_tab"] {
                let (store, path) = (&store, &path);
                scope.spawn(move || {
                    for _ in 0..ROUNDS {
                        store
                            .merge_at(
                                path,
                                &delta(&[
                                    (UsageSection::App, name, 1),
                                    (UsageSection::Vim, "N d", 1),
                                ]),
                                "2026-12-10",
                            )
                            .unwrap();
                    }
                });
            }
        });
        let totals = load_at(&path);
        assert_eq!(totals.count(UsageSection::App, "file.save"), ROUNDS);
        assert_eq!(totals.count(UsageSection::App, "workspace.new_tab"), ROUNDS);
        assert_eq!(totals.count(UsageSection::Vim, "N d"), 2 * ROUNDS);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 開発のビルドは、入れてある zz のファイルと別の名前に書く（退け先も）
    #[test]
    fn debug_builds_write_to_another_file() {
        let names = [FILE_NAME, BROKEN_NAME];
        if cfg!(debug_assertions) {
            assert_eq!(names, ["usage.dev.toml", "usage.dev.broken.toml"]);
        } else {
            assert_eq!(names, ["usage.toml", "usage.broken.toml"]);
        }
    }
}
