//! 選んでいる範囲の要約（ステータスバーに出す行数と文字数）。
//!
//! 文字数は書記素クラスタの数（列番号と同じ数え方）で、改行は数えない。数える量は範囲の広さに比例するので、
//! 呼ぶ側（Shell）は範囲とテキストが同じ間、結果を覚えておく。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::TextSource;

/// 範囲にかかっている行の数と、範囲の中の文字の数
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextSummary {
    /// 範囲がかかっている行の数。範囲の終わりが行頭ちょうど（改行の直後）なら、その行は数えない。
    /// 空の範囲は 0
    pub lines: usize,
    /// 書記素クラスタの数（改行は数えない）
    pub characters: usize,
}

/// `range` の行数と文字数を数える。
///
/// 範囲はテキストの末尾に丸め、文字の境界にない端は行の中で手前の境界に寄せる（total function）
#[must_use]
pub fn summarize<T: TextSource + ?Sized>(source: &T, range: Range<usize>) -> TextSummary {
    let end = range.end.min(source.len());
    let start = range.start.min(end);
    if start == end {
        return TextSummary::default();
    }
    let first = source.line_of(start);
    let last = match source.line_of(end) {
        // 終わりが行頭ちょうどなら、その行には 1 文字もかかっていない
        last if last > first && source.line_start(last) == end => last - 1,
        last => last,
    };
    let characters = (first..=last)
        .map(|line| {
            let line_start = source.line_start(line);
            let content = source.line(line);
            let from = floor(&content, start.saturating_sub(line_start));
            let to = floor(&content, end.saturating_sub(line_start));
            content.get(from..to).map_or(0, graphemes)
        })
        .sum();
    TextSummary {
        lines: last - first + 1,
        characters,
    }
}

/// 行の中のオフセットを、行の長さと手前の文字の境界に丸める
fn floor(line: &str, offset: usize) -> usize {
    let mut offset = offset.min(line.len());
    while !line.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// 書記素クラスタの数。ASCII だけの行（ほとんどの行）は 1 バイトが 1 文字なので、分けずに長さで答える
fn graphemes(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.graphemes(true).count()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::Buffer;
    use super::*;

    fn summary(text: &str, range: Range<usize>) -> (usize, usize) {
        let TextSummary { lines, characters } = summarize(&Buffer::new(text), range);
        (lines, characters)
    }

    #[test]
    fn selection_inside_one_line_counts_its_characters() {
        assert_eq!(summary("hello world", 0..5), (1, 5));
        assert_eq!(summary("hello world", 6..7), (1, 1));
        assert_eq!(summary("ab\ncd", 3..5), (1, 2));
    }

    #[test]
    fn selection_across_lines_counts_lines_and_skips_line_breaks() {
        assert_eq!(summary("ab\ncd\nef", 1..7), (3, 4));
        assert_eq!(summary("ab\n\ncd", 0..6), (3, 4), "空行も 1 行");
    }

    /// 終わりが行頭ちょうど（改行の直後）なら、その行は数えない（行ごとに 3 行選べば 3 行）
    #[test]
    fn line_whose_start_ends_the_selection_is_not_counted() {
        assert_eq!(summary("ab\ncd\nef\ngh", 0..9), (3, 6));
        assert_eq!(summary("ab\ncd\nef\ngh", 0..8), (3, 6), "改行の手前まで");
        assert_eq!(summary("ab\ncd", 0..3), (1, 2));
        assert_eq!(summary("ab\ncd", 2..3), (1, 0), "改行だけを選んだ");
        assert_eq!(summary("ab\n", 0..3), (1, 2), "末尾の改行まで");
    }

    #[test]
    fn wide_and_combining_characters_count_as_grapheme_clusters() {
        assert_eq!(summary("日本語", 0..9), (1, 3));
        // e + 結合アクセント、家族の絵文字（ZWJ でつないだもの）、国旗はどれも 1 文字
        let text = "e\u{301}👨‍👩‍👧🇯🇵";
        assert_eq!(summary(text, 0..text.len()), (1, 3));
        assert_eq!(summary("かな\n漢字", 0..13), (2, 4));
    }

    #[test]
    fn empty_range_has_nothing() {
        assert_eq!(summary("abc", 1..1), (0, 0));
        assert_eq!(summary("", 0..0), (0, 0));
        assert_eq!(summary("abc", 3..9), (0, 0), "末尾より後ろ");
        #[expect(clippy::reversed_empty_ranges, reason = "逆向きの範囲も空として読む")]
        let reversed = 2..1;
        assert_eq!(summary("abc", reversed), (0, 0));
    }

    #[test]
    fn range_off_the_text_or_a_character_boundary_is_rounded() {
        assert_eq!(summary("abc", 1..99), (1, 2));
        // 「あ」の途中（1・2 バイト目）は手前の境界に寄せる
        assert_eq!(summary("あい", 1..6), (1, 2));
        assert_eq!(summary("あい", 0..4), (1, 1));
        assert_eq!(summary("あい", 1..2), (1, 0));
    }

    /// 改行・全角・結合文字・絵文字の混ざったテキスト
    fn any_text() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                4 => "[a-z ]",
                2 => Just("\n".to_string()),
                1 => Just("あ".to_string()),
                1 => Just("e\u{301}".to_string()),
                1 => Just("👨‍👩‍👧".to_string()),
                1 => Just("🇯🇵".to_string()),
                1 => Just("\t".to_string()),
            ],
            0..40,
        )
        .prop_map(|parts| parts.concat())
    }

    /// 書記素クラスタの境界（先頭と末尾を含む）
    fn boundaries(text: &str) -> Vec<usize> {
        text.grapheme_indices(true)
            .map(|(at, _)| at)
            .chain([text.len()])
            .collect()
    }

    proptest! {
        /// 行をまるごと選んだ範囲の文字数は、行ごとの書記素クラスタの数の和。行数は選んだ行の数
        /// （終わりの空行は除く）
        #[test]
        fn characters_are_the_sum_of_graphemes_per_line(
            text in any_text(), a in any::<prop::sample::Index>(), b in any::<prop::sample::Index>(),
        ) {
            let buffer = Buffer::new(text.as_str());
            let (a, b) = (a.index(buffer.line_count()), b.index(buffer.line_count()));
            let (first, last) = (a.min(b), a.max(b));
            let end = buffer.line_start(last) + buffer.line(last).len();
            let expected: usize = (first..=last)
                .map(|line| buffer.line(line).graphemes(true).count())
                .sum();
            let found = summarize(&buffer, buffer.line_start(first)..end);
            prop_assert_eq!(found.characters, expected);
            // 最後の行が空なら、範囲はその行頭で終わるので数えない（1 行だけなら範囲そのものが空）
            let counted = last - first + 1 - usize::from(buffer.line(last).is_empty());
            let lines = if buffer.line_start(first) < end { counted } else { 0 };
            prop_assert_eq!(found.lines, lines);
        }

        /// 文字の切れ目で範囲を 2 つに割ると、文字数の和は全体と同じ
        #[test]
        fn splitting_a_range_keeps_the_number_of_characters(
            text in any_text(), picks in any::<[prop::sample::Index; 3]>(),
        ) {
            let boundaries = boundaries(&text);
            let mut at = picks.map(|pick| boundaries[pick.index(boundaries.len())]);
            at.sort_unstable();
            let [start, middle, end] = at;
            let buffer = Buffer::new(text.as_str());
            let whole = summarize(&buffer, start..end);
            let halves = summarize(&buffer, start..middle).characters
                + summarize(&buffer, middle..end).characters;
            prop_assert_eq!(whole.characters, halves);
            // 全体を 1 つの文字列として数えたものとも同じ（改行は数えない）
            let expected = text[start..end].graphemes(true).filter(|&g| g != "\n").count();
            prop_assert_eq!(whole.characters, expected);
        }

        /// どんな範囲でも落ちず、数はテキストの大きさを超えない
        #[test]
        fn any_range_is_summarized_without_panicking(
            text in any_text(), start in 0usize..200, end in 0usize..200,
        ) {
            let buffer = Buffer::new(text.as_str());
            let found = summarize(&buffer, start..end);
            prop_assert!(found.characters <= text.len());
            prop_assert!(found.lines <= buffer.line_count());
        }
    }
}
