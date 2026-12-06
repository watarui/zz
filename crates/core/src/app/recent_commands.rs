//! コマンドパレットで最近使ったコマンド（コマンドの表の ID）。
//!
//! 新しい順に並べ、同じ ID は 1 つだけ、数は [`RecentCommands::LIMIT`] まで。フィールドを公開せず、
//! [`RecentCommands::ran`] でしか足せないので、この 3 つは常に成り立つ。
//! パレットは、入力が空なら最近使ったものを上に並べ、入力があれば点数が同じときだけ上にする
//! （[`crate::search::fuzzy::rank`] の `preferred` に [`RecentCommands::order`] を渡す）。
//! 読み書き（どこにどう保存するか）は Shell が決める。

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentCommands {
    /// 新しい順
    ids: Vec<String>,
}

impl RecentCommands {
    /// 覚えておく数（パレットを開いたときに上に並べる数）
    pub const LIMIT: usize = 10;

    /// 保存してあった並び（新しい順）から作る。重複や多すぎる分は捨てる
    #[must_use]
    pub fn from_saved(ids: impl IntoIterator<Item = String>) -> Self {
        let mut recent = Self::default();
        for id in ids {
            if recent.ids.len() < Self::LIMIT && !recent.ids.contains(&id) {
                recent.ids.push(id);
            }
        }
        recent
    }

    /// パレットから実行したコマンドを先頭に置く。並びが変わったら true（保存し直す合図）
    pub fn ran(&mut self, id: &str) -> bool {
        if self.ids.first().is_some_and(|first| first == id) {
            return false;
        }
        self.ids.retain(|known| known != id);
        self.ids.insert(0, id.to_string());
        self.ids.truncate(Self::LIMIT);
        true
    }

    /// 新しい順
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// パレットの項目（項目ごとの ID。表にない項目は `None`）のうち、最近使ったものの番号を新しい順に
    #[must_use]
    pub fn order<'a>(&self, ids: impl IntoIterator<Item = Option<&'a str>>) -> Vec<usize> {
        let mut used: Vec<(usize, usize)> = ids
            .into_iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let newness = self
                    .ids
                    .iter()
                    .position(|known| Some(known.as_str()) == id)?;
                Some((newness, index))
            })
            .collect();
        used.sort_unstable();
        used.into_iter().map(|(_, index)| index).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_last_command_run_comes_first_without_duplicates() {
        let mut recent = RecentCommands::default();
        assert!(recent.ran("tab.close"));
        assert!(recent.ran("tab_bar.cycle_style"));
        assert!(recent.ran("tab.close"));
        assert_eq!(recent.ids(), ["tab.close", "tab_bar.cycle_style"]);
        // 先頭をもう一度実行しても並びは変わらない（保存し直さない）
        assert!(!recent.ran("tab.close"));
    }

    #[test]
    fn keeps_only_the_newest_ten() {
        let mut recent = RecentCommands::default();
        for n in 0..12 {
            recent.ran(&format!("test.command_{n}"));
        }
        assert_eq!(recent.ids().len(), RecentCommands::LIMIT);
        assert_eq!(
            recent.ids().first().map(String::as_str),
            Some("test.command_11")
        );
        assert_eq!(
            recent.ids().last().map(String::as_str),
            Some("test.command_2")
        );
    }

    #[test]
    fn drops_duplicates_and_extras_from_the_saved_list() {
        let saved = ["a.x", "b.y", "a.x"].map(String::from);
        assert_eq!(RecentCommands::from_saved(saved).ids(), ["a.x", "b.y"]);
        let many = (0..20).map(|n| format!("test.command_{n}"));
        assert_eq!(
            RecentCommands::from_saved(many).ids().len(),
            RecentCommands::LIMIT
        );
    }

    /// 項目の番号を新しい順に返す。ID のない項目と、使っていない項目は返さない
    #[test]
    fn order_lists_used_entries_newest_first() {
        let recent = RecentCommands::from_saved(["tab.close", "zz.open_log"].map(String::from));
        let entries = [
            Some("zz.open_log"),
            None,
            Some("workspace.new_tab"),
            Some("tab.close"),
        ];
        assert_eq!(recent.order(entries), [3, 0]);
        assert_eq!(RecentCommands::default().order(entries), [] as [usize; 0]);
    }

    proptest! {
        /// どんな順で実行しても、重複がなく、数は上限まで、最後に実行したものが先頭。読み直しても同じ
        #[test]
        fn unique_within_limit_and_newest_first(names in prop::collection::vec(0u8..30, 1..60)) {
            let mut recent = RecentCommands::default();
            for name in &names {
                recent.ran(&format!("test.command_{name}"));
            }
            let ids = recent.ids();
            prop_assert!(ids.len() <= RecentCommands::LIMIT);
            let unique: std::collections::HashSet<_> = ids.iter().collect();
            prop_assert_eq!(unique.len(), ids.len());
            let last = names.last().map(|name| format!("test.command_{name}"));
            prop_assert_eq!(ids.first().cloned(), last);
            prop_assert_eq!(RecentCommands::from_saved(ids.to_vec()), recent);
        }

        /// 並びが変わったと知らせるのは、先頭でないものを実行したときだけ
        #[test]
        fn ran_tells_whether_the_order_changed(names in prop::collection::vec(0u8..5, 1..20)) {
            let mut recent = RecentCommands::default();
            for name in &names {
                let before = recent.clone();
                let changed = recent.ran(&format!("test.command_{name}"));
                prop_assert_eq!(changed, before != recent);
            }
        }
    }
}
