//! すべてを検索（Search Everywhere）の並べ方: 入力の読み分けと、ファイルとコマンドを混ぜた並び。
//!
//! # 入力の読み分け（[`Query::parse`]）
//!
//! - 先頭が `>`（[`COMMANDS_PREFIX`]）: コマンドだけを探す（[`Query::Commands`]）。`>` のあとの空白は捨てる。
//!   並びは [`fuzzy::rank`] に、最近使ったコマンドを優先するものとして渡したもの。
//! - そのほか: ファイルとコマンドを混ぜて探す（[`Query::Mixed`]）。`:` もふつうの字として探す
//!   （Ex コマンドは Normal の `:` から打つ）。
//!
//! # 入力が空のとき（3 つの段）
//!
//! 上から、直前に使ったコマンド（[`RECENT_COMMANDS_SHOWN`] まで。右に薄く `recently used`）、
//! 開いているタブ（全部）、最近開いたファイル（[`RECENT_FILES_SHOWN`] まで。開いているものは除く）。
//!
//! # 混ぜた並び
//!
//! ファイルの候補（開いているタブと最近開いたファイル）とコマンドの候補を 1 本の列にして [`fuzzy::rank_by`] に渡し、
//! 同じ点数で比べる。一致の良さ（点数・語の順・名前での一致・頭からの一致・間の狭さ。[`fuzzy`] の「並べる順」の
//! 1〜5）→ 段の順
//! （[`TIE_ORDER`]: 開いているタブ → 最近開いたファイル → 最近使ったコマンド → そのほかのコマンド）→
//! 最近使ったコマンドの中は新しい順 → 名前の短い順 → 渡した順（ファイルが先）。
//! 点数が同じときの順を入れ替えるときは [`TIE_ORDER`] だけを変える。
//!
//! 入力があるとき、前に打った文字で選んだ候補は、この並びのあとで一番上に移す（[`super::palette_choices`]）。
//!
//! # 受け取るもの
//!
//! Shell の項目（送る Action・開くタブ）は知らない。比べる文字列と番号だけを受け取り（[`Candidates`]）、
//! 行は渡された並びの番号（[`Row`]）で指す（[`super::ex_palette`] と同じ形）。Shell は番号で項目をそのまま引く。

use std::path::PathBuf;

use super::fuzzy::{self, FuzzyQuery};
use super::go_to_file::{self, Candidate, OpenTab, Source};

/// 先頭に打つと、コマンドだけを探す字
pub const COMMANDS_PREFIX: char = '>';

/// 入力が空のときに出す、直前に使ったコマンドの数
pub const RECENT_COMMANDS_SHOWN: usize = 3;

/// 入力が空のときに出す、最近開いたファイルの数（開いているものは除いて数える）
pub const RECENT_FILES_SHOWN: usize = 10;

/// 点数が同じ（語の順も同じ）ときに上にする段の順。並べ方を変えるときは、ここだけを入れ替える
pub const TIE_ORDER: [Section; 4] = [
    Section::OpenTabs,
    Section::RecentFiles,
    Section::RecentCommands,
    Section::OtherCommands,
];

/// 読み分けた入力（打つたびに一度だけ作る。Parse, Don't Validate）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// ファイルとコマンドを混ぜて探す（打ったまま。`:` もふつうの字）
    Mixed(FuzzyQuery),
    /// 先頭の `>`: コマンドだけを探す（`>` のあとの文字。前の空白は捨てる）
    Commands(FuzzyQuery),
}

impl Query {
    /// 入力欄の文字を読み分ける（total function）。`>` を見るのは先頭の 1 字だけ（前に空白があれば混ぜて探す）
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.strip_prefix(COMMANDS_PREFIX) {
            Some(rest) => Self::Commands(FuzzyQuery::new(rest.trim_start())),
            None => Self::Mixed(FuzzyQuery::new(text)),
        }
    }
}

/// 候補の段（入力が空のときの見出しと、点数が同じときの順に使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// 最近使ったコマンド（入力が空なら右に薄く `recently used`）
    RecentCommands,
    /// 開いているタブ（`open` のラベル）
    OpenTabs,
    /// 最近開いたファイル（開いていないもの）
    RecentFiles,
    /// そのほかのコマンド（入力が空で出すのは、`>` だけを打ったときの、最近使ったものより下）
    OtherCommands,
}

/// ファイルの候補の出どころ（段と、選んだときにすることが変わる）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileOrigin {
    /// 開いているタブ（選ぶとそのタブに移る）
    OpenTab,
    /// 最近開いたファイル（選ぶと新しいタブで開く）
    Recent,
}

impl FileOrigin {
    /// ファイルの検索の候補の出どころから。[`file_candidates`] は同じフォルダのファイルを作らないが、
    /// 渡されたら、開いていないファイルなので最近開いたファイルと同じに扱う（total function）
    #[must_use]
    pub const fn of(source: &Source) -> Self {
        match source {
            Source::Tab(_) => Self::OpenTab,
            Source::Recent | Source::Directory => Self::Recent,
        }
    }

    const fn section(self) -> Section {
        match self {
            Self::OpenTab => Section::OpenTabs,
            Self::Recent => Section::RecentFiles,
        }
    }
}

/// ファイルの候補 1 つ: 出どころと、比べる文字列
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem<'a> {
    pub origin: FileOrigin,
    /// 比べる文字列（最初が名前。Go to File と同じく、ファイル名・フォルダ・出どころの語）
    pub texts: Vec<&'a str>,
}

/// 並べる材料: Shell の項目を、比べる文字列と番号にしたもの
#[derive(Debug, Clone, Copy)]
pub struct Candidates<'a> {
    /// コマンドの項目ごとの、比べる文字列（最初が名前）
    pub commands: &'a [Vec<&'a str>],
    /// 最近使ったコマンドの、[`Self::commands`] の中の番号（新しい順。`RecentCommands::order` が返すもの）。
    /// 範囲の外と 2 度目は無視する
    pub recent_commands: &'a [usize],
    /// ファイルの候補（[`file_candidates`] の順: 開いているタブがタブの並びの順、最近開いたファイルが新しい順）。
    /// 同じファイルを 2 つ入れない（[`file_candidates`] で作れば重ならない）
    pub files: &'a [FileItem<'a>],
}

/// 並べた行の中身（渡した並びの何番目か）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Row {
    /// コマンドの項目（[`Candidates::commands`] の何番目か）
    Command(usize),
    /// ファイルの候補（[`Candidates::files`] の何番目か）
    File(usize),
}

/// 並べた行 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub row: Row,
    pub reason: Reason,
}

/// その行が並んだわけ（描き方が変わる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// 入力が空なので、段に並べた（段の見出しと `recently used` の印に使う）
    Section(Section),
    /// 入力に一致した。一致した文字の位置（その候補の何番目の文字列か・バイトの位置。
    /// [`fuzzy::Ranked::positions`] と同じ形で、強調する範囲は [`fuzzy::emphasis`] で作る）
    Matched(Vec<(usize, usize)>),
}

impl Listed {
    /// 一致した文字の位置（段に並べた行は空）
    #[must_use]
    pub fn positions(&self) -> &[(usize, usize)] {
        match &self.reason {
            Reason::Section(_) => &[],
            Reason::Matched(positions) => positions,
        }
    }

    /// 段に並べた行の段（入力に一致して並んだ行は `None`）
    #[must_use]
    pub const fn section(&self) -> Option<Section> {
        match self.reason {
            Reason::Section(section) => Some(section),
            Reason::Matched(_) => None,
        }
    }

    /// 右に薄く `recently used` を出すか（入力が空で、最近使ったので上に来ているコマンド）
    #[must_use]
    pub fn recently_used(&self) -> bool {
        self.section() == Some(Section::RecentCommands)
    }
}

/// すべてを検索のファイルの候補: 開いているタブ（並びの順）と、最近開いたファイル（新しい順。開いているものは除く）。
/// Go to File の候補から、同じフォルダのファイルを除いたもの
#[must_use]
pub fn file_candidates(tabs: &[OpenTab<'_>], recent: &[PathBuf]) -> Vec<Candidate> {
    go_to_file::candidates(tabs, recent, &[])
}

impl Candidates<'_> {
    /// 入力 `query` で並べる（total function。並びの決まりはこのモジュールの先頭）
    #[must_use]
    pub fn list(&self, query: &Query) -> Vec<Listed> {
        match query {
            Query::Mixed(query) if query.is_empty() => self.at_rest(),
            Query::Mixed(query) => self.mixed(query),
            Query::Commands(query) => self.commands_only(query),
        }
    }

    /// 最近使ったコマンドの番号（新しい順。範囲の外と 2 度目を除く）
    fn recent(&self) -> Vec<usize> {
        let mut recent: Vec<usize> = Vec::new();
        for &index in self.recent_commands {
            if index < self.commands.len() && !recent.contains(&index) {
                recent.push(index);
            }
        }
        recent
    }

    /// `origin` のファイルの候補の番号（渡した順）
    fn files_from(&self, origin: FileOrigin) -> impl Iterator<Item = usize> + '_ {
        self.files
            .iter()
            .enumerate()
            .filter(move |(_, file)| file.origin == origin)
            .map(|(index, _)| index)
    }

    /// 入力が空のとき: 直前に使ったコマンド・開いているタブ・最近開いたファイルの 3 つの段
    fn at_rest(&self) -> Vec<Listed> {
        let commands = self
            .recent()
            .into_iter()
            .take(RECENT_COMMANDS_SHOWN)
            .map(|index| (Row::Command(index), Section::RecentCommands));
        let tabs = self
            .files_from(FileOrigin::OpenTab)
            .map(|index| (Row::File(index), Section::OpenTabs));
        let recent_files = self
            .files_from(FileOrigin::Recent)
            .take(RECENT_FILES_SHOWN)
            .map(|index| (Row::File(index), Section::RecentFiles));
        commands
            .chain(tabs)
            .chain(recent_files)
            .map(|(row, section)| Listed {
                row,
                reason: Reason::Section(section),
            })
            .collect()
    }

    /// ファイルとコマンドを 1 本の列（ファイルが先）にして並べる
    fn mixed(&self, query: &FuzzyQuery) -> Vec<Listed> {
        let texts: Vec<Vec<&str>> = self
            .files
            .iter()
            .map(|file| file.texts.clone())
            .chain(self.commands.iter().cloned())
            .collect();
        let files = self.files.len();
        let row = |index: usize| {
            if index < files {
                Row::File(index)
            } else {
                Row::Command(index - files)
            }
        };
        let ties = self.tie_keys();
        fuzzy::rank_by(query, &texts, |index| {
            ties.get(index).copied().unwrap_or((usize::MAX, 0))
        })
        .into_iter()
        .map(|ranked| Listed {
            row: row(ranked.index),
            reason: Reason::Matched(ranked.positions),
        })
        .collect()
    }

    /// 1 本の列（ファイルが先）の候補ごとの、点数が同じときの鍵（段の順・最近使ったコマンドは新しい順）。
    /// 同点のときの順を決めるのはここと [`TIE_ORDER`] だけ
    fn tie_keys(&self) -> Vec<(usize, usize)> {
        let order = |section: Section| {
            TIE_ORDER
                .iter()
                .position(|&known| known == section)
                .unwrap_or(TIE_ORDER.len())
        };
        let mut newness: Vec<Option<usize>> = vec![None; self.commands.len()];
        for (rank, index) in self.recent().into_iter().enumerate() {
            newness[index] = Some(rank);
        }
        let files = self
            .files
            .iter()
            .map(|file| (order(file.origin.section()), 0));
        let commands = newness.into_iter().map(|newness| match newness {
            Some(rank) => (order(Section::RecentCommands), rank),
            None => (order(Section::OtherCommands), 0),
        });
        files.chain(commands).collect()
    }

    /// `>` のとき: コマンドだけを、最近使ったものを優先して
    fn commands_only(&self, query: &FuzzyQuery) -> Vec<Listed> {
        let recent = self.recent();
        fuzzy::rank(query, self.commands, self.recent_commands)
            .into_iter()
            .map(|ranked| {
                let reason = if query.is_empty() {
                    Reason::Section(if recent.contains(&ranked.index) {
                        Section::RecentCommands
                    } else {
                        Section::OtherCommands
                    })
                } else {
                    Reason::Matched(ranked.positions)
                };
                Listed {
                    row: Row::Command(ranked.index),
                    reason,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
