//! 検索・置換（パレットのあいまい検索は [`crate::app::fuzzy`]）
//!
//! 範囲はすべて UTF-8 のバイトオフセット。
//!
//! 正規表現を使わない場合（[`PatternKind::Literal`]）、パターンと置換文字列は文字どおりに扱う。
//! 正規表現を使う場合（[`PatternKind::Regex`]）、パターンは `regex` crate の文法、置換文字列は
//! `$1` で参照し `\` で逃がす規則（[`Replacement`] を参照）。
//! どちらも `^` `$` は行の先頭・末尾に一致する。
//!
//! 設計:
//! - Parse, Don't Validate: [`Pattern::new`] は smart constructor で、正規表現を組み立てた値を返す。
//!   不正なパターンの [`Pattern`] は作れないので、検索・置換の関数は `Result` を返さない total function になる。
//!   パターンは作るときに一度だけ組み立てる。
//! - 「正規表現か」「大文字小文字を区別するか」は `Bool` でなく [`PatternKind`] と [`CaseSensitivity`]。
//!   前方・後方も [`Direction`]。
//! - 置換文字列も一度だけ読んで [`Replacement`] にする。
//!
//! 正規表現の文法の制限と注意:
//! - パターンの中の後方参照（`(a)\1`）、先読み・後読み（`(?=…)` `(?<=…)`）、
//!   アトミックグループ・強欲な量指定子（`(?>…)` `a*+`）は使えない（不正なパターンになる）。
//! - `.` は `\n` 以外のすべてに一致する（`\r` や U+2028 にも一致する）。
//!   `$` は `\n` の前だけに一致する（`\r` の前では一致しない）。テキストは LF に正規化して持つので、ふだんは問題にならない。
//! - [`Pattern::replace_at`] で範囲の先頭から一致を調べるとき、範囲より前の文字も見る（`^` や `\b` が行の途中で
//!   一致しない）。範囲の先頭をテキストの先頭とはみなさない。
//!
//! 次の一致（[`Pattern::find_next`]）は、テキストの頭からすべての一致を集めずに探す。手間は探し始めた所の行頭から
//! 見つかった一致までの長さで決まる（大きいテキストでも、打つたび・Enter のたびに全体をなめない）。
//! どちらの向きも、探し始めた所の行頭から順に探す（[`Pattern::matches_from`]）ので、行をまたがない一致なら、頭から
//! 順に集めた一致（[`Pattern::matches`]）のうちの 1 つになる（貪欲な一致の途中から探しても、そのしっぽは選ばない。
//! 自分に重なる一致（`aaaa` の `aa`）も一覧とずれない）。行の頭が [`OVERHANG`] より前なら、そこから探し始める:
//! - 前へは、探し始めた所以降で始まる最初の一致。
//! - 後ろへは、探し始めた所より前で始まる最後の一致。見つからなければ、見る所を倍々に前へ広げる。探し始めた所から
//!   [`OVERHANG`] 先までを読み、読んだ所の端で終わる一致は全文を相手に確かめ直す（端をテキストの終わりとみなさない）。

pub mod match_marks;
pub mod occurrence;
mod replacement;

use std::ops::Range;

use crate::i18n::Message;
use crate::user_text::UserText;

use regex::{Captures, Regex, RegexBuilder};

pub use replacement::{CaseChange, Replacement, ReplacementPiece};
pub(crate) use replacement::{lower, upper};

/// パターンの読み方
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PatternKind {
    /// 文字どおりに探す
    #[default]
    Literal,
    /// 正規表現（`regex` crate の文法）
    Regex,
}

/// 大文字小文字を区別するか
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaseSensitivity {
    #[default]
    Insensitive,
    Sensitive,
}

/// 次の一致を探す向き
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Forward,
    Backward,
}

/// 探す所の外に読む長さ（バイト）。
///
/// 後ろへ探すときは、探し始めた所よりこれだけ先までを読み（そこより後ろに一致がないとき、テキストの終わりまで
/// 探しに行かない）、最初はこれだけ前の行頭から探す。画面に見えている所の一致を探すときも、見えている所の前後に
/// これだけ読む。これより長い一致は、読んだ所の端で切れることがある
pub const OVERHANG: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternError {
    /// 正規表現として読めないパターン
    InvalidPattern {
        /// 利用者が入力したパターン
        pattern: String,
        /// `regex` crate のエラーの説明
        reason: String,
    },
}

impl PatternError {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::InvalidPattern { pattern, reason } => {
                crate::message!("Invalid regular expression: {}\n{}", pattern, reason)
            }
        }
    }
}

/// 英語の文
impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for PatternError {}

/// 検証済みの検索クエリ。
///
/// 不透明型: フィールドは公開せず、[`Pattern::new`]（smart constructor）でだけ作る。
/// 組み立てた正規表現を持つので、不正なパターンを持つクエリはありえない（Make Illegal States Unrepresentable）。
/// 空のパターンは「何にも一致しない」クエリになる。
///
/// `Debug` は手書き: 組み立てた正規表現の `Debug` はパターンをそのまま出すので、出さない（検索語は伏せた形で出る）
#[derive(Clone)]
pub struct Pattern {
    text: UserText,
    kind: PatternKind,
    case: CaseSensitivity,
    /// 空のパターンなら `None`
    regex: Option<Regex>,
}

/// 正規表現はパターンと設定から決まるので、比べるのはパターンと設定だけ
impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text && self.kind == other.kind && self.case == other.case
    }
}

impl Eq for Pattern {}

/// 正規表現（`regex`）はパターンと設定から決まり、`Debug` が検索語をそのまま出すので書かない
impl std::fmt::Debug for Pattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pattern")
            .field("text", &self.text)
            .field("kind", &self.kind)
            .field("case", &self.case)
            .finish_non_exhaustive()
    }
}

/// [`Pattern::replace_at`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub text: String,
    /// 置換後のテキストで、置き換えた部分の範囲
    pub replaced_range: Range<usize>,
}

/// すべて置き換えるとき（[`Pattern::replace_all`] [`Pattern::replace_span`]）の、空の一致の扱い
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyMatches {
    /// 空の一致は置き換えない。置き換えるのは [`Pattern::matches`] で数える一致と同じ所だけ（検索バーのすべて置換）
    Skipped,
    /// Vim の `:s///g` と同じ規則で、空の一致も置き換える（テキストは改行を含まない 1 行とみなす）。
    /// 空でない一致のすぐ後ろの空の一致は飛ばす。一致のあと（飛ばしたあとも）で行末に着いたら、行末の空の一致は
    /// 置き換えない。`a*` で `baaac` を `X` に置き換えると `XbXc`、`x*` で `abc` を `-` に置き換えると `-a-b-c`。
    /// 空の行と、行末にしか一致しない `$` は置き換える
    LikeVim,
}

/// [`Pattern::replace_all`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceAllResult {
    pub text: String,
    /// 置き換えた数
    pub count: usize,
    /// 置換後のテキストで、最後に置き換えた部分の範囲（置き換えなければ `None`）
    pub last_replaced: Option<Range<usize>>,
}

/// [`Pattern::replace_span`] の結果: すべての一致を置き換えるのと同じになる、1 か所の置き換え
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanReplaced {
    /// 元のテキストで、最初の一致の頭から最後の一致の終わりまで
    pub range: Range<usize>,
    /// `range` に入れる文字列（一致の間の文字は元のまま）
    pub text: String,
    /// 置き換えた数（1 以上）
    pub count: usize,
    /// 置換後のテキスト全体で、最後に置き換えた部分の範囲
    pub last_replaced: Range<usize>,
}

impl Pattern {
    /// パターンを読んで検索クエリを作る（smart constructor）。
    ///
    /// # Errors
    ///
    /// 正規表現として読めないパターン（[`PatternKind::Literal`] でも、大きすぎて組み立てられないとき）なら
    /// [`PatternError::InvalidPattern`]。
    pub fn new(
        pattern: &str,
        kind: PatternKind,
        case: CaseSensitivity,
    ) -> Result<Self, PatternError> {
        let regex = if pattern.is_empty() {
            None
        } else {
            let source = match kind {
                PatternKind::Literal => regex::escape(pattern),
                PatternKind::Regex => pattern.to_string(),
            };
            let regex = RegexBuilder::new(&source)
                .case_insensitive(case == CaseSensitivity::Insensitive)
                .multi_line(true)
                .build()
                .map_err(|error| PatternError::InvalidPattern {
                    pattern: pattern.to_string(),
                    reason: error.to_string(),
                })?;
            Some(regex)
        };
        Ok(Self {
            text: pattern.into(),
            kind,
            case,
            regex,
        })
    }

    #[must_use]
    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    #[must_use]
    pub fn kind(&self) -> PatternKind {
        self.kind
    }

    #[must_use]
    pub fn case_sensitivity(&self) -> CaseSensitivity {
        self.case
    }

    /// 組み立てた正規表現（Vim の `:g` などで行ごとに使う）。空のパターンなら `None`。
    #[must_use]
    pub fn regex(&self) -> Option<&Regex> {
        self.regex.as_ref()
    }

    /// 一致する範囲を前から順に返す。空の一致は除く。
    pub fn matches<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.regex
            .iter()
            .flat_map(move |regex| regex.find_iter(text))
            .map(|found| found.range())
            .filter(|range| !range.is_empty())
    }

    /// 一致する範囲をすべて返す。空の一致は除く（[`Self::matches`] を集めたもの。テストで、頭から順に集めた一致の
    /// 手本に使う）
    #[cfg(test)]
    #[must_use]
    pub(crate) fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.matches(text).collect()
    }

    /// `from` から探し始めて、一致する範囲を前から順に返す。空の一致は除く。
    ///
    /// 最初に返すのは `from` 以降で始まる最も左の一致。`from` より前の文字も `^` や `\b` の判じに使う（`from` を
    /// テキストの頭とはみなさない）。`from` が文字の途中なら次の文字から、テキストの外なら何も返さない。
    /// `from` が 0 なら [`Self::matches`] と同じ
    pub fn matches_from<'a>(
        &'a self,
        text: &'a str,
        from: usize,
    ) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut at = (from <= text.len()).then(|| text.ceil_char_boundary(from));
        std::iter::from_fn(move || {
            let regex = self.regex.as_ref()?;
            loop {
                let found = regex.find_at(text, at?)?;
                if found.is_empty() {
                    // 同じ所で何度も一致しないように 1 文字進める。末尾なら終わり
                    at = text[found.end()..]
                        .chars()
                        .next()
                        .map(|next| found.end() + next.len_utf8());
                    continue;
                }
                at = Some(found.end());
                return Some(found.range());
            }
        })
    }

    /// `from` から `direction` の向きへ次の一致を探す。端まで行ったら反対側から探し直す。
    ///
    /// 前方検索は `from` 以降で始まる最初の一致、後方検索は `from` より前で始まる一致のうち最後のものを返す
    /// （どちらも全体を集めずに、行頭から探す。決まりはモジュールの説明）。
    #[must_use]
    pub fn find_next(&self, text: &str, from: usize, direction: Direction) -> Option<Range<usize>> {
        match direction {
            Direction::Forward => self
                .find_from(text, from)
                .or_else(|| self.matches(text).next()),
            Direction::Backward => self
                .find_before(text, from)
                .or_else(|| self.find_before(text, text.len())),
        }
    }

    /// `from` 以降で始まる最初の一致。
    ///
    /// `from` の行頭（[`scan_start`]）から順に探し、`from` 以降で始まる最初のものを返す（`from` の手前から続く一致の
    /// しっぽは選ばない）。行をまたがない一致なら、テキストの頭から順に集めた一致のうち、`from` 以降で始まる最初のもの
    fn find_from(&self, text: &str, from: usize) -> Option<Range<usize>> {
        self.matches_from(text, scan_start(text, from))
            .find(|range| range.start >= from)
    }

    /// `before` より前で始まる一致のうち、最後のもの。
    ///
    /// `before` の少し前の行頭から順に探し、なければ見る所を倍々に前へ広げる（行頭から探すので、行をまたがない
    /// 一致は、テキストの頭から順に集めた一致と同じものが見つかる）。読むのは `before` から [`OVERHANG`] 先まで
    fn find_before(&self, text: &str, before: usize) -> Option<Range<usize>> {
        let before = before.min(text.len());
        let haystack = &text[..text.floor_char_boundary(before.saturating_add(OVERHANG))];
        let mut start = before;
        let mut reach = OVERHANG;
        loop {
            // 前に見た所より必ず前から探す（長い行では、同じ行頭から探し直さない）
            let probe = before.saturating_sub(reach).min(start.saturating_sub(1));
            start = line_start(text, probe);
            let last = self.last_before(text, haystack, start, before);
            if last.is_some() || start == 0 {
                return last;
            }
            reach = reach.saturating_mul(2);
        }
    }

    /// `haystack`（`text` の頭の部分）を `start` から順に探した一致のうち、`before` より前で始まる最後のもの。
    ///
    /// 最後の一致が `haystack` の端で終わっていたら、端をテキストの終わりとみなした（`$`・`\b`）か、一致が端で
    /// 切れたかもしれないので、全文を相手に確かめ直す: 同じ所で始まる一致があれば、その全体。なければ、そこから全文を
    /// 探し直した最後のもの（それもなければ、1 つ前の一致）
    fn last_before(
        &self,
        text: &str,
        haystack: &str,
        start: usize,
        before: usize,
    ) -> Option<Range<usize>> {
        let mut previous = None;
        let mut last = None;
        for range in self
            .matches_from(haystack, start)
            .take_while(|range| range.start < before)
        {
            previous = last.replace(range);
        }
        match last {
            Some(cut) if cut.end == haystack.len() && haystack.len() < text.len() => {
                match self.matches_from(text, cut.start).next() {
                    Some(whole) if whole.start == cut.start => Some(whole),
                    _ => self
                        .matches_from(text, cut.start)
                        .take_while(|range| range.start < before)
                        .last()
                        .or(previous),
                }
            }
            last => last,
        }
    }

    /// 置換文字列を読む（total function）。正規表現のクエリならテンプレートとして、
    /// そうでなければ文字どおりに読む。
    #[must_use]
    pub fn replacement(&self, replacement: &str) -> Replacement {
        match (self.kind, &self.regex) {
            (PatternKind::Regex, Some(regex)) => {
                Replacement::template(replacement, regex.captures_len().saturating_sub(1))
            }
            _ => Replacement::literal(replacement),
        }
    }

    /// `range` がちょうど一致しているときだけ、そこを置き換える。
    /// 置換後のテキストと、置き換えた部分の範囲を返す。一致していなければ `None`。
    #[must_use]
    pub fn replace_at(
        &self,
        text: &str,
        range: Range<usize>,
        replacement: &Replacement,
    ) -> Option<Replaced> {
        let inserted = self.expand_at(text, range.clone(), replacement)?;
        let replaced_range = range.start..range.start + inserted.len();
        Some(Replaced {
            text: [&text[..range.start], &inserted, &text[range.end..]].concat(),
            replaced_range,
        })
    }

    /// `range` がちょうど一致しているときだけ、そこに入れる文字列（置換文字列の参照を一致で埋めたもの）。
    /// 一致していなければ `None`。テキストは作り直さない（置き換えは呼んだ側が 1 か所の編集として当てる）
    #[must_use]
    pub fn expand_at(
        &self,
        text: &str,
        range: Range<usize>,
        replacement: &Replacement,
    ) -> Option<String> {
        let regex = self.regex.as_ref()?;
        if range.start > range.end
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            return None;
        }
        // 最左の一致を探すので、`range.start` で始まる一致があれば必ずそれが見つかる
        let captures = regex.captures_at(text, range.start)?;
        if captures.get(0)?.range() != range {
            return None;
        }
        Some(replacement.expand(&captures))
    }

    /// 一致する箇所をすべて置き換える（空の一致の扱いは `empty`）
    #[must_use]
    pub fn replace_all(
        &self,
        text: &str,
        replacement: &Replacement,
        empty: EmptyMatches,
    ) -> ReplaceAllResult {
        let Some(span) = self.replace_span(text, replacement, empty) else {
            return ReplaceAllResult {
                text: text.to_string(),
                count: 0,
                last_replaced: None,
            };
        };
        let mut result = String::with_capacity(text.len() - span.range.len() + span.text.len());
        result.push_str(&text[..span.range.start]);
        result.push_str(&span.text);
        result.push_str(&text[span.range.end..]);
        ReplaceAllResult {
            text: result,
            count: span.count,
            last_replaced: Some(span.last_replaced),
        }
    }

    /// [`Self::replace_all`] と同じ置き換えを、最初の一致の頭から最後の一致の終わりまでの 1 か所の置き換えにする
    /// （テキスト全体は作らない。一致が一部にしかなければ、置き換える所も狭い）。置き換える一致がなければ `None`
    #[must_use]
    pub fn replace_span(
        &self,
        text: &str,
        replacement: &Replacement,
        empty: EmptyMatches,
    ) -> Option<SpanReplaced> {
        let regex = self.regex.as_ref()?;
        let mut found: Box<dyn Iterator<Item = (Range<usize>, Captures<'_>)>> = match empty {
            EmptyMatches::Skipped => {
                Box::new(all_captures(regex, text).filter(|(whole, _)| !whole.is_empty()))
            }
            EmptyMatches::LikeVim => Box::new(vim_captures(regex, text)),
        };
        let (first, captures) = found.next()?;
        let mut replaced = replacement.expand(&captures);
        // `copied`: 元のテキストをどこまで写したか
        let (mut copied, mut count, mut last) = (first.end, 1, 0..replaced.len());
        for (whole, captures) in found {
            replaced.push_str(&text[copied..whole.start]);
            let start = replaced.len();
            replaced.push_str(&replacement.expand(&captures));
            (copied, count, last) = (whole.end, count + 1, start..replaced.len());
        }
        Some(SpanReplaced {
            range: first.start..copied,
            text: replaced,
            count,
            last_replaced: first.start + last.start..first.start + last.end,
        })
    }
}

/// `at` の前から順に探し始める所: `at` の行頭。行頭が `at` より [`OVERHANG`] 以上前なら、`at` のそれだけ前
/// （文字の境界。長い 1 行でも、行頭まで読み戻らない）
fn scan_start(text: &str, at: usize) -> usize {
    let at = text.floor_char_boundary(at);
    let from = text.floor_char_boundary(at.saturating_sub(OVERHANG));
    text[from..at]
        .rfind('\n')
        .map_or(from, |newline| from + newline + 1)
}

/// `offset` を含む行の頭（`offset` が文字の途中でもよい）
fn line_start(text: &str, offset: usize) -> usize {
    let end = text.floor_char_boundary(offset);
    text[..end].rfind('\n').map_or(0, |newline| newline + 1)
}

/// 1 行の一致を、Vim の `:s///g` と同じ規則で順に返す（[`EmptyMatches::LikeVim`]）。
///
/// 一致のあとは、その終わりから探す。そこで空に一致したら（前の一致の終わりと同じ所）、1 文字進めて探し直す。
/// 一致のあと・進めたあとで行末に着いたら終わる（Neovim の `do_sub` の `prev_matchcol` と `lastone` と同じ）
fn vim_captures<'t>(
    regex: &Regex,
    text: &'t str,
) -> impl Iterator<Item = (Range<usize>, Captures<'t>)> {
    // `from`: 次に探し始める所（終わったら `None`）。`previous_end`: 前の一致の終わり
    let mut from = Some(0);
    let mut previous_end = None;
    std::iter::from_fn(move || {
        loop {
            let at = from?;
            let captures = regex.captures_at(text, at)?;
            let whole = captures.get(0)?.range();
            if whole.is_empty() && whole.start == at && previous_end == Some(at) {
                // 前の一致のすぐ後ろの空の一致は飛ばす。進めた先が行末なら終わり
                from = text[at..]
                    .chars()
                    .next()
                    .map(|next| at + next.len_utf8())
                    .filter(|&next| next < text.len());
                continue;
            }
            previous_end = Some(whole.end);
            from = (whole.end < text.len()).then_some(whole.end);
            return Some((whole, captures));
        }
    })
}

/// 一致を順に返す: 空の一致のあとは 1 文字進めて探し、空でない一致のあとはその末尾から探す
/// （末尾での空の一致も返す）。空でないものだけを取り出すと、[`Pattern::matches`] の一致と同じ
fn all_captures<'t>(
    regex: &Regex,
    text: &'t str,
) -> impl Iterator<Item = (Range<usize>, Captures<'t>)> {
    let mut position = Some(0);
    std::iter::from_fn(move || {
        let captures = regex.captures_at(text, position?)?;
        let whole = captures.get(0)?.range();
        position = if whole.is_empty() {
            // 同じ位置で何度も一致しないように 1 文字進める。末尾なら終わり
            text[whole.end..]
                .chars()
                .next()
                .map(|next| whole.end + next.len_utf8())
        } else {
            Some(whole.end)
        };
        Some((whole, captures))
    })
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "一致する範囲が 1 つだけの期待値を書く"
)]
mod tests {
    use super::*;

    fn literal(pattern: &str) -> Pattern {
        Pattern::new(pattern, PatternKind::Literal, CaseSensitivity::Insensitive).unwrap()
    }

    fn regex(pattern: &str) -> Pattern {
        Pattern::new(pattern, PatternKind::Regex, CaseSensitivity::Insensitive).unwrap()
    }

    /// 検索バーと同じく、空の一致は置き換えない
    fn replace_all(query: &Pattern, replacement: &str, text: &str) -> ReplaceAllResult {
        query.replace_all(text, &query.replacement(replacement), EmptyMatches::Skipped)
    }

    /// Vim の `:s///g` と同じ規則で、1 行を置き換えた結果
    fn substitute(query: &Pattern, replacement: &str, line: &str) -> ReplaceAllResult {
        query.replace_all(line, &query.replacement(replacement), EmptyMatches::LikeVim)
    }

    fn replace_at(
        query: &Pattern,
        replacement: &str,
        range: Range<usize>,
        text: &str,
    ) -> Option<Replaced> {
        query.replace_at(text, range, &query.replacement(replacement))
    }

    #[test]
    fn literal_search_is_case_insensitive() {
        assert_eq!(literal("ab").find_all("ab AB aB"), [0..2, 3..5, 6..8]);
    }

    #[test]
    fn case_sensitive_search() {
        let query = Pattern::new("ab", PatternKind::Literal, CaseSensitivity::Sensitive).unwrap();
        assert_eq!(query.find_all("ab AB aB"), [0..2]);
    }

    #[test]
    fn literal_search_matches_symbols_verbatim() {
        assert_eq!(literal("a.b(").find_all("axb( a.b("), [5..9]);
    }

    #[test]
    fn regex_search() {
        assert_eq!(regex(r"^\d+").find_all("12 a\n345 b"), [0..2, 5..8]);
    }

    #[test]
    fn invalid_regex_fails() {
        let result = Pattern::new("(", PatternKind::Regex, CaseSensitivity::Insensitive);
        assert!(matches!(
            result,
            Err(PatternError::InvalidPattern { pattern, .. }) if pattern == "("
        ));
    }

    #[test]
    fn empty_pattern_matches_nothing() {
        assert_eq!(literal("").find_all("abc"), [] as [Range<usize>; 0]);
        assert_eq!(literal("").find_next("abc", 0, Direction::Forward), None);
        // 空のパターンは正規表現でも不正にならない
        assert_eq!(regex("").find_all("abc"), [] as [Range<usize>; 0]);
    }

    #[test]
    fn ranges_are_byte_offsets() {
        // 絵文字は UTF-8 で 4 バイト
        assert_eq!(literal("x").find_all("😀x"), [4..5]);
        assert_eq!(literal("い").find_all("あい"), [3..6]);
    }

    #[test]
    fn find_next_and_previous_wraps_around() {
        let text = "x--x--x";
        let query = literal("x");
        assert_eq!(query.find_next(text, 1, Direction::Forward), Some(3..4));
        assert_eq!(query.find_next(text, 7, Direction::Forward), Some(0..1));
        assert_eq!(query.find_next(text, 3, Direction::Backward), Some(0..1));
        assert_eq!(query.find_next(text, 0, Direction::Backward), Some(6..7));
    }

    /// 自分に重なる一致でも、どちらの向きも頭から順に集めた一致のうちの 1 つ（行頭から探す）
    #[test]
    fn find_next_on_self_overlapping_matches() {
        let query = literal("aa");
        assert_eq!(query.find_all("aaaa"), [0..2, 2..4]);
        assert_eq!(query.find_next("aaaa", 1, Direction::Forward), Some(2..4));
        assert_eq!(
            query.find_next("b\naaaa", 3, Direction::Forward),
            Some(4..6)
        );
        assert_eq!(query.find_next("aaa", 3, Direction::Backward), Some(0..2));
        assert_eq!(
            query.find_next("b\naaa", 5, Direction::Backward),
            Some(2..4),
            "行頭から数える"
        );
    }

    /// 探し始めた所が貪欲な一致の途中でも、そのしっぽは選ばない（前へは次の一致、なければ先頭へ回って一致の全体）
    #[test]
    fn find_next_does_not_select_the_tail_of_a_match() {
        assert_eq!(
            regex(r"\d+").find_next("id 12345 x", 5, Direction::Forward),
            Some(3..8)
        );
        assert_eq!(
            regex(r"\w+").find_next("abcd ef", 2, Direction::Forward),
            Some(5..7)
        );
        assert_eq!(
            regex("foo.*").find_next("foo bar\nfoo", 2, Direction::Forward),
            Some(8..11)
        );
        // 行の頭がずっと前の長い行でも、探し始めた所の少し前から探すので、しっぽは選ばない
        let word = "a".repeat(3 * OVERHANG);
        let line = format!("{word} b");
        assert_eq!(
            regex(r"\w+").find_next(&line, 2 * OVERHANG, Direction::Forward),
            Some(line.len() - 1..line.len())
        );
    }

    /// 後ろへ探すとき、読んだ所の端で終わる一致は、全文を相手に確かめ直す（端を行やテキストの終わりとみなさない・
    /// 端で切れた一致は全体にする）
    #[test]
    fn find_previous_checks_a_match_ending_where_it_stopped_reading() {
        let query = regex("x-*$");
        let dashes = "-".repeat(OVERHANG + 10);
        let line = format!("x{dashes}\nz");
        assert_eq!(query.find_all(&line), [0..dashes.len() + 1]);
        assert_eq!(
            query.find_next(&line, 1, Direction::Backward),
            Some(0..dashes.len() + 1),
            "端で切れない"
        );
        let line = format!("x{dashes}y\nx\n");
        let last = line.len() - 2..line.len() - 1;
        assert_eq!(query.find_all(&line), std::slice::from_ref(&last));
        assert_eq!(
            query.find_next(&line, 1, Direction::Backward),
            Some(last),
            "端を行の終わりとみなさない（回り込んで最後の一致）"
        );
    }

    /// 後ろへ探すとき、近くになければ見る所を前へ広げる（長い行の中でも、行をまたいでも）。文字の途中から探しても
    /// 文字の境界の一致を返す
    #[test]
    fn find_previous_reaches_far_back() {
        let query = literal("fox");
        let filler = "-".repeat(5 * OVERHANG);
        let one_line = format!("fox{filler}fox{filler}");
        let second = 3 + filler.len();
        assert_eq!(
            query.find_next(&one_line, one_line.len(), Direction::Backward),
            Some(second..second + 3)
        );
        assert_eq!(
            query.find_next(&one_line, second, Direction::Backward),
            Some(0..3)
        );
        let lines = format!("fox\n{}", "-\n".repeat(4 * OVERHANG));
        assert_eq!(
            query.find_next(&lines, lines.len(), Direction::Backward),
            Some(0..3)
        );
        assert_eq!(
            literal("い").find_next("あい", 4, Direction::Backward),
            Some(3..6)
        );
        assert_eq!(
            literal("い").find_next("あい", 1, Direction::Forward),
            Some(3..6)
        );
    }

    /// 探し始めた所より前の文字も `^` と `\b` の判じに使う
    #[test]
    fn matches_from_sees_the_text_before_it() {
        assert_eq!(
            regex("^a").matches_from("ba\na", 1).collect::<Vec<_>>(),
            [3..4]
        );
        assert_eq!(
            regex(r"\ba").matches_from("ba a", 1).collect::<Vec<_>>(),
            [3..4]
        );
        assert_eq!(literal("a").matches_from("a", 2).count(), 0, "テキストの外");
        assert_eq!(literal("").matches_from("a", 0).count(), 0);
    }

    /// すべて置換を、最初の一致の頭から最後の一致の終わりまでの 1 か所にする（間の文字はそのまま）
    #[test]
    fn replace_span_covers_the_first_to_the_last_match() {
        let query = literal("ab");
        let skipped = EmptyMatches::Skipped;
        assert_eq!(
            query.replace_span("x ab y ab z", &query.replacement("cd"), skipped),
            Some(SpanReplaced {
                range: 2..9,
                text: "cd y cd".into(),
                count: 2,
                last_replaced: 7..9,
            })
        );
        assert_eq!(
            query.replace_span("x", &query.replacement("cd"), skipped),
            None
        );
        // 検索バーと同じく空の一致を置き換えないなら、数える一致（`aaa`）だけ
        let empty = regex("a*");
        assert_eq!(
            empty.replace_span("baaac", &empty.replacement("X"), skipped),
            Some(SpanReplaced {
                range: 1..4,
                text: "X".into(),
                count: 1,
                last_replaced: 1..2,
            })
        );
        // Vim の `:s` と同じ規則なら、頭の空の一致から
        assert_eq!(
            empty.replace_span("baaac", &empty.replacement("X"), EmptyMatches::LikeVim),
            Some(SpanReplaced {
                range: 0..4,
                text: "XbX".into(),
                count: 2,
                last_replaced: 2..3,
            })
        );
        // 空にだけ一致するパターンは、検索バーの規則では置き換えるものがない
        assert_eq!(
            regex("^").replace_span("ab", &query.replacement("x"), skipped),
            None
        );
    }

    #[test]
    fn replace_at_only_replaces_a_match() {
        let query = literal("foo");
        let replaced = replace_at(&query, "$bar", 4..7, "foo foo").unwrap();
        assert_eq!(replaced.text, "foo $bar");
        assert_eq!(replaced.replaced_range, 4..8);
        assert_eq!(replace_at(&query, "x", 1..4, "foo foo"), None);
    }

    #[test]
    fn replace_with_regex_backreferences() {
        let query = regex(r"(\w+)@(\w+)");
        let replaced = replace_at(&query, "$2 at $1", 0..3, "a@b c@d");
        assert_eq!(replaced.map(|r| r.text).as_deref(), Some("b at a c@d"));
        assert_eq!(
            replace_all(&query, "$2 at $1", "a@b c@d"),
            ReplaceAllResult {
                text: "b at a d at c".to_string(),
                count: 2,
                last_replaced: Some(7..13),
            }
        );
    }

    #[test]
    fn replace_all_matches() {
        assert_eq!(
            replace_all(&literal("a"), "\\1$0", "banana"),
            ReplaceAllResult {
                text: "b\\1$0n\\1$0n\\1$0".to_string(),
                count: 3,
                last_replaced: Some(11..15),
            }
        );
    }

    /// 最後に置き換えた部分の範囲は、置換後のテキストで数える（前の置き換えで長さが変わっても）。
    /// 空の文字列で置き換えたなら空の範囲。置き換えなければ `None`
    #[test]
    fn replace_all_reports_the_last_replaced_range_in_the_result() {
        let result = replace_all(&literal("ab"), "xyz", "ab-ab-c");
        assert_eq!(result.text, "xyz-xyz-c");
        assert_eq!(result.last_replaced, Some(4..7));
        let result = replace_all(&literal("ab"), "", "ab-ab-c");
        assert_eq!(
            (result.text.as_str(), result.last_replaced),
            ("--c", Some(1..1))
        );
        assert_eq!(replace_all(&literal("z"), "y", "abc").last_replaced, None);
        assert_eq!(replace_all(&literal(""), "y", "abc").last_replaced, None);
    }

    // ここから下は zz で足したテスト

    #[test]
    fn backslash_and_ampersand_are_not_references() {
        // `\1` は `1`、`&` はそのまま
        assert_eq!(
            replace_all(&regex("(a)"), r"[\1&\$1$1]", "xa").text,
            "x[1&$1a]"
        );
    }

    #[test]
    fn no_replace_if_range_splits_char_or_out_of_text() {
        let query = literal("あ");
        assert_eq!(replace_at(&query, "x", 1..3, "あ"), None);
        assert_eq!(replace_at(&query, "x", 3..6, "あ"), None);
        assert_eq!(replace_at(&query, "x", 3..6, "aaあ"), None);
        let replaced = replace_at(&query, "xy", 2..5, "aaあb").unwrap();
        assert_eq!(replaced.text, "aaxyb");
        assert_eq!(replaced.replaced_range, 2..4);
    }

    /// 空の一致（`a*` が `b` の前で）も、その位置なら置き換える
    #[test]
    fn replace_at_an_empty_match() {
        let replaced = replace_at(&regex("a*"), "x", 1..1, "bb").unwrap();
        assert_eq!(replaced.text, "bxb");
    }

    #[test]
    fn invalid_pattern_explains_why() {
        let error = Pattern::new("(", PatternKind::Regex, CaseSensitivity::Sensitive).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Invalid regular expression: (\n"),
            "{error}"
        );
    }

    /// 検索バーの規則では、空の一致を置き換えない（置き換えた数は、数える一致の数と同じ）
    #[test]
    fn empty_matches_are_not_replaced_in_the_find_bar() {
        let query = regex("a*");
        assert_eq!(
            replace_all(&query, "X", "baaac"),
            ReplaceAllResult {
                text: "bXc".to_string(),
                count: 1,
                last_replaced: Some(1..2),
            }
        );
        assert_eq!(query.find_all("baaac"), [1..4]);
        assert_eq!(replace_all(&regex("x*"), "-", "あい").count, 0);
        assert_eq!(replace_all(&regex("x*"), "-", "あい").text, "あい");
    }

    /// Vim の `:s` の規則では、空の一致を Neovim 0.13 と同じく置き換える（期待値は `nvim --clean --headless` で
    /// 確かめた）
    #[test]
    fn empty_matches_are_replaced_as_vim_substitute_does() {
        assert_eq!(
            substitute(&regex("a*"), "X", "baaac"),
            ReplaceAllResult {
                text: "XbXc".to_string(),
                count: 2,
                last_replaced: Some(2..3),
            }
        );
        // （パターン, 行, 置き換えた行）。置換文字列はどれも `-`
        let cases = [
            ("a*", "baaacaa", "-b-c-"),
            ("a*", "aaa", "-"),
            ("a*", "", "-"),
            ("x*", "abc", "-a-b-c"),
            ("x*", "あい", "-あ-い"),
            (",*", "a,b", "-a-b"),
            ("b*", "abba", "-a-a"),
            ("X?", "aXbX", "-a-b-"),
            ("$", "abc", "abc-"),
            ("^", "abc", "-abc"),
            ("a", "banana", "b-n-n-"),
        ];
        for (pattern, line, expected) in cases {
            let query =
                Pattern::new(pattern, PatternKind::Regex, CaseSensitivity::Sensitive).unwrap();
            assert_eq!(
                substitute(&query, "-", line).text,
                expected,
                "{pattern:?} {line:?}"
            );
        }
    }

    #[test]
    fn replace_respects_case_and_multiline_flags() {
        let result = replace_all(&regex("^x"), "-", "x1\nX2\nax");
        assert_eq!(result.text, "-1\n-2\nax");
        assert_eq!(result.count, 2);
    }

    #[test]
    fn queries_compare_by_pattern_and_options() {
        assert_eq!(literal("a"), literal("a"));
        assert_ne!(literal("a"), regex("a"));
        assert_eq!(regex("a").text(), "a");
        assert_eq!(regex("a").kind(), PatternKind::Regex);
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// 日本語・絵文字・改行・正規表現の記号を混ぜたテキスト
        const TEXT: &str = "[abAB あ😀\n.*$\\\\]{0,40}";
        const PATTERN: &str = "[abAB あ😀.*$\\\\]{1,3}";
        /// テキストにもパターンにも出てこない文字（私用領域）
        const MARKER: &str = "\u{E000}";

        fn any_query() -> impl Strategy<Value = Pattern> {
            (
                PATTERN,
                prop_oneof![
                    Just(CaseSensitivity::Sensitive),
                    Just(CaseSensitivity::Insensitive)
                ],
            )
                .prop_map(|(pattern, case)| {
                    Pattern::new(&pattern, PatternKind::Literal, case).unwrap()
                })
        }

        fn sensitive(pattern: &str) -> Pattern {
            Pattern::new(pattern, PatternKind::Literal, CaseSensitivity::Sensitive).unwrap()
        }

        proptest! {
            /// 一致は空でなく、文字境界にあり、重ならず昇順に並ぶ
            #[test]
            fn matches_are_disjoint_sorted_on_char_boundaries(query in any_query(), text in TEXT) {
                let matches = query.find_all(&text);
                for range in &matches {
                    prop_assert!(!range.is_empty());
                    prop_assert!(text.get(range.clone()).is_some());
                }
                for pair in matches.windows(2) {
                    prop_assert!(pair[0].end <= pair[1].start);
                }
            }

            /// 大文字小文字を区別する文字どおりの検索では、一致した部分はパターンそのもの
            #[test]
            fn literal_match_equals_pattern(pattern in PATTERN, text in TEXT) {
                for range in sensitive(&pattern).find_all(&text) {
                    prop_assert_eq!(&text[range], pattern.as_str());
                }
            }

            /// 見つけた一致はどれも `replace_at` で置き換えられる
            #[test]
            fn found_matches_are_replaceable(query in any_query(), text in TEXT) {
                let replacement = query.replacement(MARKER);
                for range in query.find_all(&text) {
                    let replaced = query.replace_at(&text, range.clone(), &replacement);
                    prop_assert!(replaced.is_some(), "{range:?}");
                }
            }

            /// 一致を印に置き換えてから印をパターンに戻すと、元のテキストに戻る
            #[test]
            fn replace_round_trip_restores_text(pattern in PATTERN, text in TEXT) {
                let query = sensitive(&pattern);
                let forward = query.replace_all(&text, &query.replacement(MARKER), EmptyMatches::Skipped);
                prop_assert_eq!(forward.count, query.find_all(&text).len());
                let marker = sensitive(MARKER);
                let back = marker.replace_all(
                    &forward.text,
                    &marker.replacement(&pattern),
                    EmptyMatches::Skipped,
                );
                prop_assert_eq!(back.count, forward.count);
                prop_assert_eq!(back.text, text);
            }

            /// 最後に置き換えた部分は置換文字列そのもので、その後ろは最後の一致の後ろと同じ（置き換えがあるときだけある）
            #[test]
            fn the_last_replaced_range_holds_the_replacement(query in any_query(), text in TEXT) {
                let result = query.replace_all(&text, &query.replacement(MARKER), EmptyMatches::Skipped);
                let last_match = query.find_all(&text).last().cloned();
                prop_assert_eq!(result.last_replaced.is_some(), last_match.is_some());
                if let (Some(replaced), Some(found)) = (result.last_replaced, last_match) {
                    prop_assert_eq!(&result.text[replaced.clone()], MARKER);
                    prop_assert_eq!(&result.text[replaced.end..], &text[found.end..]);
                }
            }

            /// 一致した全体（`$0`）で置き換えても、テキストは変わらない
            #[test]
            fn replacing_with_whole_match_is_identity(pattern in "[ab.*+?|()]{1,6}", text in TEXT) {
                let Ok(query) =
                    Pattern::new(&pattern, PatternKind::Regex, CaseSensitivity::Insensitive)
                else {
                    return Ok(());
                };
                for empty in [EmptyMatches::Skipped, EmptyMatches::LikeVim] {
                    let result = query.replace_all(&text, &query.replacement("$0"), empty);
                    prop_assert_eq!(&result.text, &text);
                }
            }

            /// 次の一致は、頭から順に集めた一致のうち、前へは探し始めた所以降で始まる最初のもの（なければ回り込んで
            /// 最初）、後ろへは探し始めた所より前で始まる最後のもの（なければ回り込んで最後）。行をまたがない一致
            /// （パターンに改行は出てこない）なので、自分に重なる一致・貪欲な一致の途中から探しても一覧とずれない。
            /// 文字どおりのパターンと正規表現の両方で
            #[test]
            fn next_match_is_the_nearest_of_all_matches(
                pattern in "[abAB あ.*+?$]{1,3}",
                regex in any::<bool>(),
                case in prop_oneof![Just(CaseSensitivity::Sensitive), Just(CaseSensitivity::Insensitive)],
                text in TEXT,
                from in 0usize..50,
                forward in any::<bool>(),
            ) {
                let kind = if regex { PatternKind::Regex } else { PatternKind::Literal };
                let Ok(query) = Pattern::new(&pattern, kind, case) else {
                    return Ok(());
                };
                let matches = query.find_all(&text);
                let (direction, expected) = if forward {
                    let after = matches.iter().find(|range| range.start >= from);
                    (Direction::Forward, after.or(matches.first()))
                } else {
                    let before = matches.iter().rev().find(|range| range.start < from);
                    (Direction::Backward, before.or(matches.last()))
                };
                let next = query.find_next(&text, from, direction);
                prop_assert_eq!(next.as_ref(), expected);
            }

            /// 頭から探した一致の並びは、集めた一致と同じ
            #[test]
            fn matches_from_the_head_are_all_matches(query in any_query(), text in TEXT) {
                prop_assert_eq!(query.matches_from(&text, 0).collect::<Vec<_>>(), query.find_all(&text));
            }

            /// 検索バーの規則（空の一致は置き換えない）の 1 か所の置き換え（とすべて置換）は、集めた一致を 1 つずつ
            /// 後ろから `expand_at` で置き換えた素朴な結果と同じ（置き換える範囲・数・最後に置き換えた所も）。集めた
            /// 一致にも空の一致は入らないので、空にも一致するパターン（`a*`）も作る
            #[test]
            fn replacing_the_span_equals_replacing_each_match_from_the_back(
                pattern in "[ab.]{1,3}[+*]?[ab]{0,2}",
                text in TEXT,
            ) {
                let Ok(query) = Pattern::new(&pattern, PatternKind::Regex, CaseSensitivity::Insensitive)
                else {
                    return Ok(());
                };
                let replacement = query.replacement("<$0>");
                let matches = query.find_all(&text);
                let mut expected = text.clone();
                let mut inserted = Vec::new();
                for range in matches.iter().rev() {
                    let Some(piece) = query.expand_at(&text, range.clone(), &replacement) else {
                        return Err(TestCaseError::fail(format!("{range:?} を置き換えられない")));
                    };
                    expected.replace_range(range.clone(), &piece);
                    inserted.push(piece.len());
                }
                let all = query.replace_all(&text, &replacement, EmptyMatches::Skipped);
                prop_assert_eq!(&all.text, &expected);
                prop_assert_eq!(all.count, matches.len());
                let span = query.replace_span(&text, &replacement, EmptyMatches::Skipped);
                let (Some(first), Some(last), Some(span)) = (matches.first(), matches.last(), span) else {
                    prop_assert!(matches.is_empty());
                    return Ok(());
                };
                prop_assert_eq!(span.range.clone(), first.start..last.end);
                let applied = [&text[..span.range.start], &span.text, &text[span.range.end..]].concat();
                prop_assert_eq!(&applied, &expected);
                prop_assert_eq!(span.count, matches.len());
                // 最後に置き換えた所は、置き換えたあとのテキストで、最後の一致の後ろの文字の手前まで
                let end = expected.len() - (text.len() - last.end);
                prop_assert_eq!(span.last_replaced, end - inserted[0]..end);
            }
        }
    }
}
