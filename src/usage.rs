//! 使用回数を貯める所（[`UsageTally`]。アプリに 1 つの GPUI のグローバル）。
//!
//! どのアプリのコマンド・Ex コマンド・Vim のキーを何回使ったかを、書き戻すまでの間ここに貯める（[`tally`] で引く）。
//! 数える口（[`UsageTally::count_command`]・[`UsageTally::count_vim`]・[`UsageTally::count_sheet_ex`]）はキーごとに
//! 呼ばれるので、文字列を作らず、`Copy` の鍵で `HashMap` を 1 回足すだけにする。名前の文字列（ファイルの鍵）に
//! するのは、書く時に増分（[`UsageDelta`]）を作る [`TakenUsage::delta`] だけ。
//!
//! 書き戻すのは、貯めたものを取り出して（[`UsageTally::take`]）外界に渡す所（`Host::merge_usage`）。書けなければ
//! 取り出したものを戻し（[`UsageTally::put_back`]）、次に書くときに足す。累計の読み書きと見せる表は Core の
//! `app::usage`。

use std::collections::HashMap;

use gpui_kit::{App, Global};
use zz_core::app::usage::{UsageDelta, UsageSection};
use zz_core::command::CommandId;
use zz_core::vim::VimUse;

/// 前に書き戻してからの使用回数（アプリに 1 つ）。呼び名は「貯める所」。
///
/// 数えるか（`enabled`。既定は数える）も持つ。数えないときは、数える口が何もせず、貯めたものも捨てる
#[derive(Debug)]
pub struct UsageTally {
    /// 数えるか
    enabled: bool,
    /// 貯めた回数
    counts: TakenUsage,
}

impl Default for UsageTally {
    fn default() -> Self {
        Self {
            enabled: true,
            counts: TakenUsage::default(),
        }
    }
}

impl Global for UsageTally {}

/// 数える口（キーごとに呼ばれる）と、数えるかの切り替え
impl UsageTally {
    /// アプリのコマンドを 1 回数える
    pub fn count_command(&mut self, id: CommandId) {
        if self.enabled {
            add(&mut self.counts.app, id, 1);
        }
    }

    /// Vim のキーか Ex コマンド（`Vim::used` が返したもの）を 1 回数える
    pub fn count_vim(&mut self, used: VimUse) {
        if self.enabled {
            add(&mut self.counts.vim, used, 1);
        }
    }

    /// 表表示でだけ読む Ex コマンド（一覧の行の名前）を 1 回数える
    pub fn count_sheet_ex(&mut self, name: &'static str) {
        if self.enabled {
            add(&mut self.counts.sheet_ex, name, 1);
        }
    }

    /// 数えるかを切り替える。数えないことにしたら、貯めたものを捨てる（書き戻さない）
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.counts = TakenUsage::default();
        }
    }
}

/// 書き戻すときに取り出す・戻す
impl UsageTally {
    /// 貯めたものを取り出す（貯める所は空になる）。数えていなければ `None`（書き戻さない）
    pub fn take(&mut self) -> Option<TakenUsage> {
        self.enabled.then(|| std::mem::take(&mut self.counts))
    }

    /// 取り出したものを戻す（書き戻せなかった）。取り出したあとに数えたものと足し合わせる。数えないことにしたあとなら捨てる
    pub fn put_back(&mut self, taken: TakenUsage) {
        if !self.enabled {
            return;
        }
        for (id, count) in taken.app {
            add(&mut self.counts.app, id, count);
        }
        for (used, count) in taken.vim {
            add(&mut self.counts.vim, used, count);
        }
        for (name, count) in taken.sheet_ex {
            add(&mut self.counts.sheet_ex, name, count);
        }
    }
}

/// 貯める所から取り出した回数。呼び名は「取り出した増分」。鍵は数えたときの `Copy` の値のままで、書き戻すときに
/// [`Self::delta`] で名前の文字列にする（書けなければ、このまま貯める所へ戻す）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TakenUsage {
    app: HashMap<CommandId, u64>,
    /// Vim のキーと Ex コマンド（どちらも `Vim::used` が返す）
    vim: HashMap<VimUse, u64>,
    sheet_ex: HashMap<&'static str, u64>,
}

impl TakenUsage {
    /// 何も数えていないか（書き戻すものがない）
    pub fn is_empty(&self) -> bool {
        self.app.is_empty() && self.vim.is_empty() && self.sheet_ex.is_empty()
    }

    /// 数えた名前の数（どの節も合わせて。回数ではない）
    pub fn len(&self) -> usize {
        self.app.len() + self.vim.len() + self.sheet_ex.len()
    }

    /// 書き戻す形（名前の文字列）にする。アプリのコマンドは `CommandId::as_str`、Vim のキーは Vim の節、Ex コマンドは
    /// Ex の節に `VimUse::usage_name`、表表示の Ex は一覧の行の名前
    pub fn delta(&self) -> UsageDelta {
        let mut delta = UsageDelta::default();
        for (id, &count) in &self.app {
            delta.add(UsageSection::App, id.as_str(), count);
        }
        for (used, &count) in &self.vim {
            let section = match used {
                VimUse::Key { .. } => UsageSection::Vim,
                VimUse::Ex(_) => UsageSection::Ex,
            };
            delta.add(section, &used.usage_name(), count);
        }
        for (&name, &count) in &self.sheet_ex {
            delta.add(UsageSection::SheetEx, name, count);
        }
        delta
    }
}

/// `key` の回数に `count` を足す（飽和の足し算）
fn add<K: std::hash::Hash + Eq>(counts: &mut HashMap<K, u64>, key: K, count: u64) {
    let total = counts.entry(key).or_default();
    *total = total.saturating_add(count);
}

/// アプリに 1 つの貯める所（まだなければ、数える形で作る）
pub fn tally(cx: &mut App) -> &mut UsageTally {
    cx.default_global::<UsageTally>()
}

#[cfg(test)]
mod tests {
    use zz_core::app::usage::{UsageTotals, utc_date};
    use zz_core::vim::UsePlace;
    use zz_core::vim::keymap::VimKey;

    use super::*;

    /// `N d` などの Vim のキー
    fn key(chord: char, place: UsePlace) -> VimUse {
        VimUse::Key {
            lead: None,
            chord: VimKey::Char(chord),
            place,
        }
    }

    /// 取り出した増分を、節と名前で引ける形（累計）にする
    fn totals(taken: &TakenUsage) -> UsageTotals {
        let mut totals = UsageTotals::default();
        totals.merge(&taken.delta(), &utc_date(0));
        totals
    }

    /// 数えたものは、取り出すと節ごとの名前になる（Vim のキーは Vim の節、Ex コマンドは Ex の節）。取り出したあとは空
    #[test]
    fn counts_come_out_as_names_in_their_sections() {
        let mut tally = UsageTally::default();
        tally.count_command(CommandId::Save);
        tally.count_command(CommandId::Save);
        tally.count_command(CommandId::ShowKeys);
        tally.count_vim(key('d', UsePlace::Normal));
        tally.count_vim(key('d', UsePlace::Normal));
        tally.count_vim(key('w', UsePlace::Operator));
        tally.count_vim(VimUse::Ex("w"));
        tally.count_sheet_ex("B11");
        let taken = tally.take().expect("counting");
        assert_eq!(taken.len(), 6, "名前の数");
        let totals = totals(&taken);
        for (section, name, count) in [
            (UsageSection::App, "file.save", 2),
            (UsageSection::App, "zz.show_keys", 1),
            (UsageSection::Vim, "N d", 2),
            (UsageSection::Vim, "O w", 1),
            (UsageSection::Ex, "w", 1),
            (UsageSection::SheetEx, "B11", 1),
        ] {
            assert_eq!(totals.count(section, name), count, "{section:?} {name}");
        }
        // Ex コマンドの `w` は Vim の節に入らず、Vim のキーは Ex の節に入らない
        assert_eq!(totals.count(UsageSection::Vim, "w"), 0);
        assert_eq!(totals.count(UsageSection::Ex, "N d"), 0);
        assert!(tally.take().expect("counting").delta().is_empty());
    }

    /// 数えないことにすると、数える口は何もせず、貯めたものも捨てる。取り出せない（書き戻さない）
    #[test]
    fn a_tally_that_is_not_counting_counts_nothing() {
        let mut tally = UsageTally::default();
        tally.count_command(CommandId::Save);
        tally.set_enabled(false);
        tally.count_command(CommandId::Save);
        tally.count_vim(key('d', UsePlace::Normal));
        tally.count_sheet_ex("B11");
        assert_eq!(tally.take(), None);
        // 数え直すと、切っていた間のものも、切る前のものもない
        tally.set_enabled(true);
        tally.count_command(CommandId::NewTab);
        let totals = totals(&tally.take().expect("counting"));
        assert_eq!(totals.count(UsageSection::App, "file.save"), 0);
        assert_eq!(totals.count(UsageSection::App, "workspace.new_tab"), 1);
    }

    /// 書き戻せずに戻したものは、そのあとに数えたものと合わせて、次に取り出すときに入る
    #[test]
    fn what_is_put_back_comes_out_next_time() {
        let mut tally = UsageTally::default();
        tally.count_command(CommandId::Save);
        tally.count_vim(VimUse::Ex("w"));
        let taken = tally.take().expect("counting");
        tally.count_command(CommandId::Save);
        tally.count_sheet_ex("B11");
        tally.put_back(taken);
        let totals = totals(&tally.take().expect("counting"));
        assert_eq!(totals.count(UsageSection::App, "file.save"), 2);
        assert_eq!(totals.count(UsageSection::Ex, "w"), 1);
        assert_eq!(totals.count(UsageSection::SheetEx, "B11"), 1);
        // 取り出している間に数えないことにしたら、戻しても捨てる
        tally.count_command(CommandId::Save);
        let taken = tally.take().expect("counting");
        tally.set_enabled(false);
        tally.put_back(taken);
        tally.set_enabled(true);
        assert!(tally.take().expect("counting").delta().is_empty());
    }

    /// アプリに 1 つの貯める所: 引くたびに同じものに足し・取り出す（まだなければ、数える形で作る）
    #[gpui_kit::test]
    fn the_app_has_one_tally(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            tally(cx).count_command(CommandId::Save);
            tally(cx).count_vim(VimUse::Ex("w"));
            tally(cx).count_sheet_ex("B11");
            let totals = totals(&tally(cx).take().expect("counting"));
            assert_eq!(totals.count(UsageSection::App, "file.save"), 1);
            assert_eq!(totals.count(UsageSection::Ex, "w"), 1);
            assert_eq!(totals.count(UsageSection::SheetEx, "B11"), 1);
            tally(cx).set_enabled(false);
            tally(cx).count_command(CommandId::Save);
            assert_eq!(tally(cx).take(), None);
        });
    }

    /// 何も数えていなければ、取り出したものは空（書き戻さない）。どの節でも 1 つ数えれば空でない
    #[test]
    fn taken_usage_is_empty_until_something_is_counted() {
        let mut tally = UsageTally::default();
        assert!(tally.take().expect("counting").is_empty());
        tally.count_command(CommandId::Save);
        assert!(!tally.take().expect("counting").is_empty());
        tally.count_vim(VimUse::Ex("w"));
        assert!(!tally.take().expect("counting").is_empty());
        tally.count_sheet_ex("B11");
        assert!(!tally.take().expect("counting").is_empty());
        assert!(tally.take().expect("counting").is_empty());
    }

    /// 足し算は飽和する（回数が溢れてもアプリを落とさない）
    #[test]
    fn counts_saturate() {
        let mut tally = UsageTally::default();
        tally.count_command(CommandId::Save);
        let mut full = TakenUsage::default();
        full.app.insert(CommandId::Save, u64::MAX);
        tally.put_back(full);
        assert_eq!(tally.counts.app.get(&CommandId::Save), Some(&u64::MAX));
    }
}
