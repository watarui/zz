//! エディタコンポーネントの Rope を、Core が読む [`TextSource`] として見せる

use std::borrow::Cow;

use gpui_kit::base::input::{Rope, RopeExt as _};
use zz_core::text::TextSource;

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
}

