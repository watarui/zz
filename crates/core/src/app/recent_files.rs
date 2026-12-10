//! 最近使ったファイルの一覧。
//!
//! 新しい順に並べ、同じファイルは 1 つだけ、数は上限（設定の `files.recent_limit`）まで。
//! フィールドを公開せず、[`RecentFiles::touch`] でしか足せないので、この 3 つは常に成り立つ。
//! 読み書き（どこにどう保存するか）は Shell が決める。

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFiles {
    /// 新しい順
    paths: Vec<PathBuf>,
    /// 覚えておく数
    limit: usize,
}

impl Default for RecentFiles {
    fn default() -> Self {
        Self::new(Self::DEFAULT_LIMIT)
    }
}

impl RecentFiles {
    /// 設定にないときに覚えておく数
    pub const DEFAULT_LIMIT: usize = 100;

    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            paths: Vec::new(),
            limit,
        }
    }

    /// 保存してあった並び（新しい順）から作る。重複や多すぎる分は捨てる
    #[must_use]
    pub fn from_saved(paths: impl IntoIterator<Item = PathBuf>, limit: usize) -> Self {
        let mut recent = Self::new(limit);
        for path in paths {
            if recent.paths.len() < limit && !recent.paths.contains(&path) {
                recent.paths.push(path);
            }
        }
        recent
    }

    /// 覚えておく数を変える（設定を読み直したとき）。減らしたら古いものから捨てる。並びが変わったら true
    pub fn set_limit(&mut self, limit: usize) -> bool {
        self.limit = limit;
        let before = self.paths.len();
        self.paths.truncate(limit);
        self.paths.len() != before
    }

    /// 使ったファイルを先頭に置く。並びが変わったら true（保存し直す合図）
    pub fn touch(&mut self, path: &Path) -> bool {
        if self.paths.first().is_some_and(|first| first == path) {
            return false;
        }
        self.paths.retain(|known| known != path);
        self.paths.insert(0, path.to_path_buf());
        self.paths.truncate(self.limit);
        true
    }

    /// まだ一覧になければ末尾に足す（開いたままのファイルを、順番を崩さずに載せる）。足したら true
    pub fn include(&mut self, path: &Path) -> bool {
        if self.paths.len() >= self.limit || self.paths.iter().any(|known| known == path) {
            return false;
        }
        self.paths.push(path.to_path_buf());
        true
    }

    /// `keep` が偽のパスを一覧から消す（順は保つ。機微なファイルを残さないため）。消したら true
    pub fn retain(&mut self, keep: impl Fn(&Path) -> bool) -> bool {
        let before = self.paths.len();
        self.paths.retain(|path| keep(path));
        self.paths.len() != before
    }

    /// 新しい順
    #[must_use]
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn touched_file_moves_to_front_without_duplicates() {
        let mut recent = RecentFiles::default();
        assert!(recent.touch(&path("/a")));
        assert!(recent.touch(&path("/b")));
        assert!(recent.touch(&path("/a")));
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
        // 先頭をもう一度使っても並びは変わらない
        assert!(!recent.touch(&path("/a")));
    }

    #[test]
    fn include_appends_missing_file_keeping_order() {
        let mut recent = RecentFiles::default();
        recent.touch(&path("/a"));
        assert!(recent.include(&path("/b")));
        assert!(!recent.include(&path("/a")));
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
    }

    #[test]
    fn drops_duplicates_from_saved_list() {
        let recent = RecentFiles::from_saved([path("/a"), path("/b"), path("/a")], 10);
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
        // 多すぎる分は古いもの（後ろ）から捨てる
        let recent = RecentFiles::from_saved([path("/a"), path("/b"), path("/c")], 2);
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
    }

    #[test]
    fn lowering_limit_drops_oldest() {
        let mut recent = RecentFiles::from_saved([path("/a"), path("/b"), path("/c")], 10);
        assert!(recent.set_limit(2));
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
        assert!(!recent.include(&path("/d")));
        assert!(!recent.set_limit(5));
    }

    #[test]
    fn retain_drops_paths_and_keeps_the_order() {
        let mut recent = RecentFiles::from_saved([path("/a"), path("/b.zzsecret"), path("/c")], 10);
        assert!(recent.retain(|known| known.extension().is_none_or(|ext| ext != "zzsecret")));
        assert_eq!(recent.paths(), [path("/a"), path("/c")]);
        // 消すものがなければ並びは変わらない
        assert!(!recent.retain(|_| true));
        assert_eq!(recent.paths(), [path("/a"), path("/c")]);
    }

    proptest! {
        /// 残ったものは元の並びの部分列で、`keep` が真のものだけ（偽のものは 1 つも残らない）
        #[test]
        fn retain_keeps_a_subsequence_of_kept_paths(names in prop::collection::vec(0u8..40, 0..60), dropped in 0u8..8) {
            let mut recent = RecentFiles::new(100);
            for name in &names {
                recent.touch(&path(&format!("/{name}")));
            }
            let before = recent.paths().to_vec();
            let keep = |known: &Path| !known.to_string_lossy().ends_with(&dropped.to_string());
            let changed = recent.retain(keep);
            let expected: Vec<PathBuf> = before.iter().filter(|known| keep(known)).cloned().collect();
            prop_assert_eq!(recent.paths(), expected.as_slice());
            prop_assert_eq!(changed, expected.len() != before.len());
        }

        /// どんな順で使っても、重複がなく、数は上限まで、最後に使ったものが先頭
        #[test]
        fn unique_within_limit_and_most_recent_first(names in prop::collection::vec(0u8..40, 1..100), limit in 1usize..30) {
            let mut recent = RecentFiles::new(limit);
            for name in &names {
                recent.touch(&path(&format!("/{name}")));
            }
            let paths = recent.paths();
            prop_assert!(paths.len() <= limit);
            let unique: std::collections::HashSet<_> = paths.iter().collect();
            prop_assert_eq!(unique.len(), paths.len());
            let last = names.last().map(|name| path(&format!("/{name}")));
            prop_assert_eq!(paths.first().cloned(), last);
            // 読み直しても同じ並びになる
            prop_assert_eq!(RecentFiles::from_saved(paths.to_vec(), limit), recent);
        }
    }
}
