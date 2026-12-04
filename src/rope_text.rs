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

    fn line(&self, line: usize) -> Cow<'_, str> {
        Cow::Owned(self.0.slice_line(line).to_string())
    }
}
