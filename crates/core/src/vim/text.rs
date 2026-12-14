//! 文字（書記素クラスタ）単位でオフセットを動かす補助と、モーション・テキストオブジェクトの計算。
//!
//! テキストは [`TextSource`] から行単位で読み、直前に読んだ 1 行を覚えておく（同じ行の中を動くことが多いので）。

use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::config::TabWidth;
use crate::layout::cells::grapheme_cells;
use crate::text::{Patched, TextSource};

mod bracket;
mod grow;
mod object;
mod screen;
mod sentence;
mod word;

pub use grow::ParagraphGrowth;
pub use object::InnerBlock;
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

/// 行を移るときに保つ列（Neovim の `curswant`）。[`Column`] と違い、見た目の列で数える（[`grapheme_cells`]）。
/// `$` のあとは行末を保つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayColumn {
    /// 行頭からの見た目の列（0 始まり）
    At(usize),
    /// 行末
    End,
}

/// Normal モードで（メニューから）`pasted` を貼るときの、入れる位置と入れたあとのカーソル（Neovim の `nvim_paste`）。
/// カーソルの文字の後ろに入れる（空の行・改行の上なら、その位置に）。入れたあとは貼った最後の文字の上に置き、
/// 改行で終わるなら次の行の頭に置く
#[must_use]
pub fn normal_mode_paste<T: TextSource + ?Sized>(
    text: &T,
    cursor: usize,
    pasted: &str,
) -> (usize, usize) {
    let text = VimText::new(text);
    let line_end = text.line_range(text.line(cursor)).end;
    let at = if cursor < line_end {
        text.next(cursor)
    } else {
        cursor
    };
    let end = at + pasted.len();
    let after = match pasted.graphemes(true).next_back() {
        Some(last) if !last.ends_with('\n') => end - last.len(),
        _ => end,
    };
    (at, after)
}

pub struct VimText<'a, T: TextSource + ?Sized> {
    source: &'a T,
    /// 改行で終わるテキストの後ろの空の行を行として数えるか（カーソルが乗ったことがあるとき・Vim の編集で足したとき。
    /// [`Self::last_line`]）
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

    /// 語の文字か（記号でも空白でもない文字。Vim の `*` `#` が `\<` `\>` を付けるか）
    #[must_use]
    pub fn is_keyword(ch: char) -> bool {
        !matches!(
            Self::of(Some(ch)),
            Self::Blank | Self::Newline | Self::Punctuation
        )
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

    /// カーソルが `cursor` にあるときのテキスト。改行で終わるテキストの後ろの空の行は、覚えている（`remembered`。
    /// 前にカーソルが乗った・Vim の編集で足した）か、いまカーソルがその上にあれば、行として数える（[`Self::last_line`]）
    pub fn at_cursor(source: &'a T, cursor: usize, remembered: bool) -> Self {
        let mut text = Self::new(source);
        let last = text.raw_last_line();
        text.trailing_line =
            text.raw_ends_with_newline() && (remembered || text.line(cursor) == last);
        text
    }

    /// 改行で終わるか（後ろの空の行を行として数えるかによらない。[`Self::ends_with_newline`] は数えるなら false）。
    /// キーのたびに呼ぶので、最後の行の中身は読まない（長い 1 行のテキストでも写さない）
    pub fn raw_ends_with_newline(&self) -> bool {
        let last = self.raw_last_line();
        last > 0 && self.source.line_start(last) == self.source.len()
    }

    /// 改行で終わるテキストの後ろの空の行を行として数えるか（改行で終わらないテキストなら false。Vim は次に
    /// [`Self::at_cursor`] で作るときに渡して覚えておく）
    pub fn counts_trailing_line(&self) -> bool {
        self.trailing_line
    }

    /// 編集を当てた後のテキスト（写しは作らない）
    pub fn patched(&self, range: Range<usize>, replacement: &str) -> Patched<'a, T> {
        Patched::new(self.source, range, replacement)
    }

    pub fn len(&self) -> usize {
        self.source.len()
    }

    pub fn is_empty(&self) -> bool {
        self.source.is_empty()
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
    /// ただし、カーソルが 1 度でもその空の行に乗ったら（[`Self::at_cursor`]。新しいタブで打って Enter・
    /// 改行で終わらないテキストで `o<Esc>` と行を足したときなど）、利用者が足した行として数える（Vim のバッファには
    /// カーソルの乗る行しかないので、そこから離れても `j` `G` `J` が Vim と同じになる）。改行で終わらなかった
    /// テキストを Vim の編集が改行で終わるようにしたとき（`]<Space>`・矩形で最後の行を空にするなど）も、その編集で
    /// 足した行として数える。ファイルから開いただけで乗っていない行へ、利用者がマウスなどで動かしたときは、Shell が
    /// 最後の行へ置き直す（[`Self::off_trailing_line`]）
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

    /// `offset` が改行で終わるテキストの後ろの空の行にあれば、`k` と同じく最後の行の行頭。ほかはそのまま。
    /// その行を行として数えるテキスト（[`Self::at_cursor`]）でも、数えないものとして見る
    /// （利用者がマウスなどでそこへ動かしたときに使う。[`crate::vim::Vim::off_trailing_line`]）
    pub fn off_trailing_line(&self, offset: usize) -> usize {
        let last = self.raw_last_line();
        if last > 0 && self.line(offset) == last && self.line_range(last).is_empty() {
            self.source.line_start(last - 1)
        } else {
            offset
        }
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

    /// 行の範囲（改行は含まない）。終わりは次の行頭の手前の改行（最後の行ならテキストの終わり）で、行を読まない
    /// （長さを知るためだけに、改行のない長い行を写さない）
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let start = self.source.line_start(line);
        let end = if line < self.source.line_count().saturating_sub(1) {
            self.source.line_start(line + 1).saturating_sub(1)
        } else {
            self.source.len()
        };
        start..end.max(start)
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

    /// 全体の文字列。全体を 1 つの文字列で持つテキスト（Shell の版ごとの写しなど）は写さずに貸す
    /// （[`TextSource::whole`]。検索がキーのたびに全文を写さないため）
    pub fn whole(&self) -> Cow<'a, str> {
        self.source.whole()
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

    /// 行頭から `offset` までの見た目の幅（Vim の表示の列。[`grapheme_cells`]）
    pub fn display_column(&self, offset: usize, tab_width: TabWidth) -> usize {
        let line = self.line(offset);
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

    /// `offset` の文字の上にあるカーソルの見た目の列。タブの上では、タブの最後の桁
    /// （Neovim の Normal モードは、タブの上のカーソルをタブの終わりに置き、上下に動くときもその列を保つ）
    pub fn cursor_display_column(&self, offset: usize, tab_width: TabWidth) -> usize {
        if self.char_at(offset) == Some('\t') {
            self.display_column(self.next(offset), tab_width)
                .saturating_sub(1)
        } else {
            self.display_column(offset, tab_width)
        }
    }

    /// 行の見た目の列 `column` にかかる文字の先頭（Neovim の `coladvance`）。行が短ければ行末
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

    /// 行頭の空白（インデント）
    pub fn indentation(&self, line: usize) -> String {
        let start = self.line_range(line).start;
        self.substring(start..self.indent_end(line))
    }

    /// 字下げの中の Backspace（`smarttab`）で消す所: `cursor` から 1 つ前の `width` の倍数の列まで消す範囲の頭と、
    /// 行き過ぎたら埋める空白の数（タブを消して行き過ぎたとき）。カーソルの前が空白だけでなければ `None`
    pub fn indent_backspace(&self, cursor: usize, width: TabWidth) -> Option<(usize, usize)> {
        let line_start = self.line_range(self.line(cursor)).start;
        let in_indent = cursor > line_start
            && self
                .substring(line_start..cursor)
                .chars()
                .all(|ch| matches!(ch, ' ' | '\t'));
        if !in_indent {
            return None;
        }
        let target = (self.display_column(cursor, width) - 1) / width.get() * width.get();
        let mut start = cursor;
        while start > line_start && self.display_column(start, width) > target {
            start = self.previous(start);
        }
        Some((
            start,
            target.saturating_sub(self.display_column(start, width)),
        ))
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

    /// `%`: カーソル位置以降で行内の最初の括弧から、対応する括弧の位置。
    ///
    /// `//` からのコメント（[`line_comment_start`]）の外から始めたら、コメントの中の括弧は使わない（カーソルの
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

    /// 行 `line` の `//` からのコメントの始まり（行頭からのバイト数。Neovim の `check_linecomment`）。
    /// 文字列（`"…"` と `'c'`）の中の `//` と、`*//*`（C のコメントの終わりと始まり）は数えない
    pub fn line_comment_start(&self, line: usize) -> Option<usize> {
        self.with_line(line, line_comment_start)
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
}

/// 行 `content` の `//` からのコメントの始まり（[`VimText::line_comment_start`]。Neovim の `check_linecomment`）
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

    /// `//` からのコメントの始まり。文字列・文字の中と `*//*` は数えない（Neovim の `check_linecomment`）
    #[test]
    fn line_comments_start_outside_strings() {
        assert_eq!(line_comment_start("a // b"), Some(2));
        assert_eq!(line_comment_start("// b"), Some(0));
        assert_eq!(line_comment_start("a / / b"), None);
        assert_eq!(line_comment_start("a \"//\" b"), None);
        assert_eq!(line_comment_start("a \"//\" // b"), Some(7));
        assert_eq!(line_comment_start("a \"x\"// b"), Some(5));
        assert_eq!(line_comment_start("'/'// b"), Some(3));
        assert_eq!(line_comment_start("a *//* b"), None);
        assert_eq!(line_comment_start("a \"x// b"), None);
        assert_eq!(line_comment_start("a \"\\\"// b\" //"), Some(11));
    }

    /// Normal モードの貼り付け: カーソルの文字の後ろに入れ、貼った最後の文字の上に置く。期待値は Neovim 0.13 の
    /// `nvim_paste` で確かめた（全角は Neovim では確かめていない）
    #[test]
    fn normal_mode_paste_goes_after_the_cursor() {
        let paste =
            |text: &str, cursor, pasted| normal_mode_paste(&StringText::new(text), cursor, pasted);
        // `abc` の b の上で `xy`: `abxyc`、y の上
        assert_eq!(paste("abc", 1, "xy"), (2, 3));
        // 最後の文字の上: `abcxy`、y の上
        assert_eq!(paste("abc", 2, "xy"), (3, 4));
        // 空の行: 行頭に入れる
        assert_eq!(paste("\nabc", 0, "xy"), (0, 1));
        // 何行か: 最後の文字（y）の上
        assert_eq!(paste("abc", 1, "x\ny"), (2, 4));
        // 改行で終わる: 次の行の頭
        assert_eq!(paste("abc\ndef", 1, "xy\n"), (2, 5));
        // 全角の文字の後ろ
        assert_eq!(paste("あい", 0, "x"), (3, 3));
    }

    proptest::proptest! {
        /// 行の範囲は、行頭から行の中身の長さだけ（行頭の差で求めても、行を読んで求めたのと同じ。範囲の外の行は
        /// 最後の行）。編集を当てたテキスト（Patched）でも同じ
        #[test]
        fn line_ranges_agree_with_the_line_contents(
            text in "[ab\nあ]{0,16}",
            replacement in "[x\n]{0,4}",
            at in 0usize..20,
        ) {
            let buffer = StringText::new(text.as_str());
            let at = (0..=at.min(text.len()))
                .rev()
                .find(|&at| text.is_char_boundary(at))
                .unwrap_or(0);
            let patched = Patched::new(&buffer, at..at, &replacement);
            for source in [&buffer as &dyn TextSource, &patched] {
                let vim_text = VimText::new(source);
                for line in 0..source.line_count() + 2 {
                    let start = source.line_start(line);
                    proptest::prop_assert_eq!(
                        vim_text.line_range(line),
                        start..start + source.line(line).len()
                    );
                }
            }
        }
    }
}
