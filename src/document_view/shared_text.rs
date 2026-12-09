//! 今の版の全文の写しを貸す口。
//!
//! テキスト本体はエディタコンポーネントの Rope にある。全文を 1 つの文字列で使う処理（セッション・表の索引・
//! 不可視文字・検索バー・Vim の検索・保存・差分）はそれを写すので、同じ版を何度も写さないよう、写しを
//! [`Document`](zz_core::app::document::Document) の版と組にして持ち、版が同じなら前の写し（同じ `Arc`）を貸す。
//!
//! 版は、エディタコンポーネントの変化の知らせ（`InputEvent::Change`）を受けたときに上がる。知らせは今の処理が
//! 終わってから届くので、Shell が自分でテキストを置き換えた直後は、版が上がる前にテキストが変わっている。
//! そのため、Shell がエディタのテキストを変えたときと、変化の知らせを受けた最初に、写しを捨てる
//! （[`TextCopy::forget`]）。念のため、長さが違っても写し直す（知らせの届かない変化があっても古い写しを貸さない）。

use std::borrow::Cow;
use std::cell::{Cell, OnceCell};
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::input::Rope;
use zz_core::text::TextSource;

use crate::rope_text::RopeText;

/// 全文の写しと、写したときの版。
///
/// 読む側（`&self` しか持たないセッションの書き出しなど）からも写しを覚えさせるので、`Cell` に入れる。
/// 取り出して戻すだけなので、借用の重なりで落ちることはない
#[derive(Default)]
pub(super) struct TextCopy {
    latest: Cell<Option<Copied>>,
    /// 写した回数（テストで、同じ版を写し直していないかを見る）
    #[cfg(test)]
    copies: Cell<usize>,
}

#[derive(Clone)]
struct Copied {
    generation: u64,
    text: Arc<str>,
}

impl TextCopy {
    /// `generation` の版の全文。前に写した版と同じなら、前の写しを貸す
    pub(super) fn get(&self, generation: u64, rope: &Rope) -> Arc<str> {
        let copied = self
            .latest
            .take()
            .filter(|copied| copied.generation == generation && copied.text.len() == rope.len())
            .unwrap_or_else(|| {
                #[cfg(test)]
                self.copies.set(self.copies.get() + 1);
                Copied {
                    generation,
                    text: copy(rope),
                }
            });
        let text = copied.text.clone();
        self.latest.set(Some(copied));
        text
    }

    /// 写しを捨てる（テキストが変わった・変わったかもしれない）
    pub(super) fn forget(&self) {
        self.latest.take();
    }

    /// これまでに写した回数
    #[cfg(test)]
    pub(super) fn copies(&self) -> usize {
        self.copies.get()
    }
}

/// Rope の全文を 1 つの文字列に写す
fn copy(rope: &Rope) -> Arc<str> {
    let _span = crate::instrument::span("text.copy");
    let mut text = String::with_capacity(rope.len());
    for chunk in rope.chunks() {
        text.push_str(chunk);
    }
    Arc::from(text)
}

/// 行は Rope から読み、全体が要るときだけ版の写しを借りる [`TextSource`]（検索バーと Vim に渡す）。
/// 全体を使わない依頼（バーを閉じる・Vim の検索でないキーなど）では写さない
pub(super) struct SharedSource<'a> {
    rope: RopeText<'a>,
    copy: &'a TextCopy,
    generation: u64,
    whole: OnceCell<Arc<str>>,
}

impl<'a> SharedSource<'a> {
    pub(super) fn new(rope: &'a Rope, copy: &'a TextCopy, generation: u64) -> Self {
        Self {
            rope: RopeText(rope),
            copy,
            generation,
            whole: OnceCell::new(),
        }
    }
}

impl TextSource for SharedSource<'_> {
    fn len(&self) -> usize {
        self.rope.0.len()
    }

    fn line_count(&self) -> usize {
        self.rope.line_count()
    }

    fn line_start(&self, line: usize) -> usize {
        self.rope.line_start(line)
    }

    fn line_of(&self, offset: usize) -> usize {
        self.rope.line_of(offset)
    }

    fn line(&self, line: usize) -> Cow<'_, str> {
        self.rope.line(line)
    }

    fn slice(&self, range: Range<usize>) -> String {
        self.rope.slice(range)
    }

    fn whole(&self) -> Cow<'_, str> {
        Cow::Borrowed(
            self.whole
                .get_or_init(|| self.copy.get(self.generation, self.rope.0)),
        )
    }

    /// 行を写さずに Rope に尋ねる（既定は行を読むので、改行のない長い行を写す）
    fn is_char_boundary(&self, offset: usize) -> bool {
        self.rope.is_char_boundary(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_generation_lends_the_same_copy() {
        let copy = TextCopy::default();
        let rope = Rope::from("abc");
        let first = copy.get(1, &rope);
        assert!(Arc::ptr_eq(&first, &copy.get(1, &rope)));
        // 版が変わった・捨てた・長さが違えば写し直す
        assert!(!Arc::ptr_eq(&first, &copy.get(2, &rope)));
        let second = copy.get(2, &rope);
        copy.forget();
        assert!(!Arc::ptr_eq(&second, &copy.get(2, &rope)));
        let third = copy.get(2, &rope);
        let longer = Rope::from("abcd");
        assert_eq!(&*copy.get(2, &longer), "abcd");
        assert!(!Arc::ptr_eq(&third, &copy.get(2, &longer)));
    }

    #[test]
    fn the_source_copies_only_when_the_whole_text_is_asked() {
        let copy = TextCopy::default();
        let rope = Rope::from("ab\ncd");
        let source = SharedSource::new(&rope, &copy, 1);
        assert_eq!(source.line(1), "cd");
        assert!(copy.latest.take().is_none(), "行を読んだだけで写した");
        assert_eq!(source.whole(), "ab\ncd");
        // 写しは口にも残り、次に借りる人と共有する
        let lent = source.whole.get().cloned();
        assert!(lent.is_some_and(|lent| Arc::ptr_eq(&lent, &copy.get(1, &rope))));
    }

    proptest::proptest! {
        /// Vim が行の範囲を求めるのに読むもの（行の数・長さ・行頭。範囲の外の行は最後の行の行頭）は、Rope から読んでも
        /// 文字列から読んだ（`StringText`）のと同じ。行の範囲は行頭の差で求めるので、範囲の外の行も含めて
        /// `StringText` と同じ範囲になる。範囲の中の行は中身も同じ（Rope の塊をまたぐ大きさも作る）
        #[test]
        fn rope_lines_agree_with_the_string(
            piece in "[ab\nあ]{0,16}",
            repeat in 1usize..80,
        ) {
            let text = piece.repeat(repeat);
            let string = zz_core::text::StringText::new(text.as_str());
            let rope = Rope::from(text.as_str());
            let copy = TextCopy::default();
            let shared = SharedSource::new(&rope, &copy, 1);
            for source in [&RopeText(&rope) as &dyn TextSource, &shared] {
                proptest::prop_assert_eq!(source.line_count(), string.line_count());
                proptest::prop_assert_eq!(source.len(), string.len());
                for line in 0..string.line_count() + 2 {
                    let start = string.line_start(line);
                    proptest::prop_assert_eq!(source.line_start(line), start, "{}", line);
                    if line < string.line_count() {
                        let content = string.line(line);
                        proptest::prop_assert_eq!(source.line(line), content, "{}", line);
                    }
                }
            }
        }
    }
}
