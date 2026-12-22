//! ディスクの印（更新時刻と大きさとファイルの番号）と、自分のファイルへの保存を押し切るか・通すかの型。
//!
//! 付帯情報（[`super::Document`]）は、ファイルを読んだとき・保存したときのディスクの印を覚えておく（新しいファイルを
//! 開いたときは「なかった」と覚える: [`KnownDisk`]）。Shell がディスクの今の印を取って渡し、覚えているものと違えば
//! 「ほかで書き換えられた」とする（比べ方は [`KnownDisk::changed_since`] の 1 か所）。比べるのは 2 つの時:
//!
//! - 書く直前（[`WriteIf`]。I/O ワーカーが確かめる）: 書かずに止める（Vim の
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

use crate::encoding::DecodedFile;
use crate::next::Overwrite;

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

/// 付帯情報が覚えている、ディスクのファイルの状態（読んだとき・保存したとき・開いたとき）。
///
/// 「開いたときにファイルがなかった（新しいファイル）」と「印を取れなかった」は、どちらも印がないが、扱いが違う。
/// 新しいファイルは、保存するまでにほかでファイルができていたら書き換えられたとし（Neovim の W13）、ステータス
/// バーに新しいファイルと出す。`Option<DiskStamp>` では 2 つを分けられないので enum にする
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownDisk {
    /// 読んだとき・保存したときの印
    Stamp(DiskStamp),
    /// 開いたときにファイルがなかった（新しいファイル。保存すればできる）
    Absent,
    /// 分からない（無題のタブ・印を取れなかった）。ほかで書き換えられたかを確かめない
    Unknown,
}

/// 読んだ・保存したあとに取った印から（取れなければ分からない）
impl From<Option<DiskStamp>> for KnownDisk {
    fn from(stamp: Option<DiskStamp>) -> Self {
        stamp.map_or(Self::Unknown, Self::Stamp)
    }
}

impl KnownDisk {
    /// 覚えている印（印でなければ `None`）
    #[must_use]
    pub const fn stamp(self) -> Option<DiskStamp> {
        match self {
            Self::Stamp(stamp) => Some(stamp),
            Self::Absent | Self::Unknown => None,
        }
    }

    /// 覚えている状態のあとに、ほかで書き換えられたか（`now` はディスクの今の印。ファイルがない・取れなければ
    /// `None`）。
    ///
    /// - 印を覚えていれば、時刻・大きさ・番号のどれかが違えば書き換えられた。今はファイルがない（消えた。保存すれば
    ///   作り直す）ときは、書き換えられたとしない
    /// - 開いたときにファイルがなかったなら、今はファイルがあれば（ほかで作られた）書き換えられた
    /// - 分からなければ、書き換えられたとしない
    #[must_use]
    pub fn changed_since(self, now: Option<DiskStamp>) -> bool {
        match (self, now) {
            (Self::Stamp(known), Some(now)) => known != now,
            (Self::Absent, Some(_)) => true,
            (Self::Stamp(_) | Self::Absent | Self::Unknown, None) | (Self::Unknown, Some(_)) => {
                false
            }
        }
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
    /// 保存を始めた回数と、保存した回数の和（書いている間に届いた結果も古い）
    pub(super) saves: u64,
    /// 保存していない変更があるか（文字コード・改行コードを変えても、テキストの世代は進まない）
    pub(super) changes: super::Changes,
    /// 読み直しを頼んだ回数（[`super::DocumentEffect::ReadAgain`] と、利用者が頼んだ読み込み
    /// [`super::DocumentEvent::ReadStarted`]）
    pub(super) reads: u64,
}

/// 裏のスレッドでしている、このタブのファイルの読み書き（[`super::Document::file_work`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileWork {
    /// 利用者が頼んで読んでいる（`:e!`・読み直す・文字コードを指定して開き直す）。読み終えるまで、テキストを変える
    /// 編集と保存を止める
    Reading,
    /// 保存のために書いている。書き終えたら保存済みにする
    Writing,
}

/// 利用者が頼んだ読み込み（[`super::DocumentEvent::ReadStarted`]）の番号。読んだものが届いたときに今の番号と違えば
/// （[`super::Document::read_ticket`]）、あとでもう 1 度頼んだので、届いたものは古い
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadTicket(pub(super) u64);

/// 日本語入力の変換の途中に届いた、外の変更を確かめた結果（タブに戻ったときに取ったディスクの印か、ほかで書き換え
/// られたので読み直した中身）。変換中の文字は、まだ付帯情報にも履歴にも入っていないので、Shell は当てずに 1 つだけ
/// 預かる（当てると、変換中の文字と入れ替わる）。
///
/// 変換が終わったら、今届いたものとして世代（[`DiskTicket`]）で決め直す。変換を取り消したなら世代はそのままなので
/// 当てる。確定したなら、打った文字の編集で世代が進んでいるので捨てる: 覚えている印は古いままなので、ほかで書き換え
/// られた扱いが続く（保存は書く直前の確かめで止まり、次にタブに戻ったときに知らせる）。捨てずに預かるのは、取り消した
/// あとの保存が、ほかで書き換えられたとして止まらないようにするため
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueuedExternalChange {
    /// タブに戻ったときに取ったディスクの印（ファイルがない・取れなければ `None`）。付帯情報にはまだ渡していない
    /// （[`super::DocumentEvent::Returned`]）
    Stamp {
        disk: Option<DiskStamp>,
        ticket: DiskTicket,
    },
    /// ほかで書き換えられたので読み直した中身（[`super::DocumentEffect::ReadAgain`]。`disk` は読む前の印、`ticket` は
    /// 読み直しを頼んだときの世代）
    ReadAgain {
        file: DecodedFile,
        disk: DiskStamp,
        ticket: DiskTicket,
    },
}

impl QueuedExternalChange {
    /// 預かっている結果に、あとに届いた結果 `later` を重ねる: あとに届いたほうを預かる。ただし、読み直した中身は、
    /// あとに届いた印が読み直しを頼んだときの印のあとの書き換えを示さなければ（同じ印・ファイルがない）残す。読み直しは
    /// その印への応じ方なので、印に替えると、付帯情報は同じ印にはもう読み直しを頼んだとして応じ直さず、読み直しが消える
    #[must_use]
    pub fn merged(self, later: Self) -> Self {
        match (self, later) {
            (Self::ReadAgain { file, disk, ticket }, Self::Stamp { disk: now, .. })
                if !KnownDisk::Stamp(disk).changed_since(now) =>
            {
                Self::ReadAgain { file, disk, ticket }
            }
            (_, later) => later,
        }
    }
}

/// 自分のファイルへの保存で、何を押し切るか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveForce {
    /// 何も押し切らない（保存・`:w`・`:wq`・`:wa`）
    Unforced,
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
            Overwrite::Unforced => Self::Unforced,
            Overwrite::Forced => Self::Forced,
        }
    }
}

impl SaveForce {
    /// 読み取り専用を押し切るか（[`super::Document::judge_write`] に渡す形）
    #[must_use]
    pub const fn overwrite(self) -> Overwrite {
        match self {
            Self::Unforced | Self::OtherChanges => Overwrite::Unforced,
            Self::Forced => Overwrite::Forced,
        }
    }

    /// 読んだあとにほかで書き換えられていたら止めるか（[`super::Document::write_if`]）
    #[must_use]
    pub const fn stops_for_other_changes(self) -> bool {
        matches!(self, Self::Unforced)
    }
}

/// 自分のファイルに保存するか（[`super::Document::judge_save`]。ディスクを見ずに決まる。ほかで書き換えられたかは、
/// 書く仕事が書く直前に確かめる: [`WriteIf`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveVerdict {
    /// 書く（書く仕事が、書く直前に書いてよい条件を確かめる）
    Write,
    /// 読み取り専用のタブなので書かない
    ReadOnly,
    /// 利用者が頼んだ読み込みの途中なので書かない（読み終えてから保存し直す。[`FileWork::Reading`]）
    Reading,
    /// 書いている途中なので、書き終えてから保存の段取りをはじめからする（Shell が依頼を預かる。書き終えるまで、
    /// ディスクの印は自分の書き込みで変わっていくので、今は判定しない。[`FileWork::Writing`]）
    AfterWriting,
}

impl SaveVerdict {
    /// 書くか
    #[must_use]
    pub const fn writes(self) -> bool {
        matches!(self, Self::Write)
    }
}

/// 書く仕事に添える、書いてよい条件。I/O ワーカーが、書く直前に取ったディスクの印で確かめ（[`Self::check`]）、
/// 合わなければ書かずにわけを返す。画面の側で尋ねた結果だけで決めないのは、尋ねてから書くまでの間のほかの書き換えを
/// 見落とさないため
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteIf {
    /// 覚えているディスクの状態のまま（読んだあと・保存したあとに、ほかで書き換えられていない）なら書く。このタブの
    /// ファイルへの保存（保存・`:w`・`:wq`・`:wa`）
    Unchanged(KnownDisk),
    /// 書く先に何もなければ書く。別の名前への `:sav` `:w ファイル`（Neovim の E13）
    Vacant,
    /// いつでも書く（`!`・パレットの「保存（ほかの変更を上書き）」・保存先のダイアログで選んだ名前）
    Always,
}

impl WriteIf {
    /// 別の名前への `:sav` `:w ファイル` の条件: `!` があればいつでも、なければ書く先に何もなければ書く
    #[must_use]
    pub const fn vacant_unless_forced(overwrite: Overwrite) -> Self {
        match overwrite {
            Overwrite::Unforced => Self::Vacant,
            Overwrite::Forced => Self::Always,
        }
    }
}

/// 書く直前に確かめて、書かなかったわけ（[`WriteIf::check`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotWritten {
    /// 覚えている状態のあとに、ほかで書き換えられた（新しいファイルなら、ほかで作られた）
    ChangedElsewhere,
    /// 書く先にもう何かある
    Exists,
}

impl WriteIf {
    /// 書く直前のディスクの印 `now`（書く先に何もない・調べられなければ `None`）で、書いてよいか。
    ///
    /// 覚えている状態との比べ方は [`KnownDisk::changed_since`] と同じ（今はファイルがない・覚えている状態が
    /// 分からないなら、書く）。書く先にあるものがフォルダでも印はあるので、[`Self::Vacant`] は書かない
    ///
    /// # Errors
    ///
    /// 条件に合わなければ、書かなかったわけ
    pub fn check(self, now: Option<DiskStamp>) -> Result<(), NotWritten> {
        match self {
            Self::Unchanged(known) if known.changed_since(now) => Err(NotWritten::ChangedElsewhere),
            Self::Vacant if now.is_some() => Err(NotWritten::Exists),
            Self::Unchanged(_) | Self::Vacant | Self::Always => Ok(()),
        }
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
        let read = KnownDisk::Stamp(stamp(10, 100));
        assert!(!read.changed_since(Some(stamp(10, 100))));
        assert!(read.changed_since(Some(stamp(11, 100))));
        assert!(read.changed_since(Some(stamp(10, 101))));
        // 時刻が戻っても（ほかのアプリが元の時刻を付け直しても）、違えば書き換えられた
        assert!(read.changed_since(Some(stamp(9, 100))));
        // 同じ時計の刻みに、同じ大きさで、名前を付け替えて書いた
        let renamed = DiskStamp {
            inode: Some(8),
            ..stamp(10, 100)
        };
        assert!(read.changed_since(Some(renamed)));
    }

    /// 分からない・ファイルがなくなったときは、書き換えられたとしない（保存すれば作り直す）
    #[test]
    fn unknown_or_missing_is_not_a_change() {
        assert!(!KnownDisk::Unknown.changed_since(Some(stamp(10, 100))));
        assert!(!KnownDisk::Stamp(stamp(10, 100)).changed_since(None));
        assert!(!KnownDisk::Unknown.changed_since(None));
    }

    /// 開いたときになかったファイルが、今はある（ほかで作られた）なら書き換えられた。まだなければ書き換えられていない
    #[test]
    fn a_file_made_elsewhere_after_opening_a_new_file_is_a_change() {
        assert!(KnownDisk::Absent.changed_since(Some(stamp(10, 0))));
        assert!(!KnownDisk::Absent.changed_since(None));
    }

    /// Vim の `!` は両方を押し切り、パレットの上書きは読み取り専用を押し切らない
    #[test]
    fn the_bang_of_vim_also_overwrites_changes_made_elsewhere() {
        assert_eq!(SaveForce::from(Overwrite::Unforced), SaveForce::Unforced);
        assert_eq!(SaveForce::from(Overwrite::Forced), SaveForce::Forced);
        assert_eq!(SaveForce::Unforced.overwrite(), Overwrite::Unforced);
        assert_eq!(SaveForce::OtherChanges.overwrite(), Overwrite::Unforced);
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
        /// 印を覚えていれば、今の印があって違うときだけ書き換えられた。向きによらない。同じ印なら書き換えられていない
        #[test]
        fn changed_means_both_known_and_different(
            known in proptest::option::of(any_stamp()),
            now in proptest::option::of(any_stamp()),
        ) {
            let expected = match (known, now) {
                (Some(known), Some(now)) => known != now,
                _ => false,
            };
            prop_assert_eq!(KnownDisk::from(known).changed_since(now), expected);
            prop_assert_eq!(KnownDisk::from(now).changed_since(known), expected);
            prop_assert!(!KnownDisk::from(known).changed_since(known));
        }

        /// 開いたときになかったなら、今の印があるときだけ書き換えられた
        #[test]
        fn absent_is_changed_exactly_when_a_file_is_there(now in proptest::option::of(any_stamp())) {
            prop_assert_eq!(KnownDisk::Absent.changed_since(now), now.is_some());
        }

        /// 覚えている印のままでなければ、ほかで書き換えられたものを上書きしない: 書くと答えたなら、今の印は
        /// 覚えている印と同じか、今はファイルがない（消えた。書けば作り直す）
        #[test]
        fn unchanged_never_writes_over_a_different_stamp(
            known in any_stamp(),
            now in proptest::option::of(any_stamp()),
        ) {
            let checked = WriteIf::Unchanged(KnownDisk::Stamp(known)).check(now);
            if checked.is_ok() {
                prop_assert!(now.is_none_or(|now| now == known));
            } else {
                prop_assert_eq!(checked, Err(NotWritten::ChangedElsewhere));
            }
            prop_assert_eq!(checked.is_ok(), now.is_none_or(|now| now == known));
        }

        /// 覚えている状態のままなら書くかは、ほかで書き換えられたかの判定（[`KnownDisk::changed_since`]）の
        /// ちょうど逆
        #[test]
        fn unchanged_writes_exactly_when_not_changed_since(
            known in prop_oneof![
                any_stamp().prop_map(KnownDisk::Stamp),
                Just(KnownDisk::Absent),
                Just(KnownDisk::Unknown),
            ],
            now in proptest::option::of(any_stamp()),
        ) {
            prop_assert_eq!(
                WriteIf::Unchanged(known).check(now).is_ok(),
                !known.changed_since(now)
            );
        }

        /// 何もなければ書く、は書く先に何かあれば（印が取れれば）決して書かない
        #[test]
        fn vacant_never_writes_over_something(now in proptest::option::of(any_stamp())) {
            let expected = match now {
                Some(_) => Err(NotWritten::Exists),
                None => Ok(()),
            };
            prop_assert_eq!(WriteIf::Vacant.check(now), expected);
        }

        /// いつでも書く、はどんな印でも書く
        #[test]
        fn always_writes(now in proptest::option::of(any_stamp())) {
            prop_assert_eq!(WriteIf::Always.check(now), Ok(()));
        }
    }

    /// 覚えている印と同じなら書き、違えば書かない。今はファイルがない（消えた）なら書いて作り直す
    #[test]
    fn unchanged_writes_over_the_same_stamp_or_a_missing_file() {
        let read = WriteIf::Unchanged(KnownDisk::Stamp(stamp(10, 100)));
        assert_eq!(read.check(Some(stamp(10, 100))), Ok(()));
        assert_eq!(
            read.check(Some(stamp(11, 100))),
            Err(NotWritten::ChangedElsewhere)
        );
        assert_eq!(read.check(None), Ok(()));
    }

    /// 新しいファイルのタブは、ほかでファイルが作られていたら書かない（Neovim の W13）
    #[test]
    fn a_new_file_is_not_written_over_a_file_made_elsewhere() {
        let new_file = WriteIf::Unchanged(KnownDisk::Absent);
        assert_eq!(new_file.check(None), Ok(()));
        assert_eq!(
            new_file.check(Some(stamp(10, 0))),
            Err(NotWritten::ChangedElsewhere)
        );
    }

    /// 覚えている状態が分からなければ（印を取れなかった）、確かめずに書く
    #[test]
    fn an_unknown_disk_is_written_without_checking() {
        let unknown = WriteIf::Unchanged(KnownDisk::Unknown);
        assert_eq!(unknown.check(Some(stamp(10, 100))), Ok(()));
        assert_eq!(unknown.check(None), Ok(()));
    }

    /// 別の名前への保存は、何もなければ書き、何かあれば書かない
    #[test]
    fn vacant_writes_only_where_nothing_is() {
        assert_eq!(WriteIf::Vacant.check(None), Ok(()));
        assert_eq!(
            WriteIf::Vacant.check(Some(stamp(10, 100))),
            Err(NotWritten::Exists)
        );
    }

    /// 尋ね始めたときの世代（中身は使わない）
    fn ticket() -> DiskTicket {
        super::super::Document::untitled().disk_ticket()
    }

    /// 預かったタブに戻ったときの印
    fn queued_stamp(disk: Option<DiskStamp>) -> QueuedExternalChange {
        QueuedExternalChange::Stamp {
            disk,
            ticket: ticket(),
        }
    }

    /// 印 `disk` の書き換えを読み直した、預かった中身
    fn queued_read(disk: DiskStamp) -> QueuedExternalChange {
        QueuedExternalChange::ReadAgain {
            file: DecodedFile::empty(),
            disk,
            ticket: ticket(),
        }
    }

    /// 変換の途中に 2 度戻ったら、あとの印を預かる
    #[test]
    fn a_later_stamp_replaces_a_queued_stamp() {
        let first = queued_stamp(Some(stamp(10, 100)));
        let later = queued_stamp(Some(stamp(11, 100)));
        assert_eq!(first.merged(later.clone()), later);
    }

    /// 預かった印のあとに読み直した中身が届いたら、読み直した中身を預かる
    #[test]
    fn a_read_replaces_a_queued_stamp() {
        let read = queued_read(stamp(10, 100));
        assert_eq!(
            queued_stamp(Some(stamp(10, 100))).merged(read.clone()),
            read
        );
    }

    /// 読み直した中身を預かっている間に、そのあとのまた別の書き換えの印が届いたら、その印を預かる（取り消したら、新しい
    /// 書き換えを読み直す）
    #[test]
    fn a_stamp_of_a_later_change_replaces_a_queued_read() {
        let later = queued_stamp(Some(stamp(11, 100)));
        assert_eq!(queued_read(stamp(10, 100)).merged(later.clone()), later);
    }

    /// 読み直した中身を預かっている間に、同じ書き換えの印か、ファイルがない印が届いても、読み直した中身を残す
    #[test]
    fn the_same_stamp_or_no_file_keeps_a_queued_read() {
        let read = queued_read(stamp(10, 100));
        assert_eq!(
            read.clone().merged(queued_stamp(Some(stamp(10, 100)))),
            read
        );
        assert_eq!(read.clone().merged(queued_stamp(None)), read);
    }
}
