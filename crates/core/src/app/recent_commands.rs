//! コマンドパレットで最近使ったコマンド。
//!
//! 新しい順に並べ、同じコマンドは 1 つだけ、数は [`RecentCommands::LIMIT`] まで。フィールドを公開せず、
//! [`RecentCommands::ran`] でしか足せないので、この 3 つは常に成り立つ。
//! パレットは、入力が空なら最近使ったものを上に並べ、入力があれば点数が同じときだけ上にする
//! （[`crate::pattern::fuzzy::rank`] の `preferred` に [`RecentCommands::order`] を渡す）。
//! 読み書き（どこにどう保存するか。ファイルには [`CommandId::as_str`] の ID で書く）は Shell が決める。

use crate::command::CommandId;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentCommands {
    /// 新しい順
    ids: Vec<CommandId>,
}

impl RecentCommands {
    /// 覚えておく数（パレットを開いたときに上に並べる数）
    pub const LIMIT: usize = 10;

    /// 保存してあった並び（新しい順）から作る。重複や多すぎる分は捨てる
    #[must_use]
    pub fn from_saved(ids: impl IntoIterator<Item = CommandId>) -> Self {
        let mut recent = Self::default();
        for id in ids {
            if recent.ids.len() < Self::LIMIT && !recent.ids.contains(&id) {
                recent.ids.push(id);
            }
        }
        recent
    }

    /// パレットから実行したコマンドを先頭に置く。並びが変わったら true（保存し直す合図）
    pub fn ran(&mut self, id: CommandId) -> bool {
        if self.ids.first() == Some(&id) {
            return false;
        }
        self.ids.retain(|&known| known != id);
        self.ids.insert(0, id);
        self.ids.truncate(Self::LIMIT);
        true
    }

    /// 新しい順
    #[must_use]
    pub fn ids(&self) -> &[CommandId] {
        &self.ids
    }

    /// パレットの項目（項目ごとのコマンド。表にない項目は `None`）のうち、最近使ったものの番号を新しい順に
    #[must_use]
    pub fn order(&self, ids: impl IntoIterator<Item = Option<CommandId>>) -> Vec<usize> {
        let mut used: Vec<(usize, usize)> = ids
            .into_iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let newness = self.ids.iter().position(|&known| Some(known) == id)?;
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

    use CommandId::{CloseTab, CycleTabStyle, NewTab, OpenLog};

    #[test]
    fn the_last_command_run_comes_first_without_duplicates() {
        let mut recent = RecentCommands::default();
        assert!(recent.ran(CloseTab));
        assert!(recent.ran(CycleTabStyle));
        assert!(recent.ran(CloseTab));
        assert_eq!(recent.ids(), [CloseTab, CycleTabStyle]);
        // 先頭をもう一度実行しても並びは変わらない（保存し直さない）
        assert!(!recent.ran(CloseTab));
    }

    #[test]
    fn keeps_only_the_newest_ten() {
        let mut recent = RecentCommands::default();
        for &id in &CommandId::ALL[..12] {
            recent.ran(id);
        }
        assert_eq!(recent.ids().len(), RecentCommands::LIMIT);
        assert_eq!(recent.ids().first(), Some(&CommandId::ALL[11]));
        assert_eq!(recent.ids().last(), Some(&CommandId::ALL[2]));
    }

    #[test]
    fn drops_duplicates_and_extras_from_the_saved_list() {
        let saved = [CloseTab, OpenLog, CloseTab];
        assert_eq!(RecentCommands::from_saved(saved).ids(), [CloseTab, OpenLog]);
        let many = CommandId::ALL[..20].iter().copied();
        assert_eq!(
            RecentCommands::from_saved(many).ids().len(),
            RecentCommands::LIMIT
        );
    }

    /// 項目の番号を新しい順に返す。コマンドのない項目と、使っていない項目は返さない
    #[test]
    fn order_lists_used_entries_newest_first() {
        let recent = RecentCommands::from_saved([CloseTab, OpenLog]);
        let entries = [Some(OpenLog), None, Some(NewTab), Some(CloseTab)];
        assert_eq!(recent.order(entries), [3, 0]);
        assert_eq!(RecentCommands::default().order(entries), [] as [usize; 0]);
    }

    proptest! {
        /// どんな順で実行しても、重複がなく、数は上限まで、最後に実行したものが先頭。読み直しても同じ
        #[test]
        fn unique_within_limit_and_newest_first(picks in prop::collection::vec(0usize..30, 1..60)) {
            let mut recent = RecentCommands::default();
            for &pick in &picks {
                recent.ran(CommandId::ALL[pick]);
            }
            let ids = recent.ids();
            prop_assert!(ids.len() <= RecentCommands::LIMIT);
            let unique: std::collections::HashSet<_> = ids.iter().collect();
            prop_assert_eq!(unique.len(), ids.len());
            let last = picks.last().map(|&pick| CommandId::ALL[pick]);
            prop_assert_eq!(ids.first().copied(), last);
            prop_assert_eq!(RecentCommands::from_saved(ids.to_vec()), recent);
        }

        /// 並びが変わったと知らせるのは、先頭でないものを実行したときだけ
        #[test]
        fn ran_tells_whether_the_order_changed(picks in prop::collection::vec(0usize..5, 1..20)) {
            let mut recent = RecentCommands::default();
            for &pick in &picks {
                let before = recent.clone();
                let changed = recent.ran(CommandId::ALL[pick]);
                prop_assert_eq!(changed, before != recent);
            }
        }
    }
}
