//! 外から届く行（`:r` で読んだファイル・外部コマンドの出力と、`:{範囲}!` の出力）を当てる頼み（[`IncomingLines`]）と、
//! 書くことを頼んだときのテキスト（[`AskedText`]）。
//!
//! 頼んだときの行とテキストを覚えておき、届いたときに、まだ同じ所に当てられるかを確かめる（当てるのは
//! `Editor::receive_lines`）。Ex コマンドを当てるときに作る。呼ぶ側が受け取るのは、マクロなどの残りのキーを流し
//! 終えてからなので、そこで作ると、行の番号が指すテキストが変わっていることがある。

use std::fmt;
use std::ops::Range;

use super::text::VimText;
use crate::text::history::Revision;
use crate::text::{RopeText, TextBuffer, TextSource as _};
use crate::user_text::UserText;

/// 外から届く行を当てる頼み。頼んだときのテキストを覚えておく
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingLines(pub(super) Incoming);

/// 何を当てるか
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Incoming {
    /// `:r`: 届いた中身を `at`（行の境目）に行として差し込む
    Insert {
        before: TextBefore,
        at: usize,
        /// 改行で終わらない最後の行の後ろなので、前に改行を足すか
        newline_before: bool,
    },
    /// `:{範囲}!`: `range` の行（頼んだときの中身は `input`）を、届いた出力で置き換える
    Filter {
        range: Range<usize>,
        input: UserText,
    },
}

/// 書くことを頼んだときのテキストと、その版（マクロの中の `:w`。呼ぶ側が受け取るのは、残りのキーを流し終えてから）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedText {
    text: TextBefore,
    revision: Revision,
}

impl AskedText {
    pub(super) fn of(buffer: &TextBuffer) -> Self {
        Self {
            text: TextBefore(buffer.text().clone()),
            revision: buffer.revision(),
        }
    }

    #[must_use]
    pub const fn text(&self) -> &RopeText {
        &self.text.0
    }

    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.revision
    }
}

/// 頼んだときのテキスト
#[derive(Clone)]
pub(super) struct TextBefore(pub RopeText);

/// 本文をログに出さないよう、長さだけを出す
impl fmt::Debug for TextBefore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes>", self.0.len())
    }
}

impl PartialEq for TextBefore {
    fn eq(&self, other: &Self) -> bool {
        self.0.rope() == other.0.rope()
    }
}

impl Eq for TextBefore {}

impl IncomingLines {
    /// 届いた中身を、`text` の行 `line` の前（0 〜 行数）に差し込む頼み
    pub(super) fn insertion(text: &VimText<'_, RopeText>, line: usize) -> Self {
        let (at, newline_before) = if line == 0 {
            (0, false)
        } else {
            let above = (line - 1).min(text.last_line());
            let at = text.line_range_with_newline(above).end;
            (at, at == text.line_range(above).end)
        };
        Self(Incoming::Insert {
            before: TextBefore(text.source().clone()),
            at,
            newline_before,
        })
    }

    /// `text` の行 `lines`（空でない）を、届いた出力で置き換える頼み
    pub(super) fn filter(text: &VimText<'_, RopeText>, lines: &Range<usize>) -> Self {
        let last = lines.end.saturating_sub(1).max(lines.start);
        let range = text.lines_range(lines.start, last);
        let input = text.source().slice(range.clone()).into();
        Self(Incoming::Filter { range, input })
    }

    /// 外部コマンドの標準入力に渡すもの（`:{範囲}!` は範囲の行。`:r` は空）
    #[must_use]
    pub fn input(&self) -> &str {
        match &self.0 {
            Incoming::Insert { .. } => "",
            Incoming::Filter { input, .. } => input,
        }
    }
}
