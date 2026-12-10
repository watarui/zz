//! 使用回数: どのアプリのコマンド・Ex コマンド・Vim のキーを何回使ったかの累計（[`UsageTotals`]）と、
//! 前に書いてからの増分（[`UsageDelta`]）、その読み書き（1 つの読める TOML）と、見せる表（[`markdown()`]）。
//!
//! 1 か月の普段使いのあとに、1 度も使っていない機能を見つけて引き算する材料にする。そのため見せる表は、
//! どの一覧も行をすべて出し、回数の少ないものから並べる（0 回のものが先）。
//!
//! 名前は文字列のまま持つ（節は [`UsageSection`]）: アプリは [`CommandId::as_str`]、Ex は一覧の名前
//! （[`ExEntry::name`]）、表表示の Ex は [`TableExEntry::name`]、Vim は Vim が数えるのと同じ鍵
//! （[`VimUse::usage_name`]。「打った場所の字 + 空白 + キーの書き方」で `"N d"`・`"O w"`・`"N g Ctrl-A"`）。
//! **一覧にない名前も、知らない節も捨てない**（開発のビルドと入れてあるビルドが
//! 同じファイルを読み書きするので、落とすと古いほうが新しいほうの数を消す）。見せる表では、Vim の名前を割り当ての表の行へ寄せ、
//! 場所ごとの回数を内訳にする（行の場所を変えても・行を 2 つに分けても、累計は壊れない）。
//!
//! 数えるのと、ファイルを読み書きするのと、時計から今日の日付を取るのは Shell。ここは純粋な関数だけ
//! （同じ入力なら同じ出力）。
//!
//! [`ExEntry::name`]: crate::vim::ex_catalog::ExEntry::name
//! [`TableExEntry::name`]: crate::app::table::TableExEntry::name

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use toml::{Table, Value};

use crate::app::key_ledger::typed_places;
use crate::app::table::TABLE_EX_COMMANDS;
use crate::command::CommandId;
use crate::i18n::{UiLanguage, fill, translate};
use crate::vim::ex_catalog::EX_COMMANDS;
use crate::vim::keymap::{self, Binding, Leader, Operator, Place, key_name};
use crate::vim::ledger::UNBOUND_KEYS;
use crate::vim::{UsePlace, VimUse};

/// ファイルの頭に書く 1 行のコメント
const HEADER: &str =
    "# zz usage counts. Kept on this computer only. Delete this file to start over.\n";

/// 数え始めた日の鍵
const SINCE: &str = "since";

/// 1 つの名前の回数の上限（TOML の整数は 64 ビットの符号つきなので、それを超えると書いたものが読めなくなる）
pub const MAX_COUNT: u64 = i64::MAX.unsigned_abs();

/// 使用回数の節（ファイルの表 1 つ）。呼び名は「節」
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsageSection {
    /// アプリのコマンド（`[app]`。名前は `CommandId::as_str`）
    App,
    /// Ex コマンド（`[ex]`。名前は `EX_COMMANDS` の行の名前）
    Ex,
    /// 表表示でだけ読む Ex コマンド（`[table_ex]`。名前は `TABLE_EX_COMMANDS` の行の名前）
    TableEx,
    /// Vim のキー（`[vim]`。名前は「打った場所の字 + 空白 + キーの書き方」）
    Vim,
}

impl UsageSection {
    /// すべての節（ファイルに書く順）
    pub const ALL: [Self; 4] = [Self::App, Self::Ex, Self::TableEx, Self::Vim];

    /// ファイルの表の名前
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Ex => "ex",
            Self::TableEx => "table_ex",
            Self::Vim => "vim",
        }
    }
}

/// 節ごとの、名前 → 回数（名前の順）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Counts {
    app: BTreeMap<String, u64>,
    ex: BTreeMap<String, u64>,
    table_ex: BTreeMap<String, u64>,
    vim: BTreeMap<String, u64>,
}

impl Counts {
    const fn of(&self, section: UsageSection) -> &BTreeMap<String, u64> {
        match section {
            UsageSection::App => &self.app,
            UsageSection::Ex => &self.ex,
            UsageSection::TableEx => &self.table_ex,
            UsageSection::Vim => &self.vim,
        }
    }

    const fn of_mut(&mut self, section: UsageSection) -> &mut BTreeMap<String, u64> {
        match section {
            UsageSection::App => &mut self.app,
            UsageSection::Ex => &mut self.ex,
            UsageSection::TableEx => &mut self.table_ex,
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
/// 名前は文字列のまま持ち、一覧にない名前も、知らない節も捨てない。読む・足す・書くは [`Self::parse`]・
/// [`Self::merge`]・[`Self::to_toml`]（`parse(to_toml(x)) == x`）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageTotals {
    /// 数え始めた日（`YYYY-MM-DD`）。まだ 1 度も足していなければ `None`
    since: Option<String>,
    counts: Counts,
    /// 知らない節（新しい版の zz が足した節）: 節の名前 → 名前 → 回数。書き戻しで消さないために持つだけで、
    /// 足さず、回数にも見せる表にも出さない
    unknown: BTreeMap<String, BTreeMap<String, u64>>,
}

impl UsageTotals {
    /// ファイルの中身を読む。値が 0 以上の整数でない名前は読み飛ばす（一覧にない名前は残す）。知らない節も、
    /// 表なら同じ読み方で持っておく（表でない値は読み飛ばす）。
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
        let since = match root.get(SINCE) {
            Some(Value::String(since)) => Some(since.clone()),
            // 手で `since = 2026-12-10` と書き直しても読む
            Some(Value::Datetime(since)) => Some(since.to_string()),
            _ => None,
        };
        let mut counts = Counts::default();
        let mut unknown = BTreeMap::new();
        for (key, value) in &root {
            let Value::Table(table) = value else {
                continue;
            };
            match UsageSection::ALL
                .into_iter()
                .find(|section| section.key() == key)
            {
                Some(section) => *counts.of_mut(section) = counts_in(table),
                // `since` の名前の表は節にしない（書き戻すと `since` が 2 つになり、読めなくなる）
                None if key == SINCE => {}
                None => {
                    unknown.insert(key.clone(), counts_in(table));
                }
            }
        }
        Ok(Self {
            since,
            counts,
            unknown,
        })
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

    /// ファイルに書く中身: 頭に 1 行のコメント、`since`、節ごとの表（節は [`UsageSection::ALL`] の順で、そのあとに
    /// 知らない節を節の名前の順で。名前は名前の順。知らない節の名前と、名前はいつも引用符で囲む）。
    /// 同じ累計なら同じ文字列
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out = String::from(HEADER);
        if let Some(since) = &self.since {
            out.push_str(SINCE);
            out.push_str(" = ");
            out.push_str(&quoted(since));
            out.push('\n');
        }
        for section in UsageSection::ALL {
            out.push_str("\n[");
            out.push_str(section.key());
            out.push_str("]\n");
            write_counts(&mut out, self.counts.of(section));
        }
        for (section, names) in &self.unknown {
            out.push_str("\n[");
            out.push_str(&quoted(section));
            out.push_str("]\n");
            write_counts(&mut out, names);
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

/// 表の中の、値が 0 以上の整数の名前（ほかは読み飛ばす）
fn counts_in(table: &Table) -> BTreeMap<String, u64> {
    table
        .iter()
        .filter_map(|(name, value)| {
            let count = value.as_integer().and_then(|n| u64::try_from(n).ok())?;
            Some((name.clone(), count))
        })
        .collect()
}

/// 名前ごとの回数を 1 行ずつ書く（`"名前" = 回数`。名前の順）
fn write_counts(out: &mut String, names: &BTreeMap<String, u64>) {
    for (name, count) in names {
        out.push_str(&quoted(name));
        out.push_str(" = ");
        out.push_str(&count.to_string());
        out.push('\n');
    }
}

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

/// Vim のキーの場所（見せる表の内訳の列の順。オペレータのあとは `d` で代表する。鍵の字は場所の種類
/// （[`UsePlace`]）だけで決まる）。行を打てる場所（[`typed_places`]）も、この 3 つの値で返る
const PLACES: [Place; 3] = [
    Place::Normal,
    Place::Visual,
    Place::AfterOperator(Operator::Delete),
];

/// 行 `binding` を場所 `place` で打ったときの、使った割り当て。ファイルの鍵はその [`VimUse::usage_name`] で、
/// 数える側（Vim のエンジン）と同じ所で作る（鍵を作る所を 2 つにしない）
fn key_use(binding: &Binding, place: Place) -> VimUse {
    VimUse::Key {
        lead: binding.lead,
        chord: binding.chord,
        place: UsePlace::of(place),
    }
}

/// 場所の字（`N V O`。鍵の頭の字と同じ [`UsePlace::letter`]）を空白で並べる
fn place_letters(places: &[Place]) -> String {
    let letters: Vec<String> = places
        .iter()
        .map(|&place| UsePlace::of(place).letter().to_string())
        .collect();
    letters.join(" ")
}

/// 空のセルに出すもの
const NONE: &str = "—";

/// 見せる表に出すアプリのコマンド 1 つ（Shell がコマンドの表から作って渡す。Core は Action を知らない）。
/// 呼び名は「表に出すコマンド」
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageCommand {
    pub id: CommandId,
    /// 名前（英語の `crate::text!`。パレット・メニューに出す名前。どこにも出さないコマンドは `None` で、ID だけを出す）
    pub label: Option<&'static str>,
    /// 数えるか（決めるのは Shell。数えないものは表に出さず、「数えていないもの」に並べる）
    pub counting: Counting,
}

/// アプリのコマンドを数えるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counting {
    /// 数える
    Counted,
    /// 数えない（受け口が上流のコンポーネントにあり、走ったかが zz に見えない。0 回と取り違えないよう、表に出さない）
    NotCounted,
}

/// 使用回数の表（Markdown）。頭（数え始めた日と、一覧ごとの「行の数 / 0 回の数」）→ アプリのコマンド →
/// Ex コマンド（表表示の Ex も）→ Vim のキー → 一覧にない名前（あれば）→ 数えていないもの。
///
/// どの一覧も行をすべて出し、回数の少ないものから並べる（0 回のものが先。同じ回数は一覧の順）。
/// アプリのコマンドは [`CommandId::ALL`] の全部で、名前と数えるかは `commands` に従う（ないコマンドは、名前なしで
/// 数えるものとする）。Vim のキーは割り当ての表（[`keymap::VIM`]）の行ごとで、行の回数は、その行を打てる場所ごとの
/// 回数（N / V / O の内訳）の合計。`leader` は設定の `<Leader>`（キーの台帳と同じく、そのキーの行からは `<Leader>`
/// になる場所を外す）。同じ入力なら同じ出力
#[must_use]
pub fn markdown(
    language: UiLanguage,
    totals: &UsageTotals,
    commands: &[UsageCommand],
    leader: &Leader,
) -> String {
    let mut doc = Doc {
        language,
        out: String::new(),
    };
    let (counted, apart): (Vec<UsageCommand>, Vec<UsageCommand>) = CommandId::ALL
        .iter()
        .map(|&id| command_of(commands, id))
        .partition(|command| command.counting == Counting::Counted);
    let app = least_first(doc.app_lines(totals, &counted));
    let ex = least_first(ex_lines(totals));
    let table_ex = least_first(table_ex_lines(totals));
    let vim = least_first(doc.vim_lines(totals, leader));
    let app_title = crate::text!("App commands");
    let ex_title = crate::text!("Ex commands");
    let table_ex_title = crate::text!("Ex commands in the table");
    let vim_title = crate::text!("Vim keys");

    doc.heading(1, crate::text!("Usage"));
    let since = totals.since().map_or_else(|| NONE.to_string(), printable);
    let opening = fill(
        doc.t(crate::text!(
            "Counted since {}, on this computer only. In each table the least used come first: 0 means not used once."
        )),
        &[since],
    );
    doc.paragraph(&opening);
    // アプリのコマンドは、数えないものの数も添える
    let app_summary = fill(
        doc.t(crate::text!("{}: {} listed, {} not used, {} not counted")),
        &[
            doc.t(app_title).to_string(),
            app.len().to_string(),
            unused(&app).to_string(),
            apart.len().to_string(),
        ],
    );
    doc.bullet(&app_summary);
    for (title, lines) in [
        (ex_title, &ex),
        (table_ex_title, &table_ex),
        (vim_title, &vim),
    ] {
        let summary = fill(
            doc.t(crate::text!("{}: {} listed, {} not used")),
            &[
                doc.t(title).to_string(),
                lines.len().to_string(),
                unused(lines).to_string(),
            ],
        );
        doc.bullet(&summary);
    }
    doc.out.push('\n');

    let command = [
        crate::text!("Command"),
        crate::text!("Also"),
        crate::text!("Count"),
    ];
    doc.heading(2, app_title);
    doc.table(&["ID", crate::text!("Name"), crate::text!("Count")], &app);
    doc.heading(2, ex_title);
    doc.table(&command, &ex);
    doc.heading(3, table_ex_title);
    doc.table(&command, &table_ex);
    doc.heading(2, vim_title);
    doc.paragraph(doc.t(crate::text!(
        "Where: N = Normal, V = Visual, O = after an operator (d, c, y and so on)."
    )));
    doc.table(
        &[
            crate::text!("Key"),
            crate::text!("Where"),
            crate::text!("Does"),
            crate::text!("Count"),
            "N",
            "V",
            "O",
        ],
        &vim,
    );
    doc.unlisted(totals, leader);
    let dropped = vim.len() < keymap::VIM.len();
    doc.not_counted(&apart, leader, dropped);
    doc.out
}

/// 表の 1 行（回数のセルも入れたもの）と、並べるための回数
struct Line {
    cells: Vec<String>,
    count: u64,
}

/// 0 回の行の数
fn unused(lines: &[Line]) -> usize {
    lines.iter().filter(|line| line.count == 0).count()
}

/// 回数の少ないものから（安定な並べ替えなので、同じ回数は一覧の順のまま）
fn least_first(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by_key(|line| line.count);
    lines
}

/// Ex の行（名前・ほかの名前・回数）
fn ex_line(name: &str, also: &[&str], count: u64) -> Line {
    let also: Vec<String> = also
        .iter()
        .map(|alias| code(&format!(":{alias}")))
        .collect();
    Line {
        cells: vec![code(&format!(":{name}")), also.join(" "), count.to_string()],
        count,
    }
}

/// Ex コマンドの行（名前・ほかの名前と近いコマンド・回数。一覧の順）
fn ex_lines(totals: &UsageTotals) -> Vec<Line> {
    EX_COMMANDS
        .iter()
        .map(|entry| {
            let also: Vec<&str> = entry.aliases.iter().chain(entry.related).copied().collect();
            ex_line(
                entry.name,
                &also,
                totals.count(UsageSection::Ex, entry.name),
            )
        })
        .collect()
}

/// 表表示の Ex の行（ほかの名前はない。一覧の順）
fn table_ex_lines(totals: &UsageTotals) -> Vec<Line> {
    TABLE_EX_COMMANDS
        .iter()
        .map(|entry| {
            ex_line(
                entry.name,
                &[],
                totals.count(UsageSection::TableEx, entry.name),
            )
        })
        .collect()
}

/// `commands` の中の `id`（なければ、名前なしで数えるもの）
fn command_of(commands: &[UsageCommand], id: CommandId) -> UsageCommand {
    commands
        .iter()
        .find(|command| command.id == id)
        .copied()
        .unwrap_or(UsageCommand {
            id,
            label: None,
            counting: Counting::Counted,
        })
}

/// 一覧にある名前か（Vim は、割り当ての表の行が効く場所ごとの鍵。`vim` に渡す）
fn is_listed(section: UsageSection, name: &str, vim: &BTreeSet<String>) -> bool {
    match section {
        UsageSection::App => CommandId::parse(name).is_some(),
        UsageSection::Ex => EX_COMMANDS.iter().any(|entry| entry.name == name),
        UsageSection::TableEx => TABLE_EX_COMMANDS.iter().any(|entry| entry.name == name),
        UsageSection::Vim => vim.contains(name),
    }
}

/// 書きかけの表
struct Doc {
    language: UiLanguage,
    out: String,
}

impl Doc {
    fn t(&self, english: &'static str) -> &'static str {
        translate(self.language, english)
    }

    fn heading(&mut self, level: usize, english: &'static str) {
        let title = self.t(english);
        self.out.push_str(&"#".repeat(level));
        self.out.push(' ');
        self.out.push_str(title);
        self.out.push_str("\n\n");
    }

    fn paragraph(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push_str("\n\n");
    }

    fn bullet(&mut self, text: &str) {
        self.out.push_str("- ");
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// 表。見出しは英語（訳す）で、セルは書き上げたもの（空なら「—」）
    fn table(&mut self, header: &[&'static str], lines: &[Line]) {
        let header: Vec<&str> = header.iter().map(|title| self.t(title)).collect();
        self.row(&header);
        self.out.push('|');
        self.out.push_str(&" --- |".repeat(header.len()));
        self.out.push('\n');
        for line in lines {
            let cells: Vec<&str> = line
                .cells
                .iter()
                .map(|cell| if cell.is_empty() { NONE } else { cell.as_str() })
                .collect();
            self.row(&cells);
        }
        self.out.push('\n');
    }

    fn row(&mut self, cells: &[&str]) {
        self.out.push_str("| ");
        self.out.push_str(&cells.join(" | "));
        self.out.push_str(" |\n");
    }

    /// アプリのコマンドの行（ID・名前・回数。`counted` の順）
    fn app_lines(&self, totals: &UsageTotals, counted: &[UsageCommand]) -> Vec<Line> {
        counted
            .iter()
            .map(|command| {
                let id = command.id.as_str();
                let count = totals.count(UsageSection::App, id);
                let name = command
                    .label
                    .map_or_else(String::new, |label| escape(self.t(label)));
                Line {
                    cells: vec![code(id), name, count.to_string()],
                    count,
                }
            })
            .collect()
    }

    /// Vim のキーの行（キー・場所・すること・回数・N / V / O の内訳。割り当ての表の順）。場所は打てる場所
    /// （[`typed_places`]。`<Leader>` になる場所を外す）で、打てない場所の内訳は空。打てる場所の残らない行は出さない
    fn vim_lines(&self, totals: &UsageTotals, leader: &Leader) -> Vec<Line> {
        keymap::VIM
            .iter()
            .filter_map(|binding| {
                let places = typed_places(binding, leader);
                if places.is_empty() {
                    return None;
                }
                let split: Vec<Option<u64>> = PLACES
                    .iter()
                    .map(|place| {
                        places.contains(place).then(|| {
                            let name = key_use(binding, *place).usage_name();
                            totals.count(UsageSection::Vim, &name)
                        })
                    })
                    .collect();
                let count = split
                    .iter()
                    .flatten()
                    .fold(0, |sum, &count| plus(sum, count));
                let mut cells = vec![
                    code(&key_name(binding.lead, binding.chord)),
                    place_letters(&places),
                    escape(self.t(keymap::describe(binding.bound))),
                    count.to_string(),
                ];
                cells.extend(
                    split
                        .iter()
                        .map(|count| count.map_or_else(String::new, |count| count.to_string())),
                );
                Some(Line { cells, count })
            })
            .collect()
    }

    /// ファイルにあって一覧にない名前（節の順、節の中は名前の順）。Vim は、打てる場所（[`typed_places`]）の鍵の
    /// ほか（`<Leader>` になる場所で数えた鍵も）。なければ章ごと出さない
    fn unlisted(&mut self, totals: &UsageTotals, leader: &Leader) {
        let listed: BTreeSet<String> = keymap::VIM
            .iter()
            .flat_map(|binding| {
                typed_places(binding, leader)
                    .into_iter()
                    .map(|place| key_use(binding, place).usage_name())
            })
            .collect();
        let vim = &listed;
        let lines: Vec<Line> = UsageSection::ALL
            .iter()
            .flat_map(|&section| {
                totals
                    .counts
                    .of(section)
                    .iter()
                    .filter(move |(name, _)| !is_listed(section, name, vim))
                    .map(move |(name, &count)| Line {
                        cells: vec![
                            code(&format!("[{}]", section.key())),
                            code(&printable(name)),
                            count.to_string(),
                        ],
                        count,
                    })
            })
            .collect();
        if lines.is_empty() {
            return;
        }
        self.heading(2, crate::text!("Names not in the lists"));
        self.paragraph(self.t(crate::text!(
            "Names in the file that this zz does not list (counted by another version of zz, with another `<Leader>`, or renamed since). They stay in the file."
        )));
        self.table(
            &[
                crate::text!("Where"),
                crate::text!("Name"),
                crate::text!("Count"),
            ],
            &lines,
        );
    }

    /// 数えていないもの（0 回と取り違えないため）。`apart` は数えないアプリのコマンド（コマンドの表の順）、
    /// `dropped` は、`<Leader>` のキーの行で打てる場所の残らないものを Vim のキーの表から外したか
    fn not_counted(&mut self, apart: &[UsageCommand], leader: &Leader, dropped: bool) {
        self.heading(2, crate::text!("Not counted"));
        // キーの台帳の「ほかの Vim のキー」の章の表と同じく、モードを添える（Visual 矩形の `I` は、表の Normal の `I` とは別）
        let keys: Vec<String> = UNBOUND_KEYS
            .iter()
            .filter(|key| !key.keys.is_empty())
            .map(|key| {
                let codes: Vec<String> = key.keys.iter().map(|key| inline_code(key)).collect();
                fill(
                    self.t(crate::text!("{} ({})")),
                    &[codes.join(" "), self.t(key.mode).to_string()],
                )
            })
            .collect();
        let outside = fill(
            self.t(crate::text!("Keys outside the Vim table: {}")),
            &[keys.join(self.t(crate::text!(", ")))],
        );
        self.bullet(&outside);
        let waits = self.t(crate::text!(
            "The key after a key that waits for one more (text objects after i or a, registers, marks, the character after f or r), and keys replayed by ., a macro, :g or :norm"
        ));
        self.bullet(waits);
        // `<Leader>` を使わない設定なら、どのキーもふつうに数えるので触れない
        if let Some(key) = leader.key {
            let template = if dropped {
                crate::text!(
                    "`<Leader>` ({0}) and the key after it, which count as the app command they run. The Vim keys do not count {0} in Normal and Visual, and leave out the row of {0}, which has no other place to type it"
                )
            } else {
                crate::text!(
                    "`<Leader>` ({0}) and the key after it, which count as the app command they run. The Vim keys do not count {0} in Normal and Visual"
                )
            };
            let text = fill(self.t(template), &[inline_code(&key_name(None, key))]);
            self.bullet(&text);
        }
        let values = self.t(crate::text!(
            "Palette items made from values (languages, encodings, line endings and so on), the menus of the status bar, the command bar, the ≡ button, the × and + buttons of the tab bar, and the corner mark of a pinned tab"
        ));
        self.bullet(values);
        if apart.is_empty() {
            return;
        }
        let commands: Vec<String> = apart
            .iter()
            .map(|command| {
                let id = inline_code(command.id.as_str());
                match command.label {
                    Some(label) => fill(
                        self.t(crate::text!("{} ({})")),
                        &[id, self.t(label).to_string()],
                    ),
                    None => id,
                }
            })
            .collect();
        let apart = fill(
            self.t(crate::text!(
                "App commands that the editor and list components handle themselves: {}"
            )),
            &[commands.join(self.t(crate::text!(", ")))],
        );
        self.bullet(&apart);
    }
}

/// Markdown のコード（文の中に置く）。バッククォートを含むなら 2 重のバッククォートで囲む
fn inline_code(text: &str) -> String {
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

/// Markdown のコード（表のセルの中に置く）。`|` は `\|` にする
fn code(text: &str) -> String {
    inline_code(&text.replace('|', "\\|"))
}

/// 表のセルに入れる文（`|` は `\|` に）
fn escape(text: &str) -> String {
    text.replace('|', "\\|")
}

/// ファイルから読んだ文字列を、表と文に置ける形にする（改行などの制御文字は `\n` `\u{1b}` の書き方に）
fn printable(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_control() {
                ch.escape_default().to_string()
            } else {
                ch.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vim::keymap::VimKey;
    use proptest::prelude::*;

    use UsageSection::{App, Ex, TableEx, Vim};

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
                (TableEx, "B11", 1),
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
             [table_ex]\n\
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
            format!("{HEADER}since = \"2026-12-10\"\n\n[app]\n\n[ex]\n\n[table_ex]\n\n[vim]\n")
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

    /// 値が 0 以上の整数でない名前は読み飛ばし、ほかの名前は読む。表でない節（知っている名前でも）も読み飛ばす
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
                    \"tab.pin\" = 0\n";
        let totals = UsageTotals::parse(text).unwrap();
        assert!(totals.unknown.is_empty(), "表でない値は節にしない");
        assert_eq!(totals.since(), None, "日付でない since は読まない");
        let app: Vec<(&str, u64)> = totals
            .counts
            .app
            .iter()
            .map(|(name, &count)| (name.as_str(), count))
            .collect();
        assert_eq!(app, [("file.save", 2), ("tab.pin", 0)]);
        assert!(totals.counts.ex.is_empty());
        assert!(totals.counts.table_ex.is_empty());
        assert!(totals.counts.vim.is_empty());
        // 手で引用符を外した日付も読む
        let totals = UsageTotals::parse("since = 2026-12-10\n").unwrap();
        assert_eq!(totals.since(), Some("2026-12-10"));
    }

    /// 知らない節（新しい版の zz が足した節）は、読んで足して書き戻しても残る。知っている節のあとに、節の名前の順で
    /// 書く。中身は 0 以上の整数の名前だけで、表でない値・`since` の名前の表は節にしない。回数には入らない
    #[test]
    fn unknown_sections_survive_writing_back() {
        let text = "since = \"2026-12-01\"\n\
                    unknown = 1\n\
                    [vim]\n\
                    \"N d\" = 1\n\
                    [zeta]\n\
                    \"z\" = 3\n\
                    [future]\n\
                    \"x\" = 1\n\
                    \"bad\" = \"2\"\n\
                    \"nested\" = { a = 1 }\n\
                    [\"odd name\"]\n\
                    \"a \\\"b\\\"\" = 2\n\
                    [empty]\n";
        let mut totals = UsageTotals::parse(text).unwrap();
        totals.merge(&delta(&[(Vim, "N d", 1), (App, "x", 4)]), "2026-12-10");
        assert_eq!(
            totals.count(App, "x"),
            4,
            "知らない節の名前は回数に入らない"
        );
        let written = totals.to_toml();
        let (_, after_vim) = written.split_once("\n[vim]\n").unwrap();
        assert_eq!(
            after_vim,
            "\"N d\" = 2\n\
             \n\
             [\"empty\"]\n\
             \n\
             [\"future\"]\n\
             \"x\" = 1\n\
             \n\
             [\"odd name\"]\n\
             \"a \\\"b\\\"\" = 2\n\
             \n\
             [\"zeta\"]\n\
             \"z\" = 3\n"
        );
        assert_eq!(UsageTotals::parse(&written).unwrap(), totals);
        // `since` を表に書き換えたものは節にしない（書き戻すと `since` が 2 つになって読めなくなる）
        let since = UsageTotals::parse("[since]\n\"x\" = 1\n").unwrap();
        assert_eq!(since, UsageTotals::default());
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

    /// 表が引く鍵は、Vim が数える鍵と同じ: Vim に実際に打たせて、返った使った割り当て（[`crate::vim::Vim::used`]。
    /// Harness が `uses` に貯める）の [`VimUse::usage_name`] を足すと、どれも Vim のキーの表の、その行の打った場所の
    /// 内訳に数えられ、一覧にない名前に回らない（鍵を作る所がまた 2 か所に分かれたら落ちる）
    #[test]
    fn keys_counted_by_vim_land_on_their_rows() {
        let mut vim = crate::vim::harness::Harness::new("abc def\nghi |jkl\nmno pqr\n");
        // Normal とオペレータのあと（`dw`）、Visual（`vjd`）、前置きのある Visual だけの行（`v` `g Ctrl-A`）
        vim.keys("dwvjdvg<C-a>");
        let names: Vec<String> = vim.uses.iter().map(VimUse::usage_name).collect();
        for letter in ["N", "V", "O"] {
            assert!(
                names
                    .iter()
                    .any(|name| name.starts_with(&format!("{letter} "))),
                "{names:?}"
            );
        }
        let mut adds = UsageDelta::default();
        for name in &names {
            adds.add(Vim, name, 1);
        }
        let mut totals = UsageTotals::default();
        totals.merge(&adds, "2026-12-10");
        let text = markdown(UiLanguage::En, &totals, &[], &leader());

        assert!(!text.contains("\n## Names not in the lists\n"), "{text}");
        let vim_rows = rows(chapter(&text, "Vim keys"));
        let counted: u64 = vim_rows.iter().map(|row| count_of(row, 3)).sum();
        assert_eq!(
            counted,
            names.len() as u64,
            "どの鍵も、どこかの行に 1 回ずつ数える"
        );
        // 打った行の、打った場所の内訳（列は N 4・V 5・O 6）
        let split = |key: &str, column: usize| -> u64 {
            let row = vim_rows.iter().find(|row| row[0] == key).unwrap();
            count_of(row, column)
        };
        assert_eq!(split("`d`", 4), 1);
        assert_eq!(split("`d`", 5), 1);
        assert_eq!(split("`w`", 6), 1);
        assert_eq!(split("`g Ctrl-A`", 5), 1);
    }

    /// 見本の表に出すコマンド（Shell がコマンドの表から渡すものの代わり）。数えないものが 3 つ（名前のないものも）
    fn app_names() -> Vec<UsageCommand> {
        let command = |id, label, counting| UsageCommand {
            id,
            label,
            counting,
        };
        vec![
            command(
                CommandId::Save,
                Some(crate::text!("Save")),
                Counting::Counted,
            ),
            command(
                CommandId::NewTab,
                Some(crate::text!("New Tab")),
                Counting::Counted,
            ),
            command(
                CommandId::ShowKeys,
                Some(crate::text!("Keys")),
                Counting::Counted,
            ),
            command(
                CommandId::Undo,
                Some(crate::text!("Undo")),
                Counting::NotCounted,
            ),
            command(
                CommandId::Copy,
                Some(crate::text!("Copy")),
                Counting::NotCounted,
            ),
            command(CommandId::InputDelete, None, Counting::NotCounted),
        ]
    }

    /// 見本で数えないコマンドの数
    const NOT_COUNTED: usize = 3;

    /// 見本の累計: どの節にも数えたものがあり、同じ回数の行と、一覧にない名前もある
    fn sample() -> UsageTotals {
        let mut totals = UsageTotals::default();
        totals.merge(
            &delta(&[
                (App, "file.save", 5),
                (App, "workspace.new_tab", 2),
                (App, "zz.show_keys", 2),
                (App, "future.command", 7),
                (Ex, "w", 3),
                (Ex, "q", 1),
                (Ex, "nope", 1),
                (TableEx, "B11", 1),
                (Vim, "N d", 4),
                (Vim, "V d", 1),
                (Vim, "O d", 2),
                (Vim, "N j", 9),
                (Vim, "V g Ctrl-A", 1),
                (Vim, "V Z", 1),
                (Vim, "X d", 1),
            ]),
            "2026-12-10",
        );
        totals
    }

    fn usage(language: UiLanguage) -> String {
        markdown(language, &sample(), &app_names(), &leader())
    }

    /// `## {title}` の章の、見出しのあとから次の章の前まで
    fn chapter<'a>(text: &'a str, title: &str) -> &'a str {
        let part = text.split(&format!("\n## {title}\n\n")).nth(1).unwrap();
        part.split("\n## ").next().unwrap()
    }

    /// 表の行（`|` で始まる行）のセル。`\|` は区切りに数えない
    fn cells(line: &str) -> Vec<String> {
        let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
        let mut cells = vec![String::new()];
        let mut chars = inner.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' if chars.peek() == Some(&'|') => {
                    chars.next();
                    cells.last_mut().unwrap().push('|');
                }
                '|' => cells.push(String::new()),
                _ => cells.last_mut().unwrap().push(ch),
            }
        }
        cells.iter().map(|cell| cell.trim().to_string()).collect()
    }

    /// 文の中の、最初の表の行（見出しと区切りの行を除く）
    fn rows(part: &str) -> Vec<Vec<String>> {
        part.lines()
            .skip_while(|line| !line.starts_with('|'))
            .take_while(|line| line.starts_with('|'))
            .skip(2)
            .map(cells)
            .collect()
    }

    /// セルに出るコード（`cells` は `\|` を `|` に戻すので、ここもそろえる）
    fn cell_code(text: &str) -> String {
        code(text).replace("\\|", "|")
    }

    /// 既定の設定の `<Leader>`（Space。あとのキーは見せる表に要らない）
    fn leader() -> Leader {
        Leader {
            key: crate::config::VimConfig::default().leader,
            commands: Vec::new(),
        }
    }

    /// 割り当ての表の行が、既定の `<Leader>` で見せる表に出る頭（キーと打てる場所のセル）
    fn vim_row_head(binding: &keymap::Binding) -> (String, String) {
        (
            cell_code(&key_name(binding.lead, binding.chord)),
            place_letters(&typed_places(binding, &leader())),
        )
    }

    /// 行の回数（回数の列）
    fn count_of(row: &[String], column: usize) -> u64 {
        row[column].parse().unwrap()
    }

    /// アプリのコマンド・Ex・表表示の Ex・Vim のキーの一覧の行は、どれも 1 回ずつ出る（0 回のものも）
    #[test]
    fn every_listed_row_appears_once() {
        let text = usage(UiLanguage::En);
        let app: Vec<String> = rows(chapter(&text, "App commands"))
            .into_iter()
            .map(|row| row[0].clone())
            .collect();
        let not_counted = app_names()
            .into_iter()
            .filter(|command| command.counting == Counting::NotCounted)
            .map(|command| command.id)
            .collect::<Vec<_>>();
        let mut expected: Vec<String> = CommandId::ALL
            .iter()
            .filter(|id| !not_counted.contains(id))
            .map(|id| cell_code(id.as_str()))
            .collect();
        let mut sorted = app.clone();
        sorted.sort();
        expected.sort();
        assert_eq!(sorted, expected);

        let ex_chapter = chapter(&text, "Ex commands");
        let mut ex: Vec<String> = rows(ex_chapter)
            .into_iter()
            .map(|row| row[0].clone())
            .collect();
        let mut expected: Vec<String> = EX_COMMANDS
            .iter()
            .map(|entry| cell_code(&format!(":{}", entry.name)))
            .collect();
        ex.sort();
        expected.sort();
        assert_eq!(ex, expected);

        let sheet = ex_chapter
            .split("### Ex commands in the table\n\n")
            .nth(1)
            .unwrap();
        let mut sheet: Vec<String> = rows(sheet).into_iter().map(|row| row[0].clone()).collect();
        let mut expected: Vec<String> = TABLE_EX_COMMANDS
            .iter()
            .map(|entry| cell_code(&format!(":{}", entry.name)))
            .collect();
        sheet.sort();
        expected.sort();
        assert_eq!(sheet, expected);

        let mut vim: Vec<(String, String)> = rows(chapter(&text, "Vim keys"))
            .into_iter()
            .map(|row| (row[0].clone(), row[1].clone()))
            .collect();
        let mut expected: Vec<(String, String)> = keymap::VIM
            .iter()
            .map(vim_row_head)
            .filter(|(_, places)| !places.is_empty())
            .collect();
        vim.sort();
        expected.sort();
        assert_eq!(vim, expected);
    }

    /// どの一覧も回数の少ないものから並び（0 回が先）、同じ回数は一覧の順のまま
    #[test]
    fn least_used_come_first_and_ties_keep_the_list_order() {
        let text = usage(UiLanguage::En);
        let app = rows(chapter(&text, "App commands"));
        let position = |cell: &str| {
            CommandId::ALL
                .iter()
                .position(|id| cell_code(id.as_str()) == cell)
                .unwrap()
        };
        for pair in app.windows(2) {
            let (above, below) = (count_of(&pair[0], 2), count_of(&pair[1], 2));
            assert!(above <= below, "{pair:?}");
            if above == below {
                assert!(position(&pair[0][0]) < position(&pair[1][0]), "{pair:?}");
            }
        }
        assert_eq!(count_of(&app[0], 2), 0, "0 回が先");
        let tail: Vec<(&str, &str, &str)> = app[app.len() - 3..]
            .iter()
            .map(|row| (row[0].as_str(), row[1].as_str(), row[2].as_str()))
            .collect();
        assert_eq!(
            tail,
            [
                ("`workspace.new_tab`", "New Tab", "2"),
                ("`zz.show_keys`", "Keys", "2"),
                ("`file.save`", "Save", "5"),
            ]
        );
        assert_eq!(app[0][1], "—", "名前のないコマンドは ID だけ");

        let ex = rows(chapter(&text, "Ex commands"));
        let position = |cell: &str| {
            EX_COMMANDS
                .iter()
                .position(|entry| cell_code(&format!(":{}", entry.name)) == cell)
                .unwrap()
        };
        for pair in ex.windows(2) {
            let (above, below) = (count_of(&pair[0], 2), count_of(&pair[1], 2));
            assert!(above <= below, "{pair:?}");
            if above == below {
                assert!(position(&pair[0][0]) < position(&pair[1][0]), "{pair:?}");
            }
        }
        let last: Vec<&str> = ex[ex.len() - 2..]
            .iter()
            .map(|row| row[0].as_str())
            .collect();
        assert_eq!(last, ["`:q`", "`:w`"]);

        let vim = rows(chapter(&text, "Vim keys"));
        let position = |row: &[String]| {
            keymap::VIM
                .iter()
                .position(|binding| vim_row_head(binding) == (row[0].clone(), row[1].clone()))
                .unwrap()
        };
        for pair in vim.windows(2) {
            let (above, below) = (count_of(&pair[0], 3), count_of(&pair[1], 3));
            assert!(above <= below, "{pair:?}");
            if above == below {
                assert!(position(&pair[0]) < position(&pair[1]), "{pair:?}");
            }
        }
    }

    /// Vim の行の回数は、その行が効く場所ごとの回数（N / V / O）の合計。効かない場所の内訳は「—」。
    /// ファイルの鍵は、打った場所の行へ寄る
    #[test]
    fn vim_rows_add_up_their_places() {
        let text = usage(UiLanguage::En);
        let vim = rows(chapter(&text, "Vim keys"));
        let row = |key: &str, places: &str| -> Vec<String> {
            let found = vim.iter().find(|row| row[0] == key && row[1] == places);
            assert!(found.is_some(), "{key} {places}");
            found.unwrap().clone()
        };
        assert_eq!(
            row("`d`", "N V O")[3..],
            ["7", "4", "1", "2"].map(String::from)
        );
        assert_eq!(
            row("`j`", "N V O")[3..],
            ["9", "9", "0", "0"].map(String::from)
        );
        assert_eq!(
            row("`g Ctrl-A`", "V")[3..],
            ["1", "—", "1", "—"].map(String::from)
        );
        assert_eq!(row("`Z`", "N")[3..], ["0", "0", "—", "—"].map(String::from));
        for row in &vim {
            let split: u64 = row[4..]
                .iter()
                .filter(|cell| *cell != "—")
                .map(|cell| cell.parse::<u64>().unwrap())
                .sum();
            assert_eq!(count_of(row, 3), split, "{row:?}");
        }
    }

    /// `<Leader>` のキー（既定は Space）の行からは、キーの台帳と同じく `<Leader>` になる場所（Normal・Visual）を外す
    /// （内訳は「—」）。外した場所で数えた鍵は「一覧にない名前」に回る。打てる場所の残らない行は表から外し、
    /// 「数えていないもの」の `<Leader>` の文で触れる。`<Leader>` を使わない設定なら、どの場所も残し、その文を出さない
    #[test]
    fn the_leader_key_leaves_out_the_places_where_it_is_the_leader() {
        let mut totals = sample();
        totals.merge(
            &delta(&[(Vim, "N Space", 2), (Vim, "O Space", 1)]),
            "2026-12-10",
        );
        let render = |key: Option<VimKey>| {
            let leader = Leader {
                key,
                commands: Vec::new(),
            };
            markdown(UiLanguage::En, &totals, &app_names(), &leader)
        };
        let rows_of = |text: &str, key: &str| -> Vec<Vec<String>> {
            rows(chapter(text, "Vim keys"))
                .into_iter()
                .filter(|row| row[0] == key)
                .collect()
        };
        let leader_line = |text: &str| -> Option<String> {
            chapter(text, "Not counted")
                .lines()
                .find(|line| line.starts_with("- `<Leader>`"))
                .map(String::from)
        };

        // Space（既定）: オペレータのあとだけが残る
        let text = render(Some(VimKey::Char(' ')));
        let space = rows_of(&text, "`Space`");
        assert_eq!(space.len(), 1, "{space:?}");
        assert_eq!(space[0][1], "O");
        assert_eq!(space[0][3..], ["1", "—", "—", "1"].map(String::from));
        assert!(
            rows(chapter(&text, "Names not in the lists"))
                .contains(&["`[vim]`", "`N Space`", "2"].map(String::from).to_vec())
        );
        let line = leader_line(&text).unwrap_or_default();
        assert!(line.starts_with("- `<Leader>` (`Space`) "), "{line}");
        assert!(
            line.ends_with("do not count `Space` in Normal and Visual"),
            "行を外していなければ、外したことに触れない: {line}"
        );
        assert!(text.contains(&format!("- Vim keys: {} listed,", keymap::VIM.len())));

        // Z: 前置きのない `Z` の行は Normal だけなので、行ごと外す（`ZZ` `ZQ` は残る）
        let text = render(Some(VimKey::Char('Z')));
        assert_eq!(rows_of(&text, "`Z`"), Vec::<Vec<String>>::new());
        assert_eq!(rows_of(&text, "`ZZ`").len(), 1);
        assert_eq!(rows_of(&text, "`Space`")[0][1], "N V O");
        assert!(text.contains(&format!("- Vim keys: {} listed,", keymap::VIM.len() - 1)));
        let line = leader_line(&text).unwrap_or_default();
        assert!(line.starts_with("- `<Leader>` (`Z`) "), "{line}");
        assert!(
            line.ends_with("leave out the row of `Z`, which has no other place to type it"),
            "{line}"
        );
        let japanese = markdown(
            UiLanguage::Ja,
            &totals,
            &app_names(),
            &Leader {
                key: Some(VimKey::Char('Z')),
                commands: Vec::new(),
            },
        );
        assert!(japanese.contains("ほかに打てる場所のない `Z` の行を出さない"));

        // 使わない: どの場所も残し、`<Leader>` の文を出さない
        let text = render(None);
        let space = rows_of(&text, "`Space`");
        assert_eq!(space[0][1], "N V O");
        assert_eq!(space[0][3..], ["3", "2", "0", "1"].map(String::from));
        assert_eq!(leader_line(&text), None);
        assert!(!text.contains("`N Space`"));
    }

    /// 頭: 数え始めた日と、一覧ごとの「行の数 / 0 回の数」
    #[test]
    fn the_opening_counts_listed_and_unused_rows() {
        let text = usage(UiLanguage::En);
        assert!(text.starts_with("# Usage\n\nCounted since 2026-12-10, on this computer only."));
        let bullets: Vec<&str> = text
            .lines()
            .take_while(|line| !line.starts_with("## "))
            .filter(|line| line.starts_with("- "))
            .collect();
        assert_eq!(
            bullets,
            [
                format!(
                    "- App commands: {} listed, {} not used, {NOT_COUNTED} not counted",
                    CommandId::ALL.len() - NOT_COUNTED,
                    CommandId::ALL.len() - NOT_COUNTED - 3
                ),
                format!(
                    "- Ex commands: {} listed, {} not used",
                    EX_COMMANDS.len(),
                    EX_COMMANDS.len() - 2
                ),
                "- Ex commands in the table: 2 listed, 1 not used".to_string(),
                format!(
                    "- Vim keys: {} listed, {} not used",
                    keymap::VIM.len(),
                    keymap::VIM.len() - 3
                ),
            ]
        );
        // まだ何も足していない累計
        let empty = markdown(UiLanguage::En, &UsageTotals::default(), &[], &leader());
        assert!(empty.starts_with("# Usage\n\nCounted since —, on this computer only."));
        assert!(empty.contains(&format!(
            "- Vim keys: {0} listed, {0} not used",
            keymap::VIM.len()
        )));
    }

    /// ファイルにだけある名前（一覧にない名前）は、節の順・名前の順で、自分の章に出る。なければ章ごと出さない
    #[test]
    fn names_not_in_the_lists_have_their_own_chapter() {
        let text = usage(UiLanguage::En);
        let part = chapter(&text, "Names not in the lists");
        assert_eq!(
            rows(part),
            [
                ["`[app]`", "`future.command`", "7"],
                ["`[ex]`", "`nope`", "1"],
                ["`[vim]`", "`V Z`", "1"],
                ["`[vim]`", "`X d`", "1"],
            ]
        );
        let empty = markdown(
            UiLanguage::En,
            &UsageTotals::default(),
            &app_names(),
            &leader(),
        );
        assert!(!empty.contains("Names not in the lists"));
        // 一覧の名前だけなら出さない
        let mut listed = UsageTotals::default();
        listed.merge(
            &delta(&[(App, "file.save", 1), (Vim, "O w", 1)]),
            "2026-12-10",
        );
        let text = markdown(UiLanguage::En, &listed, &app_names(), &leader());
        assert!(!text.contains("Names not in the lists"));
    }

    /// 一覧にない名前に `|` や改行があっても、表の行は 1 行のまま、セルの数も崩れない
    #[test]
    fn odd_names_do_not_break_the_table() {
        let mut totals = UsageTotals::default();
        totals.merge(
            &delta(&[(Vim, "N |x\ny", 1), (Ex, "a`b", 2)]),
            "line\nbreak",
        );
        let text = markdown(UiLanguage::En, &totals, &[], &leader());
        let part = chapter(&text, "Names not in the lists");
        assert_eq!(
            rows(part),
            [["`[ex]`", "`` a`b ``", "2"], ["`[vim]`", "`N |x\\ny`", "1"],]
        );
        assert!(text.contains("Counted since line\\nbreak,"));
    }

    /// 最後の章: 数えていないもの。表の外のキーをすべて並べる
    #[test]
    fn the_last_chapter_lists_what_is_not_counted() {
        let text = usage(UiLanguage::En);
        let (_, last) = text.rsplit_once("\n## ").unwrap();
        assert!(last.starts_with("Not counted\n\n"), "{last}");
        let outside = last
            .lines()
            .find(|line| line.starts_with("- Keys outside the Vim table: "))
            .unwrap();
        for key in UNBOUND_KEYS.iter().flat_map(|key| key.keys) {
            assert!(outside.contains(&inline_code(key)), "{key}");
        }
        assert_eq!(
            last.lines().filter(|line| line.starts_with("- ")).count(),
            5
        );
    }

    /// 数えないコマンド（決めるのは Shell）は、アプリのコマンドの表に出さず、「数えていないもの」に ID と名前で
    /// （コマンドの表の順に）並ぶ。どのコマンドも、表か「数えていないもの」のどちらかに 1 回ずつ出る。
    /// 数えないものがなければ、その文を出さない
    #[test]
    fn commands_not_counted_are_listed_apart_from_the_table() {
        let text = usage(UiLanguage::En);
        let table: Vec<String> = rows(chapter(&text, "App commands"))
            .into_iter()
            .map(|row| row[0].clone())
            .collect();
        let apart = chapter(&text, "Not counted")
            .lines()
            .find(|line| line.starts_with("- App commands "))
            .unwrap_or_default();
        assert!(
            apart.ends_with(": `edit.undo` (Undo), `edit.copy` (Copy), `input.delete`"),
            "{apart}"
        );
        for id in CommandId::ALL {
            let code = cell_code(id.as_str());
            let in_table = table.iter().filter(|cell| **cell == code).count();
            assert_eq!(in_table + apart.matches(&code).count(), 1, "{id:?}");
        }
        let japanese = usage(UiLanguage::Ja);
        assert!(
            japanese.contains("`edit.undo`（取り消す）、`edit.copy`（コピー）、`input.delete`"),
            "{japanese}"
        );
        // 数えないものがなければ文を出さない（どのコマンドも表に出る）
        let all = markdown(UiLanguage::En, &sample(), &[], &leader());
        assert!(!chapter(&all, "Not counted").contains("- App commands "));
        assert_eq!(
            rows(chapter(&all, "App commands")).len(),
            CommandId::ALL.len()
        );
        assert!(all.contains(&format!(
            "- App commands: {} listed, {} not used, 0 not counted\n",
            CommandId::ALL.len(),
            CommandId::ALL.len() - 3
        )));
    }

    /// どの表の行も見出しと同じ数のセルを持ち、空のセルがない（日本語でも）。日本語では見出しと文が訳で出る
    #[test]
    fn every_table_stays_whole_in_both_languages() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let text = usage(language);
            let mut columns = None;
            let mut tables = 0;
            for line in text.lines() {
                if !line.starts_with('|') {
                    columns = None;
                    continue;
                }
                let row = cells(line);
                if columns.is_none() {
                    tables += 1;
                }
                let columns = *columns.get_or_insert(row.len());
                assert_eq!(row.len(), columns, "{line}");
                assert!(row.iter().all(|cell| !cell.is_empty()), "{line}");
            }
            assert_eq!(tables, 5, "アプリ・Ex・表の Ex・Vim・一覧にない名前");
        }
        let japanese = usage(UiLanguage::Ja);
        for heading in [
            "# 使用回数\n",
            "\n## アプリのコマンド\n",
            "\n## Ex コマンド\n",
            "\n### 表の Ex コマンド\n",
            "\n## Vim のキー\n",
            "\n## 一覧にない名前\n",
            "\n## 数えていないもの\n",
        ] {
            assert!(japanese.contains(heading), "{heading}");
        }
        assert!(japanese.contains("- アプリのコマンド: 一覧 "));
        assert!(japanese.contains("| ID | 名前 | 回数 |"));
        assert!(japanese.contains("| `file.save` | "));
        let save = translate(UiLanguage::Ja, crate::text!("Save"));
        assert!(japanese.contains(&format!("| `file.save` | {save} | 5 |")));
        let english = keymap::describe(keymap::VIM[0].bound);
        let does = translate(UiLanguage::Ja, english);
        assert_ne!(does, english);
        assert!(japanese.contains(&format!(" | {does} | ")), "{does}");
        assert!(!japanese.contains("App commands"));
        assert!(!japanese.contains("Not counted"));
    }

    /// 同じ入力なら同じ出力
    #[test]
    fn the_same_input_makes_the_same_text() {
        assert_eq!(usage(UiLanguage::En), usage(UiLanguage::En));
        assert_eq!(usage(UiLanguage::Ja), usage(UiLanguage::Ja));
        // 足した順が違っても、累計が同じなら同じ
        let mut reversed = UsageTotals::default();
        reversed.merge(
            &delta(&[(Vim, "N j", 9), (App, "file.save", 5)]),
            "2026-12-10",
        );
        let mut forward = UsageTotals::default();
        forward.merge(
            &delta(&[(App, "file.save", 5), (Vim, "N j", 9)]),
            "2026-12-10",
        );
        assert_eq!(
            markdown(UiLanguage::En, &reversed, &app_names(), &leader()),
            markdown(UiLanguage::En, &forward, &app_names(), &leader())
        );
    }

    fn section() -> impl Strategy<Value = UsageSection> {
        prop_oneof![Just(App), Just(Ex), Just(TableEx), Just(Vim)]
    }

    fn counts() -> impl Strategy<Value = BTreeMap<String, u64>> {
        proptest::collection::btree_map(any::<String>(), 0..=MAX_COUNT, 0..6)
    }

    /// 知らない節（節の名前は、知っている節と `since` 以外の、どんな文字列でも）
    fn unknown() -> impl Strategy<Value = BTreeMap<String, BTreeMap<String, u64>>> {
        let name = any::<String>().prop_filter("知っている名前でない", |name| {
            name != SINCE
                && UsageSection::ALL
                    .iter()
                    .all(|section| section.key() != name)
        });
        proptest::collection::btree_map(name, counts(), 0..3)
    }

    fn totals() -> impl Strategy<Value = UsageTotals> {
        (
            proptest::option::of(any::<String>()),
            counts(),
            counts(),
            counts(),
            counts(),
            unknown(),
        )
            .prop_map(|(since, app, ex, table_ex, vim, unknown)| UsageTotals {
                since,
                counts: Counts {
                    app,
                    ex,
                    table_ex,
                    vim,
                },
                unknown,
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
