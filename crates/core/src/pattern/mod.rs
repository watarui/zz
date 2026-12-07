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

pub mod match_marks;
pub mod occurrence;
mod replacement;

use std::ops::Range;

use crate::i18n::Message;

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
#[derive(Debug, Clone)]
pub struct Pattern {
    text: String,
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

/// [`Pattern::replace_at`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub text: String,
    /// 置換後のテキストで、置き換えた部分の範囲
    pub replaced_range: Range<usize>,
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
            text: pattern.to_string(),
            kind,
            case,
            regex,
        })
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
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

    /// 一致する範囲をすべて返す。空の一致は除く。
    #[must_use]
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.matches(text).collect()
    }

    /// `from` から `direction` の向きへ次の一致を探す。端まで行ったら反対側から探し直す。
    ///
    /// 前方検索は `from` 以降で始まる一致、後方検索は `from` より前で始まる一致を返す。
    #[must_use]
    pub fn find_next(&self, text: &str, from: usize, direction: Direction) -> Option<Range<usize>> {
        match direction {
            Direction::Forward => {
                let mut matches = self.matches(text);
                let first = matches.next()?;
                if first.start >= from {
                    return Some(first);
                }
                matches.find(|range| range.start >= from).or(Some(first))
            }
            Direction::Backward => {
                let matches = self.find_all(text);
                matches
                    .iter()
                    .rev()
                    .find(|range| range.start < from)
                    .or(matches.last())
                    .cloned()
            }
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
        let inserted = replacement.expand(&captures);
        let replaced_range = range.start..range.start + inserted.len();
        Some(Replaced {
            text: [&text[..range.start], &inserted, &text[range.end..]].concat(),
            replaced_range,
        })
    }

    /// 一致する箇所をすべて置き換える（空の一致も置き換える）。
    ///
    /// 空の一致の扱い: 空でない一致のすぐ後ろの空の一致も置き換える
    /// （`a*` で `baaac` を `X` に置き換えると `XbXXcX`）。`regex` crate の `replace_all` は
    /// この空の一致を飛ばす（`XbXcX`）ので使わない。
    #[must_use]
    pub fn replace_all(&self, text: &str, replacement: &Replacement) -> ReplaceAllResult {
        let Some(regex) = &self.regex else {
            return ReplaceAllResult {
                text: text.to_string(),
                count: 0,
                last_replaced: None,
            };
        };
        // `copied`: 元のテキストをどこまで写したか
        let (mut result, copied, count, last_replaced) = all_captures(regex, text).fold(
            (String::with_capacity(text.len()), 0, 0, None),
            |(mut result, copied, count, _), (whole, captures)| {
                result.push_str(&text[copied..whole.start]);
                let start = result.len();
                result.push_str(&replacement.expand(&captures));
                let replaced = start..result.len();
                (result, whole.end, count + 1, Some(replaced))
            },
        );
        result.push_str(&text[copied..]);
        ReplaceAllResult {
            text: result,
            count,
            last_replaced,
        }
    }
}

/// 一致を順に返す: 空の一致のあとは 1 文字進めて探し、空でない一致のあとはその末尾から探す
/// （末尾での空の一致も返す）。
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

    fn replace_all(query: &Pattern, replacement: &str, text: &str) -> ReplaceAllResult {
        query.replace_all(text, &query.replacement(replacement))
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

    #[test]
    fn empty_match_replaced_right_after_nonempty_match() {
        let query = regex("a*");
        assert_eq!(
            replace_all(&query, "X", "baaac"),
            ReplaceAllResult {
                text: "XbXXcX".to_string(),
                count: 4,
                // 末尾の空の一致
                last_replaced: Some(5..6),
            }
        );
        assert_eq!(replace_all(&regex("x*"), "-", "あい").text, "-あ-い-");
        // 検索では空の一致を除く
        assert_eq!(query.find_all("baaac"), [1..4]);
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
                let forward = query.replace_all(&text, &query.replacement(MARKER));
                prop_assert_eq!(forward.count, query.find_all(&text).len());
                let marker = sensitive(MARKER);
                let back = marker.replace_all(&forward.text, &marker.replacement(&pattern));
                prop_assert_eq!(back.count, forward.count);
                prop_assert_eq!(back.text, text);
            }

            /// 最後に置き換えた部分は置換文字列そのもので、その後ろは最後の一致の後ろと同じ（置き換えがあるときだけある）
            #[test]
            fn the_last_replaced_range_holds_the_replacement(query in any_query(), text in TEXT) {
                let result = query.replace_all(&text, &query.replacement(MARKER));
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
                let result = query.replace_all(&text, &query.replacement("$0"));
                prop_assert_eq!(result.text, text);
            }

            /// 次の一致は、一致があれば必ず見つかり、一致のどれか
            #[test]
            fn next_match_is_one_of_all_matches(
                query in any_query(),
                text in TEXT,
                from in 0usize..50,
                forward in any::<bool>(),
            ) {
                let direction = if forward { Direction::Forward } else { Direction::Backward };
                let matches = query.find_all(&text);
                let next = query.find_next(&text, from, direction);
                prop_assert_eq!(next.is_some(), !matches.is_empty());
                if let Some(next) = next {
                    prop_assert!(matches.contains(&next));
                }
            }
        }
    }
}
