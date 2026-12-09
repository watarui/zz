//! ディスクの印（更新時刻と大きさとファイルの番号）と、自分のファイルへの保存を押し切るか・通すかの型。
//!
//! 付帯情報（[`super::Document`]）は、ファイルを読んだとき・保存したときのディスクの印を覚えておく。Shell がディスクの
//! 今の印を取って渡し、覚えているものと違えば「ほかで書き換えられた」とする（比べるのは
//! [`super::Document::changed_elsewhere`] の 1 か所）。比べるのは 2 つの時:
//!
//! - 保存の前（[`super::Document::judge_save`]）: 書かずに止める（Vim の
//!   "WARNING: The file has been changed since reading it"）。
//! - タブに戻ったとき（[`super::DocumentEvent::Returned`]。タブを選んだ・ウインドウにフォーカスが戻った）:
//!   保存していない変更もやり直せる段もなければ読み直し、あれば知らせる（Vim の 'autoread' と W12）。
//!
//! 印を取るのは Shell（`Host`）で、ここは比べるだけ。
//!
//! 中身（ハッシュ）は比べない（大きなファイルで保存が遅くなる）。比べるのは時刻と大きさとファイルの番号（Unix の
//! inode）。時刻は粗い時計で進む（Linux の ext4 でも数ミリ秒の刻み）ので、同じ刻みの中に同じ大きさで書き換え
//! られると、時刻と大きさだけでは見落とす。一時ファイルに書いて名前を付け替えるもの（git checkout・多くの
//! エディタ）は番号が変わるので、同じ刻みでも拾える。その場で書き直すもの（zz の保存も）は番号が変わらず、同じ
//! 刻み・同じ大きさなら見落とす。逆に、中身が同じまま印だけ変わる（`touch`・同じ中身を書き直した）ものは
//! 書き換えたとみなし、タブに戻ったときは読み直してから同じだと分かる（[`super::Reading::Unchanged`]）。
//!
//! 分かっている限界: inode を保たないファイルシステム（`use_ino` なしの sshfs・rclone のような FUSE、Linux の
//! vfat・exFAT）では、書き換えていなくても inode だけが変わることがある。保存していない変更のないタブは、読み直して
//! 同じテキストだと分かるので黙って印を覚え直すが、変更のあるタブでは、ほかで書き換えられたと知らせて保存を止める
//! （`:w!` で押し切れる）。中身で確かめるには、読んだ・保存したときの中身（かハッシュ）を覚えておく必要があり、
//! 今はしない。
//!
//! 属性の変更時刻（ctime）は比べない: アクセス権を変えても進むので、zz のアクセス権のメニューや `chmod` だけで
//! 保存を止めてしまう（Vim もアクセス権の変更では保存を止めない）。時計の刻みは更新時刻と同じなので、同じ刻みの
//! 書き換えを拾う役にも立たない。

use std::time::SystemTime;

use crate::vim::Overwrite;

/// ある時点の、ディスクのファイルの印
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskStamp {
    /// 更新時刻
    pub modified: SystemTime,
    /// 大きさ（バイト）
    pub len: u64,
    /// ファイルの番号（Unix の inode）。`None` は分からない（番号を持たない Host）で、両方の印が `None` なら時刻と
    /// 大きさだけで比べる
    pub inode: Option<u64>,
}

impl DiskStamp {
    /// 覚えている印 `known` のあとに、ほかで書き換えられたか（`now` はディスクの今の印。時刻・大きさ・番号のどれかが
    /// 違えば書き換えられた）。
    /// 覚えていない（分からない）とき・今はファイルがない（消えた。保存すれば作り直す）ときは、書き換えられたとしない
    #[must_use]
    pub fn changed_since(known: Option<Self>, now: Option<Self>) -> bool {
        matches!((known, now), (Some(known), Some(now)) if known != now)
    }
}

/// 裏でディスクに尋ねる（タブに戻ったときに印を取る・読み直す）のを始めたときの付帯情報の世代
/// （[`super::Document::disk_ticket`]・[`super::DocumentEffect::ReadAgain`]）。結果が届いたときに今の世代と違えば
/// （[`super::Document::is_current`]）、その間に保存・読み直し・編集（文字コード・改行コードの変更も）があったので、
/// 結果は古い: 保存の前に取った印を保存のあとで比べると、保存した自分の書き込みをほかの書き換えと見誤る。読み直しが
/// 届くまでに打った文字を、読み直しで消してしまう。あとで読み直しを頼んでいても古い: 届く順は頼んだ順と限らず、
/// 先に頼んだ読み直しがあとで届くと、覚えている印を古いものに戻してしまう
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskTicket {
    /// テキストの世代（編集・読み直しで進む）
    pub(super) generation: u64,
    /// 保存した回数
    pub(super) saves: u64,
    /// 保存していない変更があるか（文字コード・改行コードを変えても、テキストの世代は進まない）
    pub(super) changes: super::Changes,
    /// 読み直しを頼んだ回数（[`super::DocumentEffect::ReadAgain`]）
    pub(super) reads: u64,
}

/// 自分のファイルへの保存で、何を押し切るか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveForce {
    /// 何も押し切らない（保存・`:w`・`:wq`・`:wa`）
    Guarded,
    /// 読んだあとにほかで書き換えられたことだけを押し切る（パレットの「保存（ほかの変更を上書き）」）。
    /// 読み取り専用は押し切らない（解くのは鍵のボタンなどで）
    OtherChanges,
    /// 読み取り専用も、ほかで書き換えられたことも押し切る（Vim の `!`: `:w!` `:wq!` `:wa!`。Vim と同じ）
    Forced,
}

/// Vim の `!` は、読み取り専用と同じく、ほかの変更も押し切って書く。読み取り専用だけを押し切る書き方はない
impl From<Overwrite> for SaveForce {
    fn from(overwrite: Overwrite) -> Self {
        match overwrite {
            Overwrite::Guarded => Self::Guarded,
            Overwrite::Forced => Self::Forced,
        }
    }
}

impl SaveForce {
    /// 読み取り専用を押し切るか（[`super::Document::judge_write`] に渡す形）
    #[must_use]
    pub const fn overwrite(self) -> Overwrite {
        match self {
            Self::Guarded | Self::OtherChanges => Overwrite::Guarded,
            Self::Forced => Overwrite::Forced,
        }
    }
}

/// 自分のファイルに保存するか（[`super::Document::judge_save`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveVerdict {
    /// 書く
    Write,
    /// 書く。読んだあとにほかで書き換えられたものを、押し切って上書きする（Shell がログに書く）
    WriteOverOtherChanges,
    /// 読み取り専用のタブなので書かない
    ReadOnly,
    /// 読んだあとにほかで書き換えられたので書かない
    ChangedElsewhere,
}

impl SaveVerdict {
    /// 書くか
    #[must_use]
    pub const fn writes(self) -> bool {
        matches!(self, Self::Write | Self::WriteOverOtherChanges)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use proptest::prelude::*;

    use super::*;

    fn stamp(seconds: u64, len: u64) -> DiskStamp {
        DiskStamp {
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            len,
            inode: Some(7),
        }
    }

    /// 時刻・大きさ・番号のどれかが違えば、書き換えられた
    #[test]
    fn a_different_time_size_or_inode_means_changed() {
        let read = stamp(10, 100);
        assert!(!DiskStamp::changed_since(Some(read), Some(read)));
        assert!(DiskStamp::changed_since(Some(read), Some(stamp(11, 100))));
        assert!(DiskStamp::changed_since(Some(read), Some(stamp(10, 101))));
        // 時刻が戻っても（ほかのアプリが元の時刻を付け直しても）、違えば書き換えられた
        assert!(DiskStamp::changed_since(Some(read), Some(stamp(9, 100))));
        // 同じ時計の刻みに、同じ大きさで、名前を付け替えて書いた
        let renamed = DiskStamp {
            inode: Some(8),
            ..read
        };
        assert!(DiskStamp::changed_since(Some(read), Some(renamed)));
    }

    /// 覚えていない・ファイルがなくなったときは、書き換えられたとしない（保存すれば作り直す）
    #[test]
    fn unknown_or_missing_is_not_a_change() {
        assert!(!DiskStamp::changed_since(None, Some(stamp(10, 100))));
        assert!(!DiskStamp::changed_since(Some(stamp(10, 100)), None));
        assert!(!DiskStamp::changed_since(None, None));
    }

    /// Vim の `!` は両方を押し切り、パレットの上書きは読み取り専用を押し切らない
    #[test]
    fn the_bang_of_vim_also_overwrites_changes_made_elsewhere() {
        assert_eq!(SaveForce::from(Overwrite::Guarded), SaveForce::Guarded);
        assert_eq!(SaveForce::from(Overwrite::Forced), SaveForce::Forced);
        assert_eq!(SaveForce::Guarded.overwrite(), Overwrite::Guarded);
        assert_eq!(SaveForce::OtherChanges.overwrite(), Overwrite::Guarded);
        assert_eq!(SaveForce::Forced.overwrite(), Overwrite::Forced);
    }

    fn any_stamp() -> impl Strategy<Value = DiskStamp> {
        (
            0..4_000_000_000u64,
            0..1_000_000_000u32,
            any::<u64>(),
            proptest::option::of(any::<u64>()),
        )
            .prop_map(|(seconds, nanos, len, inode)| DiskStamp {
                modified: SystemTime::UNIX_EPOCH + Duration::new(seconds, nanos),
                len,
                inode,
            })
    }

    proptest! {
        /// 両方あれば「違う」と同じ。どちらかがなければ書き換えられていない。向きによらない
        #[test]
        fn changed_means_both_known_and_different(
            known in proptest::option::of(any_stamp()),
            now in proptest::option::of(any_stamp()),
        ) {
            let expected = match (known, now) {
                (Some(known), Some(now)) => known != now,
                _ => false,
            };
            prop_assert_eq!(DiskStamp::changed_since(known, now), expected);
            prop_assert_eq!(DiskStamp::changed_since(now, known), expected);
            prop_assert!(!DiskStamp::changed_since(known, known));
        }
    }
}
