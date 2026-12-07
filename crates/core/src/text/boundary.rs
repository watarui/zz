//! 文字の境界の計算（カーソルを文字の先頭に置く・前後の文字へ動く・Normal モードで置ける位置にする）。
//!
//! どれも [`TextSource::is_char_boundary`] と行頭の位置だけで歩くので、行を写さない（1 行が数 MB でも、
//! カーソルを描くたびに呼んでよい）。改行も 1 文字として数える。どのオフセットを渡しても、返すのは
//! テキストの中の文字の境界（total function。テキストの外は末尾とみなす）。

use super::TextSource;

/// `offset` 以下で一番近い文字の境界（テキストの外なら末尾）
#[must_use]
pub fn floor_char_boundary<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    let end = offset.min(text.len());
    (0..=end)
        .rev()
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(0)
}

/// `offset` より前で始まる最後の文字の先頭。前に文字がなければ 0。
/// 文字の途中を渡したら、その文字の先頭
#[must_use]
pub fn previous_char<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    let end = offset.min(text.len());
    (0..end)
        .rev()
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(0)
}

/// `offset` より後ろで始まる最初の文字の先頭。後ろに文字がなければ末尾
#[must_use]
pub fn next_char<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    let len = text.len();
    (offset.saturating_add(1)..=len)
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(len)
}

/// 行の終わり（行末の改行の位置。最後の行ならテキストの末尾）。行を写さずに、次の行の頭から求める
#[must_use]
pub fn line_end<T: TextSource + ?Sized>(text: &T, line: usize) -> usize {
    if line.saturating_add(1) < text.line_count() {
        text.line_start(line + 1).saturating_sub(1)
    } else {
        text.len()
    }
}

/// Normal モードのカーソルを置ける位置にする: 行末（改行の上・テキストの末尾）なら行の最後の文字へ戻す
/// （空の行はそのまま）。文字の途中なら、その文字の先頭
#[must_use]
pub fn last_char_on_line<T: TextSource + ?Sized>(text: &T, offset: usize) -> usize {
    let offset = floor_char_boundary(text, offset);
    let line = text.line_of(offset);
    if offset > text.line_start(line) && offset >= line_end(text, line) {
        previous_char(text, offset)
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{Patched, StringText};
    use proptest::prelude::*;

    #[test]
    fn floor_char_boundary_steps_back_to_the_char_start() {
        let text = StringText::new("aあい\nう");
        let floors: Vec<usize> = (0..=10).map(|at| floor_char_boundary(&text, at)).collect();
        assert_eq!(floors, [0, 1, 1, 1, 4, 4, 4, 7, 8, 8, 8]);
        assert_eq!(floor_char_boundary(&StringText::new("ab"), 100), 2);
    }

    #[test]
    fn previous_and_next_char_step_over_multibyte_chars_and_newlines() {
        let text = StringText::new("aあ\nb");
        assert_eq!(previous_char(&text, 4), 1);
        assert_eq!(previous_char(&text, 1), 0);
        assert_eq!(previous_char(&text, 0), 0);
        // 行頭から前は、前の行の改行
        assert_eq!(previous_char(&text, 5), 4);
        // 文字の途中からは、その文字の先頭
        assert_eq!(previous_char(&text, 2), 1);
        assert_eq!(next_char(&text, 1), 4);
        assert_eq!(next_char(&text, 4), 5);
        assert_eq!(next_char(&text, 5), 6);
        assert_eq!(next_char(&text, 6), 6);
        assert_eq!(next_char(&text, 2), 4);
        // テキストの外は末尾
        assert_eq!(previous_char(&text, 100), 5);
        assert_eq!(next_char(&text, 100), 6);
    }

    #[test]
    fn line_end_is_the_newline_or_the_end_of_the_text() {
        let text = StringText::new("ab\n\nあい");
        assert_eq!(line_end(&text, 0), 2);
        assert_eq!(line_end(&text, 1), 3);
        assert_eq!(line_end(&text, 2), 10);
        assert_eq!(line_end(&text, 9), 10);
    }

    #[test]
    fn the_line_end_goes_back_to_the_last_char() {
        let text = StringText::new("ab\n\nあい");
        // 行の途中はそのまま
        assert_eq!(last_char_on_line(&text, 1), 1);
        // 行末（改行の上）は最後の文字へ
        assert_eq!(last_char_on_line(&text, 2), 1);
        // 空の行はそのまま
        assert_eq!(last_char_on_line(&text, 3), 3);
        // テキストの末尾・外も、最後の文字へ
        assert_eq!(last_char_on_line(&text, 10), 7);
        assert_eq!(last_char_on_line(&text, 100), 7);
        // 文字の途中は、その文字の先頭
        assert_eq!(last_char_on_line(&text, 5), 4);
    }

    /// 改行・全角・4 バイトの文字を混ぜたテキスト
    const TEXT: &str = "[a\nあ😀 ]{0,12}";

    proptest! {
        /// どのオフセットを渡しても、文字の境界を返し、その境界は決めたとおりの所にある
        #[test]
        fn every_offset_lands_on_the_right_char_boundary(text in TEXT, offset in 0usize..64) {
            let buffer = StringText::new(text.as_str());
            let len = text.len();
            let end = offset.min(len);
            let floor = floor_char_boundary(&buffer, offset);
            let previous = previous_char(&buffer, offset);
            let next = next_char(&buffer, offset);
            let normal = last_char_on_line(&buffer, offset);
            for at in [floor, previous, next, normal] {
                prop_assert!(text.is_char_boundary(at), "{at} in {text:?}");
            }
            let no_boundary_between = |from: usize, to: usize| {
                (from + 1..to).all(|at| !text.is_char_boundary(at))
            };
            // 以下で一番近い境界
            prop_assert!(floor <= end && no_boundary_between(floor, end + 1));
            // 前の文字の先頭（前の境界）
            if end > 0 {
                prop_assert!(previous < end && no_boundary_between(previous, end));
            } else {
                prop_assert_eq!(previous, 0);
            }
            // 次の文字の先頭（後ろの境界）
            if offset < len {
                prop_assert!(next > offset && no_boundary_between(offset, next));
            } else {
                prop_assert_eq!(next, len);
            }
            // Normal モードで置ける位置: 改行の上・末尾に来るのは空の行だけ
            let on_line_end = normal == len || text.as_bytes()[normal] == b'\n';
            let empty_line = normal == 0 || text.as_bytes()[normal - 1] == b'\n';
            prop_assert!(!on_line_end || empty_line, "{normal} in {text:?}");
        }

        /// 行から調べる既定の `is_char_boundary` は、文字列のものと同じ（`Patched` は既定のまま）
        #[test]
        fn the_default_boundary_check_agrees_with_the_string(
            text in TEXT,
            offset in 0usize..64,
        ) {
            let empty = StringText::new("");
            let patched = Patched::new(&empty, 0..0, &text);
            prop_assert_eq!(patched.is_char_boundary(offset), text.is_char_boundary(offset));
            prop_assert_eq!(
                StringText::new(text.as_str()).is_char_boundary(offset),
                text.is_char_boundary(offset)
            );
        }
    }
}
