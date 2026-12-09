//! 使用回数: どのアプリのコマンド・Ex コマンド・Vim のキーを何回使ったかの累計（[`UsageTotals`]）と、
//! 前に書いてからの増分（[`UsageDelta`]）、その読み書き（1 つの読める TOML）。
//!
//! 1 か月の普段使いのあとに、1 度も使っていない機能を見つけて引き算する材料にする。
//!
//! 名前は文字列のまま持つ（節は [`UsageSection`]）: アプリは [`CommandId::as_str`]、Ex は一覧の名前
//! （[`ExEntry::name`]）、表表示の Ex は [`SheetExEntry::name`]、Vim は「打った場所の字 + 空白 + キーの書き方」
//! （`"N d"`・`"O w"`・`"N g Ctrl-A"`）。**一覧にない名前も捨てない**（開発のビルドと入れてあるビルドが同じファイルを
//! 読み書きするので、落とすと古いほうが新しいほうの数を消す）。
//!
//! 数えるのと、ファイルを読み書きするのと、時計から今日の日付を取るのは Shell。ここは純粋な関数だけ
//! （同じ入力なら同じ出力）。
//!
//! [`CommandId::as_str`]: crate::command::CommandId::as_str
//! [`ExEntry::name`]: crate::vim::ex_catalog::ExEntry::name
//! [`SheetExEntry::name`]: crate::app::table::SheetExEntry::name

use std::collections::BTreeMap;
use std::fmt::Write as _;

use toml::{Table, Value};

/// ファイルの頭に書く 1 行のコメント
const HEADER: &str =
    "# zz usage counts. Kept on this computer only. Delete this file to start over.\n";

/// 1 つの名前の回数の上限（TOML の整数は 64 ビットの符号つきなので、それを超えると書いたものが読めなくなる）
pub const MAX_COUNT: u64 = i64::MAX.unsigned_abs();

/// 使用回数の節（ファイルの表 1 つ）。呼び名は「節」
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsageSection {
    /// アプリのコマンド（`[app]`。名前は `CommandId::as_str`）
    App,
    /// Ex コマンド（`[ex]`。名前は `EX_COMMANDS` の行の名前）
    Ex,
    /// 表表示でだけ読む Ex コマンド（`[sheet_ex]`。名前は `SHEET_EX_COMMANDS` の行の名前）
    SheetEx,
    /// Vim のキー（`[vim]`。名前は「打った場所の字 + 空白 + キーの書き方」）
    Vim,
}

impl UsageSection {
    /// すべての節（ファイルに書く順）
    pub const ALL: [Self; 4] = [Self::App, Self::Ex, Self::SheetEx, Self::Vim];

    /// ファイルの表の名前
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Ex => "ex",
            Self::SheetEx => "sheet_ex",
            Self::Vim => "vim",
        }
    }
}

/// 節ごとの、名前 → 回数（名前の順）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Counts {
    app: BTreeMap<String, u64>,
    ex: BTreeMap<String, u64>,
    sheet_ex: BTreeMap<String, u64>,
    vim: BTreeMap<String, u64>,
}

impl Counts {
    const fn of(&self, section: UsageSection) -> &BTreeMap<String, u64> {
        match section {
            UsageSection::App => &self.app,
            UsageSection::Ex => &self.ex,
            UsageSection::SheetEx => &self.sheet_ex,
            UsageSection::Vim => &self.vim,
        }
    }

    const fn of_mut(&mut self, section: UsageSection) -> &mut BTreeMap<String, u64> {
        match section {
            UsageSection::App => &mut self.app,
            UsageSection::Ex => &mut self.ex,
            UsageSection::SheetEx => &mut self.sheet_ex,
            UsageSection::Vim => &mut self.vim,
        }
    }

    /// `name` に `count` を足す（飽和。0 なら何もしない）
    fn add(&mut self, section: UsageSection, name: &str, count: u64) {
        if count == 0 {
            return;
        }
        let names = self.of_mut(section);
        match names.get_mut(name) {
            Some(total) => *total = plus(*total, count),
            None => {
                names.insert(name.to_string(), count.min(MAX_COUNT));
            }
        }
    }
}

/// 飽和の足し算（[`MAX_COUNT`] で止める）
fn plus(total: u64, count: u64) -> u64 {
    total.saturating_add(count).min(MAX_COUNT)
}

/// 使用回数の累計（ファイルの中身）。呼び名は「累計」。
///
/// 名前は文字列のまま持ち、一覧にない名前も捨てない。読む・足す・書くは [`Self::parse`]・[`Self::merge`]・
/// [`Self::to_toml`]（`parse(to_toml(x)) == x`）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageTotals {
    /// 数え始めた日（`YYYY-MM-DD`）。まだ 1 度も足していなければ `None`
    since: Option<String>,
    counts: Counts,
}

impl UsageTotals {
    /// ファイルの中身を読む。値が 0 以上の整数でない名前と、知らない節は読み飛ばす（知っている節の中の、
    /// 一覧にない名前は残す）。
    ///
    /// # Errors
    ///
    /// TOML として読めなければ [`UsageProblem::Syntax`]
    pub fn parse(text: &str) -> Result<Self, UsageProblem> {
        let root: Table = text.parse().map_err(|error: toml::de::Error| {
            let line = error.span().map_or(0, |span| line_of(text, span.start));
            UsageProblem::Syntax {
                message: error.message().to_string(),
                line,
            }
        })?;
        let since = match root.get("since") {
            Some(Value::String(since)) => Some(since.clone()),
            // 手で `since = 2026-12-10` と書き直しても読む
            Some(Value::Datetime(since)) => Some(since.to_string()),
            _ => None,
        };
        let mut counts = Counts::default();
        for section in UsageSection::ALL {
            let Some(Value::Table(table)) = root.get(section.key()) else {
                continue;
            };
            let names = counts.of_mut(section);
            for (name, value) in table {
                if let Some(count) = value.as_integer().and_then(|n| u64::try_from(n).ok()) {
                    names.insert(name.clone(), count);
                }
            }
        }
        Ok(Self { since, counts })
    }

    /// 増分を足す（名前ごとに飽和の足し算）。数え始めた日がなければ `today`（`YYYY-MM-DD`。[`utc_date`]）にする
    pub fn merge(&mut self, delta: &UsageDelta, today: &str) {
        self.since.get_or_insert_with(|| today.to_string());
        for section in UsageSection::ALL {
            for (name, &count) in delta.counts.of(section) {
                self.counts.add(section, name, count);
            }
        }
    }

    /// ファイルに書く中身: 頭に 1 行のコメント、`since`、節ごとの表（節は [`UsageSection::ALL`] の順、名前は
    /// 名前の順。名前はいつも引用符で囲む）。同じ累計なら同じ文字列
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out = String::from(HEADER);
        if let Some(since) = &self.since {
            out.push_str("since = ");
            out.push_str(&quoted(since));
            out.push('\n');
        }
        for section in UsageSection::ALL {
            out.push_str("\n[");
            out.push_str(section.key());
            out.push_str("]\n");
            for (name, count) in self.counts.of(section) {
                out.push_str(&quoted(name));
                out.push_str(" = ");
                out.push_str(&count.to_string());
                out.push('\n');
            }
        }
        out
    }

    /// 数え始めた日（`YYYY-MM-DD`）
    #[must_use]
    pub fn since(&self) -> Option<&str> {
        self.since.as_deref()
    }

    /// `section` の `name` の回数（なければ 0）
    #[must_use]
    pub fn count(&self, section: UsageSection, name: &str) -> u64 {
        self.counts.of(section).get(name).copied().unwrap_or(0)
    }
}

/// 前に書いてからの使用回数の増分。呼び名は「増分」。
///
/// Shell が数えて貯めたものを、書く時にこの形にして [`UsageTotals::merge`] に渡す（名前は文字列）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageDelta {
    counts: Counts,
}

impl UsageDelta {
    /// `section` の `name` に `count` 回を足す（飽和の足し算。0 回は何も足さない）
    pub fn add(&mut self, section: UsageSection, name: &str, count: u64) {
        self.counts.add(section, name, count);
    }

    /// 足したものがない（書かなくてよい）
    #[must_use]
    pub fn is_empty(&self) -> bool {
        UsageSection::ALL
            .iter()
            .all(|&section| self.counts.of(section).is_empty())
    }
}

/// 使用回数のファイルを読めなかった理由
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageProblem {
    /// TOML として読めない。`line` は 1 始まり（分からなければ 0）
    Syntax { message: String, line: usize },
}

impl std::fmt::Display for UsageProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax { message, line } => write!(f, "not valid TOML: {message} (line {line})"),
        }
    }
}

impl std::error::Error for UsageProblem {}

/// 文字の位置（バイト）が何行目か（1 始まり）
fn line_of(text: &str, offset: usize) -> usize {
    text.bytes()
        .take(offset)
        .filter(|&byte| byte == b'\n')
        .count()
        + 1
}

/// TOML の基本文字列（`"…"`）にする。`"` と `\` と制御文字はエスケープする（鍵にも値にも使える形）
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            // 制御文字はどれも U+FFFF より下なので、4 桁で足りる
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(ch));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// 1970-01-01 からの日数を、その日の `YYYY-MM-DD`（UTC。先発グレゴリオ暦）にする。時計を読むのは Shell
#[must_use]
pub fn utc_date(days_since_epoch: u64) -> String {
    // 3 月 1 日始まりの 400 年（146097 日）の周期で数える（0000-03-01 から 719468 日で 1970-01-01）
    let days = u128::from(days_since_epoch) + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // 3 月を 0 とした月
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let (month, year_offset) = if month_from_march < 10 {
        (month_from_march + 3, 0)
    } else {
        (month_from_march - 9, 1)
    };
    let year = era * 400 + year_of_era + year_offset;
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    use UsageSection::{App, Ex, SheetEx, Vim};

    fn delta(adds: &[(UsageSection, &str, u64)]) -> UsageDelta {
        let mut delta = UsageDelta::default();
        for &(section, name, count) in adds {
            delta.add(section, name, count);
        }
        delta
    }

    /// 読む・足す・書くの往復: ないファイル（空の累計）に足して書いたものを読み、さらに足して書く
    #[test]
    fn reads_adds_and_writes_back() {
        let mut totals = UsageTotals::default();
        totals.merge(
            &delta(&[
                (App, "file.save", 2),
                (Ex, "w", 1),
                (SheetEx, "B11", 1),
                (Vim, "N d", 3),
                (Vim, "O d", 1),
            ]),
            "2026-12-10",
        );
        let text = totals.to_toml();
        assert_eq!(
            text,
            "# zz usage counts. Kept on this computer only. Delete this file to start over.\n\
             since = \"2026-12-10\"\n\
             \n\
             [app]\n\
             \"file.save\" = 2\n\
             \n\
             [ex]\n\
             \"w\" = 1\n\
             \n\
             [sheet_ex]\n\
             \"B11\" = 1\n\
             \n\
             [vim]\n\
             \"N d\" = 3\n\
             \"O d\" = 1\n"
        );
        let mut read = UsageTotals::parse(&text).unwrap();
        assert_eq!(read, totals);
        read.merge(&delta(&[(Vim, "N d", 1), (Vim, "N w", 4)]), "2027-01-01");
        assert_eq!(read.since(), Some("2026-12-10"), "数え始めた日は変えない");
        assert_eq!(read.count(Vim, "N d"), 4);
        assert_eq!(read.count(Vim, "N w"), 4);
        assert_eq!(read.count(Vim, "O d"), 1);
        assert_eq!(read.count(App, "file.save"), 2);
        assert_eq!(read.count(App, "file.save_as"), 0);
        assert_eq!(UsageTotals::parse(&read.to_toml()).unwrap(), read);
    }

    /// 空の累計に空の増分を足しても、数え始めた日は入る（節の見出しは中身がなくても書く）
    #[test]
    fn an_empty_merge_still_sets_the_start_date() {
        let mut totals = UsageTotals::default();
        assert_eq!(totals.since(), None);
        let empty = UsageDelta::default();
        assert!(empty.is_empty());
        totals.merge(&empty, "2026-12-10");
        assert_eq!(totals.since(), Some("2026-12-10"));
        assert_eq!(
            totals.to_toml(),
            format!("{HEADER}since = \"2026-12-10\"\n\n[app]\n\n[ex]\n\n[sheet_ex]\n\n[vim]\n")
        );
        // `since` のない累計は `since` の行を書かない
        let text = UsageTotals::default().to_toml();
        assert!(!text.contains("since"), "{text}");
        assert_eq!(UsageTotals::parse(&text).unwrap(), UsageTotals::default());
    }

    /// TOML として読めなければ `Err`（どの行かも返す）。空の文字列は空の累計
    #[test]
    fn broken_toml_is_an_error() {
        let problem = UsageTotals::parse("[app]\n\"file.save\" = \n").unwrap_err();
        let UsageProblem::Syntax { line, .. } = &problem;
        assert_eq!(*line, 2, "{problem}");
        assert!(problem.to_string().starts_with("not valid TOML: "));
        assert!(UsageTotals::parse("[app\n").is_err());
        assert!(
            UsageTotals::parse("\"N d\" = 1\n\"N d\" = 2\n").is_err(),
            "同じ鍵が 2 つ"
        );
        assert_eq!(UsageTotals::parse("").unwrap(), UsageTotals::default());
    }

    /// 値が 0 以上の整数でない名前は読み飛ばし、ほかの名前は読む。知らない節と、表でない節も読み飛ばす
    #[test]
    fn values_that_are_not_counts_are_skipped() {
        let text = "since = 3\n\
                    unknown = 1\n\
                    ex = 5\n\
                    [app]\n\
                    \"file.save\" = 2\n\
                    \"file.save_as\" = -1\n\
                    \"tab.close\" = 1.5\n\
                    \"tab.next\" = \"3\"\n\
                    \"tab.previous\" = [1]\n\
                    \"tab.pin\" = 0\n\
                    [future]\n\
                    \"x\" = 1\n";
        let totals = UsageTotals::parse(text).unwrap();
        assert_eq!(totals.since(), None, "日付でない since は読まない");
        let app: Vec<(&str, u64)> = totals
            .counts
            .app
            .iter()
            .map(|(name, &count)| (name.as_str(), count))
            .collect();
        assert_eq!(app, [("file.save", 2), ("tab.pin", 0)]);
        assert!(totals.counts.ex.is_empty());
        assert!(totals.counts.sheet_ex.is_empty());
        assert!(totals.counts.vim.is_empty());
        // 手で引用符を外した日付も読む
        let totals = UsageTotals::parse("since = 2026-12-10\n").unwrap();
        assert_eq!(totals.since(), Some("2026-12-10"));
    }

    /// 一覧にない名前（ほかの版の zz が数えたもの・名前が変わったもの）は、読んで足して書き戻しても残る
    #[test]
    fn names_not_in_the_lists_are_kept() {
        let text = "since = \"2026-12-01\"\n\
                    [app]\n\
                    \"file.save\" = 1\n\
                    \"future.command\" = 7\n\
                    [vim]\n\
                    \"N something new\" = 2\n\
                    \"X d\" = 3\n";
        let mut totals = UsageTotals::parse(text).unwrap();
        totals.merge(&delta(&[(App, "file.save", 1)]), "2026-12-10");
        let written = UsageTotals::parse(&totals.to_toml()).unwrap();
        assert_eq!(written.count(App, "future.command"), 7);
        assert_eq!(written.count(Vim, "N something new"), 2);
        assert_eq!(written.count(Vim, "X d"), 3);
        assert_eq!(written.count(App, "file.save"), 2);
        assert_eq!(written.since(), Some("2026-12-01"));
    }

    /// 足し算は飽和する（ファイルに書ける上限 `MAX_COUNT` で止まり、書いたものが読める）
    #[test]
    fn adding_saturates_at_the_largest_count_the_file_can_hold() {
        let mut totals = UsageTotals::default();
        totals.merge(&delta(&[(Ex, "w", u64::MAX)]), "2026-12-10");
        assert_eq!(totals.count(Ex, "w"), MAX_COUNT);
        totals.merge(&delta(&[(Ex, "w", 1)]), "2026-12-10");
        assert_eq!(totals.count(Ex, "w"), MAX_COUNT);
        let mut near = UsageTotals::parse(&format!("[ex]\n\"w\" = {}\n", MAX_COUNT - 1)).unwrap();
        near.merge(&delta(&[(Ex, "w", 5)]), "2026-12-10");
        assert_eq!(near.count(Ex, "w"), MAX_COUNT);
        assert_eq!(UsageTotals::parse(&near.to_toml()).unwrap(), near);
        // 増分の中でも飽和する
        let mut both = UsageDelta::default();
        both.add(Vim, "N j", MAX_COUNT);
        both.add(Vim, "N j", MAX_COUNT);
        assert_eq!(both.counts.vim.get("N j"), Some(&MAX_COUNT));
    }

    /// 0 回の足し算は名前を作らない（増分は空のまま）
    #[test]
    fn adding_zero_adds_no_name() {
        let zero = delta(&[(App, "file.save", 0)]);
        assert!(zero.is_empty());
        assert!(!delta(&[(App, "file.save", 1)]).is_empty());
    }

    /// 名前に `"` `\` 改行・制御文字・日本語・空白があっても、書いたものを読むと同じ名前に戻る
    #[test]
    fn names_with_quotes_and_control_characters_round_trip() {
        let mut totals = UsageTotals::default();
        let names = [
            "\"quoted\"",
            "back\\slash",
            "new\nline",
            "tab\there",
            "nul\u{0}del\u{7f}c1\u{85}",
            "日本語 の 名前",
            "",
            "N Ctrl-[",
            "O `",
            "N |",
        ];
        for name in names {
            totals.merge(&delta(&[(Vim, name, 1)]), "2026-12-10");
        }
        let text = totals.to_toml();
        assert_eq!(text.lines().count(), 1 + 1 + 8 + names.len(), "{text}");
        assert_eq!(UsageTotals::parse(&text).unwrap(), totals);
    }

    /// 日付: 知っている日（`date -u` で確かめたもの）と、閏年の 2 月 29 日
    #[test]
    fn days_since_the_epoch_become_dates() {
        for (days, date) in [
            (0, "1970-01-01"),
            (59, "1970-03-01"),
            (10_956, "1999-12-31"),
            (11_016, "2000-02-29"),
            (11_017, "2000-03-01"),
            (20_797, "2026-12-10"),
            (47_541, "2100-03-01"),
        ] {
            assert_eq!(utc_date(days), date, "{days}");
        }
        // とても大きな日数でも止まらない
        assert_ne!(utc_date(u64::MAX), "");
    }

    /// 日付: 1970 年から 600 年ほど、1 日ずつ数えた暦（閏年は 4 で割れて 100 で割れないか、400 で割れる年）と合う
    #[test]
    fn dates_follow_the_calendar_day_by_day() {
        let (mut year, mut month, mut day) = (1970_u64, 1_u64, 1_u64);
        for days in 0..220_000 {
            assert_eq!(utc_date(days), format!("{year:04}-{month:02}-{day:02}"));
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let length = match month {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            day += 1;
            if day > length {
                day = 1;
                month += 1;
                if month > 12 {
                    month = 1;
                    year += 1;
                }
            }
        }
    }

    fn section() -> impl Strategy<Value = UsageSection> {
        prop_oneof![Just(App), Just(Ex), Just(SheetEx), Just(Vim)]
    }

    fn counts() -> impl Strategy<Value = BTreeMap<String, u64>> {
        proptest::collection::btree_map(any::<String>(), 0..=MAX_COUNT, 0..6)
    }

    fn totals() -> impl Strategy<Value = UsageTotals> {
        (
            proptest::option::of(any::<String>()),
            counts(),
            counts(),
            counts(),
            counts(),
        )
            .prop_map(|(since, app, ex, sheet_ex, vim)| UsageTotals {
                since,
                counts: Counts {
                    app,
                    ex,
                    sheet_ex,
                    vim,
                },
            })
    }

    /// 足すもの（名前は少ない候補から選び、同じ名前に何度も当たるようにする）
    fn adds() -> impl Strategy<Value = Vec<(UsageSection, &'static str, u64)>> {
        let name = prop_oneof![
            Just("file.save"),
            Just("w"),
            Just("N d"),
            Just("O d"),
            Just("not listed")
        ];
        let count = prop_oneof![0..10_u64, Just(MAX_COUNT), Just(u64::MAX)];
        proptest::collection::vec((section(), name, count), 0..20)
    }

    proptest! {
        /// 書いたものを読むと同じ累計に戻る（名前も日付も、どんな文字でも）
        #[test]
        fn parsing_what_was_written_gives_the_same_totals(totals in totals()) {
            prop_assert_eq!(UsageTotals::parse(&totals.to_toml()), Ok(totals));
        }

        /// 増分を 2 つに分けて続けて足しても、まとめて足しても同じ
        #[test]
        fn merging_in_two_parts_is_the_same_as_merging_at_once(
            start in totals(),
            adds in adds(),
            split in 0..20_usize,
        ) {
            let split = split.min(adds.len());
            let mut at_once = start.clone();
            at_once.merge(&delta(&adds), "2026-12-10");
            let mut in_parts = start;
            in_parts.merge(&delta(&adds[..split]), "2026-12-10");
            in_parts.merge(&delta(&adds[split..]), "2026-12-11");
            prop_assert_eq!(in_parts, at_once);
        }
    }
}
