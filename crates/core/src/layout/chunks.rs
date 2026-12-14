//! 長い行のかたまり: [`CHUNKED_LINE_BYTES`] を超える行を、[`CHUNK_BYTES`] ごとのかたまりに分ける。
//!
//! 折り返さないとき、長い行は見えているかたまりだけを測る（行の全部を配置すると、行の長さに比例して遅い）。
//! かたまり `k` の頭は、行の頭から `k × CHUNK_BYTES` バイト目以後で最初の書記素の切れ目。切れ目は、その近くの
//! 短い窓だけを読んで求めるので、行の長さに比例しない。
//!
//! 長さはバイトで数える（書記素の数で数えると、かたまりの場所を行の頭から数えることになり、行の長さに比例する）。

use std::ops::Range;

use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use crate::text::{TextSource, floor_char_boundary};

/// これより長い行（改行を除いたバイト数）は、折り返さないとき、かたまりに分けて測る
pub const CHUNKED_LINE_BYTES: usize = 4096;

/// かたまり 1 つのおよそのバイト数
pub const CHUNK_BYTES: usize = 1024;

/// 書記素の切れ目を探すときに、1 度に読む窓のバイト数
const WINDOW_BYTES: usize = 64;

/// テキストの中の 1 行（頭の位置と長さ）。かたまりの位置は、行の頭からのバイトの位置で数える
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineSpan {
    /// 行の頭（テキストの頭からのバイトの位置）
    pub start: usize,
    /// 行の長さ（改行を除いたバイト数）
    pub len: usize,
}

impl LineSpan {
    /// テキストの行 `line`
    pub fn of<T: TextSource + ?Sized>(text: &T, line: usize) -> Self {
        let start = text.line_start(line);
        Self {
            start,
            len: crate::text::line_end(text, line).saturating_sub(start),
        }
    }

    /// かたまりに分ける長さか
    #[must_use]
    pub fn is_chunked(&self) -> bool {
        self.len > CHUNKED_LINE_BYTES
    }

    /// かたまりの数（行の長さを [`CHUNK_BYTES`] で割って切り上げた数。終わりのかたまりは空のこともある）
    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.len.div_ceil(CHUNK_BYTES).max(1)
    }

    /// かたまり `chunk` の頭（行の頭からのバイトの位置）。かたまりの数より後ろは行の長さ
    pub fn chunk_start<T: TextSource + ?Sized>(&self, text: &T, chunk: usize) -> usize {
        match chunk.checked_mul(CHUNK_BYTES) {
            Some(0) => 0,
            Some(at) if at < self.len => self.boundary_at_or_after(text, at),
            _ => self.len,
        }
    }

    /// かたまり `chunk` の範囲（行の頭からのバイトの位置）
    pub fn chunk_range<T: TextSource + ?Sized>(&self, text: &T, chunk: usize) -> Range<usize> {
        self.chunk_start(text, chunk)..self.chunk_start(text, chunk + 1)
    }

    /// 行の中の位置 `offset` を含むかたまり（行の終わりは最後のかたまり）
    pub fn chunk_of<T: TextSource + ?Sized>(&self, text: &T, offset: usize) -> usize {
        let last = self.chunk_count() - 1;
        let mut chunk = (offset / CHUNK_BYTES).min(last);
        // 頭の切れ目は `chunk × CHUNK_BYTES` 以後なので、そこより前なら前のかたまり
        while chunk > 0 && offset < self.chunk_start(text, chunk) {
            chunk -= 1;
        }
        chunk
    }

    /// `at`（行の中の位置）以後で最初の書記素の切れ目。`at` の近くの窓だけを読む
    fn boundary_at_or_after<T: TextSource + ?Sized>(&self, text: &T, at: usize) -> usize {
        // 書記素の切れ目は文字の境界なので、文字の境界まで進めてから探す（UTF-8 の 1 文字は 4 バイトまで）
        let Some(at) = (at..self.len).find(|&at| text.is_char_boundary(self.start + at)) else {
            return self.len;
        };
        let mut cursor = GraphemeCursor::new(at, self.len, true);
        // 窓は `at` を含む。窓の頭と終わりは文字の境界にそろえる
        let mut window = self.window(text, at.saturating_sub(WINDOW_BYTES), at + WINDOW_BYTES);
        loop {
            match cursor.is_boundary(&window.1, window.0) {
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let context = self.window(text, end.saturating_sub(WINDOW_BYTES), end);
                    cursor.provide_context(&context.1, context.0);
                }
                Ok(false) => break,
                // 窓は `at` を含むので、ほかの誤りは来ない。来たら、ここを切れ目とみなす
                Ok(true) | Err(_) => return at,
            }
        }
        loop {
            match cursor.next_boundary(&window.1, window.0) {
                Ok(Some(boundary)) => return boundary,
                Err(GraphemeIncomplete::NextChunk) => {
                    let start = window.0 + window.1.len();
                    if start >= self.len {
                        return self.len;
                    }
                    window = self.window(text, start, start + CHUNK_BYTES);
                }
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let context = self.window(text, end.saturating_sub(WINDOW_BYTES), end);
                    cursor.provide_context(&context.1, context.0);
                }
                // 行の終わりまで切れ目がない（ほかの誤りも、行の終わりとみなす）
                Ok(None) | Err(_) => return self.len,
            }
        }
    }

    /// 行の中の範囲 `from..to` の文字列と、その頭（どちらも文字の境界まで縮めた位置。行の頭からのバイトの位置）
    fn window<T: TextSource + ?Sized>(&self, text: &T, from: usize, to: usize) -> (usize, String) {
        let to = floor_char_boundary(text, self.start + to.min(self.len));
        let from = floor_char_boundary(text, self.start + from.min(self.len)).min(to);
        (from - self.start, text.slice(from..to))
    }
}

#[cfg(test)]
pub(crate) mod counting {
    //! テストで使う: 読んだバイトの数を数えるテキスト

    use std::borrow::Cow;
    use std::cell::Cell;
    use std::ops::Range;

    use crate::text::{StringText, TextSource};

    /// 読んだバイトの数を数えるテキスト。`line` で読んだ行も数える
    pub(crate) struct Counting {
        pub(crate) text: StringText,
        pub(crate) read: Cell<usize>,
    }

    impl Counting {
        pub(crate) fn new(text: &str) -> Self {
            Self {
                text: StringText::new(text),
                read: Cell::new(0),
            }
        }
    }

    impl TextSource for Counting {
        fn len(&self) -> usize {
            self.text.len()
        }

        fn line_count(&self) -> usize {
            self.text.line_count()
        }

        fn line_start(&self, line: usize) -> usize {
            self.text.line_start(line)
        }

        fn line_of(&self, offset: usize) -> usize {
            self.text.line_of(offset)
        }

        fn line(&self, line: usize) -> Cow<'_, str> {
            let content = self.text.line(line);
            self.read.set(self.read.get() + content.len());
            content
        }

        fn slice(&self, range: Range<usize>) -> String {
            let slice = self.text.slice(range);
            self.read.set(self.read.get() + slice.len());
            slice
        }

        fn is_char_boundary(&self, offset: usize) -> bool {
            self.text.is_char_boundary(offset)
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use unicode_segmentation::UnicodeSegmentation;

    use super::counting::Counting;
    use super::*;
    use crate::text::StringText;

    fn span_of(text: &str) -> (StringText, LineSpan) {
        let text = StringText::new(text);
        let span = LineSpan::of(&text, 0);
        (text, span)
    }

    #[test]
    fn short_lines_are_one_chunk() {
        let (_, span) = span_of(&"a".repeat(CHUNKED_LINE_BYTES));
        assert!(!span.is_chunked());
        let (text, span) = span_of(&"a".repeat(CHUNKED_LINE_BYTES + 1));
        assert!(span.is_chunked());
        assert_eq!(span.chunk_count(), 5);
        assert_eq!(span.chunk_range(&text, 0), 0..1024);
        assert_eq!(span.chunk_range(&text, 4), 4096..4097);
        assert_eq!(span.chunk_range(&text, 5), 4097..4097);
    }

    /// かたまりの頭は書記素の切れ目: 文字や結合文字の途中なら、次の切れ目へ送る
    #[test]
    fn chunks_start_on_grapheme_boundaries() {
        // 3 バイトの文字が 1023 バイト目から 1026 バイト目まで
        let line = format!("{}あ{}", "a".repeat(1023), "b".repeat(5000));
        let (text, span) = span_of(&line);
        assert_eq!(span.chunk_start(&text, 1), 1026);
        assert_eq!(span.chunk_of(&text, 1024), 0);
        assert_eq!(span.chunk_of(&text, 1026), 1);
        // 結合文字が続く間は、同じ書記素
        let line = format!(
            "{}e{}{}",
            "a".repeat(1020),
            "\u{301}".repeat(10),
            "b".repeat(5000)
        );
        let (text, span) = span_of(&line);
        assert_eq!(span.chunk_start(&text, 1), 1041);
    }

    /// 行の途中のかたまりの頭を求めるのに読むのは、その近くだけ
    #[test]
    fn finding_a_chunk_reads_only_near_it() {
        let line = "a".repeat(4 * 1024 * 1024);
        let text = Counting::new(&format!("x\n{line}\ny"));
        let span = LineSpan::of(&text, 1);
        let last = span.chunk_count() - 1;
        assert_eq!(span.chunk_range(&text, last), line.len() - 1024..line.len());
        assert_eq!(span.chunk_of(&text, line.len()), last);
        assert!(text.read.get() < 1024, "{}", text.read.get());
    }

    /// 4,096 バイトを超えることの多い行（同じ文字を続けた並びをつなぐ。1 つずつ作ると遅い）
    fn line() -> impl Strategy<Value = String> {
        let part = prop_oneof![
            Just("a"),
            Just("あ"),
            Just("e\u{301}"),
            Just("\u{301}"),
            Just("👍🏽"),
            Just("🇯🇵"),
            Just("\t"),
        ];
        proptest::collection::vec((part, 1usize..40), 60..120).prop_map(|parts| {
            parts
                .into_iter()
                .map(|(part, count)| part.repeat(count))
                .collect()
        })
    }

    proptest! {
        /// かたまりは隙間なく並び、頭はどれも書記素の切れ目で、行の中の位置は自分を含むかたまりに入る
        #[test]
        fn chunks_cover_the_line_on_grapheme_boundaries(line in line()) {
            let (text, span) = span_of(&line);
            let boundaries: Vec<usize> = line
                .grapheme_indices(true)
                .map(|(at, _)| at)
                .chain(std::iter::once(line.len()))
                .collect();
            let mut end = 0;
            for chunk in 0..span.chunk_count() {
                let range = span.chunk_range(&text, chunk);
                prop_assert_eq!(range.start, end);
                prop_assert!(boundaries.contains(&range.start));
                prop_assert!(range.start >= (chunk * CHUNK_BYTES).min(line.len()));
                end = range.end;
            }
            prop_assert_eq!(end, line.len());
            // かたまりの頭の前後と、とびとびの位置だけを見る（全部を見ると遅い）
            let near_starts = (0..span.chunk_count()).flat_map(|chunk| {
                let start = span.chunk_start(&text, chunk);
                [start.saturating_sub(1), start, start + 1]
            });
            let offsets: Vec<usize> = boundaries
                .iter()
                .step_by(37)
                .copied()
                .chain(near_starts)
                .filter(|offset| boundaries.contains(offset))
                .collect();
            for offset in offsets {
                let chunk = span.chunk_of(&text, offset);
                let range = span.chunk_range(&text, chunk);
                prop_assert!(range.contains(&offset) || offset == line.len(), "{offset} {range:?}");
            }
        }
    }
}
