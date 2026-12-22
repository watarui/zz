//! テキストを Vim の行と文字（書記素クラスタ）で読む補助と、文字列だけを変える関数（コメント・字下げ・大文字
//! 小文字）。
//!
//! テキストは [`TextSource`] から行ごとに読み、直前に読んだ 1 行を覚えておく（同じ行の中を動くことが多いので）。
//!
//! Vim の行は、どれも改行で終わる（Neovim と同じ）。改行で終わるテキストの後ろの空の行（終わりの空の行）は、
//! 行に数えない（[`VimText::last_line`]）。

use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::command::WordKind;
use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::pattern::Direction;
use crate::text::{TextSource, floor_char_boundary, next_char};

pub mod block;
mod bracket;
pub mod case;
pub mod comment;
pub mod indent;
mod object;
mod screen;
mod word;

pub use object::InnerBlock;
pub use screen::ScreenMove;

/// 行を移るときに保つ列（Neovim の `curswant`）。見た目の列で数える（[`grapheme_cells`]）。`$` のあとは行末を保つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayColumn {
    /// 行頭からの見た目の列（0 始まり）
    At(usize),
    /// 行末
    End,
}

/// 行末で、カーソルをどこまで置けるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorEnd {
    /// 行の最後の文字まで（Normal モード）
    LastChar,
    /// 改行の位置まで（Visual モード。`v$d` は改行まで消す）
    Newline,
}

/// 単語の移動で使う文字の種類。
///
/// 区切り方は Vim（`utf_class`）と同じ: 全角の英数字は英数字と、全角の記号は記号と同じ種類にする。
/// ただし `々` `〆` `〇` は漢字にする（Vim では記号なので「人々」が 2 つの単語に分かれる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharClass {
    /// 空白（全角の空白・ノーブレークスペースも）
    Blank,
    Newline,
    /// 英数字と `_`
    Word,
    Punctuation,
    Hiragana,
    /// カタカナ（半角も）
    Katakana,
    Kanji,
}

impl CharClass {
    fn of(ch: Option<char>) -> Self {
        let Some(ch) = ch else {
            return Self::Newline;
        };
        match ch {
            '\n' => Self::Newline,
            '\u{3040}'..='\u{309F}' => Self::Hiragana,
            '\u{30A0}'..='\u{30FF}' | '\u{FF66}'..='\u{FF9F}' => Self::Katakana,
            '\u{4E00}'..='\u{9FFF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{3005}'..='\u{3007}' => Self::Kanji,
            _ if ch.is_whitespace() => Self::Blank,
            _ if ch == '_' || ch.is_alphanumeric() => Self::Word,
            _ => Self::Punctuation,
        }
    }

    /// 空白か改行か
    #[must_use]
    pub const fn is_space(self) -> bool {
        matches!(self, Self::Blank | Self::Newline)
    }
}

/// テキストを Vim の行と文字で読むもの
pub struct VimText<'a, T: TextSource + ?Sized> {
    source: &'a T,
    /// 直前に読んだ行（行番号と中身）。読むだけの関数（`&self`）の中で書き換える隠れた状態だが、テキストの写しを
    /// 覚えるだけなので、どの関数の結果も変えない（同じ行の中を 1 文字ずつ進むたびに、行を読み直さないため）
    cache: RefCell<Option<(usize, String)>>,
}

impl<'a, T: TextSource + ?Sized> VimText<'a, T> {
    pub const fn new(source: &'a T) -> Self {
        Self {
            source,
            cache: RefCell::new(None),
        }
    }

    /// 読んでいるテキスト
    pub const fn source(&self) -> &'a T {
        self.source
    }

    pub fn len(&self) -> usize {
        self.source.len()
    }

    pub fn is_empty(&self) -> bool {
        self.source.len() == 0
    }

    /// テキストの全部（1 つの塊なら写さずに借りる）
    pub fn whole(&self) -> Cow<'a, str> {
        self.source.whole()
    }

    fn with_line<R>(&self, line: usize, f: impl FnOnce(&str) -> R) -> R {
        let mut cache = self.cache.borrow_mut();
        match &*cache {
            Some((cached, content)) if *cached == line => f(content),
            _ => {
                let content = self.source.line(line).into_owned();
                let result = f(&content);
                *cache = Some((line, content));
                result
            }
        }
    }

    // MARK: 行

    /// `offset` のある行。終わりの空の行の上なら、最後の行
    pub fn line(&self, offset: usize) -> usize {
        self.source.line_of(offset).min(self.last_line())
    }

    /// `offset` のある行。終わりの空の行も行に数える（打つモードは、そこにも文字を入れる）
    pub fn line_of(&self, offset: usize) -> usize {
        self.source.line_of(offset)
    }

    /// 最後の行。改行で終わるテキストの後ろの空の行は、行に数えない（Vim の行は、どれも改行で終わる）
    pub fn last_line(&self) -> usize {
        let last = self.source.line_count().saturating_sub(1);
        if last > 0 && self.source.line_start(last) == self.source.len() {
            last - 1
        } else {
            last
        }
    }

    /// 改行で終わるか
    pub fn ends_with_newline(&self) -> bool {
        self.last_line() + 1 < self.source.line_count()
    }

    /// 中身の終わり。改行で終わるなら最後の改行の位置（`w` `e` `}` は終わりの空の行へ行かない）
    pub fn content_end(&self) -> usize {
        self.line_range(self.last_line()).end
    }

    /// 行の範囲（改行は含まない）。行を読まない（長さを知るためだけに、改行のない長い行を写さない）
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.source.line_start(line);
        let end = if line + 1 < self.source.line_count() {
            self.source.line_start(line + 1).saturating_sub(1)
        } else {
            self.source.len()
        };
        start..end.max(start)
    }

    /// 改行まで含めた行の範囲。最後の行に改行がなければ改行なし
    pub fn line_range_with_newline(&self, line: usize) -> Range<usize> {
        let range = self.line_range(line);
        let end = if range.end < self.len() {
            range.end + 1
        } else {
            range.end
        };
        range.start..end
    }

    /// 行 `first` から `last` までの範囲（両端を含み、最後の行の改行まで）
    pub fn lines_range(&self, first: usize, last: usize) -> Range<usize> {
        self.line_range(first).start..self.line_range_with_newline(last).end
    }

    /// 行 `first` から `last` までの中身（両端を含み、最後の行の改行は含めない）
    pub fn lines_content(&self, first: usize, last: usize) -> Range<usize> {
        self.line_range(first).start..self.line_range(last).end
    }

    pub fn line_text(&self, line: usize) -> String {
        self.with_line(line, str::to_string)
    }

    // MARK: 文字

    /// 次の文字の頭。テキストの終わりならそのまま
    pub fn next(&self, offset: usize) -> usize {
        if offset >= self.len() {
            return self.len();
        }
        let line = self.source.line_of(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            content
                .get(offset - start..)
                .and_then(|rest| rest.graphemes(true).next())
                .map_or(offset + 1, |grapheme| offset + grapheme.len())
        })
    }

    /// 前の文字の頭。テキストの頭ならそのまま
    pub fn previous(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let offset = offset.min(self.len());
        let line = self.source.line_of(offset);
        let start = self.source.line_start(line);
        if offset == start {
            return offset - 1;
        }
        self.with_line(line, |content| {
            content
                .get(..offset - start)
                .and_then(|before| before.graphemes(true).next_back())
                .map_or(offset - 1, |grapheme| offset - grapheme.len())
        })
    }

    /// `offset` を含む文字の頭（バイトの途中でも、合成した文字の途中でも、その文字の頭へ寄せる）
    pub fn char_start(&self, offset: usize) -> usize {
        let at = floor_char_boundary(self.source, offset);
        if at >= self.len() {
            return at;
        }
        // そのコードポイントまでを読んだ最後の文字の頭（文字の境目は、前にあるコードポイントだけで決まる。途中
        // から読むと、国旗の文字の組み方が変わる）
        self.previous(next_char(self.source, at))
    }

    /// 文字の最初のコードポイント。行末なら `'\n'`、テキストの終わりと文字の途中なら `None`
    pub fn char_at(&self, offset: usize) -> Option<char> {
        if offset >= self.len() {
            return None;
        }
        let line = self.source.line_of(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            let at = offset - start;
            if at >= content.len() {
                Some('\n')
            } else {
                content.get(at..).and_then(|rest| rest.chars().next())
            }
        })
    }

    pub fn substring(&self, range: Range<usize>) -> String {
        self.source.slice(range)
    }

    /// 単語の移動に使う文字の種類。WORD なら空白でない文字は、どれも同じ種類
    pub fn word_class(&self, offset: usize, kind: WordKind) -> CharClass {
        match CharClass::of(self.char_at(offset)) {
            class if kind == WordKind::BigWord && !class.is_space() => CharClass::Word,
            class => class,
        }
    }

    /// 行の最後の文字の頭。空の行なら行頭
    pub fn last_char_start(&self, line: usize) -> usize {
        let range = self.line_range(line);
        if range.is_empty() {
            range.start
        } else {
            self.previous(range.end)
        }
    }

    /// 行の最後の空白でない文字（`g_`）。空白だけの行と空の行なら行頭
    pub fn last_non_blank(&self, line: usize) -> usize {
        let range = self.line_range(line);
        let mut position = self.last_char_start(line);
        while position > range.start && matches!(self.char_at(position), Some(' ' | '\t')) {
            position = self.previous(position);
        }
        position
    }

    /// 行頭の空白の後ろ（`^`）。空白だけの行なら最後の文字
    pub fn first_non_blank(&self, line: usize) -> usize {
        let end = self.indent_end(line);
        if end < self.line_range(line).end {
            end
        } else {
            self.last_char_start(line)
        }
    }

    /// 行頭の空白の後ろ。空白だけの行なら行末
    pub fn indent_end(&self, line: usize) -> usize {
        let start = self.line_range(line).start;
        let indent = self.with_line(line, |content| {
            content.len() - content.trim_start_matches([' ', '\t']).len()
        });
        start + indent
    }

    /// 行頭の空白（字下げ）
    pub fn indentation(&self, line: usize) -> String {
        let start = self.line_range(line).start;
        self.substring(start..self.indent_end(line))
    }

    /// 行頭から `offset` までの見た目の幅（Vim の表示の列。[`grapheme_cells`]）
    pub fn display_column(&self, offset: usize, tab_width: TabWidth) -> usize {
        let line = self.source.line_of(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            let before = content
                .get(..offset.saturating_sub(start).min(content.len()))
                .unwrap_or_default();
            before.graphemes(true).fold(0, |column, grapheme| {
                column + grapheme_cells(grapheme, column, tab_width)
            })
        })
    }

    /// `offset` の文字の上にあるカーソルの見た目の列。タブの上では、タブの最後の桁（Neovim の Normal モードは、
    /// タブの上のカーソルをタブの終わりに置き、上下に動くときもその列を保つ）
    pub fn cursor_display_column(&self, offset: usize, tab_width: TabWidth) -> usize {
        if self.char_at(offset) == Some('\t') {
            self.display_column(self.next(offset), tab_width)
                .saturating_sub(1)
        } else {
            self.display_column(offset, tab_width)
        }
    }

    /// 行の見た目の列 `column` にかかる文字の頭（Neovim の `coladvance`）。行が短ければ行末
    pub fn display_offset(&self, line: usize, column: DisplayColumn, tab_width: TabWidth) -> usize {
        let range = self.line_range(line);
        let DisplayColumn::At(column) = column else {
            return range.end;
        };
        self.with_line(line, |content| {
            let mut start = 0;
            for (at, grapheme) in content.grapheme_indices(true) {
                start += grapheme_cells(grapheme, start, tab_width);
                if column < start {
                    return range.start + at;
                }
            }
            range.end
        })
    }

    /// Normal モードでカーソルを置ける位置に丸める（改行の上と、終わりの空の行には置かない）
    pub fn clamp_normal(&self, offset: usize) -> usize {
        let line = self.line(offset);
        let range = self.line_range(line);
        if range.is_empty() {
            range.start
        } else {
            offset.clamp(range.start, self.last_char_start(line))
        }
    }

    // MARK: 文字・括弧・段落の移動

    /// `f` `F` `t` `T`: `offset` の次（前）の文字から、同じ行の中で `target` を探す
    pub fn find_char(&self, target: char, offset: usize, direction: Direction) -> Option<usize> {
        let line = self.line_range(self.line(offset));
        let mut position = offset;
        loop {
            match direction {
                Direction::Forward => {
                    position = self.next(position);
                    if position >= line.end {
                        return None;
                    }
                }
                Direction::Backward => {
                    if position <= line.start {
                        return None;
                    }
                    position = self.previous(position);
                }
            }
            if self.char_at(position) == Some(target) {
                return Some(position);
            }
        }
    }

    /// `%`: カーソル以降で行の中の最初の括弧から、対応する括弧の位置。
    ///
    /// `//` からのコメント（`line_comment_start`）の外から始めたら、コメントの中の括弧は使わない（カーソルの
    /// 行のコメントの中の括弧から始めず、どの行のコメントの中の括弧とも組にしない）。コメントの中から始めたら、
    /// 外の括弧とも組にする。どれも Neovim の組み込みの `%` と同じ（言語によらず `//` だけを見る）
    pub fn matching_bracket(&self, offset: usize) -> Option<usize> {
        let partner = |ch: char| match ch {
            '(' => Some((')', true)),
            '[' => Some((']', true)),
            '{' => Some(('}', true)),
            ')' => Some(('(', false)),
            ']' => Some(('[', false)),
            '}' => Some(('{', false)),
            _ => None,
        };
        let line = self.line(offset);
        let line_start = self.line_range(line).start;
        let comment = self
            .line_comment_start(line)
            .map(|column| line_start + column);
        // コメントの外から始めたか（コメントの中の括弧を飛ばす）
        let outside = comment.is_none_or(|comment| offset < comment);
        let line_end = match comment {
            Some(comment) if outside => comment,
            _ => self.line_range(line).end,
        };
        let mut start = offset;
        while start < line_end && self.char_at(start).and_then(partner).is_none() {
            start = self.next(start);
        }
        if start >= line_end {
            return None;
        }
        let bracket = self.char_at(start)?;
        let (close, forward) = partner(bracket)?;
        let mut depth = 0usize;
        let mut position = start;
        // 今見ている行の範囲と、その行のコメントの始まり（コメントの外から始めたときだけ使う）
        let mut current = self.line_range(line);
        let mut current_comment = comment;
        loop {
            if forward {
                position = self.next(position);
                if position >= self.len() {
                    return None;
                }
            } else {
                if position == 0 {
                    return None;
                }
                position = self.previous(position);
            }
            if outside {
                if !current.contains(&position) && position != current.end {
                    let line = self.line(position);
                    current = self.line_range(line);
                    current_comment = self
                        .line_comment_start(line)
                        .map(|column| current.start + column);
                }
                if current_comment.is_some_and(|comment| position >= comment) {
                    continue;
                }
            }
            let ch = self.char_at(position);
            if ch == Some(bracket) {
                depth += 1;
            }
            if ch == Some(close) {
                if depth == 0 {
                    return Some(position);
                }
                depth -= 1;
            }
        }
    }

    /// 行 `line` の `//` からのコメントの始まり（行頭からのバイト数。Neovim の `check_linecomment`）
    pub fn line_comment_start(&self, line: usize) -> Option<usize> {
        self.with_line(line, line_comment_start)
    }

    /// `}` `{` の 1 回分: 次（前）の段落の区切り（空の行）。見つからずに端まで来たら `Err(最後の行か最初の行)`
    /// （回数が残っていれば失敗にするため、見つけた区切りと分ける。Vim の `findpar` と同じ）
    ///
    /// # Errors
    ///
    /// 区切りがないまま端まで来たら、その端の行
    pub fn paragraph_boundary(&self, line: usize, direction: Direction) -> Result<usize, usize> {
        let limit = match direction {
            Direction::Forward => self.last_line(),
            Direction::Backward => 0,
        };
        let step = |line: usize| match direction {
            Direction::Forward => line + 1,
            Direction::Backward => line - 1,
        };
        let empty = |line: usize| self.line_range(line).is_empty();
        let mut current = line;
        // いま空の行にいるなら、まず空の行を抜ける
        while current != limit && empty(current) {
            current = step(current);
        }
        if empty(current) {
            return Err(current);
        }
        while current != limit {
            current = step(current);
            if empty(current) {
                return Ok(current);
            }
        }
        Err(current)
    }
}

/// 行 `content` の `//` からのコメントの始まり（Neovim の `check_linecomment`）。文字列（`"…"` と `'c'`）の中の
/// `//` と、`*//*`（C のコメントの終わりと始まり）は数えない
fn line_comment_start(content: &str) -> Option<usize> {
    let bytes = content.as_bytes();
    let mut from = 0;
    while let Some(found) = bytes
        .get(from..)
        .and_then(|rest| rest.iter().position(|&byte| byte == b'/'))
        .map(|position| from + position)
    {
        let double = bytes.get(found + 1) == Some(&b'/');
        let c_comments =
            found > 0 && bytes[found - 1] == b'*' && bytes.get(found + 2) == Some(&b'*');
        if double && !c_comments && !in_string(bytes, found) {
            return Some(found);
        }
        from = found + 1;
    }
    None
}

/// `bytes` の `at` が文字列・文字の中か（Neovim の `is_pos_in_string`。行頭から文字列を飛ばして進み、`at` を
/// 越えたら中）
fn in_string(bytes: &[u8], at: usize) -> bool {
    let mut position = 0;
    while position < bytes.len() && position < at {
        position = skip_string(bytes, position) + 1;
    }
    position > at
}

/// `bytes` の `at` から始まる文字列（`"…"`。`\` のあとの文字は飛ばす）と文字（`'c'` `'\n'`）を、続けて書いた
/// ものまで飛ばし、最後の閉じる引用符の位置を返す。どれも始まらなければ `at`。閉じていない文字列は最後のバイト
/// まで（Neovim の `skip_string`）
fn skip_string(bytes: &[u8], at: usize) -> usize {
    let mut at = at;
    // 飛ばした最後の文字列・文字の閉じる引用符
    let mut closed = None;
    loop {
        match bytes.get(at) {
            Some(b'\'') if at + 1 < bytes.len() => {
                let mut width = 2;
                if bytes[at + 1] == b'\\' && at + 2 < bytes.len() {
                    width += 1;
                    while bytes.get(at + width - 1).is_some_and(u8::is_ascii_digit) {
                        width += 1;
                    }
                }
                if at + width - 1 < bytes.len() && bytes.get(at + width) == Some(&b'\'') {
                    closed = Some(at + width);
                    at += width + 1;
                    continue;
                }
            }
            Some(b'"') => {
                let mut end = at + 1;
                while end < bytes.len() {
                    if bytes[end] == b'\\' && end + 1 < bytes.len() {
                        end += 1;
                    } else if bytes[end] == b'"' {
                        break;
                    }
                    end += 1;
                }
                if end >= bytes.len() {
                    return bytes.len().saturating_sub(1);
                }
                closed = Some(end);
                at = end + 1;
                continue;
            }
            _ => {}
        }
        return closed.unwrap_or(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;

    fn text(content: &str) -> StringText {
        StringText::new(content)
    }

    #[test]
    fn the_empty_line_after_the_final_newline_is_not_a_line() {
        let source = text("a\nb\n");
        let text = VimText::new(&source);
        assert_eq!(text.last_line(), 1);
        assert!(text.ends_with_newline());
        assert_eq!(text.line(4), 1);
        assert_eq!(text.clamp_normal(4), 2);
    }

    #[test]
    fn a_text_without_the_final_newline_ends_on_its_last_line() {
        let source = text("a\nb");
        let text = VimText::new(&source);
        assert_eq!(text.last_line(), 1);
        assert!(!text.ends_with_newline());
    }

    #[test]
    fn a_lone_newline_is_one_empty_line() {
        let source = text("\n");
        let text = VimText::new(&source);
        assert_eq!(text.last_line(), 0);
        assert_eq!(text.lines_range(0, 0), 0..1);
    }

    #[test]
    fn line_comments_start_outside_strings() {
        assert_eq!(line_comment_start("a // b"), Some(2));
        assert_eq!(line_comment_start("a / / b"), None);
        assert_eq!(line_comment_start("a \"//\" // b"), Some(7));
        assert_eq!(line_comment_start("/*//*/"), None);
    }

    #[test]
    fn graphemes_move_as_one_character() {
        let source = text("e\u{301}x");
        let text = VimText::new(&source);
        assert_eq!(text.next(0), 3);
        assert_eq!(text.previous(3), 0);
    }

    /// 文字の途中の位置は、その位置を含む文字の頭へ寄せる（国旗の文字は、行頭から 2 つずつ組になる）
    #[test]
    fn char_start_finds_the_character_that_contains_the_offset() {
        let source = text("e\u{301}\n🇯🇯🇯");
        let text = VimText::new(&source);
        assert_eq!(text.char_start(1), 0);
        assert_eq!(text.char_start(2), 0);
        assert_eq!(text.char_start(3), 3);
        assert_eq!(text.char_start(4), 4);
        assert_eq!(text.char_start(8), 4);
        assert_eq!(text.char_start(12), 12);
    }
}
