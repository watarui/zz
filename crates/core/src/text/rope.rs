//! Rope のテキスト（[`RopeText`]）: `ropey` の Rope を、[`TextSource`] として読み、[`EditableText`] として書き換える。
//!
//! 行の数え方は [`StringText`](super::StringText) と同じ: 行は `\n` で区切り、行の中身に `\n` は含めない（`\r` は
//! 中身に残す）。範囲の外の行番号・オフセットは、最後の行・末尾に丸める。
//!
//! Rope に直に [`TextSource`] を実装せず包むのは、Rope の同じ名前の関数（`len`・`line`・`slice`・
//! `is_char_boundary`）と取り違えないため。Rope の関数は、範囲の外で panic し、行の終わりの改行も含む

use std::borrow::{Borrow, Cow};
use std::ops::Range;

use ropey::{LineType, Rope};

use super::{EditableText, TextSource};

/// 行の区切り（`\n` だけ。`\r\n` の `\r` は行の中身に残す）
const LINES: LineType = LineType::LF;

/// Rope のテキスト。Rope を持つ（`RopeText<Rope>`）か、借りる（`RopeText<&Rope>`）。
///
/// 持つ形は本文の型（[`TextBuffer`](super::TextBuffer)）が使う。写し（`clone`）は中身を共有するので、テキストの
/// 長さによらず安い。借りる形は、Shell が Rope のまま持つテキスト（1 行ずつ色を付けるものが持つ写しなど）を、
/// 写さずに読むときに使う。
/// 本文がログに出る経路を作らないため、`Debug` は付けない
#[derive(Clone)]
pub struct RopeText<R = Rope>(pub R);

impl RopeText {
    /// 文字列から作る
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self(Rope::from_str(text))
    }
}

impl From<&str> for RopeText {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl<R: Borrow<Rope>> RopeText<R> {
    /// 中の Rope（上流の色分けに、写さずに渡す）
    #[must_use]
    pub fn rope(&self) -> &Rope {
        self.0.borrow()
    }

    /// 文字の境界に丸めた範囲（端はテキストの外なら末尾、文字の途中なら手前の境界）
    fn floor_range(&self, range: Range<usize>) -> Range<usize> {
        let rope = self.rope();
        let end = rope.floor_char_boundary(range.end.min(rope.len()));
        let start = rope.floor_char_boundary(range.start.min(end));
        start..end
    }
}

impl<R: Borrow<Rope>> TextSource for RopeText<R> {
    fn len(&self) -> usize {
        self.rope().len()
    }

    fn line_count(&self) -> usize {
        self.rope().len_lines(LINES)
    }

    fn line_start(&self, line: usize) -> usize {
        let last = self.line_count() - 1;
        self.rope().line_to_byte_idx(line.min(last), LINES)
    }

    fn line_of(&self, offset: usize) -> usize {
        let rope = self.rope();
        rope.byte_to_line_idx(offset.min(rope.len()), LINES)
    }

    /// 行が Rope の 1 つの塊に収まっていれば（ほとんどの行）、写さずにそのまま貸す。塊をまたぐ行だけ写す
    /// （色分けは見えている行ごとにこれを呼ぶので、描くたびの確保を減らす）
    fn line(&self, line: usize) -> Cow<'_, str> {
        let last = self.line_count() - 1;
        let slice = self.rope().line(line.min(last), LINES);
        let newline = slice.len() > 0 && slice.byte(slice.len() - 1) == b'\n';
        let content = slice.slice(..slice.len() - usize::from(newline));
        content.as_str().map_or_else(
            || {
                let mut text = String::with_capacity(content.len());
                for chunk in content.chunks() {
                    text.push_str(chunk);
                }
                Cow::Owned(text)
            },
            Cow::Borrowed,
        )
    }

    /// 範囲の分だけを Rope から写す（既定の実装は行ごとに読むので、行の一部が要るだけでも、塊をまたぐ長い行を
    /// 丸ごと写す）。文字の途中の端は、手前の境界に寄せる
    fn slice(&self, range: Range<usize>) -> String {
        let range = self.floor_range(range);
        let mut text = String::with_capacity(range.len());
        for chunk in self.rope().slice(range).chunks() {
            text.push_str(chunk);
        }
        text
    }

    /// 全体が 1 つの塊に収まっていれば（小さいテキスト）、写さずに貸す
    fn whole(&self) -> Cow<'_, str> {
        self.rope()
            .as_str()
            .map_or_else(|| Cow::Owned(self.slice(0..self.len())), Cow::Borrowed)
    }

    /// 行を写さずに Rope に尋ねる（カーソルを描くたびに呼ぶので、1 行が長くても重くしない）
    fn is_char_boundary(&self, offset: usize) -> bool {
        let rope = self.rope();
        offset <= rope.len() && rope.is_char_boundary(offset)
    }
}

impl EditableText for RopeText {
    /// 範囲を置き換える。範囲は末尾と文字の境界に丸める（[`StringText`](super::StringText) と同じ）
    fn replace(&mut self, range: Range<usize>, replacement: &str) {
        let range = self.floor_range(range);
        let start = range.start;
        self.0.remove(range);
        self.0.insert(start, replacement);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;
    use proptest::prelude::*;

    /// Rope の塊をいくつもまたぐ大きさのテキスト（長い行・全角の字・空の行・`\r\n`・末尾の改行）
    fn long_text() -> String {
        let long = "あいう".repeat(2_000);
        format!("one\n\n{long}\r\nlast😀\n{long}")
    }

    /// 2 つのテキストが、行・位置・範囲・文字の境界のどれも同じに読める（範囲の外も）
    fn reads_alike(
        rope: &impl TextSource,
        text: &StringText,
    ) -> Result<(), proptest::test_runner::TestCaseError> {
        prop_assert_eq!(rope.len(), text.len());
        prop_assert_eq!(rope.line_count(), text.line_count());
        prop_assert!(rope.whole() == text.as_str());
        for line in 0..text.line_count() + 2 {
            prop_assert_eq!(rope.line_start(line), text.line_start(line), "{}", line);
            prop_assert!(rope.line(line) == text.line(line), "{}", line);
        }
        for offset in 0..=text.len() + 2 {
            prop_assert_eq!(rope.line_of(offset), text.line_of(offset), "{}", offset);
            prop_assert_eq!(
                rope.is_char_boundary(offset),
                text.is_char_boundary(offset),
                "{}",
                offset
            );
        }
        Ok(())
    }

    proptest! {
        /// Rope のテキストは、同じ文字列の `StringText` と同じに読める
        #[test]
        fn a_rope_reads_like_a_string(text in "[ab\r\nあ😀]{0,24}") {
            let rope = RopeText::new(&text);
            reads_alike(&rope, &StringText::new(text.as_str()))?;
            // 借りる形も同じ
            reads_alike(&RopeText(rope.rope()), &StringText::new(text.as_str()))?;
        }

        /// 行と位置の往復: どの行も、行頭の位置の行はその行。どの位置も、その行の頭から行の終わり（改行の前）までにある
        #[test]
        fn lines_and_offsets_round_trip(text in "[ab\nあ😀]{0,24}", repeat in 1usize..400) {
            let rope = RopeText::new(&text.repeat(repeat));
            for line in 0..rope.line_count() {
                prop_assert_eq!(rope.line_of(rope.line_start(line)), line);
            }
            for offset in 0..=rope.len() {
                let line = rope.line_of(offset);
                let start = rope.line_start(line);
                prop_assert!(start <= offset && offset <= start + rope.line(line).len());
            }
        }

        /// 範囲の端は、テキストの外なら末尾、文字の途中なら手前の文字の境界に丸める（`StringText` と同じ）
        #[test]
        fn slices_end_on_char_boundaries(text in "[ab\nあ😀]{0,16}", start in 0usize..40, end in 0usize..40) {
            let rope = RopeText::new(&text);
            let expected = StringText::new(text.as_str()).slice(start..end);
            prop_assert_eq!(rope.slice(start..end), expected);
        }

        /// 置き換えたあとのテキストは、同じ置き換えをした `StringText` と同じ（範囲がテキストの外・文字の途中・
        /// 逆向きでも落ちずに丸める）
        #[test]
        fn replacing_matches_a_string(
            text in "[ab\nあ]{0,16}",
            start in 0usize..20,
            end in 0usize..20,
            replacement in "[x\nい]{0,6}",
        ) {
            let mut rope = RopeText::new(&text);
            let mut expected = StringText::new(text.as_str());
            rope.replace(start..end, &replacement);
            expected.replace(start..end, &replacement);
            reads_alike(&rope, &expected)?;
        }
    }

    /// 塊をまたぐ長い行も、`StringText` と同じに読める。塊に収まる行は写さずに貸す
    #[test]
    fn long_lines_across_chunks_read_like_a_string() {
        let text = long_text();
        let rope = RopeText::new(&text);
        assert!(rope.rope().chunks().count() > 2, "塊をまたぐ大きさ");
        reads_alike(&rope, &StringText::new(text.as_str())).unwrap();
        assert!(matches!(rope.line(0), Cow::Borrowed("one")));
        assert!(matches!(rope.whole(), Cow::Owned(_)));
        assert!(matches!(
            RopeText::new("ab\ncd").whole(),
            Cow::Borrowed("ab\ncd")
        ));
    }

    /// どの範囲も、`String` に写して切り出したときと同じ（塊をまたぐ範囲・文字の途中の端・テキストの外も）
    #[test]
    fn slices_across_chunks_match_a_string() {
        let text = long_text();
        let rope = RopeText::new(&text);
        let buffer = StringText::new(text.as_str());
        let ends = [0, 1, 3, 4, 5, 6, 7, 9_000, 9_001, 18_004, 18_005, 18_010];
        let ends = ends.into_iter().chain(text.len() - 6..=text.len() + 2);
        for start in ends.clone() {
            for end in ends.clone() {
                // 長い文字列を失敗の文に並べない
                assert!(
                    rope.slice(start..end) == buffer.slice(start..end),
                    "{start}..{end}"
                );
            }
        }
    }

    /// 改行で終わるテキストは、終わりの空の行も 1 行に数える（`StringText` と同じ）
    #[test]
    fn a_final_newline_starts_an_empty_last_line() {
        for text in ["", "a", "a\n", "a\nb\n", "\n\n"] {
            let (rope, buffer) = (RopeText::new(text), StringText::new(text));
            assert_eq!(rope.line_count(), buffer.line_count(), "{text:?}");
            let last = buffer.line_count() - 1;
            assert_eq!(rope.line_start(last), buffer.line_start(last), "{text:?}");
            assert!(rope.line(last) == buffer.line(last), "{text:?}");
        }
        assert_eq!(RopeText::new("a\n").line_count(), 2);
    }
}
