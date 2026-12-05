//! 文字（書記素クラスタ）単位でオフセットを動かす補助と、モーション・テキストオブジェクトの計算。
//!
//! テキストは [`TextSource`] から行単位で読み、直前に読んだ 1 行を覚えておく（同じ行の中を動くことが多いので）。

use std::cell::RefCell;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use unicode_segmentation::UnicodeSegmentation;

use crate::text::{Patched, TextSource};

mod screen;
mod sentence;

pub use screen::ScreenMove;
pub use sentence::SentenceObject;

/// [`VimText::offset`] に渡す列。`$` のあとは行末を保つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// 行頭から数えた文字数（0 始まり）
    At(usize),
    /// 行末
    End,
}

/// 行を移るときに保つ列（Neovim の `curswant`）。[`Column`] と違い、見た目の列で数える（[`grapheme_width`]）。
/// `$` のあとは行末を保つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayColumn {
    /// 行頭からの見た目の列（0 始まり）
    At(usize),
    /// 行末
    End,
}

/// 書記素 1 つの見た目の幅。`column` 列目から始まるタブは次の `tab_width` の倍数の列まで、ほかは
/// `unicode-width`（全角は 2、曖昧な幅は 1。Neovim の既定の `ambiwidth=single`）。幅のない文字も 1 列にする
/// （列に当たらない文字を作らない）
pub fn grapheme_width(grapheme: &str, column: usize, tab_width: usize) -> usize {
    if grapheme == "\t" {
        tab_width - column % tab_width
    } else {
        unicode_width::UnicodeWidthStr::width(grapheme).max(1)
    }
}

pub struct VimText<'a, T: TextSource + ?Sized> {
    source: &'a T,
    /// 改行で終わるテキストの後ろの空の行を行として数えるか（カーソルがその上にあるとき。[`Self::last_line`]）
    trailing_line: bool,
    /// 直前に読んだ行（行番号と中身）
    cache: RefCell<Option<(usize, String)>>,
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

    const fn is_space(self) -> bool {
        matches!(self, Self::Blank | Self::Newline)
    }
}

impl<'a, T: TextSource + ?Sized> VimText<'a, T> {
    pub fn new(source: &'a T) -> Self {
        Self {
            source,
            trailing_line: false,
            cache: RefCell::new(None),
        }
    }

    /// カーソルが `cursor` にあるときのテキスト。改行で終わるテキストの後ろの空の行にカーソルがあれば、
    /// その行も行として数える（[`Self::last_line`]）
    pub fn at_cursor(source: &'a T, cursor: usize) -> Self {
        let mut text = Self::new(source);
        let last = text.raw_last_line();
        text.trailing_line = last > 0 && text.line(cursor) == last;
        text
    }

    /// 編集を当てた後のテキスト（写しは作らない）
    pub fn patched(&self, range: Range<usize>, replacement: &str) -> Patched<'a, T> {
        Patched::new(self.source, range, replacement)
    }

    pub fn len(&self) -> usize {
        self.source.len()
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

    pub fn line(&self, offset: usize) -> usize {
        self.source.line_of(offset)
    }

    /// 最後の行。テキストが改行で終わるとき、その後ろの空の行は行として数えない（Vim のバッファと同じく、
    /// 最後の改行は最後の行の終わりの印。`Go` `Gdd` `yyGp` `J` が、改行で終わるファイルでも Vim と同じになる）。
    /// 改行で終わらないテキスト（貼り付けた断片など）は、最後の行がそのまま最後の行。
    ///
    /// ただし、カーソルがその空の行にあれば（[`Self::at_cursor`]。改行で終わらないテキストで `o<Esc>` と
    /// 行を足したときなど）、利用者が足した行として数える（Vim のバッファにはカーソルの乗る行しかないので、
    /// そこで `dd` `G` `J` を押したら Vim と同じ結果になる）
    pub fn last_line(&self) -> usize {
        let last = self.raw_last_line();
        if !self.trailing_line && last > 0 && self.line_range(last).is_empty() {
            last - 1
        } else {
            last
        }
    }

    /// 改行で分けただけの最後の行（改行で終わるなら、その後ろの空の行）。行の中だけを消したあとに、消す前に
    /// あった行を指すとき（矩形の `c` で最後の行が空になったなど）は、[`Self::last_line`] ではなくこちらで切る
    pub fn raw_last_line(&self) -> usize {
        self.source.line_count() - 1
    }

    /// 改行で終わるか（その後ろの空の行は行として数えない）
    pub fn ends_with_newline(&self) -> bool {
        self.last_line() < self.raw_last_line()
    }

    /// 中身の終わり。改行で終わるなら最後の改行の位置（`w` `e` `}` はその後ろの空の行へ行かない）
    pub fn content_end(&self) -> usize {
        self.line_range(self.last_line()).end
    }

    /// 行を消したり足したりしたあと（`self` は変えたあとのテキスト）、カーソルを置ける最後の行。
    /// 元のテキストが改行で終わっていれば（`ended_with_newline`）、後ろの空の行には置かない（Vim と同じ）。
    /// 改行で終わっていなければ、最後の空の行も中身の行（`""` に `:t.` で増えた行など）
    pub fn last_line_for_cursor(&self, ended_with_newline: bool) -> usize {
        if ended_with_newline {
            self.last_line()
        } else {
            self.raw_last_line()
        }
    }

    /// 行の範囲（改行は含まない）
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.source.line_start(line);
        start..start + self.with_line(line, str::len)
    }

    /// 改行まで含めた行の範囲。最終行に改行がなければ改行なし。
    pub fn line_range_with_newline(&self, line: usize) -> Range<usize> {
        let range = self.line_range(line);
        let end = if range.end < self.len() {
            range.end + 1
        } else {
            range.end
        };
        range.start..end
    }

    pub fn line_text(&self, line: usize) -> String {
        self.with_line(line, str::to_string)
    }

    // MARK: 文字

    /// 次の文字の先頭。末尾ならそのまま。
    pub fn next(&self, offset: usize) -> usize {
        if offset >= self.len() {
            return self.len();
        }
        let line = self.line(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            content
                .get(offset - start..)
                .and_then(|rest| rest.graphemes(true).next())
                .map_or(offset + 1, |grapheme| offset + grapheme.len())
        })
    }

    /// 前の文字の先頭。先頭ならそのまま。
    pub fn previous(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let offset = offset.min(self.len());
        let line = self.line(offset);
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

    /// 文字の最初のコードポイント。行末なら `'\n'`、テキストの末尾なら `None`。
    pub fn char_at(&self, offset: usize) -> Option<char> {
        if offset >= self.len() {
            return None;
        }
        let line = self.line(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            let at = offset - start;
            if at >= content.len() {
                Some('\n')
            } else {
                // 文字の途中なら None
                content.get(at..).and_then(|rest| rest.chars().next())
            }
        })
    }

    pub fn substring(&self, range: Range<usize>) -> String {
        self.source.slice(range)
    }

    pub fn class(&self, offset: usize) -> CharClass {
        CharClass::of(self.char_at(offset))
    }

    /// 単語移動に使う文字の種類。`big`（WORD）なら空白以外はすべて同じ種類。
    pub fn word_class(&self, offset: usize, big: bool) -> CharClass {
        match self.class(offset) {
            class if big && !class.is_space() => CharClass::Word,
            class => class,
        }
    }

    /// 行の最後の文字の先頭。空行なら行頭。
    pub fn last_char_start(&self, line: usize) -> usize {
        let range = self.line_range(line);
        if range.is_empty() {
            range.start
        } else {
            self.previous(range.end)
        }
    }

    /// 行の最後の空白でない文字（`g_`）。空白だけの行と空行なら行頭
    pub fn last_non_blank(&self, line: usize) -> usize {
        let range = self.line_range(line);
        let mut position = self.last_char_start(line);
        while position > range.start && matches!(self.char_at(position), Some(' ' | '\t')) {
            position = self.previous(position);
        }
        position
    }

    /// 行頭の空白の後ろ。空白だけの行なら最後の文字。
    pub fn first_non_blank(&self, line: usize) -> usize {
        let range = self.line_range(line);
        let end = self.indent_end(line);
        if end < range.end {
            end
        } else {
            self.last_char_start(line)
        }
    }

    /// 行頭の空白の後ろ。空白だけの行なら行末（`I` が入る位置。`^` と違い、最後の空白の後ろまで進む）
    pub fn indent_end(&self, line: usize) -> usize {
        let range = self.line_range(line);
        let indent = self.with_line(line, |content| {
            content.len() - content.trim_start_matches([' ', '\t']).len()
        });
        range.start + indent
    }

    /// 行頭から `offset` までの見た目の幅（Vim の表示の列。[`grapheme_width`]）
    pub fn display_column(&self, offset: usize, tab_width: usize) -> usize {
        let line = self.line(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            let before = content
                .get(..offset.saturating_sub(start).min(content.len()))
                .unwrap_or_default();
            before.graphemes(true).fold(0, |column, grapheme| {
                column + grapheme_width(grapheme, column, tab_width)
            })
        })
    }

    /// 行の見た目の列 `column` にかかる文字の先頭（Neovim の `coladvance`）。行が短ければ行末
    pub fn display_offset(&self, line: usize, column: DisplayColumn, tab_width: usize) -> usize {
        let range = self.line_range(line);
        let DisplayColumn::At(column) = column else {
            return range.end;
        };
        self.with_line(line, |content| {
            let mut start = 0;
            for (at, grapheme) in content.grapheme_indices(true) {
                start += grapheme_width(grapheme, start, tab_width);
                if column < start {
                    return range.start + at;
                }
            }
            range.end
        })
    }

    /// 行頭の空白（インデント）
    pub fn indentation(&self, line: usize) -> String {
        let start = self.line_range(line).start;
        self.substring(start..self.indent_end(line))
    }

    /// Insert モードを抜けたときのカーソルの位置: 1 文字左（行頭ならそのまま）
    pub fn cursor_leaving_insert(&self, offset: usize) -> usize {
        if offset > self.line_range(self.line(offset)).start {
            self.previous(offset)
        } else {
            offset
        }
    }

    /// Normal モードでカーソルを置ける位置に丸める（改行の上には置かない）
    pub fn clamp_normal(&self, offset: usize) -> usize {
        let line = self.line(offset);
        let range = self.line_range(line);
        if range.is_empty() {
            range.start
        } else {
            offset.clamp(range.start, self.last_char_start(line))
        }
    }

    /// 行頭から数えた文字数（0 始まり）
    pub fn column(&self, offset: usize) -> usize {
        let line = self.line(offset);
        let start = self.source.line_start(line);
        self.with_line(line, |content| {
            content
                .get(..offset.saturating_sub(start).min(content.len()))
                .map_or(0, |before| before.graphemes(true).count())
        })
    }

    /// 行の `column` 文字目の先頭。行が短ければ行末。
    pub fn offset(&self, line: usize, column: Column) -> usize {
        let range = self.line_range(line);
        match column {
            Column::End => range.end,
            Column::At(column) => self.with_line(line, |content| {
                content
                    .grapheme_indices(true)
                    .nth(column)
                    .map_or(range.end, |(at, _)| range.start + at)
            }),
        }
    }

    // MARK: 単語

    /// `w`: 次の単語の先頭。空行も単語として止まる。
    pub fn word_forward(&self, offset: usize, big: bool) -> usize {
        let len = self.content_end();
        let mut position = offset;
        let start = self.word_class(position, big);
        if !start.is_space() {
            while position < len && self.word_class(position, big) == start {
                position = self.next(position);
            }
        }
        while position < len {
            match self.word_class(position, big) {
                CharClass::Newline => {
                    position = self.next(position);
                    // 末尾も改行と同じ種類なので、ここで len を返しても最後の `len` と同じ
                    if self.word_class(position, big) == CharClass::Newline {
                        return position;
                    }
                }
                CharClass::Blank => position = self.next(position),
                _ => return position,
            }
        }
        len
    }

    /// `e`: 単語の末尾（少なくとも 1 文字進む）
    pub fn word_end(&self, offset: usize, big: bool) -> usize {
        let len = self.content_end();
        let mut position = self.next(offset);
        while position < len && self.word_class(position, big).is_space() {
            position = self.next(position);
        }
        // この先に単語がなければ最後の文字へ。ただし前へは戻らない（最後の空行にいるときなど）
        if position >= len {
            return self.previous(len).max(offset);
        }
        let current = self.word_class(position, big);
        while self.next(position) < len && self.word_class(self.next(position), big) == current {
            position = self.next(position);
        }
        position
    }

    /// `b`: 前の単語の先頭
    pub fn word_backward(&self, offset: usize, big: bool) -> usize {
        let mut position = self.previous(offset);
        while position > 0 && self.word_class(position, big).is_space() {
            // 空行は単語として止まる
            if self.word_class(position, big) == CharClass::Newline
                && self.word_class(self.previous(position), big) == CharClass::Newline
            {
                return position;
            }
            position = self.previous(position);
        }
        let current = self.word_class(position, big);
        while position > 0 && self.word_class(self.previous(position), big) == current {
            position = self.previous(position);
        }
        position
    }

    /// `ge`: 前の単語の末尾。空行も単語として止まる。
    pub fn word_end_backward(&self, offset: usize, big: bool) -> usize {
        let mut position = offset;
        let start = self.word_class(position, big);
        if start.is_space() {
            position = self.previous(position);
        } else {
            // いまの単語の中なら、その単語の先頭の手前まで戻る
            while position > 0 && self.word_class(position, big) == start {
                position = self.previous(position);
            }
            if self.word_class(position, big) == start {
                return position;
            }
        }
        while position > 0 && self.word_class(position, big).is_space() {
            if self.word_class(position, big) == CharClass::Newline
                && self.word_class(self.previous(position), big) == CharClass::Newline
            {
                return position;
            }
            position = self.previous(position);
        }
        position
    }

    /// 単語の最後の文字か
    pub fn is_word_end(&self, offset: usize, big: bool) -> bool {
        let next = self.next(offset);
        next >= self.len() || self.word_class(next, big) != self.word_class(offset, big)
    }

    // MARK: 文字・括弧・段落の移動

    /// `f` `F` `t` `T`: 同じ行の中で `target` を探す。`skip_adjacent` ならすぐ隣の文字は対象にしない。
    pub fn find_char(
        &self,
        target: char,
        offset: usize,
        forward: bool,
        skip_adjacent: bool,
    ) -> Option<usize> {
        let line = self.line_range(self.line(offset));
        let mut position = offset;
        let mut steps = 0;
        loop {
            if forward {
                position = self.next(position);
                if position >= line.end {
                    return None;
                }
            } else {
                if position <= line.start {
                    return None;
                }
                position = self.previous(position);
            }
            steps += 1;
            if self.char_at(position) == Some(target) && !(skip_adjacent && steps == 1) {
                return Some(position);
            }
        }
    }

    /// `%`: カーソル位置以降で行内の最初の括弧から、対応する括弧の位置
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
        let line_end = self.line_range(self.line(offset)).end;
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

    /// `}` `{` の 1 回分: 次（前）の段落の区切り（空行）。見つからずに端まで来たら `Err(最終行か先頭行)`
    /// （回数が残っていれば失敗にするため、見つけた区切りと分ける。Vim の `findpar` と同じ）
    pub fn paragraph_boundary(&self, line: usize, forward: bool) -> Result<usize, usize> {
        let limit = if forward { self.last_line() } else { 0 };
        let step = |line: usize| if forward { line + 1 } else { line - 1 };
        let empty = |line: usize| self.line_range(line).is_empty();
        let mut current = line;
        // いま空行にいるなら、まず空行を抜ける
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

    // MARK: テキストオブジェクト

    /// `ip` `ap`: 段落（空白だけの行で区切った、行のかたまり）の最初と最後の行。
    ///
    /// Vim（`current_par`）と同じく、段落の上の `ap` は後ろの空白の行も含め、後ろになければ前の空白の行を
    /// 含める。空白だけの行の上なら、`ip` はその空白の行のかたまり、`ap` はそれと後ろの段落
    /// （後ろに段落がなければ `None`）
    pub fn paragraph_object(&self, offset: usize, around: bool) -> Option<(usize, usize)> {
        let last = self.last_line();
        let blank = |line: usize| {
            self.with_line(line, |content| {
                content.chars().all(|ch| ch == ' ' || ch == '\t')
            })
        };
        let line = self.line(offset);
        let on_blank = blank(line);
        // カーソルの行と同じ種類（空白の行か、段落の行か）の行のかたまり
        let mut first = line;
        while first > 0 && blank(first - 1) == on_blank {
            first -= 1;
        }
        let mut end = line;
        while end < last && blank(end + 1) == on_blank {
            end += 1;
        }
        if !around {
            return Some((first, end));
        }
        if on_blank {
            if end == last {
                return None;
            }
            end += 1;
            while end < last && !blank(end + 1) {
                end += 1;
            }
            return Some((first, end));
        }
        if end < last {
            while end < last && blank(end + 1) {
                end += 1;
            }
        } else {
            while first > 0 && blank(first - 1) {
                first -= 1;
            }
        }
        Some((first, end))
    }

    /// `*` `#` で探す文字列（Vim と同じ規則）。カーソルの上か、同じ行のカーソルより後ろの最初の単語
    /// （記号でも空白でもない文字の並び）。なければ、カーソルの上か後ろの最初の記号の並び。
    pub fn identifier_at_or_after(&self, offset: usize) -> Option<Range<usize>> {
        let line = self.line_range(self.line(offset));
        let first = |accept: fn(CharClass) -> bool| {
            let mut at = offset;
            while at < line.end && !accept(self.class(at)) {
                at = self.next(at);
            }
            (at < line.end).then_some(at)
        };
        let at = first(|class| {
            !matches!(
                class,
                CharClass::Blank | CharClass::Newline | CharClass::Punctuation
            )
        })
        .or_else(|| first(|class| class == CharClass::Punctuation))?;
        let class = self.class(at);
        let mut lower = at;
        while lower > line.start && self.class(self.previous(lower)) == class {
            lower = self.previous(lower);
        }
        let mut upper = self.next(at);
        while upper < line.end && self.class(upper) == class {
            upper = self.next(upper);
        }
        Some(lower..upper)
    }

    /// `iw` `aw` `iW` `aW`。行をまたがない。
    pub fn word_object(&self, offset: usize, around: bool, big: bool) -> Option<Range<usize>> {
        let line = self.line_range(self.line(offset));
        if line.is_empty() {
            // 空の行の `iw` は空の範囲（`ciw` は入力に入る。Vim と同じ）。`aw` は見送る（Vim は次の行まで広げる）
            return (!around).then_some(line);
        }
        let cursor = offset.min(self.previous(line.end));
        let target = self.word_class(cursor, big);
        let mut lower = cursor;
        while lower > line.start && self.word_class(self.previous(lower), big) == target {
            lower = self.previous(lower);
        }
        let mut upper = self.next(cursor);
        while upper < line.end && self.word_class(upper, big) == target {
            upper = self.next(upper);
        }
        if !around {
            return Some(lower..upper);
        }
        if target == CharClass::Blank {
            // 空白の上の aw は、空白とその後ろの単語
            if upper < line.end {
                let after = self.word_class(upper, big);
                while upper < line.end && self.word_class(upper, big) == after {
                    upper = self.next(upper);
                }
            }
            return Some(lower..upper);
        }
        // 後ろの空白を含める。なければ前の空白を含める。
        let mut trailing = upper;
        while trailing < line.end && self.word_class(trailing, big) == CharClass::Blank {
            trailing = self.next(trailing);
        }
        if trailing > upper {
            return Some(lower..trailing);
        }
        // ただし行頭からの空白（字下げ）は含めない（字下げした行の `daw` は字下げを残す。Vim と同じ）
        let mut leading = lower;
        while leading > line.start
            && self.word_class(self.previous(leading), big) == CharClass::Blank
        {
            leading = self.previous(leading);
        }
        if leading == line.start {
            leading = lower;
        }
        Some(leading..upper)
    }

    /// `i"` `a"` など。同じ行の中で、カーソルを囲む（なければカーソルより後ろの）引用符の組を探す。
    pub fn quote_object(&self, offset: usize, quote: char, around: bool) -> Option<Range<usize>> {
        let line = self.line_range(self.line(offset));
        let mut quotes = Vec::new();
        let mut position = line.start;
        let mut escaped = false;
        while position < line.end {
            let ch = self.char_at(position);
            if escaped {
                escaped = false;
            } else if ch == Some('\\') {
                escaped = true;
            } else if ch == Some(quote) {
                quotes.push(position);
            }
            position = self.next(position);
        }
        // 組は前から順に作る。カーソルを囲む組か、カーソルより後ろの最初の組（どちらも閉じ側がカーソル以降）
        let &[open, close] = quotes
            .as_chunks::<2>()
            .0
            .iter()
            .find(|[_, close]| offset <= *close)?;
        if !around {
            return Some(self.next(open)..close);
        }
        // 後ろの空白を含める。なければ前の空白を含める（`aw` と違い、字下げも含める。Vim と同じ）
        let mut upper = self.next(close);
        while upper < line.end && self.class(upper) == CharClass::Blank {
            upper = self.next(upper);
        }
        let mut lower = open;
        if upper == self.next(close) {
            while lower > line.start && self.class(self.previous(lower)) == CharClass::Blank {
                lower = self.previous(lower);
            }
        }
        Some(lower..upper)
    }

    /// `range` が行頭から始まり行末（改行の手前）で終わる。空行 1 行だけ（行頭 = 行末）も含む
    pub fn is_whole_lines(&self, range: Range<usize>) -> bool {
        let first = self.line_range(self.line(range.start));
        let last = self.line_range(self.line(range.end));
        range.start == first.start && range.end == last.end && range.end < self.len()
    }

    /// `it` `at`: カーソルを囲む一番内側のタグの組。`it` はタグの中身、`at` はタグごと。
    pub fn tag_object(&self, offset: usize, around: bool) -> Option<Range<usize>> {
        let text = self.substring(0..self.len());
        let mut open_tags: Vec<(String, Range<usize>)> = Vec::new();
        for captures in TAG.captures_iter(&text) {
            let (Some(whole), Some(name)) = (captures.get(0), captures.get(2)) else {
                continue;
            };
            let name = name.as_str().to_lowercase();
            let is_closing = captures.get(1).is_some_and(|m| !m.is_empty());
            let is_self_closing = captures.get(3).is_some_and(|m| !m.is_empty());
            // 空要素（`<br>` など）は組にならない（開きタグを積まないので、`</br>` と書いてあっても同じ）
            if is_self_closing || VOID_ELEMENTS.contains(&name.as_str()) {
                continue;
            }
            if !is_closing {
                open_tags.push((name, whole.range()));
                continue;
            }
            // 対応する開きタグまで戻る（閉じ忘れのタグは捨てる）
            let Some(index) = open_tags.iter().rposition(|(open, _)| *open == name) else {
                continue;
            };
            let open = open_tags[index].1.clone();
            open_tags.truncate(index);
            let close = whole.range();
            // 組は閉じタグの順にでき、内側の組ほど先に閉じる。カーソルを囲む最初の組が一番内側
            if open.start <= offset && offset < close.end {
                return Some(if around {
                    open.start..close.end
                } else {
                    open.end..close.start
                });
            }
        }
        None
    }

    /// `i(` `a{` など。カーソルを囲む括弧の組を、行をまたいで探す。囲む組がなければ、同じ行の
    /// カーソルの後ろにある最初の組（`foo(|a)` の手前の `f` で `ci(`。`i"` と同じく前へ探す）。
    /// Vim 9.1 は次の行より後ろも探すが、離れた行を黙って変えないよう、同じ行に限る
    pub fn bracket_object(
        &self,
        offset: usize,
        open: char,
        close: char,
        around: bool,
    ) -> Option<Range<usize>> {
        self.enclosing_bracket_object(offset, open, close, around)
            .or_else(|| {
                let end = self.line_range(self.line(offset)).end;
                let mut position = offset;
                while position < end {
                    if self.char_at(position) == Some(open) {
                        return self.enclosing_bracket_object(position, open, close, around);
                    }
                    position = self.next(position);
                }
                None
            })
    }

    /// カーソルを囲む括弧の組（[`Self::bracket_object`]）
    fn enclosing_bracket_object(
        &self,
        offset: usize,
        open: char,
        close: char,
        around: bool,
    ) -> Option<Range<usize>> {
        let mut depth = 0usize;
        let mut position = offset;
        // カーソルが閉じ括弧の上なら、その組を対象にする
        if self.char_at(position) == Some(close) {
            if offset == 0 {
                return None;
            }
            position = self.previous(position);
        }
        let open_position = loop {
            let ch = self.char_at(position);
            if ch == Some(close) && position != offset {
                depth += 1;
            }
            if ch == Some(open) {
                if depth == 0 {
                    break Some(position);
                }
                depth -= 1;
            }
            if position == 0 {
                break None;
            }
            position = self.previous(position);
        }?;
        depth = 0;
        position = self.next(open_position);
        let close_position = loop {
            if position >= self.len() {
                break None;
            }
            let ch = self.char_at(position);
            if ch == Some(open) {
                depth += 1;
            }
            if ch == Some(close) {
                if depth == 0 {
                    break Some(position);
                }
                depth -= 1;
            }
            position = self.next(position);
        }?;
        if around {
            return Some(open_position..self.next(close_position));
        }
        let mut lower = self.next(open_position);
        let mut upper = close_position;
        // 括弧が行末・行頭にあるブロックでは、括弧の行の改行とインデントを含めない（ci{ で括弧を独立した行に残す）
        if self.char_at(lower) == Some('\n') {
            lower = self.next(lower);
        }
        // 閉じ括弧の前が字下げだけなら、その字下げと前の改行も含めない。間に行がなければ中身は空
        // （`{` のすぐ次の行の `    }` では何も消さない。Vim と同じ）
        let close_line = self.line_range(self.line(close_position));
        if close_line.start >= lower && self.indent_end(self.line(close_position)) >= close_position
        {
            upper = close_line.start - 1;
        }
        Some(lower..upper.max(lower))
    }
}

/// HTML / XML の空要素（閉じタグがない）
const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

#[expect(
    clippy::expect_used,
    reason = "定数のパターンで、テストで組み立てられることを確かめている"
)]
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<(/?)([A-Za-z][A-Za-z0-9:_.-]*)(?:\s[^<>]*?)?(/?)>").expect("正しいパターン")
});
