//! エディタコンポーネントの Rope を、Core が読む [`TextSource`] として見せる

use std::borrow::Cow;
use std::ops::Range;

use gpui_kit::base::input::{Rope, RopeExt as _};
use zz_core::text::{TextSource, floor_char_boundary};

/// Rope を [`TextSource`] として読む（orphan rule のための newtype）
pub struct RopeText<'a>(pub &'a Rope);

impl TextSource for RopeText<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn line_count(&self) -> usize {
        self.0.lines_len().max(1)
    }

    fn line_start(&self, line: usize) -> usize {
        self.0.line_start_offset(line.min(self.line_count() - 1))
    }

    fn line_of(&self, offset: usize) -> usize {
        self.0.offset_to_point(offset.min(self.0.len())).row
    }

    /// 行が Rope の 1 つの塊に収まっていれば（ほとんどの行）、写さずにそのまま貸す。
    /// 塊をまたぐ行だけ写す（色分けは見えている行ごとにこれを呼ぶので、描くたびの確保を減らす）
    fn line(&self, line: usize) -> Cow<'_, str> {
        let slice = self.0.slice_line(line);
        slice
            .as_str()
            .map_or_else(|| Cow::Owned(slice.to_string()), Cow::Borrowed)
    }

    /// 範囲の分だけを Rope から写す（既定の実装は行ごとに読むので、行の一部が要るだけでも、塊をまたぐ長い行を
    /// 丸ごと写す）。文字の途中の端は、手前の境界に寄せる
    fn slice(&self, range: Range<usize>) -> String {
        let end = floor_char_boundary(self, range.end);
        let start = floor_char_boundary(self, range.start.min(end));
        let mut text = String::with_capacity(end - start);
        for chunk in self.0.slice(start..end).chunks() {
            text.push_str(chunk);
        }
        text
    }

    /// 行を写さずに Rope に尋ねる（カーソルを描くたびに呼ぶので、1 行が長くても重くしない）
    fn is_char_boundary(&self, offset: usize) -> bool {
        offset <= self.0.len() && self.0.is_char_boundary(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::text::Buffer;

    /// どの行も、`String` に写して読んだときと同じ（塊をまたぐ長い行も）
    #[test]
    fn lines_match_a_buffer_with_the_same_text() {
        let long = "あいう".repeat(2_000);
        let text = format!("one\n\n{long}\nlast");
        let rope = Rope::from(text.as_str());
        let (rope, buffer) = (RopeText(&rope), Buffer::new(text.as_str()));
        assert_eq!(rope.line_count(), buffer.line_count());
        for line in 0..buffer.line_count() {
            assert_eq!(rope.line(line), buffer.line(line), "{line}");
            assert_eq!(rope.line_start(line), buffer.line_start(line), "{line}");
        }
        assert!(matches!(rope.line(0), Cow::Borrowed(_)));
    }

    /// どの範囲も、`String` に写して切り出したときと同じ（塊をまたぐ範囲・文字の途中の端・テキストの外も）
    #[test]
    fn slices_match_a_buffer_with_the_same_text() {
        let long = "あいう".repeat(2_000);
        let text = format!("one\n\n{long}\nlast😀\n");
        let rope = Rope::from(text.as_str());
        let (rope, buffer) = (RopeText(&rope), Buffer::new(text.as_str()));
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

    /// 文字の境界も、`String` に写して調べたときと同じ（末尾とその外も）
    #[test]
    fn char_boundaries_match_the_string() {
        let text = format!("aあ\n😀{}\n", "い".repeat(100));
        let rope = Rope::from(text.as_str());
        for offset in 0..=text.len() + 2 {
            assert_eq!(
                RopeText(&rope).is_char_boundary(offset),
                text.is_char_boundary(offset),
                "{offset}"
            );
        }
    }
}
