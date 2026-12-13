//! 保存の書き方（名前を替える保存か、その場で書く保存か）の決め方。
//!
//! 名前を替える保存は、ファイルと同じフォルダの一時ファイル（保存の一時ファイル）に書き、ディスクまで書き切ってから、
//! 元の名前へ名前を替える。元の名前には、いつも前の中身か新しい中身のどちらかがそろって残る。名前を替えると壊れる
//! もの（ハードリンク・持ち主など）があるときだけ、その場で書く（開いたファイルを空にして書き直す）。
//!
//! ファイルを調べる・一時ファイルを作る・名前を替えるのは Shell の裏のスレッドで、ここは答えだけを返す。
//!
//! - 書く前に調べた結果（[`FileFacts`]）から書き方を決める（[`choose`]）
//! - 一時ファイルに持ち主とアクセス権が当たったかを比べる（[`check_prepared`]）
//! - 一時ファイルを作る・書く・名前を替えるのに失敗したとき、その場で書く保存に戻すか、保存を失敗にするか
//!   （[`after_failure`]）
//! - 写せないと、その場で書く保存に戻す拡張属性か（[`attribute_need`]）
//! - 一時ファイルの名前の作り方と読み方（[`temporary_name`]・[`parse_temporary_name`]）
//! - 書いている状態と、終了のときに手放す取り決め（[`WritePhase`]）

use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::PathBuf;

/// 書く前に調べた、書く先のファイルとフォルダ（シンボリックリンクは、たどった先のもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFacts {
    pub file: FileKind,
    pub folder: FolderKind,
}

/// 書く先のファイルの種類（`lstat` と `stat` で調べたもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// 調べられない（`lstat`・`stat`・`canonicalize` が「ない」のほかのわけで失敗した。親のフォルダを読めない・
    /// 入出力のエラーなど）
    NotInspected,
    /// ない（新しいファイル）
    Missing,
    /// 切れたシンボリックリンク（リンク先がない）
    DanglingLink,
    /// ふつうのファイルでない（FIFO・デバイスなど）
    NotRegular,
    /// ふつうのファイル
    Regular {
        /// ハードリンクの数（`st_nlink`）
        links: u64,
        /// 種類とアクセス権のビット（`st_mode`）
        mode: u32,
        /// macOS のファイルのフラグ（`st_flags`。Linux では 0）
        flags: u32,
        /// 自分が書けるか（`access(W_OK)`）
        write: WriteAccess,
    },
}

/// 元のファイルに、自分が書けるか（アクセス権・ACL・読み取り専用のファイルシステムで決まる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteAccess {
    Allowed,
    /// 書けない（名前を替えれば書けてしまうので、その場で書いて、今と同じく書けずに止める）
    Denied,
}

/// 書く先のファイルの親のフォルダ（リンクをたどった先の親）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderKind {
    /// 一時フォルダ（`TMPDIR`・`TMP`・`TEMP`・`/tmp`・`/var/tmp`）そのもの。ファイルはその直下にある
    TemporaryTop,
    /// そのほか（一時フォルダの下の深い所も）
    Other,
}

/// 保存の書き方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMethod {
    /// 一時ファイルに書いてから、元の名前へ名前を替える
    Rename,
    /// その場で書く（名前を替えると壊れるものがある）
    InPlace(InPlaceReason),
}

/// その場で書くわけ（名前を替える保存をやめた条件。条件ごとに 1 つ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlaceReason {
    /// 書く先を調べられない（今と同じく、その場で書く。調べられなくても書ける場合を、失敗にしない）
    NotInspected,
    /// 切れたシンボリックリンク（今と同じく、リンク先にファイルを作る）
    DanglingLink,
    /// 元のファイルに書けない（名前を替えれば、フォルダに書ければ書けてしまう。その場で書いて、今と同じく止める）
    NotWritable,
    /// ふつうのファイルでない（名前を替えると、FIFO やデバイスがふつうのファイルに替わる）
    NotRegular,
    /// ハードリンクが 2 つ以上ある（名前を替えると、ほかのリンクが前の中身を指したまま残る）
    HardLinks,
    /// 特殊ビット（setuid・setgid・sticky）がある（当て直すと結果が変わる）
    SpecialBits,
    /// macOS のファイルのフラグがある（標準ライブラリで当て直せない）
    FileFlags,
    /// 一時フォルダの直下にある（ファイルを開いたまま zz の終わりを待つプログラムが、古いファイルを読むため）
    TemporaryFolder,
    /// フォルダに一時ファイルを作れない
    TemporaryNotCreated,
    /// 一時ファイルに元のファイルの持ち主・グループを当てられない
    OwnerNotKept,
    /// 一時ファイルに元のファイルのアクセス権が当たらない
    PermissionsNotKept,
    /// 守る拡張属性（[`AttributeNeed::Required`]）を一時ファイルに当てられない・元のファイルから読めない
    AttributesNotKept,
    /// 名前を替えるのに失敗した（一時ファイルを消して、その場で書き直す）
    RenameFailed,
}

impl InPlaceReason {
    /// ログに書く名前（`file.saved … method=in_place reason=<名前>`）
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotInspected => "not_inspected",
            Self::DanglingLink => "dangling_link",
            Self::NotWritable => "not_writable",
            Self::NotRegular => "not_regular",
            Self::HardLinks => "hard_links",
            Self::SpecialBits => "special_bits",
            Self::FileFlags => "file_flags",
            Self::TemporaryFolder => "temporary_folder",
            Self::TemporaryNotCreated => "temporary_not_created",
            Self::OwnerNotKept => "owner_not_kept",
            Self::PermissionsNotKept => "permissions_not_kept",
            Self::AttributesNotKept => "attributes_not_kept",
            Self::RenameFailed => "rename_failed",
        }
    }
}

/// アクセス権のうち比べるビット（持ち主・グループ・ほかの人の読み書き実行）
const PERMISSION_BITS: u32 = 0o777;

/// 特殊ビット（setuid・setgid・sticky）
const SPECIAL_BITS: u32 = 0o7000;

/// 書く前に調べた結果から、書き方を決める。条件を順に調べ、最初に当たったもので決める（どれにも当たらなければ
/// 名前を替える）。新しいファイルは、一時フォルダの直下でも名前を替える（開いたまま待つプログラムがない）。
/// 調べられない・元のファイルに書けないときは、その場で書く（今と同じ動き。書けないわけがあれば、その場で書いたときの
/// エラーで知らせる）
#[must_use]
pub const fn choose(facts: &FileFacts) -> SaveMethod {
    let (links, mode, flags, write) = match facts.file {
        FileKind::NotInspected => return SaveMethod::InPlace(InPlaceReason::NotInspected),
        FileKind::Missing => return SaveMethod::Rename,
        FileKind::DanglingLink => return SaveMethod::InPlace(InPlaceReason::DanglingLink),
        FileKind::NotRegular => return SaveMethod::InPlace(InPlaceReason::NotRegular),
        FileKind::Regular {
            links,
            mode,
            flags,
            write,
        } => (links, mode, flags, write),
    };
    if matches!(write, WriteAccess::Denied) {
        SaveMethod::InPlace(InPlaceReason::NotWritable)
    } else if links > 1 {
        SaveMethod::InPlace(InPlaceReason::HardLinks)
    } else if mode & SPECIAL_BITS != 0 {
        SaveMethod::InPlace(InPlaceReason::SpecialBits)
    } else if flags != 0 {
        SaveMethod::InPlace(InPlaceReason::FileFlags)
    } else if matches!(facts.folder, FolderKind::TemporaryTop) {
        SaveMethod::InPlace(InPlaceReason::TemporaryFolder)
    } else {
        SaveMethod::Rename
    }
}

/// ファイルの持ち主・グループ・アクセス権（`stat` の `st_uid`・`st_gid`・`st_mode`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ownership {
    pub owner: u32,
    pub group: u32,
    /// 種類とアクセス権のビット（比べるのはアクセス権の下位 9 ビットだけ）
    pub mode: u32,
}

/// 持ち主・グループ・アクセス権を当てた一時ファイル（`prepared`。`fstat` で取り直したもの）が、元のファイル
/// （`original`）と同じか。違えば、その場で書くわけを返す（持ち主・グループの違いを先に見る）
///
/// # Errors
///
/// 持ち主かグループが違えば [`InPlaceReason::OwnerNotKept`]、アクセス権が違えば
/// [`InPlaceReason::PermissionsNotKept`]
pub const fn check_prepared(original: Ownership, prepared: Ownership) -> Result<(), InPlaceReason> {
    if original.owner != prepared.owner || original.group != prepared.group {
        Err(InPlaceReason::OwnerNotKept)
    } else if original.mode & PERMISSION_BITS != prepared.mode & PERMISSION_BITS {
        Err(InPlaceReason::PermissionsNotKept)
    } else {
        Ok(())
    }
}

/// 名前を替える保存の、どこで失敗したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedStep {
    /// 一時ファイルを作るとき（同じ名前があるときは、[`CREATE_RETRIES`] 回作り直したあと）
    CreateTemporary,
    /// 一時ファイルに中身を書く・ディスクまで書き切るとき
    WriteTemporary,
    /// 名前を替えるとき
    Rename,
}

/// 失敗したあとにすること（一時ファイルは、どちらでも裏のスレッドがその場で消す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// その場で書く保存に戻す
    InPlace(InPlaceReason),
    /// 保存を失敗にする（元のファイルは前のまま）
    Fail,
}

/// 一時ファイルを作るとき、同じ名前のファイルがもうあれば、通し番号を進めて作り直す回数
pub const CREATE_RETRIES: u32 = 3;

/// 名前を替える保存が `step` で `kind` のエラーになったら、その場で書く保存に戻すか、保存を失敗にするか。
///
/// - 一時ファイルを作れないのが、フォルダに書けない・名前が作れないなど、その場でなら書けうるわけなら戻す。
///   ディスクがいっぱいなど、その場でも途中で止まりうるわけなら失敗にする
/// - 一時ファイルに書けないときは戻さない（ディスクがいっぱい・入出力のエラーなど。その場で書くと、同じわけで
///   途中で止まり、元のファイルを書きかけにするおそれがある）
/// - 名前を替えられないのが、権限・マウントの場所・ファイルシステムをまたぐ・できない操作なら戻す
#[must_use]
pub const fn after_failure(step: FailedStep, kind: ErrorKind) -> AfterFailure {
    match (step, kind) {
        (
            FailedStep::CreateTemporary,
            ErrorKind::PermissionDenied
            | ErrorKind::ReadOnlyFilesystem
            | ErrorKind::InvalidFilename
            | ErrorKind::Unsupported
            | ErrorKind::AlreadyExists,
        ) => AfterFailure::InPlace(InPlaceReason::TemporaryNotCreated),
        (
            FailedStep::Rename,
            ErrorKind::PermissionDenied
            | ErrorKind::ResourceBusy
            | ErrorKind::CrossesDevices
            | ErrorKind::Unsupported,
        ) => AfterFailure::InPlace(InPlaceReason::RenameFailed),
        _ => AfterFailure::Fail,
    }
}

/// 拡張属性を一時ファイルに写せないときにどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeNeed {
    /// 守る（写せない・読めない・元のファイルにないのに一時ファイルから外せないなら、その場で書く）
    Required,
    /// 写してみる（写せなくても書く）
    BestEffort,
}

/// 守る拡張属性の名前。消えると利用者の手元で見える違いになるもの
const REQUIRED_ATTRIBUTES: &[&[u8]] = &[
    // Linux の ACL
    b"system.posix_acl_access",
    // NFS の ACL
    b"system.nfs4_acl",
    // SELinux の文脈
    b"security.selinux",
    // macOS の Finder のタグ
    b"com.apple.metadata:_kMDItemUserTags",
    // macOS の Finder の情報（色のラベル・種類など）
    b"com.apple.FinderInfo",
    // macOS のダウンロードの記録（消えると、Gatekeeper の確かめを通らなくなる）
    b"com.apple.quarantine",
    // macOS のリソースフォーク
    b"com.apple.ResourceFork",
];

/// 拡張属性 `name` を写せないとき、その場で書く保存に戻すか。守る名前のほか（`user.*`・ファイルのケーパビリティ・
/// OS だけが付けられるものなど）は、写せなくても書く
#[must_use]
pub fn attribute_need(name: &[u8]) -> AttributeNeed {
    if REQUIRED_ATTRIBUTES.contains(&name) {
        AttributeNeed::Required
    } else {
        AttributeNeed::BestEffort
    }
}

/// 保存の一時ファイルの番号（作ったプロセスの番号と、そのプロセスの中の通し番号）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemporaryId {
    pub process: u32,
    pub serial: u64,
}

/// ファイルの名前の長さの上限（バイト）
const NAME_MAX: usize = 255;

/// 一時ファイルの名前の、元の名前の前に付けるもの・番号の前に付けるもの・末尾
const NAME_HEAD: &[u8] = b".";
const ID_HEAD: &[u8] = b"zz-";
const NAME_TAIL: &[u8] = b".tmp";

/// 元のファイルの名前が `original` の保存の一時ファイルの名前。`.<元の名前>.zz-<プロセスの番号>-<通し番号>.tmp`
/// （頭の `.` で一覧に出さず、残ったときに何のファイルの中身かが分かる。`.tmp` は多くのツールが無視する）。
/// 255 バイトを超えるときは、元の名前を入れずに `.zz-<プロセスの番号>-<通し番号>.tmp` にする
#[must_use]
pub fn temporary_name(original: &OsStr, id: TemporaryId) -> OsString {
    let short = short_name(id);
    let original = original.as_bytes();
    let long_len = NAME_HEAD.len() + original.len() + short.len();
    if long_len > NAME_MAX {
        return OsString::from_vec(short);
    }
    let mut name = Vec::with_capacity(long_len);
    name.extend_from_slice(NAME_HEAD);
    name.extend_from_slice(original);
    name.extend_from_slice(&short);
    OsString::from_vec(name)
}

/// 元の名前を入れない一時ファイルの名前（`.zz-<プロセスの番号>-<通し番号>.tmp`）。元の名前を入れるときは、その
/// 間に入れる
fn short_name(id: TemporaryId) -> Vec<u8> {
    let mut name = Vec::new();
    name.extend_from_slice(NAME_HEAD);
    name.extend_from_slice(ID_HEAD);
    name.extend_from_slice(format!("{}-{}", id.process, id.serial).as_bytes());
    name.extend_from_slice(NAME_TAIL);
    name
}

/// 名前が保存の一時ファイルの形（[`temporary_name`] が作る形）なら、その番号。形でなければ（利用者のファイルの
/// 名前）`None`。番号は、`temporary_name` が書く形（`+` や 0 の頭のない 10 進）だけを読む
#[must_use]
pub fn parse_temporary_name(name: &OsStr) -> Option<TemporaryId> {
    let rest = name
        .as_bytes()
        .strip_prefix(NAME_HEAD)?
        .strip_suffix(NAME_TAIL)?;
    // 元の名前があれば `<元の名前>.zz-<番号>`、なければ `zz-<番号>`。元の名前にも `.zz-` が入りうるので、最後のもので切る
    let numbers = match rest.strip_prefix(ID_HEAD) {
        Some(numbers) if !numbers.contains(&b'.') => numbers,
        _ => {
            let at = rest
                .windows(ID_HEAD.len() + 1)
                .rposition(|window| window[0] == b'.' && &window[1..] == ID_HEAD)?;
            if at == 0 {
                return None;
            }
            &rest[at + 1 + ID_HEAD.len()..]
        }
    };
    let dash = numbers.iter().position(|&byte| byte == b'-')?;
    Some(TemporaryId {
        process: decimal(&numbers[..dash])?,
        serial: decimal(&numbers[dash + 1..])?,
    })
}

/// `+` や 0 の頭のない 10 進の数（`0` そのものは読む）
fn decimal<T: std::str::FromStr>(digits: &[u8]) -> Option<T> {
    let canonical = !digits.is_empty()
        && digits.iter().all(u8::is_ascii_digit)
        && (digits.len() == 1 || digits[0] != b'0');
    if !canonical {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// 裏のスレッドで書いている保存の状態。Shell は保存の結果の置き場（`WriteOutcome`）の中に `Mutex` で持ち、裏の
/// スレッドが移し、画面のスレッドが読む・手放す。
///
/// 手放す（[`Self::abandon`]）のと、その場で書き始める（[`Self::enter_in_place`]）・名前を替える
/// （[`Self::may_rename`]）のは、同じ `Mutex` の中で状態を見て移る。そのため、手放したあとに、裏のスレッドが名前を
/// 替える失敗からその場で書く保存へ移り、プロセスの終わりで書きかけを残す、ということが起きない
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum WritePhase {
    /// 書く先を調べている（元のファイルにも一時ファイルにも、まだ何も書いていない）
    #[default]
    Preparing,
    /// 一時ファイル（このパス）を作り、書いている・名前を替えている
    ViaTemporary(PathBuf),
    /// その場で書いている（元のファイルを空にした・書いている）
    InPlace,
    /// 終了のときに手放した。手放したときに一時ファイルがあれば、そのパス
    Abandoned { temporary: Option<PathBuf> },
}

/// 裏のスレッドが、次の手順へ進んでよいか
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proceed {
    /// 進む
    Go,
    /// 進まない（手放された）。一時ファイルがあれば消して終わる
    Stop,
}

/// 画面のスレッドが手放した結果
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Abandon {
    /// 手放した。一時ファイルがあれば、そのパス（セッションに書き、次の起動で消す）
    Abandoned { temporary: Option<PathBuf> },
    /// その場で書いているので手放せない（プロセスが終わると、書きかけが残りうる）
    InPlace,
}

impl WritePhase {
    /// 裏のスレッドが一時ファイル `temporary` を作った。手放されていたら `Stop`（作った一時ファイルを消して終わる）
    pub fn created(&mut self, temporary: PathBuf) -> Proceed {
        match self {
            Self::Preparing | Self::ViaTemporary(_) => {
                *self = Self::ViaTemporary(temporary);
                Proceed::Go
            }
            // その場で書き始めたあとに一時ファイルは作らない。作ったものは使わずに消す
            Self::InPlace | Self::Abandoned { .. } => Proceed::Stop,
        }
    }

    /// 裏のスレッドが、その場で書き始める（はじめからその場で書く・名前を替える保存から戻る）。手放されていたら
    /// `Stop`（その場で書かない。プロセスの終わりで書きかけを残さない）
    pub fn enter_in_place(&mut self) -> Proceed {
        match self {
            Self::Preparing | Self::ViaTemporary(_) | Self::InPlace => {
                *self = Self::InPlace;
                Proceed::Go
            }
            Self::Abandoned { .. } => Proceed::Stop,
        }
    }

    /// 裏のスレッドが、一時ファイルを元の名前へ替えてよいか。手放されていたら `Stop`（名前を替えない。セッションに
    /// 残した保存していない変更とディスクの中身を合わせる）。状態は変えない（名前を替える間は `Mutex` を放す。応答
    /// しないディスクで止まると、画面のスレッドも止まるため）
    pub const fn may_rename(&self) -> Proceed {
        match self {
            Self::ViaTemporary(_) => Proceed::Go,
            Self::Preparing | Self::InPlace | Self::Abandoned { .. } => Proceed::Stop,
        }
    }

    /// 画面のスレッドが、終了のときに手放す。その場で書いていれば手放せない。2 度目は、1 度目と同じ答え
    pub fn abandon(&mut self) -> Abandon {
        let temporary = match std::mem::take(self) {
            Self::Preparing => None,
            Self::ViaTemporary(temporary) => Some(temporary),
            Self::Abandoned { temporary } => temporary,
            Self::InPlace => {
                *self = Self::InPlace;
                return Abandon::InPlace;
            }
        };
        *self = Self::Abandoned {
            temporary: temporary.clone(),
        };
        Abandon::Abandoned { temporary }
    }
}

#[cfg(test)]
mod tests;
