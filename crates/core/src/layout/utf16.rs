//! IME とやりとりする位置（UTF-16 の符号単位の数）と、テキストのバイトの位置の変換。
//!
//! OS の IME は、テキストの位置を UTF-16 で数える。zz はバイトで持つので、IME の受け口だけがここで直す。
//! 文字の途中を指す位置は、その文字の頭に丸める（バイトの位置は文字の境界へ、UTF-16 の位置はサロゲートペアの頭へ）。

use std::ops::Range;

use ropey::Rope;

/// バイトの位置 `offset` を、UTF-16 の位置にする（テキストの外は終わりに丸める）。テキストの頭から数えるので、
/// 時間は `offset` に比例する
#[must_use]
pub fn utf16_of(text: &Rope, offset: usize) -> usize {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let mut units = 0;
    let mut start = 0;
    for chunk in text.chunks() {
        let end = start + chunk.len();
        if offset < end {
            // 塊の切れ目は文字の境界なので、塊の中の `offset` も文字の境界
            return units + chunk.get(..offset - start).map_or(0, utf16_len);
        }
        units += utf16_len(chunk);
        start = end;
    }
    units
}

/// UTF-16 の位置 `index` を、バイトの位置にする（テキストの外は終わりに丸める）。テキストの頭から数えるので、
/// 時間は `index` に比例する
#[must_use]
pub fn offset_of(text: &Rope, index: usize) -> usize {
    let mut units = 0;
    let mut start = 0;
    for chunk in text.chunks() {
        for (at, ch) in chunk.char_indices() {
            let next = units + ch.len_utf16();
            if index < next {
                return start + at;
            }
            units = next;
        }
        start += chunk.len();
    }
    start
}

/// 文字列の UTF-16 の長さ
fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// バイトの範囲を、UTF-16 の範囲にする
#[must_use]
pub fn utf16_range(text: &Rope, range: &Range<usize>) -> Range<usize> {
    utf16_of(text, range.start)..utf16_of(text, range.end)
}

/// UTF-16 の範囲を、バイトの範囲にする
#[must_use]
pub fn offset_range(text: &Rope, range: &Range<usize>) -> Range<usize> {
    offset_of(text, range.start)..offset_of(text, range.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ASCII・全角・サロゲートペア（絵文字）・結合文字を混ぜたテキスト
    const MIXED: &str = "a日😀b\u{301}\n漢";

    #[test]
    fn every_character_boundary_round_trips() {
        let text = Rope::from_str(MIXED);
        for (offset, _) in MIXED.char_indices().chain([(MIXED.len(), ' ')]) {
            assert_eq!(
                offset_of(&text, utf16_of(&text, offset)),
                offset,
                "{offset}"
            );
        }
    }

    #[test]
    fn every_utf16_index_outside_a_pair_round_trips() {
        let text = Rope::from_str(MIXED);
        let units: Vec<u16> = MIXED.encode_utf16().collect();
        for index in 0..=units.len() {
            let inside_pair = units
                .get(index)
                .is_some_and(|unit| (0xDC00..0xE000).contains(unit));
            if !inside_pair {
                assert_eq!(utf16_of(&text, offset_of(&text, index)), index, "{index}");
            }
        }
    }

    /// 塊がいくつもある長いテキストでも、文字列で数えた位置と同じ
    #[test]
    fn a_text_of_many_chunks_matches_counting_the_string() {
        let string = "a日😀\n".repeat(5000);
        let text = Rope::from_str(&string);
        for (offset, _) in string.char_indices().step_by(997) {
            let units = string[..offset].encode_utf16().count();
            assert_eq!(utf16_of(&text, offset), units, "{offset}");
            assert_eq!(offset_of(&text, units), offset, "{units}");
        }
    }

    #[test]
    fn the_middle_of_a_surrogate_pair_rounds_to_its_start() {
        let text = Rope::from_str("a😀b");
        // a = 1 単位、😀 = 2 単位。2 は 😀 の 2 つ目の単位
        assert_eq!(offset_of(&text, 2), 1);
        assert_eq!(utf16_of(&text, 1), 1);
        assert_eq!(utf16_of(&text, 5), 3);
    }

    #[test]
    fn the_middle_of_a_character_rounds_to_its_start() {
        let text = Rope::from_str("日本");
        assert_eq!(utf16_of(&text, 1), 0);
        assert_eq!(utf16_of(&text, 4), 1);
    }

    #[test]
    fn positions_past_the_end_are_clamped() {
        let text = Rope::from_str("日本");
        assert_eq!(utf16_of(&text, 100), 2);
        assert_eq!(offset_of(&text, 100), 6);
    }

    #[test]
    fn ranges_convert_both_ends() {
        let text = Rope::from_str("a日😀");
        assert_eq!(utf16_range(&text, &(1..8)), 1..4);
        assert_eq!(offset_range(&text, &(1..4)), 1..8);
    }
}
