//! テキストの一部の置き換え（表の編集が、テキストに当てる変更として返す）。
//!
//! 範囲は UTF-8 のバイトオフセット。

use std::ops::Range;

use crate::user_text::UserText;

/// テキストの一部の置き換え。`range` は置き換える前のテキストでの範囲。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: UserText,
}
