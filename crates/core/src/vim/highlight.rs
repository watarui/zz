//! 検索の強調表示（Vim の 'hlsearch'）
//!
//! どのパターンを強調するかは Vim の状態が決める（[`super::Vim::search_highlight`]）。画面は見えている行の
//! 一致だけを [`SearchHighlight::ranges`] で求めて飾る。テキスト全体は探さないので、大きなファイルで一致が
//! 多くても（`/a`）、手間は見えている行の長さで決まる。

use std::ops::Range;

use crate::search::{CaseSensitivity, PatternSyntax, SearchQuery};
use crate::text::TextSource;

/// 強調表示するパターンと、大文字小文字の区別（ignorecase と smartcase を当てたもの）。
///
/// 正規表現は [`Self::ranges`] のたびに組み立てる。画面は、これと見えている行とテキストの版が変わったときだけ
/// 求め直すので、毎回の描画では組み立てない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHighlight {
    pattern: String,
    case: CaseSensitivity,
}

impl SearchHighlight {
    /// 空のパターンなら `None`（何も強調しない）
    #[must_use]
    pub(super) fn new(pattern: &str, case: CaseSensitivity) -> Option<Self> {
        (!pattern.is_empty()).then(|| Self {
            pattern: pattern.to_string(),
            case,
        })
    }

    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// `lines`（0 始まりの行。終わりを含まない）で一致する範囲（テキスト全体のバイトオフセット）を前から順に、
    /// 多くても `limit` 個返す。
    ///
    /// 範囲は重ならず、昇順で、文字の境界にある。空の一致（`^` や `a*` の空の所）は除く（zz の検索は空の一致に
    /// 止まらないので、強調もしない）。読めないパターンなら空。最後の行の改行は含めて探すので、行をまたぐ
    /// パターン（`a\nb`）も見えている行の中なら見つかる
    #[must_use]
    pub fn ranges<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        limit: usize,
    ) -> Vec<Range<usize>> {
        let count = text.line_count();
        let (first, end) = (lines.start.min(count), lines.end.min(count));
        if first >= end {
            return Vec::new();
        }
        let Ok(query) = SearchQuery::new(&self.pattern, PatternSyntax::Regex, self.case) else {
            return Vec::new();
        };
        let start = text.line_start(first);
        let stop = if end < count {
            text.line_start(end)
        } else {
            text.len()
        };
        let window = text.slice(start..stop);
        query
            .matches(&window)
            .take(limit)
            .map(|range| range.start + start..range.end + start)
            .collect()
    }
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::text::Buffer;

    const NONE: [Range<usize>; 0] = [];

    fn highlight(pattern: &str) -> SearchHighlight {
        SearchHighlight::new(pattern, CaseSensitivity::Insensitive).unwrap()
    }

    #[test]
    fn finds_matches_only_in_the_given_lines() {
        let text = Buffer::new("a b\nb a\na\n");
        let all = highlight("a").ranges(&text, 0..10, 100);
        assert_eq!(all, [0..1, 6..7, 8..9]);
        assert_eq!(highlight("a").ranges(&text, 1..2, 100), [6..7]);
        assert_eq!(highlight("a").ranges(&text, 2..2, 100), NONE);
        assert_eq!(highlight("a").ranges(&text, 5..9, 100), NONE);
    }

    #[test]
    fn stops_at_the_limit() {
        let text = Buffer::new("aaaa");
        assert_eq!(highlight("a").ranges(&text, 0..1, 2), [0..1, 1..2]);
    }

    /// `^` は空の一致だけなので何も出さない。`a*` は空でない所だけ。行頭の `^` は窓の先頭でも行頭として効く
    #[test]
    fn skips_empty_matches() {
        let text = Buffer::new("baa\nab\n");
        assert_eq!(highlight("^").ranges(&text, 0..3, 100), NONE);
        assert_eq!(highlight("a*").ranges(&text, 0..3, 100), [1..3, 4..5]);
        assert_eq!(highlight("^a").ranges(&text, 1..2, 100), [4..5]);
        assert_eq!(highlight("b$").ranges(&text, 1..2, 100), [5..6]);
    }

    #[test]
    fn invalid_or_empty_patterns_highlight_nothing() {
        let text = Buffer::new("a(b");
        assert_eq!(highlight("(").ranges(&text, 0..1, 100), NONE);
        assert_eq!(SearchHighlight::new("", CaseSensitivity::Sensitive), None);
    }

    #[test]
    fn follows_the_case_sensitivity() {
        let text = Buffer::new("A a");
        let sensitive = SearchHighlight::new("a", CaseSensitivity::Sensitive).unwrap();
        assert_eq!(sensitive.ranges(&text, 0..1, 100), [2..3]);
        assert_eq!(highlight("a").ranges(&text, 0..1, 100), [0..1, 2..3]);
    }

    const PATTERNS: &[&str] = &[
        "a", "^", "$", "a*", "b|", "\\b", ".", "a\\nb", "^a", "あ", "[あa]+", "(", "",
    ];

    proptest! {
        /// どのパターン・行の窓でも、範囲は重ならず、昇順で、空でなく、文字の境界にあり、窓の行の中にある
        #[test]
        fn ranges_are_disjoint_sorted_and_on_char_boundaries(
            text in "[ab\\nあ ]{0,40}",
            pattern in proptest::sample::select(PATTERNS),
            first in 0usize..8,
            len in 0usize..8,
            limit in 0usize..20,
        ) {
            let buffer = Buffer::new(text.clone());
            let Some(highlight) = SearchHighlight::new(pattern, CaseSensitivity::Insensitive) else {
                return Ok(());
            };
            let ranges = highlight.ranges(&buffer, first..first + len, limit);
            prop_assert!(ranges.len() <= limit);
            let count = buffer.line_count();
            let window_start = if first < count { buffer.line_start(first) } else { buffer.len() };
            let end = (first + len).min(count);
            let window_end = if end < count { buffer.line_start(end) } else { buffer.len() };
            for range in &ranges {
                prop_assert!(range.start < range.end, "{range:?}");
                prop_assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
                prop_assert!(window_start <= range.start && range.end <= window_end, "{range:?}");
            }
            for pair in ranges.windows(2) {
                prop_assert!(pair[0].end <= pair[1].start, "{pair:?}");
            }
        }
    }
}
