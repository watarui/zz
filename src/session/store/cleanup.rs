//! 古い残りものの片付け（起動のとき、裏のスレッドで 1 回）。
//!
//! 片付けるのは、壊れていて移して残したもの（`session.json.broken`・`session.broken/` の中身）と、`lock` のない
//! 持ち分のフォルダ（`lock` を使えないファイルシステムで書いた・作っている途中で止まった）。どれも、今の
//! `session.json` と残っている `session.json.broken` が指していなくて、最後に変わってから [`KEEP_FOR`] を超えた
//! ものだけを消す。`lock` のある持ち分には触らない（持ち主が終わったものは、書き出しのたびに片付ける）。
//! `lock` のない持ち分の持ち主は、動いている間は書き出すたびにフォルダの更新時刻を今にする（[`super::Store`]）ので、
//! 消えるのは最後の書き出しから 30 日を超えたもの。
//!
//! 古さは、最後に変わった時刻から数える。中身の更新時刻だけでなく、名前を付け替えた・リンクした時刻（Unix の
//! ctime）も見て、新しいほうにする（移すと更新時刻は元のままなので、更新時刻だけだと、古い本文や長く使わなかった
//! セッションは移したすぐあとの片付けで消える）。持ち分ごと移した本文は、中のファイルの名前は付け替わらないので、
//! 入っている `session.broken/<持ち分>/` の時刻も合わせて、いちばん新しいもので数える。移して残すときは、移した
//! 時刻を更新時刻にもする（[`mark_kept`]。ctime を持たないファイルシステムでも移した時刻から数える）。
//!
//! `session.broken`・`session`・`session.json.broken` そのものがシンボリックリンクなら、その先には触らない。
//!
//! `session.json.broken` を消しても、それが指していた本文はその回は残す（指していたかは消す前に読む）。次の
//! 片付けで、ほかの決まりに従って消える。

use std::collections::HashSet;
use std::fs::Metadata;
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
    /// 最後に変わった時刻になりうるもの（更新時刻と ctime。持ち分のフォルダは中のファイルの分も、移した本文は
    /// 入っているフォルダの分も）。いちばん新しいもので古さを数える
    pub(super) times: Vec<SystemTime>,
    /// 持ち分のフォルダなら、集めたときに中にあったファイル（消すのはこれだけ）
    pub(super) contents: Vec<PathBuf>,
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
        // 時刻が分からない・最後に変わった時刻が今より先（時計が戻った）なら古くない
        let old = self
            .times
            .iter()
            .max()
            .is_some_and(|&newest| now.duration_since(newest).is_ok_and(|age| age > KEEP_FOR));
        old && match &self.kind {
            Kind::BrokenIndex => true,
            Kind::Kept { name } => !referenced.contains(name),
            Kind::Owner { names, locked } => {
                !locked && !names.iter().any(|name| referenced.contains(name))
            }
        }
    }
}

/// 片付けてよいという証。セッションの持ち主の置き場だけが渡す（[`super::Store::cleanup_permit`]）。持ち主でない
/// zz は、呼ぶ側を間違えても片付けを始められない
pub(in crate::session) struct Permit {
    /// 片付けるデータフォルダ
    data_dir: PathBuf,
}

impl Permit {
    /// データフォルダ `data_dir` を片付ける証（置き場が、持ち主と確かめてから作る）
    pub(super) fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
        }
    }
}

/// 証のデータフォルダの古い残りものを消す（`now` は今の時刻）。消した数を返す
pub(in crate::session) fn clean_up(permit: &Permit, now: SystemTime) -> usize {
    let data_dir = permit.data_dir.as_path();
    let index = data_dir.join(FILE_NAME);
    // 指しているかは、消す前に読む（消した `session.json.broken` が指していた本文は、この回は残す）
    // あるのに読めなければ、どの本文を指すか分からないので、この回は何も片付けない
    let mut referenced = HashSet::new();
    for path in [index.clone(), broken_path(&index)] {
        match std::fs::read(&path) {
            Ok(bytes) => referenced.extend(text_names(&bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                // 読めないので、今回は古い残りを片付けない
                log::warn!(
                    "session.cleanup_skipped reason=unreadable name={} error={}",
                    crate::logger::file_value(&path),
                    crate::logger::value(&error)
                );
                return 0;
            }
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
    if is_real_folder(&kept) {
        for (dir, _) in owner_folders(&kept) {
            let _ = std::fs::remove_dir(dir);
        }
        let _ = std::fs::remove_dir(kept);
    }
    if removed > 0 {
        log::info!("session.leftovers_removed count={removed}");
    }
    removed
}

/// 片付けの候補を集める: `session.json.broken`・`session.broken/<持ち分>/<ファイル>`・`session/<持ち分>/`
fn leftovers(data_dir: &Path, index: &Path) -> Vec<Leftover> {
    let mut found = Vec::new();
    let broken = broken_path(index);
    if let Some(metadata) = file_metadata(&broken) {
        found.push(Leftover {
            path: broken,
            kind: Kind::BrokenIndex,
            times: times(&metadata).collect(),
            contents: Vec::new(),
        });
    }
    for (dir, owner) in real_owner_folders(&data_dir.join(BROKEN_FOLDER)) {
        let Ok(folder) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        for (path, file, metadata) in files(&dir) {
            found.push(Leftover {
                path,
                kind: Kind::Kept {
                    name: format!("{owner}/{file}"),
                },
                times: times(&metadata).chain(times(&folder)).collect(),
                contents: Vec::new(),
            });
        }
    }
    for (dir, owner) in real_owner_folders(&data_dir.join(TEXT_FOLDER)) {
        let Ok(folder) = std::fs::symlink_metadata(&dir) else {
            continue;
        };
        let mut all_times: Vec<SystemTime> = times(&folder).collect();
        let mut names = Vec::new();
        let mut contents = Vec::new();
        let mut locked = false;
        for (path, file, metadata) in files(&dir) {
            locked |= file == LOCK;
            all_times.extend(times(&metadata));
            names.push(format!("{owner}/{file}"));
            contents.push(path);
        }
        found.push(Leftover {
            path: dir,
            kind: Kind::Owner { names, locked },
            times: all_times,
            contents,
        });
    }
    found
}

/// `folder`（`session/`・`session.broken/`）の中の持ち分のフォルダ。`folder` そのものがシンボリックリンクなら、
/// その先には触らないので空（中の持ち分のフォルダも、リンクはたどらない）
fn real_owner_folders(folder: &Path) -> Vec<(PathBuf, String)> {
    if is_real_folder(folder) {
        owner_folders(folder)
    } else {
        Vec::new()
    }
}

/// シンボリックリンクでないフォルダか
fn is_real_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_dir())
}

/// フォルダ `dir` の中のファイル（場所・名前・メタデータ）。名前が UTF-8 でないものも入れる（指されることは
/// ないので、名前は損なってよい）
fn files(dir: &Path) -> Vec<(PathBuf, String, Metadata)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let metadata = file_metadata(&path)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((path, name, metadata))
        })
        .collect()
}

/// ファイルなら、そのメタデータ（リンクはたどらない）
fn file_metadata(path: &Path) -> Option<Metadata> {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|metadata| metadata.file_type().is_file())
}

/// 最後に変わった時刻になりうるもの: 更新時刻と、名前を付け替えた・リンクした時刻（取れないものは除く）
fn times(metadata: &Metadata) -> impl Iterator<Item = SystemTime> {
    [metadata.modified().ok(), changed(metadata)]
        .into_iter()
        .flatten()
}

/// 名前を付け替えた・リンクした・属性を変えた時刻（Unix の ctime）
#[cfg(unix)]
fn changed(metadata: &Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt as _;
    let seconds = Duration::from_secs(u64::try_from(metadata.ctime()).ok()?);
    let nanos = Duration::from_nanos(u64::try_from(metadata.ctime_nsec()).ok()?);
    std::time::UNIX_EPOCH.checked_add(seconds.checked_add(nanos)?)
}

/// ctime のない OS では、作った時刻（移すと作り直すファイルシステムなら、移した時刻になる）
#[cfg(not(unix))]
fn changed(metadata: &Metadata) -> Option<SystemTime> {
    metadata.created().ok()
}

/// 候補を消す。消せた（もうなかった）なら `true`。持ち分のフォルダは、集めたときにあったファイルだけを消して
/// からフォルダを消す（そのあとに書かれたファイルがあれば、フォルダごと残る）
fn remove(leftover: &Leftover) -> bool {
    let result = match &leftover.kind {
        Kind::BrokenIndex | Kind::Kept { .. } => remove_file(&leftover.path),
        Kind::Owner { .. } => leftover
            .contents
            .iter()
            .try_for_each(|path| remove_file(path))
            .and_then(|()| std::fs::remove_dir(&leftover.path)),
    };
    match result {
        Ok(()) => {
            log::debug!(
                "session.leftover_removed name={}",
                crate::logger::file_value(&leftover.path)
            );
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        // 集めたあとで持ち分のフォルダに書かれた（使われている）
        Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
            log::info!("session.leftover_kept reason=written_again");
            false
        }
        Err(error) => {
            log::warn!(
                "session.leftover_remove_failed error={}",
                crate::logger::value(&error)
            );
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
        log::warn!(
            "session.kept_mark_failed error={}",
            crate::logger::value(&error)
        );
    }
}

#[cfg(test)]
mod tests;
