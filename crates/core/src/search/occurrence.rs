//! 「次の同じ語を選ぶ」（複数カーソル）のための検索。
//!
//! 1 回目はカーソルのある語を選び、2 回目からは同じ文字列の次の出現を足していく。
//! ここは「次にどこを選ぶか」だけを決める純粋関数で、選択を足すのは Shell（エディタコンポーネント）。

use std::ops::Range;

/// 語を作る文字（英数字・`_`・かなや漢字などの文字）
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// `offset` にある語の範囲。語の上（または語のすぐ後ろ）になければ `None`
#[must_use]
pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let offset = offset.min(text.len());
    if !text.is_char_boundary(offset) {
        return None;
    }
    let (before, after) = text.split_at(offset);
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, ch)| is_word(*ch))
        .last()
        .map_or(offset, |(at, _)| at);
    let end = after
        .char_indices()
        .find(|(_, ch)| !is_word(*ch))
        .map_or(text.len(), |(at, _)| offset + at);
    (start < end).then_some(start..end)
}

/// `needle` の次の出現。`after` から後ろを探し、末尾まで行ったら先頭に戻る。
/// すでに選んである範囲（`taken`）と重なるものは飛ばす。もう残っていなければ `None`
#[must_use]
pub fn next_occurrence(
    text: &str,
    needle: &str,
    after: usize,
    taken: &[Range<usize>],
) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let after = after.min(text.len());
    let free = |range: &Range<usize>| {
        taken
            .iter()
            .all(|taken| range.end <= taken.start || taken.end <= range.start)
    };
    let find_in = |from: usize, to: usize| {
        text.get(from..to)?
            .match_indices(needle)
            .map(|(at, found)| from + at..from + at + found.len())
            .find(free)
    };
    find_in(after, text.len()).or_else(|| find_in(0, after))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn selects_word_at_cursor() {
        let text = "foo bar_1 日本語。";
        assert_eq!(word_at(text, 1), Some(0..3));
        // 語のすぐ後ろでも選ぶ
        assert_eq!(word_at(text, 3), Some(0..3));
        assert_eq!(word_at(text, 5), Some(4..9));
        assert_eq!(word_at(text, 10), Some(10..19));
        assert_eq!(word_at("a  b", 2), None);
        assert_eq!(word_at("", 0), None);
    }

    #[test]
    fn adds_next_occurrence_and_wraps_to_start() {
        let text = "ab ab ab";
        let mut taken: Vec<_> = std::iter::once(3..5).collect();
        let next = next_occurrence(text, "ab", 5, &taken).unwrap();
        assert_eq!(next, 6..8);
        taken.push(next);
        let next = next_occurrence(text, "ab", 8, &taken).unwrap();
        assert_eq!(next, 0..2);
        taken.push(next);
        assert_eq!(next_occurrence(text, "ab", 2, &taken), None);
    }

    #[test]
    fn empty_needle_is_not_searched() {
        assert_eq!(next_occurrence("abc", "", 0, &[]), None);
    }

    proptest! {
        /// 見つかった範囲は `needle` と同じ文字列で、選んである範囲と重ならない
        #[test]
        fn found_ranges_match_needle_and_do_not_overlap(
            text in "[ab ]{0,40}",
            needle in "[ab]{1,3}",
            after in 0usize..50,
        ) {
            let mut taken: Vec<Range<usize>> = Vec::new();
            let mut from = after;
            while let Some(found) = next_occurrence(&text, &needle, from, &taken) {
                prop_assert_eq!(&text[found.clone()], needle.as_str());
                prop_assert!(taken.iter().all(|t| found.end <= t.start || t.end <= found.start));
                from = found.end;
                taken.push(found);
                prop_assert!(taken.len() <= text.len());
            }
        }

        /// 語の範囲は文字の境界にあり、元の位置を含む
        #[test]
        fn word_range_contains_offset(text in "[a-c あ_ .]{0,20}", offset in 0usize..70) {
            if let Some(range) = word_at(&text, offset) {
                prop_assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
                prop_assert!(range.start <= offset.min(text.len()) && offset.min(text.len()) <= range.end);
                prop_assert!(text[range].chars().all(is_word));
            }
        }
    }
}
