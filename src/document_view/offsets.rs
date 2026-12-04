//! エディタコンポーネントのテキスト（Rope）の上での、文字の境界の計算。

use gpui_kit::base::input::{Rope, RopeExt as _};
use zz_core::text::TextSource as _;

use crate::rope_text::RopeText;

/// `offset` 以下で一番近い文字の境界（テキストの外なら末尾）
pub(super) fn floor_boundary(text: &Rope, offset: usize) -> usize {
    let source = RopeText(text);
    let offset = offset.min(source.len());
    let line = source.line_of(offset);
    let start = source.line_start(line);
    let content = source.line(line);
    let mut column = (offset - start).min(content.len());
    while !content.is_char_boundary(column) {
        column -= 1;
    }
    start + column
}

/// `offset` の前の文字の先頭（先頭なら `offset` のまま）
pub(super) fn previous_char(text: &Rope, offset: usize) -> usize {
    (1..=4)
        .filter_map(|back| offset.checked_sub(back))
        .find(|&start| {
            text.char_at(start)
                .is_some_and(|ch| start + ch.len_utf8() == offset)
        })
        .unwrap_or(offset)
}

/// `offset` の次の文字の先頭（末尾なら `offset` のまま）
pub(super) fn next_char(text: &Rope, offset: usize) -> usize {
    text.char_at(offset)
        .map_or(offset, |ch| offset + ch.len_utf8())
}

/// Normal モードのカーソルを置ける位置にする: 行末（改行の上）なら行の最後の文字へ戻す（空の行はそのまま）
pub(super) fn last_char_on_line(text: &Rope, offset: usize) -> usize {
    let row = text.offset_to_point(offset).row;
    if offset > text.line_start_offset(row) && offset >= text.line_end_offset(row) {
        previous_char(text, offset)
    } else {
        offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_boundary_steps_back_to_char_start() {
        let text = Rope::from_str("aあい\nう");
        assert_eq!(floor_boundary(&text, 0), 0);
        assert_eq!(floor_boundary(&text, 1), 1);
        assert_eq!(floor_boundary(&text, 2), 1);
        assert_eq!(floor_boundary(&text, 3), 1);
        assert_eq!(floor_boundary(&text, 4), 4);
        assert_eq!(floor_boundary(&text, 9), 8);
    }

    #[test]
    fn floor_boundary_clamps_to_text_end() {
        let text = Rope::from_str("ab");
        assert_eq!(floor_boundary(&text, 100), 2);
    }

    #[test]
    fn previous_and_next_char_step_over_multibyte_chars() {
        let text = Rope::from_str("aあb");
        assert_eq!(previous_char(&text, 4), 1);
        assert_eq!(previous_char(&text, 1), 0);
        assert_eq!(previous_char(&text, 0), 0);
        assert_eq!(next_char(&text, 1), 4);
        assert_eq!(next_char(&text, 4), 5);
        assert_eq!(next_char(&text, 5), 5);
    }

    #[test]
    fn line_end_goes_back_to_last_char() {
        let text = Rope::from_str("ab\n\nあい");
        // 行の途中はそのまま
        assert_eq!(last_char_on_line(&text, 1), 1);
        // 行末（改行の上）は最後の文字へ
        assert_eq!(last_char_on_line(&text, 2), 1);
        // 空の行はそのまま
        assert_eq!(last_char_on_line(&text, 3), 3);
        // テキストの末尾も、最後の文字へ
        assert_eq!(last_char_on_line(&text, 10), 7);
    }
}
