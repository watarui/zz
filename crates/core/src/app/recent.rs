//! 最近使ったファイルの一覧。
//!
//! 新しい順に並べ、同じファイルは 1 つだけ、数は [`Recent::LIMIT`] まで。
//! フィールドを公開せず、[`Recent::touch`] でしか足せないので、この 3 つは常に成り立つ。
//! 読み書き（どこにどう保存するか）は Shell が決める。

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Recent {
    /// 新しい順
    paths: Vec<PathBuf>,
}

impl Recent {
    /// 覚えておく数
    pub const LIMIT: usize = 20;

    /// 保存してあった並び（新しい順）から作る。重複や多すぎる分は捨てる
    #[must_use]
    pub fn from_saved(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut recent = Self::default();
        for path in paths {
            if recent.paths.len() < Self::LIMIT && !recent.paths.contains(&path) {
                recent.paths.push(path);
            }
        }
        recent
    }

    /// 使ったファイルを先頭に置く。並びが変わったら true（保存し直す合図）
    pub fn touch(&mut self, path: &Path) -> bool {
        if self.paths.first().is_some_and(|first| first == path) {
            return false;
        }
        self.paths.retain(|known| known != path);
        self.paths.insert(0, path.to_path_buf());
        self.paths.truncate(Self::LIMIT);
        true
    }

    /// まだ一覧になければ末尾に足す（開いたままのファイルを、順番を崩さずに載せる）。足したら true
    pub fn include(&mut self, path: &Path) -> bool {
        if self.paths.len() >= Self::LIMIT || self.paths.iter().any(|known| known == path) {
            return false;
        }
        self.paths.push(path.to_path_buf());
        true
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
    fn 使ったファイルは先頭に来て重複しない() {
        let mut recent = Recent::default();
        assert!(recent.touch(&path("/a")));
        assert!(recent.touch(&path("/b")));
        assert!(recent.touch(&path("/a")));
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
        // 先頭をもう一度使っても並びは変わらない
        assert!(!recent.touch(&path("/a")));
    }

    #[test]
    fn 載っていないファイルは末尾に足し順番は崩さない() {
        let mut recent = Recent::default();
        recent.touch(&path("/a"));
        assert!(recent.include(&path("/b")));
        assert!(!recent.include(&path("/a")));
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
    }

    #[test]
    fn 保存してあった並びの重複は捨てる() {
        let recent = Recent::from_saved([path("/a"), path("/b"), path("/a")]);
        assert_eq!(recent.paths(), [path("/a"), path("/b")]);
    }

    proptest! {
        /// どんな順で使っても、重複がなく、数は上限まで、最後に使ったものが先頭
        #[test]
        fn 重複がなく上限を超えず最後に使ったものが先頭(names in prop::collection::vec(0u8..40, 1..100)) {
            let mut recent = Recent::default();
            for name in &names {
                recent.touch(&path(&format!("/{name}")));
            }
            let paths = recent.paths();
            prop_assert!(paths.len() <= Recent::LIMIT);
            let unique: std::collections::HashSet<_> = paths.iter().collect();
            prop_assert_eq!(unique.len(), paths.len());
            let last = names.last().map(|name| path(&format!("/{name}")));
            prop_assert_eq!(paths.first().cloned(), last);
            // 読み直しても同じ並びになる
            prop_assert_eq!(Recent::from_saved(paths.to_vec()), recent);
        }
    }
}
