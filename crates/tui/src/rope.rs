//! テキストを Rope で持つ（[`RopeText`]）。
//!
//! 画面のないエディタ（Core の `vim::HeadlessEditor`）は、テキストを Core の [`EditableText`] 越しに読み書きする。
//! ターミナル版は、大きなファイルでも 1 回の置き換えが全体の写しにならないよう、Rope で持つ。
//! 答えは Core の [`StringText`](zz_core::text::StringText) と同じにする（行は `\n` だけで区切る・範囲の外と
//! 文字の途中は境界まで縮める。落とさない）。

use std::borrow::Cow;
use std::ops::Range;

use ropey::{LineType, Rope};
use zz_core::text::{EditableText, TextSource};

/// 行の数え方。Core のテキストは LF だけで区切る（CR は行の中の 1 文字）
const LINES: LineType = LineType::LF;

/// Rope を持つテキスト。Core の [`TextSource`] と [`EditableText`] を実装する
#[derive(Debug, Clone, Default)]
pub struct RopeText {
    rope: Rope,
}

impl From<&str> for RopeText {
    fn from(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }
}

impl RopeText {
    /// `offset` 以下でいちばん近い文字の境界（テキストの外なら末尾）
    fn floor_boundary(&self, offset: usize) -> usize {
        self.rope.floor_char_boundary(offset.min(self.rope.len()))
    }

    /// 範囲を、テキストの中の文字の境界まで縮める（逆向きなら `end` の位置の空の範囲。
    /// [`StringText`](zz_core::text::StringText) と同じ縮め方）
    fn clamp(&self, range: Range<usize>) -> Range<usize> {
        let end = self.floor_boundary(range.end);
        let start = self.floor_boundary(range.start.min(end));
        start..end
    }

    /// 範囲の文字列（範囲は [`Self::clamp`] したもの）。1 つの塊に収まっていれば、写さずに貸す
    fn borrow(&self, range: Range<usize>) -> Cow<'_, str> {
        let Ok(slice) = self.rope.try_slice(range) else {
            return Cow::Borrowed("");
        };
        if let Some(text) = slice.as_str() {
            return Cow::Borrowed(text);
        }
        let mut text = String::with_capacity(slice.len());
        for chunk in slice.chunks() {
            text.push_str(chunk);
        }
        Cow::Owned(text)
    }
}

impl TextSource for RopeText {
    fn len(&self) -> usize {
        self.rope.len()
    }

    fn line_count(&self) -> usize {
        self.rope.len_lines(LINES)
    }

    fn line_start(&self, line: usize) -> usize {
        let last = self.line_count().saturating_sub(1);
        self.rope.line_to_byte_idx(line.min(last), LINES)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.rope.byte_to_line_idx(offset.min(self.len()), LINES)
    }

    /// 行が Rope の 1 つの塊に収まっていれば（ほとんどの行）、写さずに貸す
    fn line(&self, line: usize) -> Cow<'_, str> {
        let line = line.min(self.line_count().saturating_sub(1));
        let start = self.line_start(line);
        // 次の行の頭の 1 つ前が、この行の改行
        let end = if line + 1 < self.line_count() {
            self.line_start(line + 1).saturating_sub(1)
        } else {
            self.len()
        };
        self.borrow(start..end)
    }

    fn slice(&self, range: Range<usize>) -> String {
        self.borrow(self.clamp(range)).into_owned()
    }

    /// 1 つの塊に収まる小さなテキストは、写さずに貸す
    fn whole(&self) -> Cow<'_, str> {
        self.borrow(0..self.len())
    }

    /// 行を写さずに Rope に尋ねる
    fn is_char_boundary(&self, offset: usize) -> bool {
        offset <= self.len() && self.rope.is_char_boundary(offset)
    }
}

impl EditableText for RopeText {
    /// 範囲を、テキストの中の文字の境界まで縮めてから置き換える（Rope は文字の途中で切ると落ちるので、先に寄せる）
    fn replace(&mut self, range: Range<usize>, replacement: &str) {
        let range = self.clamp(range);
        // 両端を文字の境界に寄せたので、どちらも失敗しない（失敗しても落とさず、そこでやめる）
        if self.rope.try_remove(range.clone()).is_ok() {
            self.rope.try_insert(range.start, replacement).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use zz_core::text::StringText;

    /// 調べる所（行・オフセット・範囲。どれもテキストの外を含めてよい）
    struct Probes {
        lines: Vec<usize>,
        offsets: Vec<usize>,
        slices: Vec<Range<usize>>,
    }

    /// 読む口の全部が、同じテキストの `StringText` と同じ答え
    fn check_same(
        rope: &RopeText,
        expected: &StringText,
        probes: &Probes,
    ) -> Result<(), TestCaseError> {
        let Probes {
            lines,
            offsets,
            slices,
        } = probes;
        prop_assert_eq!(rope.len(), expected.len());
        prop_assert_eq!(rope.is_empty(), expected.is_empty());
        prop_assert_eq!(rope.line_count(), expected.line_count());
        // 長い文字列を失敗の文に並べない
        prop_assert!(rope.whole() == expected.whole(), "whole");
        for &line in lines {
            prop_assert_eq!(
                rope.line_start(line),
                expected.line_start(line),
                "line_start({})",
                line
            );
            prop_assert!(rope.line(line) == expected.line(line), "line({})", line);
        }
        for &offset in offsets {
            prop_assert_eq!(
                rope.line_of(offset),
                expected.line_of(offset),
                "line_of({})",
                offset
            );
            prop_assert_eq!(
                rope.is_char_boundary(offset),
                expected.is_char_boundary(offset),
                "is_char_boundary({})",
                offset
            );
        }
        for range in slices {
            prop_assert!(
                rope.slice(range.clone()) == expected.slice(range.clone()),
                "slice({:?})",
                range
            );
        }
        Ok(())
    }

    /// テキストの全部の行・オフセット・範囲（範囲は逆向きも。行とオフセットは外の 2 つまで）
    fn everything(text: &StringText) -> Probes {
        let offsets: Vec<usize> = (0..=text.len() + 2).collect();
        let slices = offsets
            .iter()
            .flat_map(|&start| offsets.iter().map(move |&end| start..end))
            .collect();
        Probes {
            lines: (0..text.line_count() + 2).collect(),
            offsets,
            slices,
        }
    }

    /// 大きなテキストの、`at` の近く: オフセットのある行と前後の行・短い範囲と塊をまたぐ長さの範囲・逆向きの範囲
    /// （全部を調べると数が多い）
    fn around(text: &StringText, at: &[usize]) -> Probes {
        let len = text.len();
        let offsets: Vec<usize> = at
            .iter()
            .map(|&at| at % (len + 3))
            .chain([0, len, len + 1])
            .collect();
        let last = text.line_count() - 1;
        let lines = offsets
            .iter()
            .flat_map(|&at| {
                let line = text.line_of(at);
                [line.saturating_sub(1), line, line + 1]
            })
            .chain([0, last, last + 1, last + 2])
            .collect();
        let slices = offsets
            .iter()
            .flat_map(|&at| {
                [0, 1, 2, 3, 5, 1_500]
                    .map(|length| at..at + length)
                    .into_iter()
                    .chain(std::iter::once(at + 3..at))
            })
            .collect();
        Probes {
            lines,
            offsets,
            slices,
        }
    }

    /// 置き換え 1 つ（始まり・終わり・入れる文字列。範囲は逆向き・テキストの外・文字の途中もある）
    fn edit() -> impl Strategy<Value = (usize, usize, String)> {
        (0usize..40, 0usize..40, "[ab\n\rあ😀]{0,4}")
    }

    proptest! {
        /// 全角・絵文字・改行・CR・空のテキストに置き換えを重ねても、読む口の全部が `StringText` と同じ
        /// （範囲が逆向き・テキストの外・文字の途中の置き換えも、落ちずに同じだけ縮める）
        #[test]
        fn edits_give_the_same_answers_as_a_string_text(
            text in "[ab\n\rあ😀]{0,16}",
            edits in proptest::collection::vec(edit(), 0..5),
        ) {
            let mut rope = RopeText::from(text.as_str());
            let mut expected = StringText::new(text.as_str());
            check_same(&rope, &expected, &everything(&expected))?;
            for (start, end, replacement) in edits {
                rope.replace(start..end, &replacement);
                expected.replace(start..end, &replacement);
                check_same(&rope, &expected, &everything(&expected))?;
            }
        }

        /// Rope の塊をいくつもまたぐ大きさでも同じ（塊の境目にかかる行・文字の途中・改行で終わるテキスト）
        #[test]
        fn edits_on_a_text_of_many_chunks_give_the_same_answers(
            unit in "[ab\n\rあ😀]{1,6}",
            count in 3_000usize..6_000,
            final_newline in any::<bool>(),
            edits in proptest::collection::vec((any::<usize>(), 0usize..3_000, "[ab\n\rい]{0,4}"), 1..4),
            probes in proptest::collection::vec(any::<usize>(), 8),
        ) {
            let mut text = unit.repeat(count);
            if final_newline {
                text.push('\n');
            }
            let mut rope = RopeText::from(text.as_str());
            prop_assert!(rope.rope.chunks().count() > 2, "塊をまたぐ大きさ");
            let mut expected = StringText::new(text.as_str());
            for (at, length, replacement) in edits {
                // テキストの外にもかかるよう、長さより少し先まで
                let start = at % (expected.len() + 3);
                rope.replace(start..start + length, &replacement);
                expected.replace(start..start + length, &replacement);
                check_same(&rope, &expected, &around(&expected, &probes))?;
            }
        }
    }

    /// 改行で終わるテキストは、終わりの空の行も 1 行に数える（空のテキストも 1 行）
    #[test]
    fn a_final_newline_starts_an_empty_last_line() {
        for (text, lines, last) in [
            ("", 1, ""),
            ("a", 1, "a"),
            ("a\n", 2, ""),
            ("a\nb\n", 3, ""),
            ("\n\n", 3, ""),
        ] {
            let rope = RopeText::from(text);
            assert_eq!(rope.line_count(), lines, "{text:?}");
            assert_eq!(rope.line(lines - 1), last, "{text:?}");
            assert_eq!(
                rope.line_start(lines - 1),
                text.len() - last.len(),
                "{text:?}"
            );
        }
    }

    /// CR は行を区切らない（CRLF の CR は前の行の終わりの 1 文字）
    #[test]
    fn only_line_feeds_break_lines() {
        let rope = RopeText::from("a\r\nb\rc");
        assert_eq!(rope.line_count(), 2);
        assert_eq!(rope.line(0), "a\r");
        assert_eq!(rope.line(1), "b\rc");
        assert_eq!(rope.line_of(1), 0);
        assert_eq!(rope.line_of(3), 1);
    }

    /// 文字の途中・テキストの外を指す置き換えは、手前の境界まで縮めて当てる
    #[test]
    fn replacing_inside_a_character_snaps_to_its_start() {
        let mut rope = RopeText::from("aあb");
        // 「あ」の 2 バイト目から「b」の後ろの外まで
        rope.replace(2..100, "x");
        assert_eq!(rope.whole(), "ax");
        // 逆向きは、終わりの位置に入れる
        let (start, end) = (2, 1);
        rope.replace(start..end, "y");
        assert_eq!(rope.whole(), "ayx");
    }

    /// 行・全体が 1 つの塊に収まっていれば、写さずに貸す
    #[test]
    fn text_within_one_chunk_is_borrowed() {
        let rope = RopeText::from("one\ntwo");
        assert!(matches!(rope.line(1), Cow::Borrowed("two")));
        assert!(matches!(rope.whole(), Cow::Borrowed("one\ntwo")));
    }
}
