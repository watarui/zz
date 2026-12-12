//! 測った値の表: 読み書き・周ごとの値の集計・基準との比べ（判定）・人が読む 1 枚の文。
//!
//! ファイルを読み書きするのは終わりの薄い 2 つ（[`read_file`]・[`write_file`]）だけで、ほかは全部、値を受けて値を返す
//! 純粋関数（作った表を渡すだけでテストできる）。
//!
//! # 表の形（タブ区切り。標準ライブラリだけで読め、差分で読める）
//!
//! ```text
//! # commit=<ID> date=<日付> runs=5 gen=v1 os=linux build=release renderer=<描画の名前。なければ ->
//!   kernel=<カーネルの版> gpu=<GPU のドライバの版> rustc=<rustc の版>（どれも、読めなければ `-`）
//! case      metric    kind  unit  median  min  max  n  noisy
//! text-10m  open      time  us    …       …    …    5  0
//! text-10m  rss_peak  mem   kib   …       …    …    5  0
//! text-10m  vim.key   span  us    …       …    …    5  0
//! ```
//!
//! - 上は読みやすいよう空白で揃えてある。実物の区切りはタブ 1 つ。
//! - 1 行目は頭の行（`# ` と `名前=値` の並び。値に空白は書けない）。2 行目は列の名前。3 行目からが値。
//! - 値は全部、符号のない整数。時間とスパンは µs（`us`）、メモリーは KiB（`kib`）。小数を持たないので、判定の境目
//!   （ちょうど 1.15 倍・ちょうど 10 ms）が丸めで動かない。
//! - 読むのは厳しく: 頭の行の知らない名前・足りない名前、知らない列、列の数が違う行、数でない値、空の行、
//!   同じ値（場面・名前・種類）の 2 行目、`min ≤ median ≤ max` でない行は、どれも読み取りの失敗（何行目かを言う）。
//!   書く側も同じ確かめを通すので、**書けたものは必ず読めて、同じ表に戻る**。
//!
//! # 判定（[`compare`]）
//!
//! 軸は中央値。「戻り」は、倍率と増えた量の両方を満たし（時間は 1.15 倍以上かつ 10 ms 以上、メモリーは 1.05 倍以上
//! かつ 5 MiB 以上。[`Thresholds::default`]）、幅が重ならず（今の最小 > 基準の最大）、今の値に印（込んでいた・幅が
//! 広い）がないとき。倍率と量は満たすが幅が重なる・印があるものは「疑い」まで。「速くなった」は、基準と今を入れ替えると
//! 「戻り」の倍率・量・幅になるもの（時間は 1/1.15 倍以下、メモリーは 1/1.05 倍以下）。
//! スパンは判定せず、内訳として出すだけ（[`top_spans`]）。頭の行の `gen`・`os`・`build`・`renderer` が違う表どうしは
//! 比べない（[`Incomparable`]）。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// 列の名前の行（表の 2 行目。これと違う行は読み取りの失敗）
pub const COLUMNS: &str = "case\tmetric\tkind\tunit\tmedian\tmin\tmax\tn\tnoisy";

/// 履歴の列の名前の行（履歴のファイルを新しく作るときに、呼ぶ側が頭に書く）
pub const HISTORY_COLUMNS: &str = "date\tcommit\tcase\tmetric\tmedian";

/// 幅（最大 − 最小）が中央値のこの百分率を超えたら「幅が広い」
pub const WIDE_SPREAD_PERCENT: u64 = 30;

/// 内訳に出すスパンの数
pub const TOP_SPANS: usize = 3;

/// 値の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// 区切りの時間（µs）。判定する
    Time,
    /// 最大メモリー（KiB）。判定する
    Mem,
    /// スパンの合計（µs）。判定しない（内訳）
    Span,
}

impl Kind {
    /// 表に書く名前
    pub fn name(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Mem => "mem",
            Self::Span => "span",
        }
    }

    /// 単位
    pub fn unit(self) -> Unit {
        match self {
            Self::Time | Self::Span => Unit::Micros,
            Self::Mem => Unit::Kib,
        }
    }

    /// 表の名前から
    fn parse(name: &str) -> Option<Self> {
        [Self::Time, Self::Mem, Self::Span]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

/// 値の単位（種類で決まる。表の `unit` の列は、読む人と、読むときの確かめのため）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// µs
    Micros,
    /// KiB
    Kib,
}

impl Unit {
    /// 表に書く名前
    pub fn name(self) -> &'static str {
        match self {
            Self::Micros => "us",
            Self::Kib => "kib",
        }
    }

    /// 人が読む形（µs は ms、KiB は MiB。小数 1 桁へ四捨五入）
    pub fn show(self, value: u64) -> String {
        let value = u128::from(value);
        let (tenths, suffix) = match self {
            Self::Micros => ((value + 50) / 100, "ms"),
            Self::Kib => ((value * 10 + 512) / 1024, "MiB"),
        };
        format!("{}.{} {suffix}", tenths / 10, tenths % 10)
    }
}

/// 何回かぶんの値をまとめたもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// 中央値（偶数個のときは、真ん中の 2 つの平均。端数は切り捨て）
    pub median: u64,
    /// 最小
    pub min: u64,
    /// 最大
    pub max: u64,
    /// 値の数
    pub n: u32,
}

impl Stats {
    /// 周ごとの値から。値が 1 つもなければ `None`
    pub fn of(samples: &[u64]) -> Option<Self> {
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let (min, max) = (*sorted.first()?, *sorted.last()?);
        let upper = *sorted.get(sorted.len() / 2)?;
        let median = if sorted.len().is_multiple_of(2) {
            let lower = *sorted.get(sorted.len() / 2 - 1)?;
            lower + (upper - lower) / 2
        } else {
            upper
        };
        Some(Self {
            median,
            min,
            max,
            n: u32::try_from(sorted.len()).ok()?,
        })
    }

    /// 幅（最大 − 最小）が中央値の [`WIDE_SPREAD_PERCENT`] % を超えるか（ちょうどは超えない）
    pub fn wide_spread(&self) -> bool {
        u128::from(self.max.saturating_sub(self.min)) * 100
            > u128::from(self.median) * u128::from(WIDE_SPREAD_PERCENT)
    }

    /// `中央値 (最小–最大)` の形
    fn show(&self, unit: Unit) -> String {
        let bare = |value| {
            let text = unit.show(value);
            text.split(' ').next().unwrap_or_default().to_string()
        };
        format!(
            "{} ({}–{})",
            unit.show(self.median),
            bare(self.min),
            bare(self.max)
        )
    }
}

/// 表の 1 行（場面の、1 つの値）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 場面の名前
    pub case: String,
    /// 値の名前（区切りの名前・`rss_peak`・スパンの名前）
    pub metric: String,
    /// 種類
    pub kind: Kind,
    /// 中央値・最小・最大・数
    pub stats: Stats,
    /// 印（込んだまま流した回がある・幅が広い）。印の付いた値は「戻り」と言わず「疑い」までにする
    pub noisy: bool,
}

impl Row {
    /// 周ごとの値から 1 行を作る。`crowded` は、機械が込んだまま流した回があったか。
    /// 印は「込んでいた、または幅が広い」。値が 1 つもなければ `None`
    pub fn from_samples(
        case: &str,
        metric: &str,
        kind: Kind,
        samples: &[u64],
        crowded: bool,
    ) -> Option<Self> {
        let stats = Stats::of(samples)?;
        Some(Self {
            case: case.to_string(),
            metric: metric.to_string(),
            kind,
            stats,
            noisy: crowded || stats.wide_spread(),
        })
    }

    /// 表の中でこの行を指すもの
    fn key(&self) -> Key<'_> {
        (&self.case, &self.metric, self.kind)
    }
}

/// 行を指すもの（場面・値の名前・種類）
type Key<'a> = (&'a str, &'a str, Kind);

/// 表の頭の行。値は空でなく、空白を含まない（ないものは `-`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// 測った commit の短い ID
    pub commit: String,
    /// 測った日付
    pub date: String,
    /// 流した回数
    pub runs: u32,
    /// 入力の作り方の版（表では `gen`。違えば比べない）
    pub input_version: String,
    /// OS（違えば比べない）
    pub os: String,
    /// ビルドの種類（違えば比べない）
    pub build: String,
    /// 描画の名前（違えば比べない）
    pub renderer: String,
    /// カーネルの版（読めなければ `-`）
    pub kernel: String,
    /// GPU のドライバの版（読めなければ `-`）
    pub gpu: String,
    /// ビルドに使った rustc の版（読めなければ `-`）
    pub rustc: String,
}

impl Header {
    /// 比べられるかを決める項目（表での名前と値）
    fn comparable_fields(&self) -> [(&'static str, &str); 4] {
        [
            ("gen", &self.input_version),
            ("os", &self.os),
            ("build", &self.build),
            ("renderer", &self.renderer),
        ]
    }

    /// 文字列の項目（表での名前と値。書く順）
    fn text_fields(&self) -> [(&'static str, &str); 9] {
        [
            ("commit", &self.commit),
            ("date", &self.date),
            ("gen", &self.input_version),
            ("os", &self.os),
            ("build", &self.build),
            ("renderer", &self.renderer),
            ("kernel", &self.kernel),
            ("gpu", &self.gpu),
            ("rustc", &self.rustc),
        ]
    }

    /// 測ったときの環境（表での名前と値）。**比べられるかは決めない**: 違っても比べて、戻りが残ったら
    /// 基準の commit を建て直して確かめる（[`Rebuilt`]）。ここは「あとで見て違いが分かる」ためと、
    /// 1 枚に 1 行添えるためにある
    fn environment(&self) -> [(&'static str, &str); 3] {
        [
            ("kernel", &self.kernel),
            ("gpu", &self.gpu),
            ("rustc", &self.rustc),
        ]
    }

    /// 2 つの表の環境の違い（表での名前・基準の値・今の値）。同じなら空
    fn environment_changes(&self, now: &Self) -> Vec<(&'static str, String, String)> {
        self.environment()
            .into_iter()
            .zip(now.environment())
            .filter(|((_, old), (_, new))| old != new)
            .map(|((key, old), (_, new))| (key, old.to_string(), new.to_string()))
            .collect()
    }
}

/// 測った値の表（基準も、今の値も、同じ形）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// 頭の行
    pub header: Header,
    /// 値の行
    pub rows: Vec<Row>,
}

/// 表として書けない・読めないわけ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// 頭の行（`# …`）がない
    NoHeader,
    /// 頭の行の `名前=値` の形でない語
    HeaderWord(String),
    /// 頭の行の知らない名前
    UnknownHeaderKey(String),
    /// 頭の行に同じ名前が 2 度
    RepeatedHeaderKey(String),
    /// 頭の行に足りない名前
    MissingHeaderKey(&'static str),
    /// 頭の行の値が空・空白を含む
    HeaderValue(&'static str),
    /// 列の名前の行が [`COLUMNS`] と違う（知らない列・足りない列・順の違い）
    Columns,
    /// 列の数が違う行
    FieldCount(usize),
    /// 場面や値の名前が空・タブや改行を含む
    Name(String),
    /// 知らない種類
    Kind(String),
    /// 種類と合わない単位
    Unit(String),
    /// 数でない値（列の名前と中身）
    Number(&'static str, String),
    /// 値の数が 0
    NoSamples,
    /// `min ≤ median ≤ max` でない
    Order,
    /// 同じ値（場面・名前・種類）の 2 行目
    Repeated(String, String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoHeader => write!(f, "no header line (`# commit=… date=… …`)"),
            Self::HeaderWord(word) => write!(f, "header word `{word}` is not `key=value`"),
            Self::UnknownHeaderKey(key) => write!(f, "unknown header key `{key}`"),
            Self::RepeatedHeaderKey(key) => write!(f, "header key `{key}` appears twice"),
            Self::MissingHeaderKey(key) => write!(f, "header key `{key}` is missing"),
            Self::HeaderValue(key) => {
                write!(f, "header value of `{key}` is empty or has whitespace")
            }
            Self::Columns => write!(f, "column line is not `{}`", COLUMNS.replace('\t', " ")),
            Self::FieldCount(count) => write!(f, "{count} fields (expected 9)"),
            Self::Name(name) => write!(
                f,
                "name `{}` is empty or has control characters",
                name.escape_debug()
            ),
            Self::Kind(kind) => write!(f, "unknown kind `{kind}`"),
            Self::Unit(unit) => write!(f, "unit `{unit}` does not match the kind"),
            Self::Number(column, value) => write!(f, "`{value}` in `{column}` is not a number"),
            Self::NoSamples => write!(f, "n is 0"),
            Self::Order => write!(f, "min <= median <= max does not hold"),
            Self::Repeated(case, metric) => write!(f, "`{case}` `{metric}` appears twice"),
        }
    }
}

/// 表を読めなかった（何行目の、何が）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 行の番号（1 から）
    pub line: usize,
    /// わけ
    pub problem: Problem,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.problem)
    }
}

/// 頭の行の値として書けるか（空でなく、空白・制御文字がない）
fn is_header_value(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// 場面・値の名前として書けるか（空でなく、タブ・改行などの制御文字がない）
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(char::is_control)
}

/// 1 行の中身が表に書ける形か
fn check_row(row: &Row) -> Result<(), Problem> {
    for name in [&row.case, &row.metric] {
        if !is_name(name) {
            return Err(Problem::Name(name.clone()));
        }
    }
    if row.stats.n == 0 {
        return Err(Problem::NoSamples);
    }
    if row.stats.min > row.stats.median || row.stats.median > row.stats.max {
        return Err(Problem::Order);
    }
    Ok(())
}

impl Table {
    /// 表の文にする。書けない中身（名前のタブ・頭の行の値の空白・同じ値の 2 行目など）なら、そのわけ。
    /// 書けたものは [`Table::parse`] で同じ表に戻る
    pub fn render(&self) -> Result<String, Problem> {
        let mut text = String::from("#");
        for (key, value) in self.header.text_fields() {
            if !is_header_value(value) {
                return Err(Problem::HeaderValue(key));
            }
            let _ = write!(text, " {key}={value}");
            if key == "date" {
                let _ = write!(text, " runs={}", self.header.runs);
            }
        }
        let _ = writeln!(text, "\n{COLUMNS}");
        let mut seen = BTreeSet::new();
        for row in &self.rows {
            check_row(row)?;
            if !seen.insert(row.key()) {
                return Err(Problem::Repeated(row.case.clone(), row.metric.clone()));
            }
            let _ = writeln!(
                text,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                row.case,
                row.metric,
                row.kind.name(),
                row.kind.unit().name(),
                row.stats.median,
                row.stats.min,
                row.stats.max,
                row.stats.n,
                u8::from(row.noisy),
            );
        }
        Ok(text)
    }

    /// 表の文を読む
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut lines = text.lines().enumerate().map(|(at, line)| (at + 1, line));
        let at = |line, problem| ParseError { line, problem };
        let header = match lines.next() {
            Some((line, text)) => parse_header(text).map_err(|problem| at(line, problem))?,
            None => return Err(at(1, Problem::NoHeader)),
        };
        if lines.next().map(|(_, text)| text) != Some(COLUMNS) {
            return Err(at(2, Problem::Columns));
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut seen = BTreeSet::new();
        for (line, text) in lines {
            let row = parse_row(text).map_err(|problem| at(line, problem))?;
            if !seen.insert((row.case.clone(), row.metric.clone(), row.kind)) {
                return Err(at(line, Problem::Repeated(row.case, row.metric)));
            }
            rows.push(row);
        }
        Ok(Self { header, rows })
    }

    /// 行を指すものから行へ
    fn by_key(&self) -> BTreeMap<Key<'_>, &Row> {
        self.rows.iter().map(|row| (row.key(), row)).collect()
    }
}

/// 頭の行を読む
fn parse_header(line: &str) -> Result<Header, Problem> {
    let rest = line.strip_prefix('#').ok_or(Problem::NoHeader)?;
    let mut values: BTreeMap<&str, &str> = BTreeMap::new();
    for word in rest.split_whitespace() {
        let (key, value) = word
            .split_once('=')
            .ok_or_else(|| Problem::HeaderWord(word.to_string()))?;
        if !HEADER_KEYS.contains(&key) {
            return Err(Problem::UnknownHeaderKey(key.to_string()));
        }
        if values.insert(key, value).is_some() {
            return Err(Problem::RepeatedHeaderKey(key.to_string()));
        }
    }
    let get = |key: &'static str| {
        let value = *values.get(key).ok_or(Problem::MissingHeaderKey(key))?;
        if is_header_value(value) {
            Ok(value.to_string())
        } else {
            Err(Problem::HeaderValue(key))
        }
    };
    // 環境の版（2026-12-11 に足した）は、無ければ `-`。それより前に取った表も読めるようにする
    let optional = |key: &'static str| match values.get(key) {
        None => Ok("-".to_string()),
        Some(value) if is_header_value(value) => Ok((*value).to_string()),
        Some(_) => Err(Problem::HeaderValue(key)),
    };
    let runs = get("runs")?;
    Ok(Header {
        commit: get("commit")?,
        date: get("date")?,
        runs: runs.parse().map_err(|_| Problem::Number("runs", runs))?,
        input_version: get("gen")?,
        os: get("os")?,
        build: get("build")?,
        renderer: get("renderer")?,
        kernel: optional("kernel")?,
        gpu: optional("gpu")?,
        rustc: optional("rustc")?,
    })
}

/// 頭の行の名前（これ以外は読み取りの失敗）
const HEADER_KEYS: [&str; 10] = [
    "commit", "date", "runs", "gen", "os", "build", "renderer", "kernel", "gpu", "rustc",
];

/// 値の 1 行を読む
fn parse_row(line: &str) -> Result<Row, Problem> {
    let fields: Vec<&str> = line.split('\t').collect();
    let &[case, metric, kind, unit, median, min, max, n, noisy] = fields.as_slice() else {
        return Err(Problem::FieldCount(fields.len()));
    };
    let kind = Kind::parse(kind).ok_or_else(|| Problem::Kind(kind.to_string()))?;
    if unit != kind.unit().name() {
        return Err(Problem::Unit(unit.to_string()));
    }
    let number = |column: &'static str, value: &str| {
        // `+5` のような、書く側が出さない形は読まない（書いて読むと同じ、を文の側でも保つ）
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Problem::Number(column, value.to_string()));
        }
        value
            .parse::<u64>()
            .map_err(|_| Problem::Number(column, value.to_string()))
    };
    let row = Row {
        case: case.to_string(),
        metric: metric.to_string(),
        kind,
        stats: Stats {
            median: number("median", median)?,
            min: number("min", min)?,
            max: number("max", max)?,
            n: u32::try_from(number("n", n)?).map_err(|_| Problem::Number("n", n.to_string()))?,
        },
        noisy: match noisy {
            "0" => false,
            "1" => true,
            other => return Err(Problem::Number("noisy", other.to_string())),
        },
    };
    check_row(&row)?;
    Ok(row)
}

/// 手順 1 つぶんの時間（場面の再生が書いたものを、呼ぶ側がこの形にして渡す）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepTime {
    /// かかった時間（µs）
    pub micros: u64,
    /// 絵を撮る手順なら、絵の名前（= 区切りの名前）
    pub shot: Option<String>,
}

/// 手順の時間を、区切りごとの合計にする。区切りは絵を撮る手順で、前の絵（か頭）のあとからその絵の前までの
/// 手順の時間の合計が、その絵の名前の値。絵を撮る時間そのものは足さない。終わりの絵のあとの手順は数えない
pub fn segments(steps: &[StepTime]) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut sum: u64 = 0;
    for step in steps {
        if let Some(name) = &step.shot {
            found.push((name.clone(), sum));
            sum = 0;
        } else {
            sum = sum.saturating_add(step.micros);
        }
    }
    found
}

/// 「変わった」と言う境目（倍率と、増えた量の床。両方を満たして初めて言う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// 倍率（百分率。125 = 1.25 倍以上）
    pub ratio_percent: u64,
    /// 増えた量の床（その値の単位で。これ以上）
    pub floor: u64,
}

impl Limit {
    /// `high` が `low` から、倍率も量も境目以上に増えているか
    fn grew(&self, low: &Stats, high: &Stats) -> bool {
        high.median >= low.median
            && u128::from(high.median) * 100
                >= u128::from(low.median) * u128::from(self.ratio_percent)
            && high.median - low.median >= self.floor
    }
}

/// 判定の境目（方針の値。実測ではない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// 時間（µs）
    pub time: Limit,
    /// メモリー（KiB）
    pub mem: Limit,
}

impl Default for Thresholds {
    /// 時間は 1.15 倍以上かつ 10 ms 以上、メモリーは 1.05 倍以上かつ 5 MiB 以上
    ///
    /// 2026-12-11 に、測ったばらつきに合わせて締めた（前は 1.25 倍・10 ms／1.10 倍・20 MiB）。同じ binary を
    /// 5 回流した幅（`(max-min)/median`）は、時間が中央値 3.2 %・9 割の行で 11.2 %、**メモリーは 0.1 %・
    /// 9 割で 2.9 %** だった。環境の違いは比で消える（[`mod@crate::perf`] の前置き「基準 commit を建て直して確かめる」）ので、
    /// 環境のずれ（カーネルの更新でメモリーが一律 +13 % など）を飲み込むための余裕を、ここに持たせなくてよい。
    /// 時間を 1.10 まで締めないのは、幅の広い 1 割の行が空騒ぎになるため。
    fn default() -> Self {
        Self {
            time: Limit {
                ratio_percent: 115,
                floor: 10_000,
            },
            mem: Limit {
                ratio_percent: 105,
                floor: 5 * 1024,
            },
        }
    }
}

/// 「疑い」止まりにしたわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// 幅が重なる（今の最小 ≤ 基準の最大）
    Overlapping,
    /// 込んだまま流した回がある（印があり、幅は広くない）
    Noisy,
    /// 今の値の幅が広い
    WideSpread,
}

impl Reason {
    /// 1 枚に書く語
    pub fn name(self) -> &'static str {
        match self {
            Self::Overlapping => "overlapping",
            Self::Noisy => "noisy",
            Self::WideSpread => "wide spread",
        }
    }
}

/// 1 つの値の判定
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// 戻り（遅くなった・増えた）
    Regression,
    /// 疑い（倍率と量は満たすが、幅が重なる・印がある）
    Suspect(Vec<Reason>),
    /// 速くなった（減った）
    Faster,
    /// 変わらず
    Same,
    /// 今にしかない（場面を足した・区切りの名前を変えた）
    New,
    /// 基準にしかない
    Gone,
}

/// 1 つの値について、基準と今を比べた結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// 場面の名前
    pub case: String,
    /// 値の名前
    pub metric: String,
    /// 種類（時間かメモリー。スパンは判定しない）
    pub kind: Kind,
    /// 判定
    pub verdict: Verdict,
    /// 基準の値（今にしかなければ `None`）
    pub baseline: Option<Stats>,
    /// 今の値（基準にしかなければ `None`）
    pub now: Option<Stats>,
}

impl Finding {
    /// 今 ÷ 基準 の倍率を `1.25` の形で（小数 2 桁へ切り捨て。「1.25」と出ていれば 1.25 倍以上）。
    /// どちらかがない・基準が 0 なら `-`
    pub fn ratio(&self) -> String {
        match (self.baseline, self.now) {
            (Some(baseline), Some(now)) if baseline.median > 0 => {
                let hundredths = u128::from(now.median) * 100 / u128::from(baseline.median);
                format!("{}.{:02}", hundredths / 100, hundredths % 100)
            }
            _ => "-".to_string(),
        }
    }
}

/// 頭の行が違って比べられない（別の入力・OS・ビルド・描画の表）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomparable {
    /// 違っていた項目（表での名前・基準の値・今の値）
    pub differences: Vec<(&'static str, String, String)>,
}

impl std::fmt::Display for Incomparable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "not comparable with the baseline:")?;
        for (key, baseline, now) in &self.differences {
            write!(f, " {key} {baseline} -> {now}")?;
        }
        Ok(())
    }
}

/// 基準と今を比べる。時間とメモリーの値ごとに 1 つの結果を、場面・値の名前の順で返す（表の行の順にはよらない）。
/// スパンの行は結果に入らない。頭の行の `gen`・`os`・`build`・`renderer` が違えば比べない
pub fn compare(
    baseline: &Table,
    now: &Table,
    thresholds: &Thresholds,
) -> Result<Vec<Finding>, Incomparable> {
    comparable(&baseline.header, &now.header)?;
    let (old, new) = (baseline.by_key(), now.by_key());
    let keys: BTreeSet<Key<'_>> = old.keys().chain(new.keys()).copied().collect();
    let mut findings = Vec::new();
    for key in keys {
        let (case, metric, kind) = key;
        let limit = match kind {
            Kind::Time => &thresholds.time,
            Kind::Mem => &thresholds.mem,
            Kind::Span => continue,
        };
        let (before, after) = (old.get(&key), new.get(&key));
        let verdict = match (before, after) {
            (Some(before), Some(after)) => judge(before, after, limit),
            (None, _) => Verdict::New,
            (_, None) => Verdict::Gone,
        };
        findings.push(Finding {
            case: case.to_string(),
            metric: metric.to_string(),
            kind,
            verdict,
            baseline: before.map(|row| row.stats),
            now: after.map(|row| row.stats),
        });
    }
    Ok(findings)
}

/// 2 つの頭の行の表を比べられるか（`gen`・`os`・`build`・`renderer` が同じか）。違えば、違った項目
pub fn comparable(baseline: &Header, now: &Header) -> Result<(), Incomparable> {
    let differences: Vec<_> = baseline
        .comparable_fields()
        .into_iter()
        .zip(now.comparable_fields())
        .filter(|((_, old), (_, new))| old != new)
        .map(|((key, old), (_, new))| (key, old.to_string(), new.to_string()))
        .collect();
    if differences.is_empty() {
        Ok(())
    } else {
        Err(Incomparable { differences })
    }
}

/// 基準 `baseline` のうち、`now` に行のある場面を、まるごと `now` の行に置き換えた表（場面を選んで流した値を
/// 基準にするとき。流さなかった場面の行は基準のまま残す）。場面は基準の順に並べ、基準にない場面は終わりに足す。
/// 頭の行は `now` のもの。比べられない表どうしは混ぜない
pub fn with_cases_replaced(baseline: &Table, now: &Table) -> Result<Table, Incomparable> {
    comparable(&baseline.header, &now.header)?;
    let measured: BTreeSet<&str> = now.rows.iter().map(|row| row.case.as_str()).collect();
    let mut seen = BTreeSet::new();
    let cases: Vec<&str> = baseline
        .rows
        .iter()
        .chain(&now.rows)
        .map(|row| row.case.as_str())
        .filter(|case| seen.insert(*case))
        .collect();
    let rows = cases
        .into_iter()
        .flat_map(|case| {
            let from = if measured.contains(case) {
                now
            } else {
                baseline
            };
            from.rows
                .iter()
                .filter(move |row| row.case == case)
                .cloned()
        })
        .collect();
    Ok(Table {
        header: now.header.clone(),
        rows,
    })
}

/// 1 つの値の判定（基準にも今にもある値）
fn judge(baseline: &Row, now: &Row, limit: &Limit) -> Verdict {
    let (old, new) = (&baseline.stats, &now.stats);
    if limit.grew(old, new) {
        let mut reasons = Vec::new();
        if new.min <= old.max {
            reasons.push(Reason::Overlapping);
        }
        // 印は「込んでいた、または幅が広い」。幅は値から分かるので、広ければそちらを言う
        if new.wide_spread() {
            reasons.push(Reason::WideSpread);
        } else if now.noisy {
            reasons.push(Reason::Noisy);
        }
        if reasons.is_empty() {
            Verdict::Regression
        } else {
            Verdict::Suspect(reasons)
        }
    } else if limit.grew(new, old) && new.max < old.min {
        Verdict::Faster
    } else {
        Verdict::Same
    }
}

/// `case` の場面で、合計（中央値）の増えたスパンを、増えた量の多い順に `count` 個まで（名前と、増えた µs）。
/// 基準にないスパンは 0 からの増えとして数える
pub fn top_spans(baseline: &Table, now: &Table, case: &str, count: usize) -> Vec<(String, u64)> {
    let old = baseline.by_key();
    let mut grown: Vec<(String, u64)> = now
        .rows
        .iter()
        .filter(|row| row.kind == Kind::Span && row.case == case)
        .filter_map(|row| {
            let before = old.get(&row.key()).map_or(0, |row| row.stats.median);
            let delta = row.stats.median.checked_sub(before)?;
            (delta > 0).then(|| (row.metric.clone(), delta))
        })
        .collect();
    grown.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    grown.truncate(count);
    grown
}

/// 判定の数
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// 戻り
    pub regressions: usize,
    /// 疑い
    pub suspects: usize,
    /// 速くなった
    pub faster: usize,
    /// 変わらず
    pub same: usize,
    /// 今にしかない
    pub new: usize,
    /// 基準にしかない
    pub gone: usize,
}

impl Summary {
    /// 結果を数える
    pub fn of(findings: &[Finding]) -> Self {
        let mut summary = Self::default();
        for finding in findings {
            *match finding.verdict {
                Verdict::Regression => &mut summary.regressions,
                Verdict::Suspect(_) => &mut summary.suspects,
                Verdict::Faster => &mut summary.faster,
                Verdict::Same => &mut summary.same,
                Verdict::New => &mut summary.new,
                Verdict::Gone => &mut summary.gone,
            } += 1;
        }
        summary
    }

    /// 比べた結果の終了コード: 戻りがあれば 1、なければ 0（疑いだけなら 0）。
    /// 「測れなかった」の 2 は、呼ぶ側が決める
    pub fn exit_code(&self) -> u8 {
        u8::from(self.regressions > 0)
    }

    /// 要約の 1 行（`perf: 2 regressions, 1 suspect, 0 faster, 97 same (5 runs, 9.4 min)`）。
    /// 新しい・消えた値は、あるときだけ足す
    pub fn line(&self, runs: u32, elapsed_secs: u64) -> String {
        let plural = |count: usize, word: &str| {
            let s = if count == 1 { "" } else { "s" };
            format!("{count} {word}{s}")
        };
        let mut line = format!(
            "perf: {}, {}, {} faster, {} same",
            plural(self.regressions, "regression"),
            plural(self.suspects, "suspect"),
            self.faster,
            self.same
        );
        if self.new > 0 {
            let _ = write!(line, ", {} new", self.new);
        }
        if self.gone > 0 {
            let _ = write!(line, ", {} gone", self.gone);
        }
        // 分は小数 1 桁へ四捨五入（6 秒 = 0.1 分）
        let tenths = (elapsed_secs + 3) / 6;
        let _ = write!(line, " ({runs} runs, {}.{} min)", tenths / 10, tenths % 10);
        line
    }
}

/// 測れなかった場面
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotMeasured {
    /// 場面の名前
    pub case: String,
    /// わけ（場面の結果のファイルの終わりの行など）
    pub detail: String,
}

/// 1 周ぶんの記録
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Round {
    /// 流す前の load のうち、その周でいちばん高かったもの（100 倍した整数。2.10 → 210）
    pub load_hundredths: u32,
    /// load が下がるのを待った秒の合計
    pub waited_secs: u64,
    /// 流すのにかかった秒の合計
    pub took_secs: u64,
    /// 込んだまま流した回の数
    pub crowded: u32,
}

/// 人が読む 1 枚に書くもの
#[derive(Debug, Clone, Copy)]
pub struct Report<'a> {
    /// 表の置き場の名前（機械と描画の組。呼ぶ側が渡す。なければ `-`）
    pub table_name: &'a str,
    /// 今の表
    pub now: &'a Table,
    /// 基準の表（比べなかったら `None`）
    pub baseline: Option<&'a Table>,
    /// 比べた結果（比べなかったら空）
    pub findings: &'a [Finding],
    /// 測れなかった場面
    pub not_measured: &'a [NotMeasured],
    /// 周ごとの記録（1 周目から）
    pub rounds: &'a [Round],
    /// 場面ごとの、遅い手順のログの行の数（判定しない）
    pub slow: &'a [(String, u64)],
    /// 基準 commit を建て直して確かめたなら、その跡（[`Rebuilt`]）
    pub rebuilt: Option<&'a Rebuilt>,
    /// 全体でかかった秒
    pub elapsed_secs: u64,
}

/// 基準 commit を建て直して確かめた結果（1 枚に書く）
///
/// 絶対値の表は、カーネル・ドライバ・rustc が変われば比べる土台にならない（2026-12-11 に、カーネルの更新だけで
/// メモリーが一律 +13 % ずれ、戻り 10 件に見えた）。そこで**戻りが残った場面だけ**、基準の表を取った commit を
/// その場で建てて同じ条件で測り、同じ実行の中の比で決め直す。ここはその跡を残す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebuilt {
    /// 建て直した commit（基準の表の頭にあったもの）
    pub commit: String,
    /// 測り直した場面
    pub cases: Vec<String>,
    /// 表と比べると戻りだったが、建て直した基準と比べたら戻りでなくなった値の数（＝環境の違いだった）
    pub settled: usize,
    /// 建て直した基準と比べても戻りだった値の数
    pub kept: usize,
}

/// 表のセルに書けるようにする（`|` を逃がし、改行を空白に）
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// Markdown の表（頭の行・区切りの行・中身）。中身がなければ `none`
fn markdown_table(out: &mut String, columns: &[&str], rows: &[Vec<String>]) {
    if rows.is_empty() {
        out.push_str("none\n");
        return;
    }
    let _ = writeln!(out, "| {} |", columns.join(" | "));
    let _ = writeln!(out, "|{}", " --- |".repeat(columns.len()));
    for row in rows {
        let cells: Vec<String> = row.iter().map(|text| cell(text)).collect();
        let _ = writeln!(out, "| {} |", cells.join(" | "));
    }
}

/// 比べた結果の表の、どの節にもある列
const FINDING_COLUMNS: [&str; 5] = [
    "case",
    "metric",
    "baseline (min–max)",
    "now (min–max)",
    "ratio",
];

impl Report<'_> {
    /// 1 枚の文（頭は要約の 1 行。続けて、戻り・疑い・速くなった・新しい／消えた・測れなかった・周・遅い手順の数）
    pub fn render(&self) -> String {
        let mut out = Summary::of(self.findings).line(self.now.header.runs, self.elapsed_secs);
        let baseline = self.baseline.map_or_else(
            || "-".to_string(),
            |table| format!("{} ({})", table.header.commit, table.header.date),
        );
        let _ = writeln!(
            out,
            "\nmachine table: {}   commit: {}   baseline: {baseline}",
            self.table_name, self.now.header.commit
        );
        self.render_environment(&mut out);
        self.render_rebuilt(&mut out);
        self.render_findings(&mut out);
        self.render_runs(&mut out);
        out
    }

    /// 環境（カーネル・GPU のドライバ・rustc）が基準と変わっていたら 1 行添える。
    /// 比べるのをやめはしない（戻りが残れば、基準の commit を建て直して確かめる）
    fn render_environment(&self, out: &mut String) {
        let Some(baseline) = self.baseline else {
            return;
        };
        let changes = baseline.header.environment_changes(&self.now.header);
        if changes.is_empty() {
            return;
        }
        let shown = changes
            .iter()
            .map(|(key, old, new)| format!("{key} {old} -> {new}"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "environment changed since the baseline: {shown}");
    }

    /// 基準 commit を建て直して確かめたときの節（比べた場面と、判定が変わった数）
    fn render_rebuilt(&self, out: &mut String) {
        let Some(rebuilt) = self.rebuilt else { return };
        let cases = rebuilt
            .cases
            .iter()
            .map(|case| format!("`{case}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "\nrebuilt baseline commit {} and measured these cases again in this run: {cases}",
            rebuilt.commit
        );
        let _ = writeln!(
            out,
            "({} settled as the environment, {} still a regression; those rows are judged against the rebuilt baseline, not the stored table)",
            rebuilt.settled, rebuilt.kept
        );
    }

    /// 比べた結果の節（戻り・疑い・速くなった・新しい／消えた）
    fn render_findings(&self, out: &mut String) {
        let columns = |extra: &[&'static str]| [FINDING_COLUMNS.as_slice(), extra].concat();
        let shown = |stats: Option<Stats>, kind: Kind| {
            stats.map_or_else(|| "-".to_string(), |stats| stats.show(kind.unit()))
        };
        let spans = |case: &str| {
            let Some(baseline) = self.baseline else {
                return String::new();
            };
            top_spans(baseline, self.now, case, TOP_SPANS)
                .iter()
                .map(|(name, delta)| format!("`{name}` +{}", Unit::Micros.show(*delta)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let rows = |wanted: &dyn Fn(&Verdict) -> Option<Vec<String>>| -> Vec<Vec<String>> {
            self.findings
                .iter()
                .filter_map(|finding| {
                    let extra = wanted(&finding.verdict)?;
                    let mut row = vec![
                        finding.case.clone(),
                        finding.metric.clone(),
                        shown(finding.baseline, finding.kind),
                        shown(finding.now, finding.kind),
                        finding.ratio(),
                    ];
                    if !matches!(
                        finding.verdict,
                        Verdict::Faster | Verdict::New | Verdict::Gone
                    ) {
                        row.push(spans(&finding.case));
                    }
                    row.extend(extra);
                    Some(row)
                })
                .collect()
        };

        out.push_str("\n## Regressions\n");
        let found = rows(&|verdict| (*verdict == Verdict::Regression).then(Vec::new));
        markdown_table(out, &columns(&["top spans"]), &found);

        out.push_str("\n## Suspects\n");
        let found = rows(&|verdict| match verdict {
            Verdict::Suspect(reasons) => {
                let names: Vec<&str> = reasons.iter().map(|reason| reason.name()).collect();
                Some(vec![names.join(", ")])
            }
            _ => None,
        });
        markdown_table(out, &columns(&["top spans", "why"]), &found);

        out.push_str("\n## Faster\n");
        let found = rows(&|verdict| (*verdict == Verdict::Faster).then(Vec::new));
        markdown_table(out, &columns(&[]), &found);
        if !found.is_empty() {
            out.push_str("\nrun again with `--accept` to make these the baseline\n");
        }

        let found = rows(&|verdict| match verdict {
            Verdict::New => Some(vec!["new".to_string()]),
            Verdict::Gone => Some(vec!["gone".to_string()]),
            _ => None,
        });
        if !found.is_empty() {
            out.push_str("\n## New and gone\n");
            markdown_table(out, &columns(&["what"]), &found);
            out.push_str("\n`--accept` puts these into the baseline\n");
        }
    }

    /// 流したことの節（測れなかった場面・周・遅い手順の数）
    fn render_runs(&self, out: &mut String) {
        out.push_str("\n## Not measured\n");
        let found: Vec<Vec<String>> = self
            .not_measured
            .iter()
            .map(|entry| vec![entry.case.clone(), entry.detail.clone()])
            .collect();
        markdown_table(out, &["case", "detail"], &found);

        out.push_str("\n## Runs\n");
        let found: Vec<Vec<String>> = (1..)
            .zip(self.rounds)
            .map(|(number, round): (u32, &Round)| {
                vec![
                    number.to_string(),
                    format!(
                        "{}.{:02}",
                        round.load_hundredths / 100,
                        round.load_hundredths % 100
                    ),
                    round.waited_secs.to_string(),
                    round.took_secs.to_string(),
                    round.crowded.to_string(),
                ]
            })
            .collect();
        markdown_table(
            out,
            &[
                "round",
                "max load",
                "waited (s)",
                "took (s)",
                "crowded runs",
            ],
            &found,
        );

        out.push_str("\n## perf.slow\n");
        let found: Vec<Vec<String>> = self
            .slow
            .iter()
            .map(|(case, count)| vec![case.clone(), count.to_string()])
            .collect();
        markdown_table(out, &["case", "lines"], &found);
    }
}

/// 履歴に足す行（`日付 commit 場面 値の名前 中央値`。時間とメモリーだけで、スパンは入れない）。
/// 表の行の順のまま
pub fn history_rows(table: &Table) -> String {
    let mut text = String::new();
    for row in table.rows.iter().filter(|row| row.kind != Kind::Span) {
        let _ = writeln!(
            text,
            "{}\t{}\t{}\t{}\t{}",
            table.header.date, table.header.commit, row.case, row.metric, row.stats.median
        );
    }
    text
}

/// 基準を動かしたときに履歴へ足す注の行（いつ・どの commit で・なぜ）
pub fn accepted_note(header: &Header, reason: &str) -> String {
    format!(
        "# accepted date={} commit={} reason={}\n",
        header.date,
        header.commit,
        reason.replace(['\n', '\r', '\t'], " ")
    )
}

/// 表のファイルを読めなかった
#[derive(Debug)]
pub enum FileError {
    /// ファイルを読めない
    Io(PathBuf, std::io::Error),
    /// 中身が表でない
    Parse(PathBuf, ParseError),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Parse(path, error) => write!(f, "{}: {error}", path.display()),
        }
    }
}

/// 表のファイルを読む
pub fn read_file(path: &Path) -> Result<Table, FileError> {
    let text =
        std::fs::read_to_string(path).map_err(|error| FileError::Io(path.to_path_buf(), error))?;
    Table::parse(&text).map_err(|error| FileError::Parse(path.to_path_buf(), error))
}

/// 文（表・1 枚）をファイルに書く。親のフォルダがなければ作る
pub fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 頭の行（作り話）
    fn header() -> Header {
        Header {
            commit: "abc1234".to_string(),
            date: "2000-01-02".to_string(),
            runs: 5,
            input_version: "v1".to_string(),
            os: "linux".to_string(),
            build: "release".to_string(),
            renderer: "-".to_string(),
            kernel: "6.12.121".to_string(),
            gpu: "-".to_string(),
            rustc: "1.100.1".to_string(),
        }
    }

    /// 幅のない値（中央値 = 最小 = 最大）
    fn flat(value: u64) -> Stats {
        Stats {
            median: value,
            min: value,
            max: value,
            n: 5,
        }
    }

    fn stats(median: u64, min: u64, max: u64) -> Stats {
        Stats {
            median,
            min,
            max,
            n: 5,
        }
    }

    fn row(case: &str, metric: &str, kind: Kind, stats: Stats) -> Row {
        Row {
            case: case.to_string(),
            metric: metric.to_string(),
            kind,
            stats,
            noisy: false,
        }
    }

    fn table(rows: Vec<Row>) -> Table {
        Table {
            header: header(),
            rows,
        }
    }

    /// 1 つの値どうしを比べた判定
    fn verdict_of(kind: Kind, baseline: Stats, now: Stats) -> Verdict {
        let old = table(vec![row("a", "m", kind, baseline)]);
        let new = table(vec![row("a", "m", kind, now)]);
        let findings = compare(&old, &new, &Thresholds::default()).unwrap();
        assert_eq!(findings.len(), 1);
        findings[0].verdict.clone()
    }

    fn time(baseline: u64, now: u64) -> Verdict {
        verdict_of(Kind::Time, flat(baseline), flat(now))
    }

    fn mem(baseline: u64, now: u64) -> Verdict {
        verdict_of(Kind::Mem, flat(baseline), flat(now))
    }

    /// いろいろな値の入った表（往復と法則のテストで使う）
    fn mixed() -> Table {
        table(vec![
            row("text", "open", Kind::Time, stats(100_000, 98_000, 104_000)),
            row("text", "save", Kind::Time, stats(400_000, 390_000, 410_000)),
            row("text", "idle", Kind::Time, flat(2_000)),
            row("text", "rss_peak", Kind::Mem, flat(500_000)),
            row("text", "vim.key", Kind::Span, flat(30_000)),
            row("line", "open", Kind::Time, stats(50_000, 49_000, 52_000)),
            Row {
                noisy: true,
                ..row("line", "char", Kind::Time, stats(20_000, 10_000, 40_000))
            },
        ])
    }

    // ---- 判定の境目 ----

    /// 倍率の境目: ちょうど 1.15 倍は戻り、わずかに足りなければ変わらず
    #[test]
    fn a_time_at_exactly_the_ratio_is_a_regression_and_just_under_is_not() {
        assert_eq!(time(100_000, 115_000), Verdict::Regression);
        assert_eq!(time(100_000, 114_999), Verdict::Same);
    }

    /// 量の境目: ちょうど 10 ms の増えは戻り、9.999 ms は（倍率を満たしても）変わらず
    #[test]
    fn a_time_at_exactly_the_floor_is_a_regression_and_just_under_is_not() {
        assert_eq!(time(60_000, 70_000), Verdict::Regression);
        assert_eq!(time(30_000, 39_999), Verdict::Same);
    }

    /// 片方だけ満たす: 倍になっても小さい値は変わらず。大きく増えても倍率が足りなければ変わらず
    #[test]
    fn only_the_ratio_or_only_the_amount_is_not_a_regression() {
        assert_eq!(time(2_000, 4_000), Verdict::Same);
        assert_eq!(time(1_000_000, 1_100_000), Verdict::Same);
    }

    /// 幅が重なれば疑い。今の最小が基準の最大とちょうど同じでも重なる。1 でも上なら戻り
    #[test]
    fn overlapping_ranges_make_it_a_suspect() {
        let baseline = stats(100_000, 95_000, 110_000);
        let overlapping = Verdict::Suspect(vec![Reason::Overlapping]);
        let now = |min| stats(130_000, min, 132_000);
        assert_eq!(verdict_of(Kind::Time, baseline, now(105_000)), overlapping);
        assert_eq!(verdict_of(Kind::Time, baseline, now(110_000)), overlapping);
        assert_eq!(
            verdict_of(Kind::Time, baseline, now(110_001)),
            Verdict::Regression
        );
    }

    /// 今の値に印があれば疑い（込んでいた）。幅が広ければ、そのわけを言う。基準の側の印は見ない
    #[test]
    fn a_marked_value_is_a_suspect() {
        let old = row("a", "m", Kind::Time, flat(100_000));
        let new = row("a", "m", Kind::Time, flat(200_000));
        let judge = |old: &Row, new: &Row| {
            let findings = compare(
                &table(vec![old.clone()]),
                &table(vec![new.clone()]),
                &Thresholds::default(),
            )
            .unwrap();
            findings[0].verdict.clone()
        };
        let marked = |row: &Row| Row {
            noisy: true,
            ..row.clone()
        };
        assert_eq!(
            judge(&old, &marked(&new)),
            Verdict::Suspect(vec![Reason::Noisy])
        );
        assert_eq!(judge(&marked(&old), &new), Verdict::Regression);
        let wide = Row {
            stats: stats(200_000, 150_000, 250_000),
            ..marked(&new)
        };
        assert_eq!(
            judge(&old, &wide),
            Verdict::Suspect(vec![Reason::WideSpread])
        );
        let wide_and_overlapping = Row {
            stats: stats(200_000, 100_000, 250_000),
            ..new.clone()
        };
        assert_eq!(
            judge(&old, &wide_and_overlapping),
            Verdict::Suspect(vec![Reason::Overlapping, Reason::WideSpread])
        );
    }

    /// 速くなった: ちょうど 1/1.15 倍（基準が今の 1.15 倍）は速くなった。わずかに足りない・量が足りない・
    /// 幅が重なるものは変わらず
    #[test]
    fn faster_has_the_mirrored_boundaries() {
        assert_eq!(time(115_000, 100_000), Verdict::Faster);
        assert_eq!(time(114_999, 100_000), Verdict::Same);
        assert_eq!(time(39_999, 30_000), Verdict::Same);
        let baseline = stats(115_000, 110_000, 130_000);
        assert_eq!(
            verdict_of(Kind::Time, baseline, stats(100_000, 99_000, 110_000)),
            Verdict::Same
        );
        assert_eq!(
            verdict_of(Kind::Time, baseline, stats(100_000, 99_000, 109_999)),
            Verdict::Faster
        );
    }

    /// 基準が 0 でも、増えた量が床を越えれば戻り（倍率は出せないので `-`）。0 どうしは変わらず
    #[test]
    fn a_zero_baseline_is_judged_by_the_amount() {
        assert_eq!(time(0, 10_000), Verdict::Regression);
        assert_eq!(time(0, 9_999), Verdict::Same);
        assert_eq!(time(0, 0), Verdict::Same);
        assert_eq!(time(10_000, 0), Verdict::Faster);
        let old = table(vec![row("a", "m", Kind::Time, flat(0))]);
        let new = table(vec![row("a", "m", Kind::Time, flat(10_000))]);
        let findings = compare(&old, &new, &Thresholds::default()).unwrap();
        assert_eq!(findings[0].ratio(), "-");
    }

    /// メモリーの境目: 1.05 倍以上かつ 5 MiB（5120 KiB）以上
    #[test]
    fn memory_has_its_own_boundaries() {
        assert_eq!(mem(1_000_000, 1_050_000), Verdict::Regression);
        assert_eq!(mem(1_000_000, 1_049_999), Verdict::Same);
        assert_eq!(mem(100_000, 105_120), Verdict::Regression);
        assert_eq!(mem(100_000, 105_119), Verdict::Same);
        assert_eq!(mem(1_050_000, 1_000_000), Verdict::Faster);
        // 倍率を満たしても、メモリーの床（5 MiB = 5120 KiB）に届かなければ変わらず
        assert_eq!(mem(40_000, 45_119), Verdict::Same);
        assert_eq!(mem(40_000, 45_120), Verdict::Regression);
        // 12-11 に実際にあった、カーネルの更新だけで増えた分（252,720 → 306,196 KiB = 1.21 倍）は、
        // 表と比べるかぎり戻りに見える（だから基準 commit を建て直して比で確かめる）
        assert_eq!(mem(252_720, 306_196), Verdict::Regression);
    }

    /// 基準にない値は「新しい」、今にない値は「消えた」（どちらも戻りに数えない）
    #[test]
    fn values_on_one_side_only_are_new_or_gone() {
        let old = table(vec![
            row("a", "kept", Kind::Time, flat(100_000)),
            row("a", "old", Kind::Time, flat(100_000)),
        ]);
        let new = table(vec![
            row("a", "kept", Kind::Time, flat(100_000)),
            row("a", "fresh", Kind::Time, flat(900_000)),
        ]);
        let findings = compare(&old, &new, &Thresholds::default()).unwrap();
        let verdicts: Vec<(&str, &Verdict)> = findings
            .iter()
            .map(|finding| (finding.metric.as_str(), &finding.verdict))
            .collect();
        assert_eq!(
            verdicts,
            [
                ("fresh", &Verdict::New),
                ("kept", &Verdict::Same),
                ("old", &Verdict::Gone)
            ]
        );
        assert_eq!(findings[0].baseline, None);
        assert_eq!(findings[2].now, None);
        let summary = Summary::of(&findings);
        assert_eq!((summary.new, summary.gone, summary.exit_code()), (1, 1, 0));
    }

    /// 同じ名前でも種類が違えば別の値（時間の `open` とスパンの `open` を取り違えない）
    #[test]
    fn the_same_name_with_another_kind_is_another_value() {
        let old = table(vec![row("a", "open", Kind::Time, flat(100_000))]);
        let new = table(vec![row("a", "open", Kind::Mem, flat(900_000))]);
        let findings = compare(&old, &new, &Thresholds::default()).unwrap();
        let verdicts: Vec<&Verdict> = findings.iter().map(|finding| &finding.verdict).collect();
        assert_eq!(verdicts, [&Verdict::Gone, &Verdict::New]);
    }

    /// スパンは、何倍になっても判定しない（結果に入らない）
    #[test]
    fn spans_are_not_judged() {
        let old = table(vec![row("a", "vim.key", Kind::Span, flat(100_000))]);
        let new = table(vec![row("a", "vim.key", Kind::Span, flat(900_000))]);
        assert_eq!(compare(&old, &new, &Thresholds::default()).unwrap(), []);
    }

    /// 入力の版・OS・ビルド・描画が違う表は比べない。commit・日付・回数の違いは比べてよい
    #[test]
    fn tables_from_another_setup_are_not_compared() {
        let old = mixed();
        let mut new = mixed();
        new.header.commit = "def5678".to_string();
        new.header.date = "2000-01-03".to_string();
        new.header.runs = 3;
        assert!(compare(&old, &new, &Thresholds::default()).is_ok());
        new.header.input_version = "v2".to_string();
        new.header.renderer = "soft".to_string();
        let error = compare(&old, &new, &Thresholds::default()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "not comparable with the baseline: gen v1 -> v2 renderer - -> soft"
        );
        for change in [
            |header: &mut Header| header.os = "macos".to_string(),
            |header: &mut Header| header.build = "debug".to_string(),
        ] {
            let mut new = mixed();
            change(&mut new.header);
            assert!(compare(&old, &new, &Thresholds::default()).is_err());
        }
    }

    /// 場面を選んで基準にするとき: 今の表に行のある場面は、その場面の行をまるごと今の行にし（今にない値は消える）、
    /// ほかの場面の行は基準のまま残す。並びは基準の順で、基準にない場面は終わり。頭の行は今の表のもの
    #[test]
    fn chosen_cases_replace_only_their_own_rows() {
        let old = table(vec![
            row("a", "open", Kind::Time, flat(100)),
            row("b", "open", Kind::Time, flat(200)),
            row("b", "gone", Kind::Time, flat(250)),
            row("c", "open", Kind::Time, flat(300)),
        ]);
        let mut now = table(vec![
            row("d", "open", Kind::Time, flat(400)),
            row("b", "open", Kind::Time, flat(150)),
            row("b", "vim.key", Kind::Span, flat(50)),
        ]);
        now.header.commit = "def5678".to_string();
        let merged = with_cases_replaced(&old, &now).unwrap();
        assert_eq!(merged.header, now.header);
        assert_eq!(
            merged.rows,
            [
                row("a", "open", Kind::Time, flat(100)),
                row("b", "open", Kind::Time, flat(150)),
                row("b", "vim.key", Kind::Span, flat(50)),
                row("c", "open", Kind::Time, flat(300)),
                row("d", "open", Kind::Time, flat(400)),
            ]
        );
        // 書いて読める（同じ値の行が 2 つにならない）
        assert_eq!(Table::parse(&merged.render().unwrap()).unwrap(), merged);
        // 比べられない表どうしは混ぜない
        now.header.build = "debug".to_string();
        assert!(with_cases_replaced(&old, &now).is_err());
    }

    /// 境目は引数で変えられる（番人の番人: 倍率を大きくすると、同じ値が戻りでなくなる）
    #[test]
    fn the_thresholds_are_what_decides() {
        let old = table(vec![row("a", "m", Kind::Time, flat(100_000))]);
        let new = table(vec![row("a", "m", Kind::Time, flat(200_000))]);
        let loose = Thresholds {
            time: Limit {
                ratio_percent: 999,
                floor: 10_000,
            },
            ..Thresholds::default()
        };
        assert_eq!(
            compare(&old, &new, &loose).unwrap()[0].verdict,
            Verdict::Same
        );
        assert_eq!(
            compare(&old, &new, &Thresholds::default()).unwrap()[0].verdict,
            Verdict::Regression
        );
    }

    // ---- 判定の法則 ----

    /// 同じ表どうしは、全部「変わらず」（印のある値も、幅の広い値も）
    #[test]
    fn a_table_compared_with_itself_is_all_same() {
        let findings = compare(&mixed(), &mixed(), &Thresholds::default()).unwrap();
        assert_eq!(findings.len(), 6, "スパン以外の全部の値");
        assert!(
            findings
                .iter()
                .all(|finding| finding.verdict == Verdict::Same)
        );
        let summary = Summary::of(&findings);
        assert_eq!((summary.same, summary.exit_code()), (6, 0));
    }

    /// 今の値を全部 2 倍にすると、床を越える値は「戻り」か（印・幅のあるものは）「疑い」になり、
    /// 床に届かない値は変わらずのまま
    #[test]
    fn doubling_everything_regresses_every_value_over_the_floor() {
        let old = mixed();
        let mut new = mixed();
        for row in &mut new.rows {
            row.stats = stats(row.stats.median * 2, row.stats.min * 2, row.stats.max * 2);
        }
        let findings = compare(&old, &new, &Thresholds::default()).unwrap();
        let verdict = |case: &str, metric: &str| {
            let found = findings
                .iter()
                .find(|finding| finding.case == case && finding.metric == metric);
            found.unwrap().verdict.clone()
        };
        assert_eq!(verdict("text", "open"), Verdict::Regression);
        assert_eq!(verdict("text", "save"), Verdict::Regression);
        assert_eq!(verdict("text", "rss_peak"), Verdict::Regression);
        assert_eq!(verdict("line", "open"), Verdict::Regression);
        assert_eq!(verdict("text", "idle"), Verdict::Same);
        assert_eq!(
            verdict("line", "char"),
            Verdict::Suspect(vec![Reason::Overlapping, Reason::WideSpread])
        );
        assert_eq!(Summary::of(&findings).exit_code(), 1);
    }

    /// 基準と今を入れ替えると、「戻り」と「速くなった」・「新しい」と「消えた」が入れ替わり、「変わらず」はそのまま
    /// （印のない表で。速くなったものは戻りに入らない）
    #[test]
    fn swapping_the_tables_swaps_regression_and_faster() {
        let old = table(vec![
            row("a", "slower", Kind::Time, stats(100_000, 99_000, 101_000)),
            row("a", "quicker", Kind::Time, stats(300_000, 290_000, 310_000)),
            row("a", "steady", Kind::Time, stats(100_000, 99_000, 101_000)),
            row("a", "rss_peak", Kind::Mem, flat(400_000)),
            row("a", "old", Kind::Time, flat(1_000)),
        ]);
        let new = table(vec![
            row("a", "slower", Kind::Time, stats(200_000, 198_000, 202_000)),
            row("a", "quicker", Kind::Time, stats(100_000, 99_000, 101_000)),
            row("a", "steady", Kind::Time, stats(110_000, 109_000, 111_000)),
            row("a", "rss_peak", Kind::Mem, flat(800_000)),
            row("a", "fresh", Kind::Time, flat(1_000)),
        ]);
        let forward = compare(&old, &new, &Thresholds::default()).unwrap();
        let backward = compare(&new, &old, &Thresholds::default()).unwrap();
        let mirrored = |verdict: &Verdict| match verdict {
            Verdict::Regression => Verdict::Faster,
            Verdict::Faster => Verdict::Regression,
            Verdict::New => Verdict::Gone,
            Verdict::Gone => Verdict::New,
            other => other.clone(),
        };
        assert_eq!(forward.len(), 6);
        for (there, back) in forward.iter().zip(&backward) {
            assert_eq!((&there.case, &there.metric), (&back.case, &back.metric));
            assert_eq!(mirrored(&there.verdict), back.verdict, "{}", there.metric);
            assert_eq!((there.baseline, there.now), (back.now, back.baseline));
        }
        let summary = Summary::of(&forward);
        assert_eq!(
            summary,
            Summary {
                regressions: 2,
                suspects: 0,
                faster: 1,
                same: 1,
                new: 1,
                gone: 1
            }
        );
    }

    /// 行の順を変えても、結果は順まで同じ
    #[test]
    fn the_order_of_the_rows_does_not_change_the_findings() {
        let old = mixed();
        let mut new = mixed();
        for row in &mut new.rows {
            row.stats = stats(row.stats.median * 2, row.stats.min * 2, row.stats.max * 2);
        }
        let expected = compare(&old, &new, &Thresholds::default()).unwrap();
        let (mut old_turned, mut new_turned) = (old.clone(), new.clone());
        old_turned.rows.reverse();
        new_turned.rows.rotate_left(3);
        assert_eq!(
            compare(&old_turned, &new_turned, &Thresholds::default()).unwrap(),
            expected
        );
        assert_eq!(
            top_spans(&old_turned, &new_turned, "text", TOP_SPANS),
            top_spans(&old, &new, "text", TOP_SPANS)
        );
    }

    // ---- 集計 ----

    /// 5 つの値の中央値・最小・最大（並んでいなくてよい）
    #[test]
    fn stats_of_five_samples() {
        assert_eq!(
            Stats::of(&[500, 100, 400, 200, 300]),
            Some(Stats {
                median: 300,
                min: 100,
                max: 500,
                n: 5
            })
        );
    }

    /// 偶数個のときは真ん中の 2 つの平均（端数は切り捨て）。1 個ならその値。0 個なら無し
    #[test]
    fn stats_of_an_even_count_one_sample_and_none() {
        assert_eq!(Stats::of(&[400, 100, 200, 300]).unwrap().median, 250);
        assert_eq!(Stats::of(&[100, 101]).unwrap().median, 100);
        assert_eq!(
            Stats::of(&[700]),
            Some(Stats {
                median: 700,
                min: 700,
                max: 700,
                n: 1
            })
        );
        assert_eq!(Stats::of(&[]), None);
        // 大きい値でも、平均の途中であふれない
        assert_eq!(
            Stats::of(&[u64::MAX, u64::MAX - 2]).unwrap().median,
            u64::MAX - 1
        );
    }

    /// 幅が中央値のちょうど 30% は広くない。それを超えると広い
    #[test]
    fn the_spread_is_wide_only_over_the_limit() {
        assert!(!stats(1_000, 900, 1_200).wide_spread());
        assert!(stats(1_000, 900, 1_201).wide_spread());
        assert!(!flat(0).wide_spread());
        assert!(stats(0, 0, 1).wide_spread());
    }

    /// 周ごとの値から行を作ると、幅の広い行と、込んだまま流した行に印が付き、比べると「疑い」になる
    #[test]
    fn a_row_from_wide_or_crowded_samples_is_marked_and_becomes_a_suspect() {
        let calm = [200_000, 201_000, 199_000, 200_500, 200_200];
        let wide = [200_000, 150_000, 290_000, 201_000, 199_000];
        let make = |samples: &[u64], crowded| {
            Row::from_samples("a", "m", Kind::Time, samples, crowded).unwrap()
        };
        assert!(!make(&calm, false).noisy);
        assert!(make(&calm, true).noisy);
        assert!(make(&wide, false).noisy);
        assert_eq!(make(&wide, false).stats, stats(200_000, 150_000, 290_000));
        assert_eq!(Row::from_samples("a", "m", Kind::Time, &[], false), None);

        let old = table(vec![row("a", "m", Kind::Time, flat(100_000))]);
        let verdict = |now: Row| {
            compare(&old, &table(vec![now]), &Thresholds::default()).unwrap()[0]
                .verdict
                .clone()
        };
        assert_eq!(verdict(make(&calm, false)), Verdict::Regression);
        assert_eq!(
            verdict(make(&calm, true)),
            Verdict::Suspect(vec![Reason::Noisy])
        );
        assert_eq!(
            verdict(make(&wide, false)),
            Verdict::Suspect(vec![Reason::WideSpread])
        );
    }

    /// 絵と絵のあいだの手順の合計が区切りの値。絵を撮る時間は足さず、終わりの絵のあとは数えない
    #[test]
    fn segments_sum_the_steps_between_shots() {
        let work = |micros| StepTime { micros, shot: None };
        let shot = |name: &str| StepTime {
            micros: 90_000,
            shot: Some(name.to_string()),
        };
        let steps = [
            work(100),
            work(200),
            shot("first"),
            work(1_000),
            shot("second"),
            shot("empty"),
            work(5_000),
        ];
        assert_eq!(
            segments(&steps),
            [
                ("first".to_string(), 300),
                ("second".to_string(), 1_000),
                ("empty".to_string(), 0)
            ]
        );
        assert_eq!(segments(&[work(100)]), []);
    }

    // ---- 表の読み書き ----

    /// 書いて読むと同じ表に戻り、もう 1 度書くと同じ文になる
    #[test]
    fn a_rendered_table_parses_back_to_the_same_table() {
        let table = mixed();
        let text = table.render().unwrap();
        assert_eq!(Table::parse(&text).unwrap(), table);
        assert_eq!(Table::parse(&text).unwrap().render().unwrap(), text);
        let empty = super::Table {
            header: header(),
            rows: Vec::new(),
        };
        assert_eq!(Table::parse(&empty.render().unwrap()).unwrap(), empty);
    }

    /// 環境の版は、無い表でも読める（2026-12-11 より前に取った表）。あっても比べるのはやめない
    #[test]
    fn the_environment_is_optional_when_reading_an_older_table() {
        let old_shape = "# commit=abc1234 date=2000-01-02 runs=5 gen=v1 os=linux build=release renderer=-\n\
             case\tmetric\tkind\tunit\tmedian\tmin\tmax\tn\tnoisy\n\
             text\topen\ttime\tus\t100000\t98000\t104000\t5\t0\n";
        let table = Table::parse(old_shape).unwrap();
        assert_eq!(
            (
                table.header.kernel.as_str(),
                table.header.gpu.as_str(),
                table.header.rustc.as_str()
            ),
            ("-", "-", "-")
        );
        // 環境が違っても「比べられない」にはしない（戻りが残れば、基準の commit を建て直して確かめる）
        let mut now = table.clone();
        now.header.kernel = "6.12.121".to_string();
        assert!(compare(&table, &now, &Thresholds::default()).is_ok());
    }

    /// 環境が基準と変わっていたら、1 枚に 1 行添える
    #[test]
    fn a_changed_environment_is_said_in_the_report() {
        let baseline = table(vec![row("text", "open", Kind::Time, flat(100_000))]);
        let mut now = baseline.clone();
        now.header.kernel = "6.12.107".to_string();
        now.header.gpu = "595.45.04".to_string();
        let findings = compare(&baseline, &now, &Thresholds::default()).unwrap();
        let report = Report {
            table_name: "box-gpu",
            now: &now,
            baseline: Some(&baseline),
            findings: &findings,
            not_measured: &[],
            rounds: &[],
            slow: &[],
            rebuilt: None,
            elapsed_secs: 10,
        }
        .render();
        assert!(
            report.contains(
                "environment changed since the baseline: kernel 6.12.121 -> 6.12.107, gpu - -> 595.45.04\n"
            ),
            "{report}"
        );
        // 同じ環境なら、その行は出ない
        let same = compare(&baseline, &baseline, &Thresholds::default()).unwrap();
        let quiet = Report {
            now: &baseline,
            findings: &same,
            ..Report {
                table_name: "box-gpu",
                now: &now,
                baseline: Some(&baseline),
                findings: &findings,
                not_measured: &[],
                rounds: &[],
                slow: &[],
                rebuilt: None,
                elapsed_secs: 10,
            }
        }
        .render();
        assert!(!quiet.contains("environment changed"), "{quiet}");
    }

    /// 建て直して確かめたら、1 枚にその跡を書く
    #[test]
    fn rebuilding_the_baseline_is_said_in_the_report() {
        let baseline = table(vec![row("text", "open", Kind::Time, flat(100_000))]);
        let findings = compare(&baseline, &baseline, &Thresholds::default()).unwrap();
        let rebuilt = Rebuilt {
            commit: "abc1234".to_string(),
            cases: vec!["text".to_string(), "line".to_string()],
            settled: 3,
            kept: 1,
        };
        let report = Report {
            table_name: "box-gpu",
            now: &baseline,
            baseline: Some(&baseline),
            findings: &findings,
            not_measured: &[],
            rounds: &[],
            slow: &[],
            rebuilt: Some(&rebuilt),
            elapsed_secs: 10,
        }
        .render();
        assert!(
            report.contains(
                "rebuilt baseline commit abc1234 and measured these cases again in this run: `text`, `line`"
            ),
            "{report}"
        );
        assert!(
            report.contains(
                "\n(3 settled as the environment, 1 still a regression; those rows are judged against the rebuilt baseline, not the stored table)\n"
            ),
            "{report}"
        );
    }

    /// 表の文の形（頭の行・列の名前の行・値の行）
    #[test]
    fn the_rendered_text_has_the_documented_shape() {
        let table = table(vec![
            row("text", "open", Kind::Time, stats(100_000, 98_000, 104_000)),
            Row {
                noisy: true,
                ..row("text", "rss_peak", Kind::Mem, flat(500_000))
            },
            row("text", "vim.key", Kind::Span, flat(30_000)),
        ]);
        assert_eq!(
            table.render().unwrap(),
            "# commit=abc1234 date=2000-01-02 runs=5 gen=v1 os=linux build=release renderer=- \
             kernel=6.12.121 gpu=- rustc=1.100.1\n\
             case\tmetric\tkind\tunit\tmedian\tmin\tmax\tn\tnoisy\n\
             text\topen\ttime\tus\t100000\t98000\t104000\t5\t0\n\
             text\trss_peak\tmem\tkib\t500000\t500000\t500000\t5\t1\n\
             text\tvim.key\tspan\tus\t30000\t30000\t30000\t5\t0\n"
        );
    }

    /// 名前の中の空白と日本語はそのまま往復する
    #[test]
    fn names_with_spaces_survive_the_round_trip() {
        let table = table(vec![row("text 10m", "検索 1 字目", Kind::Time, flat(1))]);
        assert_eq!(Table::parse(&table.render().unwrap()).unwrap(), table);
    }

    /// 書けない中身は、書く前に断る（書けたものは必ず読める）
    #[test]
    fn a_table_that_would_not_parse_back_is_not_rendered() {
        let with = |change: &dyn Fn(&mut Table)| {
            let mut table = mixed();
            change(&mut table);
            table.render().unwrap_err()
        };
        assert_eq!(
            with(&|table| table.rows[0].case = "a\tb".to_string()),
            Problem::Name("a\tb".to_string())
        );
        assert_eq!(
            with(&|table| table.rows[0].metric = String::new()),
            Problem::Name(String::new())
        );
        assert_eq!(
            with(&|table| table.header.renderer = String::new()),
            Problem::HeaderValue("renderer")
        );
        assert_eq!(
            with(&|table| table.header.date = "2000-01-02 03:04".to_string()),
            Problem::HeaderValue("date")
        );
        assert_eq!(with(&|table| table.rows[0].stats.n = 0), Problem::NoSamples);
        assert_eq!(
            with(&|table| table.rows[0].stats.min = u64::MAX),
            Problem::Order
        );
        assert_eq!(
            with(&|table| table.rows.push(table.rows[0].clone())),
            Problem::Repeated("text".to_string(), "open".to_string())
        );
    }

    /// 読めるはずの頭の行（作り話）
    const HEAD: &str =
        "# commit=abc1234 date=2000-01-02 runs=5 gen=v1 os=linux build=release renderer=-";

    /// 頭の行と列の名前の行に、値の行を続けた文
    fn body(line: &str) -> String {
        format!("{HEAD}\n{COLUMNS}\n{line}\n")
    }

    /// 読み取りの失敗の、行の番号とわけ
    fn fails(text: &str) -> (usize, Problem) {
        let error = Table::parse(text).unwrap_err();
        (error.line, error.problem)
    }

    /// 頭の行の知らない名前・足りない名前、知らない列は、読み取りの失敗
    #[test]
    fn a_broken_header_or_column_line_fails_to_parse() {
        let good = body("a\tm\ttime\tus\t20\t10\t30\t5\t0");
        assert!(Table::parse(&good).is_ok());

        assert_eq!(fails(""), (1, Problem::NoHeader));
        assert_eq!(fails(&format!("{COLUMNS}\n")), (1, Problem::NoHeader));
        assert_eq!(
            fails(&good.replace(" os=linux", "")),
            (1, Problem::MissingHeaderKey("os"))
        );
        assert_eq!(
            fails(&good.replace("os=linux", "os=linux host=box")),
            (1, Problem::UnknownHeaderKey("host".to_string()))
        );
        assert_eq!(
            fails(&good.replace("os=linux", "os=linux os=other")),
            (1, Problem::RepeatedHeaderKey("os".to_string()))
        );
        assert_eq!(
            fails(&good.replace("os=linux", "linux")),
            (1, Problem::HeaderWord("linux".to_string()))
        );
        assert_eq!(
            fails(&good.replace("os=linux", "os=")),
            (1, Problem::HeaderValue("os"))
        );
        assert_eq!(
            fails(&good.replace("runs=5", "runs=five")),
            (1, Problem::Number("runs", "five".to_string()))
        );
        assert_eq!(fails(&format!("{HEAD}\n")), (2, Problem::Columns));
        assert_eq!(
            fails(&good.replace("\tnoisy\n", "\tnoisy\tp95\n")),
            (2, Problem::Columns)
        );
        assert_eq!(
            fails(&good.replace("median\tmin", "min\tmedian")),
            (2, Problem::Columns)
        );
    }

    /// 壊れた行は、読み取りの失敗（何行目かを言う）
    #[test]
    fn a_broken_row_fails_to_parse_with_the_line_number() {
        let number = |column, value: &str| Problem::Number(column, value.to_string());
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t10\t30\t5")),
            (3, Problem::FieldCount(8))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t10\t30\t5\t0\t7")),
            (3, Problem::FieldCount(10))
        );
        assert_eq!(fails(&body("")), (3, Problem::FieldCount(1)));
        assert_eq!(
            fails(&body("# note")),
            (3, Problem::FieldCount(1)),
            "注の行は表には書けない"
        );
        assert_eq!(
            fails(&body("a\tm\tcount\tus\t20\t10\t30\t5\t0")),
            (3, Problem::Kind("count".to_string()))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tms\t20\t10\t30\t5\t0")),
            (3, Problem::Unit("ms".to_string()))
        );
        assert_eq!(
            fails(&body("a\tm\tmem\tus\t20\t10\t30\t5\t0")),
            (3, Problem::Unit("us".to_string()))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t2.5\t10\t30\t5\t0")),
            (3, number("median", "2.5"))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t-1\t30\t5\t0")),
            (3, number("min", "-1"))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t10\t+30\t5\t0")),
            (3, number("max", "+30"))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t10\t\t5\t0")),
            (3, number("max", ""))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t10\t30\t5\tyes")),
            (3, number("noisy", "yes"))
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t10\t30\t0\t0")),
            (3, Problem::NoSamples)
        );
        assert_eq!(
            fails(&body("a\tm\ttime\tus\t20\t25\t30\t5\t0")),
            (3, Problem::Order)
        );
        assert_eq!(
            fails(&body("\tm\ttime\tus\t20\t10\t30\t5\t0")),
            (3, Problem::Name(String::new()))
        );
        let twice = body("a\tm\ttime\tus\t20\t10\t30\t5\t0\na\tm\ttime\tus\t20\t10\t30\t5\t0");
        assert_eq!(
            fails(&twice),
            (4, Problem::Repeated("a".to_string(), "m".to_string()))
        );
        assert_eq!(
            Table::parse(&twice).unwrap_err().to_string(),
            "line 4: `a` `m` appears twice"
        );
    }

    /// ファイルに書いて読むと同じ表（親のフォルダは作る）。ないファイル・表でないファイルは、パスつきの失敗
    #[test]
    fn a_table_survives_the_file() {
        let dir = std::env::temp_dir().join(format!("xtask-perf-table-{}", std::process::id()));
        let path = dir.join("nested").join("last.tsv");
        let table = mixed();
        write_file(&path, &table.render().unwrap()).unwrap();
        assert_eq!(read_file(&path).unwrap(), table);
        write_file(&path, "not a table\n").unwrap();
        let error = read_file(&path).unwrap_err().to_string();
        assert!(error.ends_with("last.tsv: line 1: no header line (`# commit=… date=… …`)"));
        assert!(matches!(
            read_file(&dir.join("missing.tsv")),
            Err(FileError::Io(..))
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ---- 知らせる文 ----

    /// 人が読む形: µs は ms、KiB は MiB（小数 1 桁へ四捨五入）。倍率は切り捨て
    #[test]
    fn values_are_shown_in_ms_and_mib() {
        assert_eq!(Unit::Micros.show(0), "0.0 ms");
        assert_eq!(Unit::Micros.show(1_250_000), "1250.0 ms");
        assert_eq!(Unit::Micros.show(1_949), "1.9 ms");
        assert_eq!(Unit::Micros.show(1_950), "2.0 ms");
        assert_eq!(Unit::Kib.show(1_024), "1.0 MiB");
        assert_eq!(Unit::Kib.show(20_480), "20.0 MiB");
        assert_eq!(Unit::Kib.show(1_536), "1.5 MiB");
        assert_eq!(
            stats(100_000, 98_000, 104_000).show(Unit::Micros),
            "100.0 ms (98.0–104.0)"
        );
        let ratio = |baseline, now| {
            Finding {
                case: String::new(),
                metric: String::new(),
                kind: Kind::Time,
                verdict: Verdict::Same,
                baseline: Some(flat(baseline)),
                now: Some(flat(now)),
            }
            .ratio()
        };
        assert_eq!(ratio(100_000, 125_000), "1.25");
        assert_eq!(ratio(100_000, 124_999), "1.24");
        assert_eq!(ratio(300_000, 100_000), "0.33");
        assert_eq!(ratio(100_000, 1_005_000), "10.05");
    }

    /// 要約の 1 行（単数と複数・分の丸め・新しい／消えたは、あるときだけ）
    #[test]
    fn the_summary_line() {
        let summary = Summary {
            regressions: 2,
            suspects: 1,
            faster: 0,
            same: 97,
            new: 0,
            gone: 0,
        };
        assert_eq!(
            summary.line(5, 564),
            "perf: 2 regressions, 1 suspect, 0 faster, 97 same (5 runs, 9.4 min)"
        );
        let summary = Summary {
            regressions: 1,
            suspects: 0,
            faster: 3,
            same: 10,
            new: 2,
            gone: 1,
        };
        assert_eq!(
            summary.line(3, 60),
            "perf: 1 regression, 0 suspects, 3 faster, 10 same, 2 new, 1 gone (3 runs, 1.0 min)"
        );
        assert_eq!(summary.exit_code(), 1);
        assert_eq!(Summary::default().exit_code(), 0);
    }

    /// 増えたスパンを、増えた量の多い順に 3 つまで（減ったもの・別の場面のものは出さない。新しいスパンは 0 から）
    #[test]
    fn top_spans_are_the_ones_that_grew_most() {
        let span = |case: &str, name: &str, value| row(case, name, Kind::Span, flat(value));
        let old = table(vec![
            span("a", "paint", 100_000),
            span("a", "layout", 50_000),
            span("a", "search", 80_000),
            span("a", "key", 10_000),
            span("b", "paint", 1_000),
        ]);
        let new = table(vec![
            span("a", "paint", 400_000),
            span("a", "layout", 60_000),
            span("a", "search", 20_000),
            span("a", "key", 11_000),
            span("a", "fresh", 5_000),
            span("b", "paint", 900_000),
            row("a", "open", Kind::Time, flat(900_000)),
        ]);
        assert_eq!(
            top_spans(&old, &new, "a", TOP_SPANS),
            [
                ("paint".to_string(), 300_000),
                ("layout".to_string(), 10_000),
                ("fresh".to_string(), 5_000)
            ]
        );
        assert_eq!(top_spans(&old, &new, "none", TOP_SPANS), []);
    }

    /// 1 枚の文の全体（戻り・疑い・速くなった・新しい・測れなかった・周・遅い手順の数）
    #[test]
    fn the_report() {
        let old = table(vec![
            row("text", "save", Kind::Time, stats(400_000, 390_000, 410_000)),
            row("text", "open", Kind::Time, stats(100_000, 98_000, 104_000)),
            row("text", "undo", Kind::Time, flat(300_000)),
            row("text", "idle", Kind::Time, flat(2_000)),
            row("text", "rss_peak", Kind::Mem, flat(512_000)),
            row("text", "editor.paint", Kind::Span, flat(100_000)),
            row("text", "vim.key", Kind::Span, flat(30_000)),
        ]);
        let mut new = table(vec![
            row("text", "save", Kind::Time, stats(800_000, 790_000, 810_000)),
            row("text", "open", Kind::Time, stats(150_000, 100_000, 152_000)),
            row("text", "undo", Kind::Time, flat(100_000)),
            row("text", "idle", Kind::Time, flat(2_000)),
            row("text", "rss_peak", Kind::Mem, flat(512_000)),
            row("text", "fresh", Kind::Time, flat(1_000)),
            row("text", "editor.paint", Kind::Span, flat(400_000)),
            row("text", "vim.key", Kind::Span, flat(30_500)),
        ]);
        new.header.commit = "def5678".to_string();
        let findings = compare(&old, &new, &Thresholds::default()).unwrap();
        let report = Report {
            table_name: "box-gpu",
            now: &new,
            baseline: Some(&old),
            findings: &findings,
            not_measured: &[NotMeasured {
                case: "csv".to_string(),
                detail: "FAILED: step 3 | timeout".to_string(),
            }],
            rounds: &[
                Round {
                    load_hundredths: 210,
                    waited_secs: 0,
                    took_secs: 100,
                    crowded: 0,
                },
                Round {
                    load_hundredths: 905,
                    waited_secs: 300,
                    took_secs: 120,
                    crowded: 1,
                },
            ],
            slow: &[("text".to_string(), 4)],
            rebuilt: None,
            elapsed_secs: 564,
        };
        let expected = "\
perf: 1 regression, 1 suspect, 1 faster, 2 same, 1 new (5 runs, 9.4 min)
machine table: box-gpu   commit: def5678   baseline: abc1234 (2000-01-02)

## Regressions
| case | metric | baseline (min–max) | now (min–max) | ratio | top spans |
| --- | --- | --- | --- | --- | --- |
| text | save | 400.0 ms (390.0–410.0) | 800.0 ms (790.0–810.0) | 2.00 | `editor.paint` +300.0 ms, `vim.key` +0.5 ms |

## Suspects
| case | metric | baseline (min–max) | now (min–max) | ratio | top spans | why |
| --- | --- | --- | --- | --- | --- | --- |
| text | open | 100.0 ms (98.0–104.0) | 150.0 ms (100.0–152.0) | 1.50 | `editor.paint` +300.0 ms, `vim.key` +0.5 ms | overlapping, wide spread |

## Faster
| case | metric | baseline (min–max) | now (min–max) | ratio |
| --- | --- | --- | --- | --- |
| text | undo | 300.0 ms (300.0–300.0) | 100.0 ms (100.0–100.0) | 0.33 |

run again with `--accept` to make these the baseline

## New and gone
| case | metric | baseline (min–max) | now (min–max) | ratio | what |
| --- | --- | --- | --- | --- | --- |
| text | fresh | - | 1.0 ms (1.0–1.0) | - | new |

`--accept` puts these into the baseline

## Not measured
| case | detail |
| --- | --- |
| csv | FAILED: step 3 \\| timeout |

## Runs
| round | max load | waited (s) | took (s) | crowded runs |
| --- | --- | --- | --- | --- |
| 1 | 2.10 | 0 | 100 | 0 |
| 2 | 9.05 | 300 | 120 | 1 |

## perf.slow
| case | lines |
| --- | --- |
| text | 4 |
";
        assert_eq!(report.render(), expected);
    }

    /// 比べなかったとき（基準がない）の 1 枚は、頭の 1 行と、どの節も `none`
    #[test]
    fn the_report_without_a_baseline() {
        let now = mixed();
        let report = Report {
            table_name: "-",
            now: &now,
            baseline: None,
            findings: &[],
            not_measured: &[],
            rounds: &[],
            slow: &[],
            rebuilt: None,
            elapsed_secs: 30,
        };
        assert_eq!(
            report.render(),
            "perf: 0 regressions, 0 suspects, 0 faster, 0 same (5 runs, 0.5 min)\n\
             machine table: -   commit: abc1234   baseline: -\n\
             \n## Regressions\nnone\n\
             \n## Suspects\nnone\n\
             \n## Faster\nnone\n\
             \n## Not measured\nnone\n\
             \n## Runs\nnone\n\
             \n## perf.slow\nnone\n"
        );
    }

    /// 履歴の行は時間とメモリーの中央値だけ（スパンは入れない）。基準を動かした注の行は 1 行に収める
    #[test]
    fn history_rows_and_the_accepted_note() {
        let table = table(vec![
            row("text", "open", Kind::Time, stats(100_000, 98_000, 104_000)),
            row("text", "rss_peak", Kind::Mem, flat(500_000)),
            row("text", "vim.key", Kind::Span, flat(30_000)),
        ]);
        assert_eq!(
            history_rows(&table),
            "2000-01-02\tabc1234\ttext\topen\t100000\n\
             2000-01-02\tabc1234\ttext\trss_peak\t500000\n"
        );
        assert_eq!(HISTORY_COLUMNS.split('\t').count(), 5);
        assert_eq!(
            accepted_note(&table.header, "made the search\nfaster"),
            "# accepted date=2000-01-02 commit=abc1234 reason=made the search faster\n"
        );
    }
}
