//! 古い残りものの片付け（起動のとき、裏のスレッドで 1 回）。
//!
//! 片付けるのは、壊れていて移して残したもの（`session.json.broken`・`session.broken/` の中身）と、`lock` のない
//! 持ち分のフォルダ（`lock` を使えないファイルシステムで書いた・作っている途中で止まった）。どれも、今の
//! `session.json` と残っている `session.json.broken` が指していなくて、最後に変わってから [`KEEP_FOR`] を超えた
//! ものだけを消す。`lock` のある持ち分には触らない（持ち主が終わったものは、書き出しのたびに片付ける）。
//!
//! 移して残すときは、移した時刻を最後に変わった時刻にする（[`mark_kept`]。移す前のファイルの時刻のままだと、
//! 古い本文は移したすぐあとの片付けで消える）。
//!
//! `session.json.broken` を消しても、それが指していた本文はその回は残す（指していたかは消す前に読む）。次の
//! 片付けで、ほかの決まりに従って消える。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{BROKEN_FOLDER, FILE_NAME, LOCK, TEXT_FOLDER, broken_path, owner_folders, text_names};

/// 残しておく長さ（30 日）。最後に変わってからこれを超えたものを消す
pub(in crate::session) const KEEP_FOR: Duration = Duration::from_hours(30 * 24);

/// 片付けの候補（ディスクから集めたもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Leftover {
    pub(super) path: PathBuf,
    pub(super) kind: Kind,
    /// 最後に変わった時刻（フォルダは、中のファイルも合わせていちばん新しいもの）
    pub(super) modified: SystemTime,
}

/// 片付けの候補の種類
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    /// 読めずに移した `session.json.broken`
    BrokenIndex,
    /// `session.broken/<持ち分>/<ファイル>`。`name` は `<持ち分>/<ファイル>`（`session.json` が本文を指す名前と同じ形）
    Kept { name: String },
    /// `session/<持ち分>/`。`names` は中のファイルの名前（`<持ち分>/<ファイル>`）、`locked` は `lock` があるか
    Owner { names: Vec<String>, locked: bool },
}

impl Leftover {
    /// `now` に消してよいか。`referenced` は今の `session.json` と `session.json.broken` が指す本文の名前
    pub(super) fn expired(&self, referenced: &HashSet<String>, now: SystemTime) -> bool {
        // 最後に変わった時刻が今より先（時計が戻った）なら古くない
        let old = now
            .duration_since(self.modified)
            .is_ok_and(|age| age > KEEP_FOR);
        old && match &self.kind {
            Kind::BrokenIndex => true,
            Kind::Kept { name } => !referenced.contains(name),
            Kind::Owner { names, locked } => {
                !locked && !names.iter().any(|name| referenced.contains(name))
            }
        }
    }
}

/// データフォルダ `data_dir` の古い残りものを消す（`now` は今の時刻）。消した数を返す
pub(in crate::session) fn clean_up(data_dir: &Path, now: SystemTime) -> usize {
    let index = data_dir.join(FILE_NAME);
    // 指しているかは、消す前に読む（消した `session.json.broken` が指していた本文は、この回は残す）
    let mut referenced = HashSet::new();
    for path in [index.clone(), broken_path(&index)] {
        if let Ok(bytes) = std::fs::read(&path) {
            referenced.extend(text_names(&bytes));
        }
    }
    let mut removed = 0;
    for leftover in leftovers(data_dir, &index) {
        if leftover.expired(&referenced, now) && remove(&leftover) {
            removed += 1;
        }
    }
    // 空になった `session.broken/<持ち分>/` と `session.broken/` も消す（中が残っていれば消えない）
    let kept = data_dir.join(BROKEN_FOLDER);
    for (dir, _) in owner_folders(&kept) {
        let _ = std::fs::remove_dir(dir);
    }
    let _ = std::fs::remove_dir(kept);
    if removed > 0 {
        log::info!("removed {removed} old leftovers of sessions");
    }
    removed
}

/// 片付けの候補を集める: `session.json.broken`・`session.broken/<持ち分>/<ファイル>`・`session/<持ち分>/`
fn leftovers(data_dir: &Path, index: &Path) -> Vec<Leftover> {
    let mut found = Vec::new();
    let broken = broken_path(index);
    if let Some(modified) = file_modified(&broken) {
        found.push(Leftover {
            path: broken,
            kind: Kind::BrokenIndex,
            modified,
        });
    }
    for (dir, owner) in owner_folders(&data_dir.join(BROKEN_FOLDER)) {
        for (path, file, modified) in files(&dir) {
            found.push(Leftover {
                path,
                kind: Kind::Kept {
                    name: format!("{owner}/{file}"),
                },
                modified,
            });
        }
    }
    for (dir, owner) in owner_folders(&data_dir.join(TEXT_FOLDER)) {
        let Some(mut modified) = modified(&dir) else {
            continue;
        };
        let mut names = Vec::new();
        let mut locked = false;
        for (_, file, file_modified) in files(&dir) {
            locked |= file == LOCK;
            modified = modified.max(file_modified);
            names.push(format!("{owner}/{file}"));
        }
        found.push(Leftover {
            path: dir,
            kind: Kind::Owner { names, locked },
            modified,
        });
    }
    found
}

/// フォルダ `dir` の中のファイル（場所・名前・最後に変わった時刻）。名前が UTF-8 でないものも入れる
/// （指されることはないので、名前は損なってよい）
fn files(dir: &Path) -> Vec<(PathBuf, String, SystemTime)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let modified = file_modified(&path)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((path, name, modified))
        })
        .collect()
}

/// ファイルなら、その最後に変わった時刻（リンクはたどらない）
fn file_modified(path: &Path) -> Option<SystemTime> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    metadata
        .file_type()
        .is_file()
        .then(|| metadata.modified().ok())
        .flatten()
}

/// 最後に変わった時刻（リンクはたどらない）
fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::symlink_metadata(path).ok()?.modified().ok()
}

/// 候補を消す。消せた（もうなかった）なら `true`。持ち分のフォルダは、集めたときにあったファイルだけを消して
/// からフォルダを消す（そのあとに書かれたファイルがあれば、フォルダごと残る）
fn remove(leftover: &Leftover) -> bool {
    let result = match &leftover.kind {
        Kind::BrokenIndex | Kind::Kept { .. } => remove_file(&leftover.path),
        Kind::Owner { .. } => files(&leftover.path)
            .into_iter()
            .try_for_each(|(path, _, _)| remove_file(&path))
            .and_then(|()| std::fs::remove_dir(&leftover.path)),
    };
    match result {
        Ok(()) => {
            log::debug!(
                "removed an old leftover of sessions: {}",
                crate::logger::name_of(&leftover.path)
            );
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => {
            log::warn!("cannot remove an old leftover of sessions: {error}");
            false
        }
    }
}

/// ファイルを消す（もうなければ消せたものとする）
fn remove_file(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// 移して残したファイル `path` の最後に変わった時刻を今にする（[`KEEP_FOR`] を移したときから数える）。
/// できなくても移したものは残る（早めに片付けられるだけ）
pub(in crate::session) fn mark_kept(path: &Path) {
    let marked = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()));
    if let Err(error) = marked {
        log::warn!("cannot mark when a session file was kept aside: {error}");
    }
}

#[cfg(test)]
mod tests;
