//! 閉じていない括弧（`[(` `[{` `])` `]}`）
//!
//! Neovim の `findmatchlimit`（`search.c`）の手順を写す。カーソルの文字は数えずに 1 文字ずつ前・後ろへ進み、
//! 組になる括弧を数えながら、組にならない括弧を探す。行をまたいで探す。
//!
//! 引用符の中の括弧は数えない（`cpoptions` に `%` がない既定）。ただし `"` が偶数個の行だけ。Neovim は探し始めた
//! 所が引用符の外だとみなし、`"` を越えるたびに中と外を入れ替える（カーソルが文字列の中なら、外の括弧を中だと
//! みなす。Neovim と同じ）。`\` の後ろの `"` と、`'"'` の `"` は数えない。`'('` `'\('` の括弧も数えない。
//! `\` の後ろの括弧（奇数個の `\` の後ろ）も数えない。行末の `\` で続く行（C のマクロなど）の扱いは写していない。

use super::VimText;
use crate::pattern::Direction;
use crate::text::TextSource;

/// 探している行（バイト列）と、その行の引用符の数え方
struct Line {
    start: usize,
    bytes: Vec<u8>,
    /// `"` が偶数個（引用符の中を飛ばす）
    even_quotes: bool,
}

impl Line {
    fn new<T: TextSource + ?Sized>(text: &VimText<'_, T>, line: usize) -> Self {
        let range = text.line_range(line);
        let bytes = text.substring(range.clone()).into_bytes();
        let even_quotes = quotes(&bytes).is_multiple_of(2);
        Self {
            start: range.start,
            bytes,
            even_quotes,
        }
    }

    /// `column` の前に続く `\` の数
    fn backslashes_before(&self, column: usize) -> usize {
        self.bytes[..column]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count()
    }
}

/// 行の `"` の数（`\` の後ろの文字と、`'"'` の `"` は数えない）
fn quotes(bytes: &[u8]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'"'
            && (index == 0 || bytes[index - 1] != b'\'' || bytes.get(index + 1) != Some(&b'\''))
        {
            count += 1;
        }
        if byte == b'\\' && index + 1 < bytes.len() {
            index += 1;
        }
        index += 1;
    }
    count
}

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// `from` から後ろ（`Forward`）か前へ探して、組にならない閉じ括弧・開き括弧の位置（`])` は `)`、`[(` は `(`）。
    /// `from` の文字は数えない。見つからなければ `None`
    pub fn unclosed_bracket(
        &self,
        from: usize,
        open: char,
        close: char,
        direction: Direction,
    ) -> Option<usize> {
        let forward = direction == Direction::Forward;
        let (wanted, nested) = if forward {
            (close, open)
        } else {
            (open, close)
        };
        let (wanted, nested) = (u8::try_from(wanted).ok()?, u8::try_from(nested).ok()?);
        let mut line_number = self.line(from);
        let mut line = Line::new(self, line_number);
        let mut column = from - line.start;
        let mut in_quotes = false;
        let mut depth = 0usize;
        loop {
            // 1 文字進む・戻る（行の端なら次・前の行へ。前の行へは行末から）
            if forward {
                if column >= line.bytes.len() {
                    if line_number >= self.last_line() {
                        return None;
                    }
                    line_number += 1;
                    line = Line::new(self, line_number);
                    column = 0;
                } else {
                    column = self.next(line.start + column) - line.start;
                }
            } else if column == 0 {
                if line_number == 0 {
                    return None;
                }
                line_number -= 1;
                line = Line::new(self, line_number);
                column = line.bytes.len();
            } else {
                column = self.previous(line.start + column) - line.start;
            }
            match line.bytes.get(column).copied() {
                // 行末（`\` で続かない行）では引用符の外に戻る
                None => {
                    if column == 0 || line.bytes[column - 1] != b'\\' {
                        in_quotes = false;
                    }
                }
                Some(b'"') => {
                    if line.even_quotes && line.backslashes_before(column).is_multiple_of(2) {
                        in_quotes = !in_quotes;
                    }
                }
                // `'x'` `'\x'` の中の文字を飛ばす（`jon's` の `'` はそのまま）
                Some(b'\'') => {
                    let at = |index: usize| line.bytes.get(index).copied();
                    if forward {
                        if at(column + 1) == Some(b'\\')
                            && at(column + 2).is_some()
                            && at(column + 3) == Some(b'\'')
                        {
                            column += 3;
                        } else if at(column + 1).is_some() && at(column + 2) == Some(b'\'') {
                            column += 2;
                        }
                    } else if column > 1 {
                        if at(column - 2) == Some(b'\'') {
                            column -= 2;
                        } else if column > 2
                            && at(column - 2) == Some(b'\\')
                            && at(column - 3) == Some(b'\'')
                        {
                            column -= 3;
                        }
                    }
                }
                Some(byte)
                    if !in_quotes
                        && (byte == wanted || byte == nested)
                        && line.backslashes_before(column).is_multiple_of(2) =>
                {
                    if byte == nested {
                        depth += 1;
                    } else if depth == 0 {
                        return Some(line.start + column);
                    } else {
                        depth -= 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
}
