//! 今の世代の全文の写しを貸す入れ物（[`TextCopy`]）。
//!
//! 全文を 1 つの文字列で使う処理（保存・プレビュー・次の同じ語を選ぶ）は、Rope を写す。同じテキストを何度も写さない
//! よう、写しを本文の型の世代（`TextBuffer::generation`）と組にして持ち、世代が同じなら前の写し（同じ `Arc`）を貸す。
//! 世代は、テキストが変わるたびに（編集・元に戻す・やり直す・読み直し・変換中の文字）同じ処理の中で増えるので、
//! 写しを捨てる合図は要らない。

use std::cell::Cell;
use std::sync::Arc;

use zz_core::text::RopeText;

/// 全文の写しと、写したときの世代。
///
/// `&self` しか持たない所（プレビューにテキストを渡し直すなど）からも写しを覚えさせるので、`Cell` に入れる
#[derive(Default)]
pub(super) struct TextCopy {
    latest: Cell<Option<Copied>>,
    /// 写した回数（テストで、同じ世代を写し直していないかを見る）
    #[cfg(test)]
    copies: Cell<usize>,
}

struct Copied {
    generation: u64,
    text: Arc<str>,
}

impl TextCopy {
    /// `generation` の世代の全文 `text`。前に写した世代と同じなら、前の写しを貸す
    pub(super) fn get(&self, generation: u64, text: &RopeText) -> Arc<str> {
        let copied = self
            .latest
            .take()
            .filter(|copied| copied.generation == generation)
            .unwrap_or_else(|| {
                #[cfg(test)]
                self.copies.set(self.copies.get() + 1);
                let _span = crate::instrument::span("text.copy");
                Copied {
                    generation,
                    text: Arc::from(crate::rope_text::whole(text.rope())),
                }
            });
        let lent = copied.text.clone();
        self.latest.set(Some(copied));
        lent
    }

    /// これまでに写した回数
    #[cfg(test)]
    pub(super) fn copies(&self) -> usize {
        self.copies.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_generation_lends_the_same_copy() {
        let copy = TextCopy::default();
        let text = RopeText::new("abc");
        let first = copy.get(1, &text);
        assert!(Arc::ptr_eq(&first, &copy.get(1, &text)));
        assert_eq!(copy.copies(), 1);
    }

    #[test]
    fn another_generation_copies_again() {
        let copy = TextCopy::default();
        let first = copy.get(1, &RopeText::new("abc"));
        let second = copy.get(2, &RopeText::new("abcd"));
        assert_eq!(&*second, "abcd");
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(copy.copies(), 2);
    }
}
