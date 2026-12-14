//! マウスのクリックとドラッグで選ぶ範囲: 1 回のクリックは文字、2 回は語、3 回は行を単位にし、ドラッグすると単位
//! ごとに広げる（エディタコンポーネントと同じ）。語の境目は「次の同じ語を選ぶ」と同じ
//! （[`occurrence::word_at`]）。

use std::ops::Range;

use crate::pattern::occurrence;
use crate::text::{Selection, TextSource};

/// クリックで選ぶ単位
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickUnit {
    /// 1 回のクリック: カーソルを置く
    Char,
    /// 2 回: 語
    Word,
    /// 3 回より多く: 行（改行は含めない）
    Line,
}

impl ClickUnit {
    /// 続けてクリックした回数の単位
    #[must_use]
    pub fn of(clicks: usize) -> Self {
        match clicks {
            0 | 1 => Self::Char,
            2 => Self::Word,
            _ => Self::Line,
        }
    }

    /// テキストの位置 `at` を含む単位の範囲（語の上でなければ、`at` の空の範囲）
    #[must_use]
    pub fn range_at<T: TextSource + ?Sized>(self, text: &T, at: usize) -> Range<usize> {
        let at = at.min(text.len());
        let line = text.line_of(at);
        let start = text.line_start(line);
        match self {
            Self::Char => at..at,
            Self::Line => start..start + text.line(line).len(),
            Self::Word => occurrence::word_at(&text.line(line), at - start)
                .map_or(at..at, |word| start + word.start..start + word.end),
        }
    }

    /// 押した所の単位の範囲 `first` から、位置 `at` までドラッグしたときの選択: `at` の単位の範囲まで広げる。`first`
    /// より前へドラッグしたら、動く側の端（頭）は前にある
    #[must_use]
    pub fn dragged<T: TextSource + ?Sized>(
        self,
        text: &T,
        first: &Range<usize>,
        at: usize,
    ) -> Selection {
        let here = self.range_at(text, at);
        if here.start < first.start {
            Selection::new(first.end, here.start)
        } else {
            Selection::new(first.start, here.end.max(first.end))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;

    #[test]
    fn a_double_click_selects_the_word() {
        let text = StringText::new("one two\nthree");
        assert_eq!(ClickUnit::of(2).range_at(&text, 5), 4..7);
        assert_eq!(ClickUnit::of(2).range_at(&text, 10), 8..13);
    }

    #[test]
    fn a_double_click_off_a_word_places_the_cursor() {
        let text = StringText::new("a  b");
        assert_eq!(ClickUnit::Word.range_at(&text, 2), 2..2);
    }

    #[test]
    fn a_triple_click_selects_the_line_without_the_newline() {
        let text = StringText::new("one\ntwo\n");
        assert_eq!(ClickUnit::of(3).range_at(&text, 5), 4..7);
    }

    #[test]
    fn dragging_after_a_double_click_extends_by_words() {
        let text = StringText::new("one two three");
        let first = ClickUnit::Word.range_at(&text, 5);
        assert_eq!(
            ClickUnit::Word.dragged(&text, &first, 9),
            Selection::new(4, 13)
        );
        assert_eq!(
            ClickUnit::Word.dragged(&text, &first, 1),
            Selection::new(7, 0)
        );
    }

    #[test]
    fn dragging_after_a_single_click_selects_characters() {
        let text = StringText::new("abcdef");
        let first = ClickUnit::Char.range_at(&text, 2);
        assert_eq!(
            ClickUnit::Char.dragged(&text, &first, 4),
            Selection::new(2, 4)
        );
        assert_eq!(
            ClickUnit::Char.dragged(&text, &first, 0),
            Selection::new(2, 0)
        );
    }
}
