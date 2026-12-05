//! 閉じたタブの一覧（開き直すために覚えておく）。
//!
//! 閉じた順に積み、同じファイルは 1 つだけ（新しいほう）、数は [`ClosedTabs::LIMIT`] まで。
//! フィールドを公開せず、[`ClosedTabs::push`] でしか足せないので、この 3 つは常に成り立つ。
//! 覚えるのは動いている間だけ（どこにも保存しない）。何を積むか（ファイルのあるタブだけ）は Shell が決める。

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClosedTabs {
    /// 閉じた順（古いものが先。最後がいちばん新しい）
    paths: Vec<PathBuf>,
}

impl ClosedTabs {
    /// 覚えておく数
    pub const LIMIT: usize = 20;

    /// 閉じたタブのファイルを積む。同じファイルを前に積んでいたら、古いほうを消す。
    /// 上限を超えたら、いちばん古いものから捨てる
    pub fn push(&mut self, path: &Path) {
        self.paths.retain(|known| known != path);
        self.paths.push(path.to_path_buf());
        let excess = self.paths.len().saturating_sub(Self::LIMIT);
        self.paths.drain(..excess);
    }

    /// いちばん新しく閉じたファイルを取り出す。いま開いているもの（`is_open`）は飛ばして捨て、次を見る。
    /// 開き直すものがなければ `None`
    pub fn pop_unopened(&mut self, is_open: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        while let Some(path) = self.paths.pop() {
            if !is_open(&path) {
                return Some(path);
            }
        }
        None
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    /// 開いているものがないとして、取り出せるだけ取り出す（新しい順）
    fn drain(closed: &mut ClosedTabs) -> Vec<PathBuf> {
        std::iter::from_fn(|| closed.pop_unopened(|_| false)).collect()
    }

    #[test]
    fn the_last_closed_tab_comes_out_first() {
        let mut closed = ClosedTabs::default();
        closed.push(&path("/a"));
        closed.push(&path("/b"));
        assert_eq!(closed.pop_unopened(|_| false), Some(path("/b")));
        assert_eq!(closed.pop_unopened(|_| false), Some(path("/a")));
        assert_eq!(closed.pop_unopened(|_| false), None);
    }

    #[test]
    fn closing_the_same_file_twice_keeps_only_the_newer_one() {
        let mut closed = ClosedTabs::default();
        closed.push(&path("/a"));
        closed.push(&path("/b"));
        closed.push(&path("/a"));
        assert_eq!(drain(&mut closed), [path("/a"), path("/b")]);
    }

    #[test]
    fn open_files_are_skipped_and_dropped() {
        let mut closed = ClosedTabs::default();
        closed.push(&path("/a"));
        closed.push(&path("/b"));
        closed.push(&path("/c"));
        let open = |candidate: &Path| candidate != path("/a");
        assert_eq!(closed.pop_unopened(open), Some(path("/a")));
        // 飛ばしたものは残らない
        assert!(closed.is_empty());
    }

    #[test]
    fn nothing_comes_out_when_everything_is_open() {
        let mut closed = ClosedTabs::default();
        closed.push(&path("/a"));
        assert_eq!(closed.pop_unopened(|_| true), None);
        assert!(closed.is_empty());
    }

    #[test]
    fn the_oldest_is_dropped_beyond_the_limit() {
        let mut closed = ClosedTabs::default();
        for index in 0..=ClosedTabs::LIMIT {
            closed.push(&path(&format!("/{index}")));
        }
        assert_eq!(closed.len(), ClosedTabs::LIMIT);
        let all = drain(&mut closed);
        assert_eq!(all.first(), Some(&path(&format!("/{}", ClosedTabs::LIMIT))));
        assert_eq!(all.last(), Some(&path("/1")));
    }

    proptest! {
        /// どんな順で閉じても、数は上限まで、同じファイルは 1 つ、最後に閉じたものが最初に出て、
        /// 出てくる順は「最後に閉じた時」の新しい順
        #[test]
        fn unique_within_limit_and_newest_first(names in prop::collection::vec(0u8..40, 1..100)) {
            let mut closed = ClosedTabs::default();
            for name in &names {
                closed.push(&path(&format!("/{name}")));
                prop_assert!(closed.len() <= ClosedTabs::LIMIT);
            }
            let all = drain(&mut closed);
            let unique: std::collections::HashSet<_> = all.iter().collect();
            prop_assert_eq!(unique.len(), all.len());
            // 素朴な作り方（後ろから見て、初めて出たものを上限まで）と同じ
            let mut expected: Vec<PathBuf> = Vec::new();
            for name in names.iter().rev() {
                let candidate = path(&format!("/{name}"));
                if !expected.contains(&candidate) {
                    expected.push(candidate);
                }
            }
            expected.truncate(ClosedTabs::LIMIT);
            prop_assert_eq!(all, expected);
        }

        /// 開いているものは出ない。出るのは、開いていないもののうちいちばん新しく閉じたもの
        #[test]
        fn open_files_never_come_out(
            names in prop::collection::vec(0u8..40, 0..60),
            open in prop::collection::hash_set(0u8..40, 0..40),
        ) {
            let mut closed = ClosedTabs::default();
            for name in &names {
                closed.push(&path(&format!("/{name}")));
            }
            let is_open =
                |candidate: &Path| open.iter().any(|name| candidate == path(&format!("/{name}")));
            let mut all = closed.clone();
            let expected = drain(&mut all).into_iter().find(|candidate| !is_open(candidate));
            let popped = closed.pop_unopened(is_open);
            prop_assert!(popped.as_deref().is_none_or(|popped| !is_open(popped)));
            prop_assert_eq!(popped, expected);
        }
    }
}
