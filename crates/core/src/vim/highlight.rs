//! 検索の強調表示（Vim の 'hlsearch'）
//!
//! どのパターンを強調するかは Vim の状態が決める（[`super::Vim::search_highlight`]）。画面は見えている行の
//! 一致だけを [`SearchHighlight::ranges`] で求め、[`SearchHighlight::marks`] で今いる一致とほかの一致に分けて
//! 飾る。テキスト全体は探さないので、大きなファイルで一致が多くても（`/a`）、手間は見えている行の長さで決まる。

use std::ops::Range;
use std::sync::OnceLock;

use crate::pattern::match_marks::{self, MatchMark};
use crate::pattern::{CaseSensitivity, Pattern, PatternKind};
use crate::text::TextSource;

/// 強調表示するパターンと、大文字小文字の区別（ignorecase と smartcase を当てたもの）と、どの一致を
/// 今いる一致として濃くするか。
///
/// 正規表現は、はじめて [`Self::ranges`] を呼んだときに組み立てて控える。画面は、前に塗ったときと同じ強調表示
/// なら控えた方で求め直すので、テキストが変わるたびには組み立てない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHighlight {
    pattern: String,
    case: CaseSensitivity,
    current: Current,
    built: Built,
}

/// 組み立てた正規表現（読めないパターンなら `None`）。パターンと大文字小文字の区別から決まる控えなので、
/// 強調表示を比べるときは比べない（いつも等しい）
#[derive(Debug, Clone, Default)]
struct Built(OnceLock<Option<Pattern>>);

impl PartialEq for Built {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Built {}

/// どの一致を今いる一致として濃くするか（Neovim と同じ。`nvim --clean` で確かめた）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Current {
    /// `/` `?` を打っている間: 打ったパターンで飛ぶ先（見つからなければなし。Neovim の `IncSearch`）。
    /// カーソルのある一致は濃くしない
    Target(Option<Range<usize>>),
    /// それ以外（Enter・`n` `N` `*` などのあと、`/` を開いただけのときも）: カーソルのある一致
    /// （Neovim の `CurSearch`）。カーソルが一致から離れたら、どれも同じ色
    AtCursor,
}

/// 頼まれたバイトの範囲の終わりより先に読む長さ。範囲の中で始まる一致が、範囲の外（次の行も）へ続く分。
/// これより先へ続く一致はここで切れるが、塗るのは見えている所だけなので、見た目は変わらない
const OVERHANG: usize = 16 * 1024;

impl SearchHighlight {
    /// 空のパターンなら `None`（何も強調しない）
    #[must_use]
    pub(super) fn new(pattern: &str, case: CaseSensitivity, current: Current) -> Option<Self> {
        (!pattern.is_empty()).then(|| Self {
            pattern: pattern.to_string(),
            case,
            current,
            built: Built::default(),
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
        self.ranges_within(text, lines, &(0..usize::MAX), limit)
    }

    /// [`Self::ranges`] のうち、`bytes`（テキスト全体のバイトオフセット）にかかる一致だけを、前から `limit` 個返す。
    ///
    /// 1 行がとても長いテキスト（改行のない JSON など）では、見えている行の一致が多すぎて塗りきれないので、
    /// 画面は見えている所の近くだけを頼む。一致は行の先頭から探す（途中から探すと、`^` や手前から続く一致が
    /// 変わるので）。`bytes` より後ろは探さず、テキストを読む（写す）のも `bytes` の終わりから少し先（`OVERHANG`）まで
    /// （とても長い行がいくつも見えているときに、行の残りを丸ごと写さない）。`bytes` の中で始まって、そこより先へ
    /// 続く一致は、そこで切れる
    #[must_use]
    pub fn ranges_within<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        bytes: &Range<usize>,
        limit: usize,
    ) -> Vec<Range<usize>> {
        let Some(span) = match_marks::line_span(text, lines) else {
            return Vec::new();
        };
        let built = self
            .built
            .0
            .get_or_init(|| Pattern::new(&self.pattern, PatternKind::Regex, self.case).ok());
        let Some(query) = built else {
            return Vec::new();
        };
        let start = span.start;
        let end = span.end.min(bytes.end.saturating_add(OVERHANG));
        let window = text.slice(start..end);
        query
            .matches(&window)
            .map(|range| range.start + start..range.end + start)
            .skip_while(|range| range.end <= bytes.start)
            .take_while(|range| range.start < bytes.end)
            .take(limit)
            .collect()
    }

    /// [`Self::ranges`] で求めた一致を、今いる一致とほかの一致に分ける。`cursor` はカーソルのある文字
    /// （Visual モードなら選択の動く側の端）。
    ///
    /// 打っている間は飛ぶ先を今いる一致にし、ほかの一致とずれていれば重なる所を除く。それ以外はカーソルを
    /// 含む一致（途中でもよい）を今いる一致にする（[`match_marks::marks`]）
    #[must_use]
    pub fn marks(&self, ranges: &[Range<usize>], cursor: usize) -> Vec<MatchMark> {
        let current = match &self.current {
            Current::Target(target) => target.clone(),
            Current::AtCursor => match_marks::containing(ranges, cursor),
        };
        match_marks::marks(ranges, current)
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
    use crate::pattern::match_marks::MatchMarkKind;
    use crate::text::StringText;

    const NONE: [Range<usize>; 0] = [];

    fn highlight(pattern: &str) -> SearchHighlight {
        SearchHighlight::new(pattern, CaseSensitivity::Insensitive, Current::AtCursor).unwrap()
    }

    #[test]
    fn finds_matches_only_in_the_given_lines() {
        let text = StringText::new("a b\nb a\na\n");
        let all = highlight("a").ranges(&text, 0..10, 100);
        assert_eq!(all, [0..1, 6..7, 8..9]);
        assert_eq!(highlight("a").ranges(&text, 1..2, 100), [6..7]);
        assert_eq!(highlight("a").ranges(&text, 2..2, 100), NONE);
        assert_eq!(highlight("a").ranges(&text, 5..9, 100), NONE);
    }

    /// 正規表現は 1 回だけ組み立て、写した強調表示も控えた方を使う。控えがあってもなくても等しい
    #[test]
    fn builds_the_pattern_once() {
        let text = StringText::new("a b\nb a\n");
        let fresh = highlight("a");
        assert!(fresh.built.0.get().is_none());
        assert_eq!(fresh.ranges(&text, 0..2, 100), [0..1, 6..7]);
        let copy = fresh.clone();
        assert!(copy.built.0.get().is_some_and(Option::is_some));
        assert_eq!(copy.ranges(&text, 1..2, 100), [6..7]);
        assert_eq!(copy, highlight("a"));
    }

    #[test]
    fn stops_at_the_limit() {
        let text = StringText::new("aaaa");
        assert_eq!(highlight("a").ranges(&text, 0..1, 2), [0..1, 1..2]);
    }

    /// `^` は空の一致だけなので何も出さない。`a*` は空でない所だけ。行頭の `^` は窓の先頭でも行頭として効く
    #[test]
    fn skips_empty_matches() {
        let text = StringText::new("baa\nab\n");
        assert_eq!(highlight("^").ranges(&text, 0..3, 100), NONE);
        assert_eq!(highlight("a*").ranges(&text, 0..3, 100), [1..3, 4..5]);
        assert_eq!(highlight("^a").ranges(&text, 1..2, 100), [4..5]);
        assert_eq!(highlight("b$").ranges(&text, 1..2, 100), [5..6]);
    }

    #[test]
    fn invalid_or_empty_patterns_highlight_nothing() {
        let text = StringText::new("a(b");
        assert_eq!(highlight("(").ranges(&text, 0..1, 100), NONE);
        assert_eq!(
            SearchHighlight::new("", CaseSensitivity::Sensitive, Current::AtCursor),
            None
        );
    }

    #[test]
    fn follows_the_case_sensitivity() {
        let text = StringText::new("A a");
        let sensitive =
            SearchHighlight::new("a", CaseSensitivity::Sensitive, Current::AtCursor).unwrap();
        assert_eq!(sensitive.ranges(&text, 0..1, 100), [2..3]);
        assert_eq!(highlight("a").ranges(&text, 0..1, 100), [0..1, 2..3]);
    }

    /// 何を読んだかを覚える `TextSource`（写す長さを確かめる）
    struct Recording {
        text: StringText,
        sliced: std::cell::RefCell<Vec<Range<usize>>>,
    }

    impl TextSource for Recording {
        fn len(&self) -> usize {
            self.text.len()
        }

        fn line_count(&self) -> usize {
            self.text.line_count()
        }

        fn line_start(&self, line: usize) -> usize {
            self.text.line_start(line)
        }

        fn line_of(&self, offset: usize) -> usize {
            self.text.line_of(offset)
        }

        fn line(&self, line: usize) -> std::borrow::Cow<'_, str> {
            self.text.line(line)
        }

        fn slice(&self, range: Range<usize>) -> String {
            self.sliced.borrow_mut().push(range.clone());
            self.text.slice(range)
        }
    }

    /// とても長い行では、頼まれた範囲の終わりの少し先までしか読まない（行の残りと次の行を丸ごと写さない）。
    /// 見つかる一致は、すべて読んだときと同じ
    #[test]
    fn reads_only_a_little_past_the_requested_bytes() {
        let line = "fox bar ".repeat(100_000);
        let text = Recording {
            text: StringText::new(format!("{line}\n{line}\n")),
            sliced: std::cell::RefCell::default(),
        };
        let found = highlight("fox").ranges_within(&text, 0..2, &(800..840), 100);
        assert_eq!(found, [800..803, 808..811, 816..819, 824..827, 832..835]);
        assert_eq!(*text.sliced.borrow(), [0..840 + OVERHANG]);
        // 行頭から探す決まりはそのまま（2 行目の範囲を頼んでも、2 行目の先頭から読む）
        let second = line.len() + 1;
        let found = highlight("^fox").ranges_within(&text, 1..3, &(second..second + 20), 100);
        assert_eq!(found, [second..second + 3]);
        assert_eq!(
            text.sliced.borrow().last(),
            Some(&(second..second + 20 + OVERHANG))
        );
    }

    /// 範囲の終わりで始まって次の行へ続く一致も見つかる。読む所より先へ続く一致は、そこで切れる
    #[test]
    fn matches_running_past_the_requested_bytes() {
        let text = StringText::new(format!("{}\n{}\n", "a".repeat(40_000), "b".repeat(40_000)));
        let found = highlight("a\\nb").ranges_within(&text, 0..2, &(39_990..40_001), 100);
        assert_eq!(found, [39_999..40_002]);
        let found = highlight("a+").ranges_within(&text, 0..2, &(0..10), 100);
        assert_eq!(found, [0..10 + OVERHANG]);
        // 文字の途中では切らない
        let wide = StringText::new("あ".repeat(40_000));
        let found = highlight("あ+").ranges_within(&wide, 0..1, &(0..10), 100);
        assert_eq!(found, [0..(10 + OVERHANG) / 3 * 3]);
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
            let buffer = StringText::new(text.clone());
            let Some(highlight) = SearchHighlight::new(pattern, CaseSensitivity::Insensitive, Current::AtCursor) else {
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

        /// バイトの範囲で絞った一致は、絞らずに求めた一致のうち、その範囲にかかるものを前から `limit` 個
        #[test]
        fn ranges_within_bytes_are_the_ranges_touching_them(
            text in "[ab\\nあ ]{0,40}",
            pattern in proptest::sample::select(PATTERNS),
            first in 0usize..4,
            len in 0usize..8,
            from in 0usize..48,
            width in 0usize..48,
            limit in 0usize..20,
        ) {
            let buffer = StringText::new(text);
            let Some(highlight) = SearchHighlight::new(pattern, CaseSensitivity::Insensitive, Current::AtCursor) else {
                return Ok(());
            };
            let lines = first..first + len;
            let bytes = from..from + width;
            let expected: Vec<_> = highlight
                .ranges(&buffer, lines.clone(), usize::MAX)
                .into_iter()
                .filter(|range| range.start < bytes.end && bytes.start < range.end)
                .take(limit)
                .collect();
            prop_assert_eq!(highlight.ranges_within(&buffer, lines.clone(), &bytes, limit), expected);
            prop_assert_eq!(
                highlight.ranges_within(&buffer, lines.clone(), &(0..usize::MAX), limit),
                highlight.ranges(&buffer, lines, limit)
            );
        }

        /// 打っていないときは、カーソルのある一致だけを濃くする: 今いる一致はカーソルが一致の中にあれば 1 つ
        /// （その一致）、なければない。塗る範囲は求めた一致そのまま
        #[test]
        fn only_the_match_under_the_cursor_is_current(
            text in "[ab\\nあ ]{0,40}",
            pattern in proptest::sample::select(PATTERNS),
            cursor in 0usize..48,
        ) {
            let buffer = StringText::new(text);
            let Some(highlight) =
                SearchHighlight::new(pattern, CaseSensitivity::Insensitive, Current::AtCursor)
            else {
                return Ok(());
            };
            let ranges = highlight.ranges(&buffer, 0..usize::MAX, 100);
            let marked = highlight.marks(&ranges, cursor);
            let current: Vec<_> = marked
                .iter()
                .filter(|mark| mark.kind == MatchMarkKind::Current)
                .map(|mark| mark.range.clone())
                .collect();
            let under: Vec<_> = ranges.iter().filter(|range| range.contains(&cursor)).cloned().collect();
            prop_assert_eq!(current, under);
            let painted: Vec<_> = marked.into_iter().map(|mark| mark.range).collect();
            prop_assert_eq!(painted, ranges);
        }
    }

    /// 打っている間は、カーソルの位置によらず飛ぶ先を濃くする（見つからなければ、どれも同じ色）
    #[test]
    fn while_typing_the_target_is_current() {
        use MatchMarkKind::{Current as Now, Match};
        let text = StringText::new("foo bar foo\nbaz foo\n");
        let kinds = |current: Current, cursor: usize| {
            let highlight =
                SearchHighlight::new("foo", CaseSensitivity::Insensitive, current).unwrap();
            let ranges = highlight.ranges(&text, 0..2, 100);
            highlight
                .marks(&ranges, cursor)
                .into_iter()
                .map(|mark| (mark.range, mark.kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kinds(Current::Target(Some(16..19)), 8),
            [(0..3, Match), (8..11, Match), (16..19, Now)]
        );
        assert_eq!(
            kinds(Current::Target(None), 8),
            [(0..3, Match), (8..11, Match), (16..19, Match)]
        );
        assert_eq!(
            kinds(Current::AtCursor, 9),
            [(0..3, Match), (8..11, Now), (16..19, Match)]
        );
        assert_eq!(
            kinds(Current::AtCursor, 11),
            [(0..3, Match), (8..11, Match), (16..19, Match)]
        );
    }
}
