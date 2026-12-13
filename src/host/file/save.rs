//! 利用者のファイルへの保存。
//!
//! ふだんは名前を替える保存で書く: 書く先と同じフォルダに一時ファイル（保存の一時ファイル）を作り、元のファイルの
//! 持ち主・アクセス権・拡張属性を当て（[`super::attributes`]）、中身を書いてディスクまで書き切ってから、元の名前へ
//! 名前を替える。元の名前には、いつも前の中身か新しい中身のどちらかがそろって残る。名前を替えると壊れるもの
//! （ハードリンク・持ち主など）があるときだけ、その場で書く（開いたファイルを空にして書き直す）。
//!
//! どちらで書くか・失敗したらどうするかは Core（[`zz_core::app::save_method`]）が答え、ここは OS を呼んで答えに従う。
//! 裏のスレッドで動く。書いている状態（[`WritePhase`]）は、保存の結果の置き場が `Mutex` で持ち、終了のときに画面の
//! スレッドが手放せる。手放されたら、その場で書き始めず、名前も替えない（一時ファイルを消して終わる）

use std::fs::{File, Metadata};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use zz_core::app::document::DiskStamp;
use zz_core::app::save_method::{
    self, AfterFailure, FailedStep, FileFacts, FileKind, FolderKind, InPlaceReason, Ownership,
    Proceed, SaveMethod, TemporaryId, WriteAccess, WritePhase,
};

use super::SaveError;
use crate::host::{NotSaved, ParentFolder, SaveHow, WriteResult, Written};

/// 一時フォルダ（`TMPDIR`・`TMP`・`TEMP`・`/tmp`・`/var/tmp`）を、シンボリックリンクを解いたもの。直下のファイルは
/// その場で書く（`crontab -e` のように、ファイルを開いたまま zz の終わりを待ち、開いた記述子から読み直すプログラムが
/// あるため。名前を替えると、そのプログラムは古いファイルを読み、編集が黙って捨てられる）。下の深い所は名前を替える
#[derive(Debug, Clone, Default)]
pub struct TemporaryFolders(Vec<PathBuf>);

impl TemporaryFolders {
    /// 今の環境の一時フォルダ（環境変数のないもの・解けないものは除く）
    pub fn of_environment() -> Self {
        let named = ["TMPDIR", "TMP", "TEMP"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let fixed = ["/tmp", "/var/tmp"].into_iter().map(PathBuf::from);
        Self::new(named.chain(fixed))
    }

    /// `folders` を解いたもの（解けないものは除く）。テストでは、テストのフォルダを一時フォルダにする
    pub fn new(folders: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut resolved: Vec<PathBuf> = folders
            .into_iter()
            .filter_map(|folder| std::fs::canonicalize(folder).ok())
            .collect();
        resolved.sort();
        resolved.dedup();
        Self(resolved)
    }

    /// 解いたフォルダ `folder` が、一時フォルダそのものか
    fn kind_of(&self, folder: &Path) -> FolderKind {
        if self.0.iter().any(|temporary| temporary == folder) {
            FolderKind::TemporaryTop
        } else {
            FolderKind::Other
        }
    }
}

/// 保存の一時ファイルの名前に入れる通し番号（同じプロセスの中で、保存ごとに違う名前にする）
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// 一時ファイルに当てるアクセス権のビット（Core の [`save_method::check_prepared`] が比べるのと同じ、下位 9 ビット。
/// 特殊ビットのあるファイルは、はじめからその場で書く）
const PERMISSION_BITS: u32 = 0o777;

/// I/O ワーカーの書く仕事: 頼まれたら親のフォルダを作り、書いてよい条件（`how.condition`）を書く直前のディスクの
/// 印で確かめてから、[`save`] で書く。条件に合わなければ書かない（一時ファイルも作らない）。
///
/// 書けたら、書いたあとの印に、アクセス権を添える（画面の側で取り直さない）。書けなければ、書けなかった
/// あとの印を添える（その場で書く保存が途中で失敗すると、書きかけでファイルが変わる。手放したときは取らない）。
/// 書く先のパスは、書いたあとに解いて表に覚える（[`super::resolve`]）
pub fn save_if(
    path: &Path,
    bytes: &[u8],
    how: &SaveHow,
    folders: &TemporaryFolders,
    phase: &Mutex<WritePhase>,
) -> WriteResult {
    if how.parent == ParentFolder::Create
        && let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        && let Err(error) = super::create_dir(parent)
    {
        log::warn!("file.save_failed kind={:?} step=parent", error.kind());
        return Err(NotSaved::Failed {
            error: SaveError::Io(error),
            disk: None,
        });
    }
    let now = super::stamp(path);
    if let Err(reason) = how.condition.check(now) {
        log::debug!("file.save_refused reason={reason:?}");
        return Err(NotSaved::Refused { reason, now });
    }
    let saved = save(path, bytes, &how.logged_name, folders, phase);
    // 書いたファイル（まだ無かったファイルも）の解いたパスを表に覚える。名前を付けて保存した先を、画面のスレッドが
    // 表だけで機微な定義に当てる
    super::resolve(path);
    match saved {
        Ok(disk) => Ok(Written {
            before: now,
            disk,
            mode: super::mode(path).ok(),
        }),
        Err(SaveError::Abandoned) => Err(NotSaved::Failed {
            error: SaveError::Abandoned,
            disk: None,
        }),
        Err(error) => Err(NotSaved::Failed {
            error,
            disk: super::stamp(path),
        }),
    }
}

/// 書く先が `path` の保存。書き方を決めて書き、書けたら書いたあとのディスクの印を返す（取れなければ `None`）。
///
/// 名前を替える保存の印は、名前を替える前に、開いている一時ファイルから取る（名前を替えても inode・更新時刻・大きさは
/// 変わらない。替えたあとに取ると、その間のほかの書き換えを自分の書き込みと取り違える）。
///
/// 保存したことのログは、書き終えて書けてから書く（裏のスレッドで書くので、書く前に書くと、書き終えていない保存を
/// 保存したと読み違える）。名前は `logged_name`（伏せるかは、頼んだときに画面のスレッドで決めたもの。書き終えたときの
/// ログの切り替えでは決めない）。書けなかったことも、ここでログに書く（書いている間にタブを閉じても残る。知らせは
/// 呼び出し元）
pub fn save(
    path: &Path,
    bytes: &[u8],
    logged_name: &str,
    folders: &TemporaryFolders,
    phase: &Mutex<WritePhase>,
) -> Result<Option<DiskStamp>, SaveError> {
    save_with(path, bytes, logged_name, folders, phase, |from, to| {
        std::fs::rename(from, to)
    })
}

/// [`save`] の中身。名前を替える関数 `rename` を受ける（テストで、名前替えの失敗を作るため）
fn save_with(
    path: &Path,
    bytes: &[u8],
    logged_name: &str,
    folders: &TemporaryFolders,
    phase: &Mutex<WritePhase>,
    rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<Option<DiskStamp>, SaveError> {
    let _span = crate::instrument::span("file.save");
    let inspected = inspect(path, folders);
    let reason = match save_method::choose(&inspected.facts) {
        SaveMethod::Rename => match via_temporary(&inspected, bytes, phase, rename) {
            Ok(disk) => {
                log::info!(
                    "file.saved name={logged_name} bytes={} method=rename",
                    bytes.len()
                );
                return Ok(disk);
            }
            Err(Interrupted::InPlace(reason)) => reason,
            Err(Interrupted::Fail(error)) => {
                log::warn!("file.save_failed kind={:?}", error.kind());
                return Err(SaveError::Io(error));
            }
            Err(Interrupted::Abandoned) => return Err(SaveError::Abandoned),
        },
        SaveMethod::InPlace(reason) => reason,
    };
    in_place(path, bytes, logged_name, reason, phase)
}

/// 調べた書く先
struct Inspected {
    /// 名前を替える先（シンボリックリンクなら、たどった先。ないファイルなら、渡されたパス）
    target: PathBuf,
    facts: FileFacts,
    /// 元のファイルの持ち主・グループ・アクセス権（ないファイル・ふつうのファイルでない・調べられないときは `None`）
    original: Option<Ownership>,
}

/// 書く先を調べる（`lstat`・`stat`・`canonicalize`）。「ない」のほかのわけで調べられなければ
/// [`FileKind::NotInspected`]（その場で書く）
fn inspect(path: &Path, folders: &TemporaryFolders) -> Inspected {
    let only = |file| Inspected {
        target: path.to_path_buf(),
        facts: FileFacts {
            file,
            folder: FolderKind::Other,
        },
        original: None,
    };
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return only(FileKind::Missing),
        Err(_) => return only(FileKind::NotInspected),
    };
    let metadata = if metadata.file_type().is_symlink() {
        match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return only(FileKind::DanglingLink);
            }
            Err(_) => return only(FileKind::NotInspected),
        }
    } else {
        metadata
    };
    if !metadata.is_file() {
        return only(FileKind::NotRegular);
    }
    // リンクをたどった先のフォルダで名前を替える（リンクはそのまま残る）。一時フォルダと比べるのも、解いた親
    let Ok(target) = std::fs::canonicalize(path) else {
        return only(FileKind::NotInspected);
    };
    let folder = target
        .parent()
        .map_or(FolderKind::Other, |parent| folders.kind_of(parent));
    Inspected {
        facts: FileFacts {
            file: FileKind::Regular {
                links: metadata.nlink(),
                mode: metadata.mode(),
                flags: file_flags(&metadata),
                write: write_access(&target),
            },
            folder,
        },
        original: Some(ownership(&metadata)),
        target,
    }
}

/// macOS のファイルのフラグ（`chflags` の `hidden`・`uchg` など）
#[cfg(target_os = "macos")]
fn file_flags(metadata: &Metadata) -> u32 {
    std::os::macos::fs::MetadataExt::st_flags(metadata)
}

/// Linux にはファイルのフラグがない（`chattr` の属性は読まない）
#[cfg(not(target_os = "macos"))]
const fn file_flags(_metadata: &Metadata) -> u32 {
    0
}

/// 元のファイル `path` に、自分が書けるか（アクセス権・ACL・読み取り専用のファイルシステム。調べられなければ書けない
/// とみなし、その場で書いたときのエラーで知らせる）
fn write_access(path: &Path) -> WriteAccess {
    match rustix::fs::access(path, rustix::fs::Access::WRITE_OK) {
        Ok(()) => WriteAccess::Allowed,
        Err(_) => WriteAccess::Denied,
    }
}

fn ownership(metadata: &Metadata) -> Ownership {
    Ownership {
        owner: metadata.uid(),
        group: metadata.gid(),
        mode: metadata.mode(),
    }
}

/// 名前を替える保存が、名前を替えずに終わったわけ（一時ファイルは消してある）
enum Interrupted {
    /// その場で書く保存に戻す
    InPlace(InPlaceReason),
    /// 保存を失敗にする（元のファイルは前のまま）
    Fail(std::io::Error),
    /// 終了のときに手放された
    Abandoned,
}

/// 一時ファイルに書いてから名前を替える
fn via_temporary(
    inspected: &Inspected,
    bytes: &[u8],
    phase: &Mutex<WritePhase>,
    rename: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<Option<DiskStamp>, Interrupted> {
    let (mut file, temporary) = create_temporary(&inspected.target, inspected.original.is_some())
        .map_err(|error| after(FailedStep::CreateTemporary, error))?;
    if lock(phase).created(temporary.path.clone()) == Proceed::Stop {
        return Err(Interrupted::Abandoned);
    }
    if let Some(original) = inspected.original {
        keep_ownership(&file, original);
        // ACL はグループのアクセス権を決めるので、アクセス権のあとに当てる
        super::attributes::copy(&inspected.target, &file).map_err(Interrupted::InPlace)?;
        let prepared = file
            .metadata()
            // 確かめられないので、当てられないときと同じに扱う
            .map_err(|_| Interrupted::InPlace(InPlaceReason::OwnerNotKept))?;
        save_method::check_prepared(original, ownership(&prepared))
            .map_err(Interrupted::InPlace)?;
    }
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| after(FailedStep::WriteTemporary, error))?;
    #[cfg(target_os = "macos")]
    if inspected.original.is_some() {
        super::attributes::keep_created(&inspected.target, &file);
    }
    let disk = file.metadata().ok().as_ref().and_then(super::stamp_of);
    drop(file);
    if lock(phase).may_rename() == Proceed::Stop {
        return Err(Interrupted::Abandoned);
    }
    rename(&temporary.path, &inspected.target).map_err(|error| after(FailedStep::Rename, error))?;
    temporary.renamed();
    Ok(disk)
}

/// `step` が `error` で失敗したあとにすること（Core が答える）
fn after(step: FailedStep, error: std::io::Error) -> Interrupted {
    match save_method::after_failure(step, error.kind()) {
        AfterFailure::InPlace(reason) => Interrupted::InPlace(reason),
        AfterFailure::Fail => Interrupted::Fail(error),
    }
}

/// 作った保存の一時ファイル。名前を替えずに落とすと消す（どこで終わっても残さない）
struct Temporary {
    path: PathBuf,
    /// 元の名前へ替えた（もうこの名前のファイルはない）
    renamed: bool,
}

impl Temporary {
    /// 名前を替えた（もう消さない）
    fn renamed(mut self) {
        self.renamed = true;
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if self.renamed {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.path) {
            log::warn!("file.save_temporary_left kind={:?}", error.kind());
        }
    }
}

/// 書く先 `target` と同じフォルダに、保存の一時ファイルを作る（`O_EXCL`。同じ名前のファイルは上書きしない）。
/// 元のファイルがあれば（`replacing`）アクセス権 `0o600` で作る（中身を書く前に元のファイルのアクセス権を当てるので、
/// 中身が元のファイルより広いアクセス権のファイルに置かれることはない）。新しいファイルなら `0o666` で作り、umask と
/// フォルダの既定の ACL を当てる。同じ名前があれば、通し番号を進めて作り直す
fn create_temporary(target: &Path, replacing: bool) -> std::io::Result<(File, Temporary)> {
    let folder = target.parent().unwrap_or_else(|| Path::new(""));
    let name = target.file_name().unwrap_or_default();
    let mode = if replacing { 0o600 } else { 0o666 };
    let mut retries = 0;
    loop {
        let id = TemporaryId {
            process: std::process::id(),
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        };
        let path = folder.join(save_method::temporary_name(name, id));
        match File::options()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&path)
        {
            Ok(file) => {
                return Ok((
                    file,
                    Temporary {
                        path,
                        renamed: false,
                    },
                ));
            }
            Err(error)
                if error.kind() == ErrorKind::AlreadyExists
                    && retries < save_method::CREATE_RETRIES =>
            {
                retries += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// 一時ファイルに、元のファイルの持ち主・グループとアクセス権を当てる。当てられなくても、ここでは止めない（当たったかは
/// 取り直して比べる）。持ち主を替えると特殊ビットが落ちるので、アクセス権はあとで当てる
fn keep_ownership(file: &File, original: Ownership) {
    if let Ok(made) = file.metadata() {
        let owner = (made.uid() != original.owner).then_some(original.owner);
        let group = (made.gid() != original.group).then_some(original.group);
        if owner.is_some() || group.is_some() {
            let _ = std::os::unix::fs::fchown(file, owner, group);
        }
    }
    let _ = file.set_permissions(std::fs::Permissions::from_mode(
        original.mode & PERMISSION_BITS,
    ));
}

/// その場で書く（ファイルを開いて空にしてから書く。シンボリックリンクはリンク先に書き、アクセス権・持ち主・inode は
/// 変わらない）。手放されていたら書かない
fn in_place(
    path: &Path,
    bytes: &[u8],
    logged_name: &str,
    reason: InPlaceReason,
    phase: &Mutex<WritePhase>,
) -> Result<Option<DiskStamp>, SaveError> {
    if lock(phase).enter_in_place() == Proceed::Stop {
        return Err(SaveError::Abandoned);
    }
    if let Err(error) = std::fs::write(path, bytes) {
        log::warn!("file.save_failed kind={:?}", error.kind());
        return Err(SaveError::Io(error));
    }
    log::info!(
        "file.saved name={logged_name} bytes={} method=in_place reason={}",
        bytes.len(),
        reason.name()
    );
    Ok(super::stamp(path))
}

fn lock(phase: &Mutex<WritePhase>) -> MutexGuard<'_, WritePhase> {
    phase.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 保存の一時ファイル 1 つを消した結果（[`remove_temporary`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// 消した（もうなかった）
    Removed,
    /// 保存の一時ファイルでないので、消さない
    Skipped,
    /// 消せなかった（次の起動でもう 1 度）
    Kept(ErrorKind),
}

/// 前の起動が残した保存の一時ファイル `path` を消す（起動のとき、I/O ワーカーで 1 つずつ）。
///
/// 消すのは、名前が保存の一時ファイルの形で（[`save_method::parse_temporary_name`]）、`lstat` でふつうのファイルの
/// ものだけ。ほかのもの（形の違う名前・シンボリックリンク・フォルダ）は、消さず、残しもしない。もうない（名前を
/// 替え終えていた・利用者が消した）ものは、消せたものと同じに扱う。消せなかったわけの種類だけをログに書く（パスは
/// 書かない。数は [`tally_removals`] が書く）
pub fn remove_temporary(path: &Path) -> Removal {
    let removal = remove_if_temporary(path);
    if let Removal::Kept(kind) = removal {
        log::debug!("session.save_temporary_kept kind={kind:?}");
    }
    removal
}

/// [`remove_temporary`] の中身（ログを書く前）
fn remove_if_temporary(path: &Path) -> Removal {
    let ours = path
        .file_name()
        .and_then(save_method::parse_temporary_name)
        .is_some();
    if !ours {
        return Removal::Skipped;
    }
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Removal::Removed,
        Err(error) => return Removal::Kept(error.kind()),
        Ok(metadata) if !metadata.is_file() => return Removal::Skipped,
        Ok(_) => {}
    }
    match std::fs::remove_file(path) {
        Ok(()) => Removal::Removed,
        Err(error) if error.kind() == ErrorKind::NotFound => Removal::Removed,
        Err(error) => Removal::Kept(error.kind()),
    }
}

/// 前の起動が残した保存の一時ファイルを全部消し終えた（[`remove_temporary`] の結果を、頼んだ順に）: 消した数・
/// 飛ばした数・残した数をログに書き（パスは書かない）、消せずに残ったものを返す（次の起動でもう 1 度消す）。
/// ファイルシステムには触らない
pub fn tally_removals(removals: Vec<(PathBuf, Removal)>) -> Vec<PathBuf> {
    let (mut removed, mut skipped) = (0, 0);
    let mut kept = Vec::new();
    for (path, removal) in removals {
        match removal {
            Removal::Removed => removed += 1,
            Removal::Skipped => skipped += 1,
            Removal::Kept(_) => kept.push(path),
        }
    }
    log::info!(
        "session.save_temporaries_removed removed={removed} skipped={skipped} kept={}",
        kept.len()
    );
    kept
}

#[cfg(test)]
mod tests;
