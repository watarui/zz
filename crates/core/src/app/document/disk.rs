//! ディスクの印（更新時刻と大きさ）と、保存の前に「ほかで書き換えられたか」を見る判定。
//!
//! 付帯情報（[`super::Document`]）は、ファイルを読んだとき・保存したときのディスクの印を覚えておく。保存の前に
//! Shell がディスクの今の印を取って渡し、覚えているものと違えば書かずに止める（Vim の
//! "WARNING: The file has been changed since reading it"）。印を取るのは Shell（`Host`）で、ここは比べるだけ。
//!
//! 中身（ハッシュ）は比べない（大きなファイルで保存が遅くなる。時刻と大きさで足りる）。そのため、時刻の細かさが
//! 粗いファイルシステムで、同じ時刻の中に同じ大きさで書き換えられると見落とす。

use std::time::SystemTime;

use crate::vim::Overwrite;

/// ある時点の、ディスクのファイルの印
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskStamp {
    /// 更新時刻
    pub modified: SystemTime,
    /// 大きさ（バイト）
    pub len: u64,
}

impl DiskStamp {
    /// 覚えている印 `known` のあとに、ほかで書き換えられたか（`now` はディスクの今の印）。
    /// 覚えていない（分からない）とき・今はファイルがない（消えた。保存すれば作り直す）ときは、書き換えられたとしない
    #[must_use]
    pub fn changed_since(known: Option<Self>, now: Option<Self>) -> bool {
        matches!((known, now), (Some(known), Some(now)) if known != now)
    }
}

/// 保存の前に、ほかで書き換えられていないかを確かめるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskCheck {
    /// 確かめて、書き換えられていたら書かない（保存・`:w`・`:wq`・`:wa`）
    Guard,
    /// 確かめずに上書きする（`!` を付けた `:w!` など・パレットの「保存（ほかの変更を上書き）」）
    Overwrite,
}

/// Vim の `!` は、読み取り専用と同じく、ほかの変更も押し切って書く（Vim の `:w!` と同じ）。
/// 読み取り専用だけを押し切る書き方はない（パレットの「保存（ほかの変更を上書き）」は、逆にほかの変更だけを押し切る）
impl From<Overwrite> for DiskCheck {
    fn from(overwrite: Overwrite) -> Self {
        match overwrite {
            Overwrite::Guarded => Self::Guard,
            Overwrite::Forced => Self::Overwrite,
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
        }
    }

    /// 時刻か大きさのどちらかが違えば、書き換えられた
    #[test]
    fn a_different_time_or_size_means_changed() {
        let read = stamp(10, 100);
        assert!(!DiskStamp::changed_since(Some(read), Some(read)));
        assert!(DiskStamp::changed_since(Some(read), Some(stamp(11, 100))));
        assert!(DiskStamp::changed_since(Some(read), Some(stamp(10, 101))));
        // 時刻が戻っても（ほかのアプリが元の時刻を付け直しても）、違えば書き換えられた
        assert!(DiskStamp::changed_since(Some(read), Some(stamp(9, 100))));
    }

    /// 覚えていない・ファイルがなくなったときは、書き換えられたとしない（保存すれば作り直す）
    #[test]
    fn unknown_or_missing_is_not_a_change() {
        assert!(!DiskStamp::changed_since(None, Some(stamp(10, 100))));
        assert!(!DiskStamp::changed_since(Some(stamp(10, 100)), None));
        assert!(!DiskStamp::changed_since(None, None));
    }

    #[test]
    fn the_bang_of_vim_also_overwrites_changes_made_elsewhere() {
        assert_eq!(DiskCheck::from(Overwrite::Guarded), DiskCheck::Guard);
        assert_eq!(DiskCheck::from(Overwrite::Forced), DiskCheck::Overwrite);
    }

    fn any_stamp() -> impl Strategy<Value = DiskStamp> {
        (0..4_000_000_000u64, 0..1_000_000_000u32, any::<u64>()).prop_map(
            |(seconds, nanos, len)| DiskStamp {
                modified: SystemTime::UNIX_EPOCH + Duration::new(seconds, nanos),
                len,
            },
        )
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
