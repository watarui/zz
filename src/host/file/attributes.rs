//! 名前を替える保存で、元のファイルの拡張属性（ACL・SELinux の文脈・Finder のタグなど）と、macOS の作成日を、
//! 保存の一時ファイルに当て直す（名前を替えると、ファイルは新しく作った一時ファイルになるので、当て直さないと消える）。
//!
//! 元のファイルの拡張属性はパスで読み、一時ファイルへは開いた記述子で書く。どの拡張属性を守るか（当てられなければ
//! その場で書くか）は Core（[`save_method::attribute_need`]）が名前で答える。`unsafe` を使わないので、OS を呼ぶのは
//! 標準ライブラリと `rustix` の安全な関数だけ

use std::fs::File;
use std::path::Path;

use rustix::io::Errno;
use zz_core::app::save_method::{self, AttributeNeed, InPlaceReason};

/// 元のファイル `original` の拡張属性を、一時ファイル `temporary` に写す。
///
/// 守る拡張属性（[`AttributeNeed::Required`]）は、読めない・当てられない・元のファイルにないのに一時ファイルにあって
/// 外せない（フォルダの既定の ACL などで付いた）なら、その場で書く（`Err`）。ほかは写せなくても書き、写せなかった数を
/// debug のログに書く。拡張属性のないファイルシステム（一覧が「できない操作」）では、守る拡張属性もないので何もしない
pub fn copy(original: &Path, temporary: &File) -> Result<(), InPlaceReason> {
    const NOT_KEPT: InPlaceReason = InPlaceReason::AttributesNotKept;
    let names = match read(
        || rustix::fs::listxattr_query(original),
        |list| rustix::fs::listxattr(original, list),
    ) {
        Ok(names) => names,
        Err(errno) if unsupported(errno) => return Ok(()),
        Err(_) => return Err(NOT_KEPT),
    };
    let mut skipped = 0_usize;
    for name in names_in(&names) {
        if copy_one(original, temporary, name).is_err() {
            match save_method::attribute_need(name) {
                AttributeNeed::Required => return Err(NOT_KEPT),
                AttributeNeed::BestEffort => skipped += 1,
            }
        }
    }
    let made = match read(
        || rustix::fs::flistxattr_query(temporary),
        |list| rustix::fs::flistxattr(temporary, list),
    ) {
        Ok(made) => made,
        Err(errno) if unsupported(errno) => Vec::new(),
        Err(_) => return Err(NOT_KEPT),
    };
    for name in names_in(&made) {
        let required = save_method::attribute_need(name) == AttributeNeed::Required;
        if required && !names_in(&names).any(|kept| kept == name) {
            rustix::fs::fremovexattr(temporary, name).map_err(|_| NOT_KEPT)?;
        }
    }
    if skipped > 0 {
        log::debug!("file.attributes_skipped count={skipped}");
    }
    Ok(())
}

/// 拡張属性 `name` を写す。一時ファイルが作ったときから同じ値を持っていれば当てない（SELinux の文脈など。当て直す
/// 権限がなくてもよい）
fn copy_one(original: &Path, temporary: &File, name: &[u8]) -> Result<(), Errno> {
    let value = read(
        || rustix::fs::getxattr_query(original, name),
        |value| rustix::fs::getxattr(original, name, value),
    )?;
    let made = read(
        || rustix::fs::fgetxattr_query(temporary, name),
        |value| rustix::fs::fgetxattr(temporary, name, value),
    );
    if made.is_ok_and(|made| made == value) {
        return Ok(());
    }
    rustix::fs::fsetxattr(temporary, name, &value, rustix::fs::XattrFlags::empty())
}

/// 拡張属性の一覧（`\0` で区切った名前の並び）の名前
fn names_in(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|&byte| byte == 0)
        .filter(|name| !name.is_empty())
}

/// 拡張属性のないファイルシステムのエラー（Linux の `EOPNOTSUPP`、macOS の `ENOTSUP`）
fn unsupported(errno: Errno) -> bool {
    errno == Errno::NOTSUP || errno == Errno::OPNOTSUPP
}

/// 大きさを尋ねて（`query`）から読む（`read`）。尋ねてから読むまでに大きくなったら（`ERANGE`）尋ね直す
fn read(
    query: impl Fn() -> Result<usize, Errno>,
    read: impl Fn(&mut Vec<u8>) -> Result<usize, Errno>,
) -> Result<Vec<u8>, Errno> {
    const ATTEMPTS: usize = 3;
    for _ in 0..ATTEMPTS {
        let size = query()?;
        if size == 0 {
            return Ok(Vec::new());
        }
        let mut buffer = vec![0; size];
        match read(&mut buffer) {
            Ok(len) => {
                buffer.truncate(len);
                return Ok(buffer);
            }
            Err(Errno::RANGE) => {}
            Err(errno) => return Err(errno),
        }
    }
    Err(Errno::RANGE)
}

/// macOS: 一時ファイル `temporary` の作成日を、元のファイル `original` のものにする。当てられなくても書く（debug の
/// ログに書く）。Linux には作成日を変える関数がないので、作成日は保存した時刻になる
#[cfg(target_os = "macos")]
pub fn keep_created(original: &Path, temporary: &File) {
    use std::os::macos::fs::FileTimesExt as _;
    let kept = std::fs::metadata(original)
        .and_then(|metadata| metadata.created())
        .and_then(|created| temporary.set_times(std::fs::FileTimes::new().set_created(created)));
    if let Err(error) = kept {
        log::debug!("file.created_not_kept kind={:?}", error.kind());
    }
}
