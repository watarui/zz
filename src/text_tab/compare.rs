//! 比べる操作（ウインドウの `workspace::compare`）に、このタブの今の中身を渡す。
//!
//! 比べる相手（保存されているファイル・HEAD・クリップボード・ほかのタブ・選んだファイル）を読んで差分のタブを開くのは
//! ウインドウ。ここは、このタブを比べる片側にするときの中身だけを渡す。

use std::sync::Arc;

use zz_core::encoding::TextEncoding;
use zz_core::sheet::Delimiter;

use super::TextTab;

impl TextTab {
    /// 比べる片側にする中身: 今の全文（保存していない変更も含む）・今の言語の区切り文字（CSV / TSV でなければ
    /// `None`）・文字コード（同じファイルの別の版を、この文字コードで読む）
    pub(crate) fn compared_text(&self) -> (Arc<str>, Option<Delimiter>, TextEncoding) {
        (
            self.whole_text(),
            self.document.language().delimiter(),
            self.document.encoding(),
        )
    }
}
