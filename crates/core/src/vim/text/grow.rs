//! Visual で選んでいる所にテキストオブジェクトを重ねたとき（`viwiw` `vi(i(` `vipip` `vitit`）の広げ方と、
//! 回数を付けたテキストオブジェクト（`3daw` `2ip`）。Neovim の `textobject.c`（`current_word` `current_block`
//! `current_par` `current_tagblock`）の、Visual の道と回数のループを写したもの。選択が 1 文字なら、回数の
//! ない単語・括弧・タグは、ふつうのテキストオブジェクト（`object.rs`）が選ぶ（括弧の中身が広くなければ
//! 外側へ広げるのは、選択が 1 文字でも同じ）。引用符（`current_quote`）は、選択が 1 文字より広いときの道だけを
//! 写す（選択が 1 文字なら、zz の組み方で選ぶ `object.rs` の `quote_object`）。
//!
//! 位置は Vim と同じく「行と列」で考える。行末（Vim の NUL）は改行の位置（最後の行ならテキストの終わり）に
//! 当たり、Vim と同じく空白の 1 文字として数える。単語の動き（`fwd_word` など）は、モーションの `w` `e` と
//! 失敗したときの止まり方が違うので、ここに別に写す。

use crate::text::TextSource;
use crate::vim::state::Scope;

use super::sentence::Moved;
use super::{CharClass, InnerBlock, VimText};

/// 回数を付けた `iw` `aw` `iW` `aW` を、オペレータのあとか選択が 1 文字の Visual で当てた結果
/// （[`VimText::counted_word`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountedWord {
    /// 範囲の始まり（Visual の反対の端）。最初の単語を選べなければ、カーソル
    pub start: usize,
    /// 範囲の終わり（Visual の動く側の端）。回数の分だけ選べなければ、止まった所（Neovim はそこへカーソルを
    /// 動かしたまま失敗する）
    pub end: usize,
    /// `end` の文字も含めるか（含めないのは、`aw` の空白が改行で終わり、次の行の頭で止まったとき）
    pub inclusive: bool,
    /// 回数の分だけ選べたか
    pub complete: bool,
}

/// 段落のテキストオブジェクトを Visual で当てた結果（[`VimText::grow_paragraph`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphGrowth {
    /// 動く側の端を、この行の頭へ動かす（反対の端と選択の種類はそのまま）。テキストの端に着いて回数の分だけ
    /// 広げられなくても動く（`complete` が false。Neovim は動いたまま失敗する）
    Extend { line: usize, complete: bool },
    /// この 2 つの行を行単位で選ぶ（反対の端は、行が変わるときだけ行の頭へ）
    Select { first: usize, last: usize },
    /// 選べない（何も変えない）
    Fail,
}

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// `iw` `aw` `iW` `aW` を、選択が 1 文字より広い Visual で重ねる（Neovim の `current_word` の回数の
    /// ループ）: 動く側の端を、次の単語か空白のかたまりの端まで動かす（端が前にあれば前へ）。回数の分だけ
    /// 繰り返す。動かした端と、広げられたか。広げられなくても、途中まで動いた端を返す（Neovim と同じく、
    /// そこに残る）
    pub fn grow_word(
        &self,
        anchor: usize,
        head: usize,
        scope: Scope,
        big: bool,
        count: usize,
    ) -> (usize, bool) {
        let include = scope == Scope::Around;
        let mut at = head;
        for left in (0..count.max(1)).rev() {
            if self
                .word_step(&mut at, anchor, include, big, left > 0)
                .is_none()
            {
                return (at, false);
            }
        }
        (at, true)
    }

    /// `iw` `aw` `iW` `aW` に 2 以上の回数を付けて、オペレータのあとか選択が 1 文字の Visual で当てる（Neovim の
    /// `current_word`）: カーソルの単語か空白のかたまりから始め、単語と空白のかたまりを回数の分だけ選ぶ
    /// （`aw` は単語ごとに後ろの空白も）。行をまたぐ。`aw` で最後に後ろの空白を含められなければ、前の空白を
    /// 含める（字下げは含めない）
    pub fn counted_word(
        &self,
        offset: usize,
        scope: Scope,
        big: bool,
        count: usize,
    ) -> CountedWord {
        let include = scope == Scope::Around;
        let stopped = |start: usize, end: usize| CountedWord {
            start,
            end,
            inclusive: true,
            complete: false,
        };
        let mut at = offset;
        self.back_in_line(&mut at, big);
        let mut start = at;
        let mut include_white = false;
        if self.is_white(at, big) == include {
            if !self.next_word_end(&mut at, big) {
                return stopped(offset, at);
            }
        } else {
            self.next_word_start(&mut at, big);
            if self.is_line_start(at) {
                self.decl(&mut at);
            } else {
                self.one_left(&mut at);
            }
            include_white = include;
        }
        let mut inclusive = true;
        for left in (0..count.saturating_sub(1)).rev() {
            match self.word_step(&mut at, start, include, big, left > 0) {
                Some(step) => inclusive = step,
                None => return stopped(start, at),
            }
        }
        let no_white_after = !self.is_white(at, big) || (self.is_line_start(at) && !inclusive);
        if include_white && no_white_after {
            let mut before = start;
            if self.one_left(&mut before) {
                self.back_in_line(&mut before, big);
                if self.is_white(before, big) && !self.is_line_start(before) {
                    start = before;
                }
            }
        }
        CountedWord {
            start,
            end: at,
            inclusive,
            complete: true,
        }
    }

    /// Neovim の `current_word` の回数のループ 1 回分: `at`（動く側の端）を、次の単語か空白のかたまりの端まで
    /// 動かす（`anchor` より前にあれば前へ）。`more` は、このあとにも回数が残っているか（残っていれば、テキストの
    /// 終わりで止まった単語の頭への動きを失敗にする）。動けたら、`at` の文字も含めるか
    /// （改行の直後の行頭に着いたら含めない）。動けなければ `None`（`at` は途中まで動いている）
    fn word_step(
        &self,
        at: &mut usize,
        anchor: usize,
        include: bool,
        big: bool,
        more: bool,
    ) -> Option<bool> {
        if *at < anchor {
            if self.decl(at) == Moved::Stuck {
                return None;
            }
            if include == self.is_white(*at, big) {
                if !self.word_start_backward(at, big) {
                    return None;
                }
            } else {
                if !self.word_end_before(at, big) {
                    return None;
                }
                self.incl(at);
            }
            return Some(true);
        }
        if self.incl(at) == Moved::Stuck {
            return None;
        }
        if include != self.is_white(*at, big) {
            // 改行の直後に着いたら、次の行の 1 文字目は含めない（行頭なら動けず、そのまま含めないとする。
            // Neovim と同じ）
            if !self.next_word_start(at, big) && more {
                return None;
            }
            return Some(self.one_left(at));
        }
        self.next_word_end(at, big).then_some(true)
    }

    /// `i(` `a{` などを、選択が 1 文字より広い Visual で重ねるときの括弧の組（Neovim の `current_block`）:
    /// 選択の前の端より前で閉じていない開き括弧（前の端の文字は数えない。なければ同じ行の後ろ）の組。
    /// 回数を付けたら、その数だけ外側（後ろ）の開き括弧の組
    pub fn visual_bracket_pair(
        &self,
        lower: usize,
        open: char,
        close: char,
        count: usize,
    ) -> Option<(usize, usize)> {
        let more = count.max(1) - 1;
        let open_at = match self.unclosed_open_before(lower, open, close) {
            Some(first) => self.outer_open(first, open, close, more)?,
            None => self.later_open(lower, open, close, more + 1)?,
        };
        Some((open_at, self.matching_close(open_at, open, close)?))
    }

    /// Visual の `i(` などで、括弧の組の中身が今の選択（`lower` から `upper` まで）より広くなければ、外側の組の
    /// 中身に広げる（Neovim の `current_block`）。外側の組がなければ `None`
    pub fn widen_inner_block(
        &self,
        block: InnerBlock,
        lower: usize,
        upper: usize,
        open: char,
        close: char,
    ) -> Option<InnerBlock> {
        let not_bigger = block.start >= lower && block.last <= upper && block.start != block.last;
        if !not_bigger {
            return Some(block);
        }
        let mut before = lower;
        self.decl(&mut before);
        let open_at = self.unclosed_open_before(before, open, close)?;
        let close_at = self.matching_close(open_at, open, close)?;
        Some(self.inner_block(open_at, close_at))
    }

    /// `ip` `ap` を Visual で当てる（Neovim の `current_par`。`anchor` は反対の端、`head` は動く側の端、
    /// `linewise` は行単位の Visual か）。選択が複数の行にわたれば、動く側の端を段落（と空白の行のかたまり）
    /// 回数の分だけ広げる。1 行なら段落を回数の分だけ選ぶ（[`Self::paragraph_lines`]。行単位の Visual で、
    /// 段落がカーソルの行から始まるなら、広げる）
    pub fn grow_paragraph(
        &self,
        anchor: usize,
        head: usize,
        linewise: bool,
        scope: Scope,
        count: usize,
    ) -> ParagraphGrowth {
        let include = scope == Scope::Around;
        let line = self.line(head);
        let visual_line = self.line(anchor);
        if line != visual_line {
            return self.extend_paragraph(line, visual_line, include, count);
        }
        let Some((first, last)) = self.paragraph_lines(line, scope, count) else {
            return ParagraphGrowth::Fail;
        };
        if linewise && first == line {
            return self.extend_paragraph(first, visual_line, include, count);
        }
        ParagraphGrowth::Select { first, last }
    }

    /// `ip` `ap` で `line` 行から選ぶ最初と最後の行（Neovim の `current_par` の、選択を広げない道）。段落か空白の
    /// 行のかたまりを回数の分だけ選ぶ（`ap` は段落ごとに後ろの空白の行も。段落の行から始めて後ろに空白の行が
    /// なければ、前の空白の行を含める）。テキストの終わりに着いて回数の分だけ選べなければ `None`
    pub fn paragraph_lines(
        &self,
        line: usize,
        scope: Scope,
        count: usize,
    ) -> Option<(usize, usize)> {
        let include = scope == Scope::Around;
        let last = self.last_line();
        let white = |line: usize| {
            self.with_line(line, |content| {
                content.chars().all(|ch| ch == ' ' || ch == '\t')
            })
        };
        let white_in_front = white(line);
        let mut first = line;
        while first > 0 && white(first - 1) == white_in_front {
            first -= 1;
        }
        // 前の行で止まったあとの「段落の最後の行」。段落の行から始めるなら、まだ 1 行も数えていない
        let mut end = first;
        while end <= last && white(end) {
            end += 1;
        }
        let mut end = end.checked_sub(1);
        // 空白の行の上の `ip` は、その空白の行のかたまりを 1 つ目に数える
        let times = if !include && white_in_front {
            count.max(1) - 1
        } else {
            count.max(1)
        };
        for left in (0..times).rev() {
            if end == Some(last) {
                return None;
            }
            let next = end.map_or(0, |end| end + 1);
            let do_white = !include && white(next);
            if include || !do_white {
                let mut to = next;
                while to < last && !white(to + 1) {
                    to += 1;
                }
                end = Some(to);
            }
            // 空白の行から始めた `ap` は、最後の段落の後ろの空白の行を含めない
            if left == 0 && white_in_front && include {
                break;
            }
            if include || do_white {
                let mut to = end.unwrap_or(0);
                while to < last && white(to + 1) {
                    to += 1;
                }
                end = Some(to);
            }
        }
        let end = end.unwrap_or(first);
        if !white_in_front && !white(end) && include {
            while first > 0 && white(first - 1) {
                first -= 1;
            }
        }
        Some((first, end))
    }

    /// Neovim の `current_par` の `extend:` の道: `line` から、`visual_line` の反対へ、段落か空白の行のかたまり
    /// を回数の分だけ（`a` なら、続く空白の行・段落まで）進む。テキストの端に着いて回数が残ったら、そこで止まって
    /// 失敗する
    fn extend_paragraph(
        &self,
        line: usize,
        visual_line: usize,
        include: bool,
        count: usize,
    ) -> ParagraphGrowth {
        let last = self.last_line();
        let white = |line: usize| {
            self.with_line(line, |content| {
                content.chars().all(|ch| ch == ' ' || ch == '\t')
            })
        };
        let backward = line < visual_line;
        let edge = if backward { 0 } else { last };
        let step = |line: usize| if backward { line - 1 } else { line + 1 };
        let back = |line: usize| if backward { line + 1 } else { line - 1 };
        let mut line = line;
        for _ in 0..count.max(1) {
            if line == edge {
                return ParagraphGrowth::Extend {
                    line,
                    complete: false,
                };
            }
            let mut previous_white = None;
            for _ in 0..2 {
                line = step(line);
                let is_white = white(line);
                if previous_white == Some(is_white) {
                    line = back(line);
                    break;
                }
                while line != edge && white(step(line)) == is_white {
                    line = step(line);
                }
                if !include || line == edge {
                    break;
                }
                previous_white = Some(is_white);
            }
        }
        ParagraphGrowth::Extend {
            line,
            complete: true,
        }
    }

    /// `it` `at` を、選択が 1 文字より広い Visual で重ねる（Neovim の `current_tagblock`）: 選択の前の端より前で
    /// 始まり（回数を付けたら、その数だけ外側）、閉じタグが今の選択の後ろの端より前でないタグの組。`it` で中身が
    /// 今の選択と同じなら、タグごと選ぶ。選ぶ範囲の両端（反対の端・動く側の端）
    pub fn grow_tag(
        &self,
        lower: usize,
        upper: usize,
        scope: Scope,
        count: usize,
    ) -> Option<(usize, usize)> {
        let pairs = self.tag_pairs();
        // `from` より前で始まり、閉じタグが `from` より前にない組のうち一番内側（閉じタグの順で最初）
        let enclosing = |from: usize| {
            pairs
                .iter()
                .find(|(open, close)| open.start < from && from <= close.start)
        };
        let mut include = scope == Scope::Around;
        let mut from = lower;
        loop {
            // 回数を付けたら、その数だけ外側の組
            let mut pair = enclosing(from)?;
            for _ in 1..count {
                pair = enclosing(pair.0.start)?;
            }
            // 閉じタグが今の選択の終わりより前なら、もっと外側の組
            while pair.1.start < upper {
                pair = enclosing(pair.0.start)?;
            }
            let (open, close) = pair;
            if include {
                return Some((open.start, close.end - 1));
            }
            let start = open.end;
            let end = self.previous(close.start);
            if start == lower && end == upper {
                include = true;
                from = lower;
                continue;
            }
            // タグの間に何もなければ、その位置の 1 文字
            return Some((start, if end < start { start } else { end }));
        }
    }

    /// `i"` `a"` などを、選択が 1 文字より広い Visual で重ねる（Neovim の `current_quote` の Visual の道）。
    /// 選択が 1 行の中になければ選べない。選ぶ範囲の両端（反対の端・動く側の端）を返す。
    ///
    /// - 動く側の端が引用符の上なら、次の文字列（前へ選んでいれば前の文字列）を選ぶ（`va"` のあとに `f"` で
    ///   閉じ側へ動いてからの `i"`）
    /// - そうでなければ、動く側の端から後ろ（前へ選んでいれば前）の最初の引用符を含む組を、行頭から前の順に
    ///   組んで探す（`va"` で後ろの空白まで選んだあとの `a"` は、次の文字列まで広げる）
    /// - 選択がちょうど引用符の中身なら（`vi"` のあと）、`i"` は引用符も含める
    /// - 反対の端は、選択に引用符がなく、反対の端が引用符の上でも引用符のすぐ後ろ（前へ選んでいればすぐ前）でも
    ///   ないときだけ、選ぶ範囲の端へ動かす
    ///
    /// 選択がちょうど引用符の中身かは、文字で数える（Neovim はバイトで数え、中身の最後が複数バイトの文字だと
    /// 中身と見ない）
    pub fn grow_quote(
        &self,
        anchor: usize,
        head: usize,
        quote: char,
        scope: Scope,
        count: usize,
    ) -> Option<(usize, usize)> {
        let line_number = self.line(head);
        if self.line(anchor) != line_number {
            return None;
        }
        let line = self.line_range(line_number);
        let include = scope == Scope::Around;
        let forward = anchor < head;
        let (lower, upper) = if forward {
            (anchor, head)
        } else {
            (head, anchor)
        };
        let is_quote = |at: usize| at < line.end && self.char_at(at) == Some(quote);
        let inside =
            lower > line.start && is_quote(self.previous(lower)) && is_quote(self.next(upper));
        let mut at = lower;
        let mut quote_selected = false;
        while at <= upper && at < line.end {
            if is_quote(at) {
                quote_selected = true;
                break;
            }
            at = self.next(at);
        }
        let quotes = self.quotes_on(&line, quote);
        let (mut start, mut end) = if is_quote(head) {
            // 引用符の上: 次の文字列（後ろに 1 つしかなければ、動く側の端からその引用符まで）
            if forward {
                let start = *quotes.iter().find(|&&at| at > head)?;
                match quotes.iter().find(|&&at| at > start) {
                    Some(&end) => (start, end),
                    None => (head, start),
                }
            } else {
                let end = *quotes.iter().rev().find(|&&at| at < head)?;
                match quotes.iter().rev().find(|&&at| at < end) {
                    Some(&start) => (start, end),
                    None => (end, head),
                }
            }
        } else {
            let first = if forward {
                *quotes.iter().find(|&&at| at >= head)?
            } else {
                *quotes.iter().rev().find(|&&at| at < head)?
            };
            let &[open, close] = quotes
                .as_chunks::<2>()
                .0
                .iter()
                .find(|[_, close]| first <= *close)?;
            if open > first {
                return None;
            }
            (open, close)
        };
        // `a"` は後ろの空白を含める。なければ前の空白を含める
        if include {
            let blank = |at: usize| at < line.end && self.class(at) == CharClass::Blank;
            if blank(self.next(end)) {
                while blank(self.next(end)) {
                    end = self.next(end);
                }
            } else {
                while start > line.start && blank(self.previous(start)) {
                    start = self.previous(start);
                }
            }
        }
        if !include && count < 2 && !inside {
            start = self.next(start);
        }
        // 動く側の端（`a"`・回数付き・中身を選んでいたなら引用符か空白まで、そうでなければ閉じる引用符の手前）
        let last = if include || count > 1 || inside {
            end
        } else {
            self.previous(end)
        };
        if forward {
            let moves = !quote_selected
                && (inside
                    || (!is_quote(anchor)
                        && (anchor == line.start || !is_quote(self.previous(anchor)))));
            Some((if moves { start } else { anchor }, last))
        } else {
            let moves =
                inside || (!quote_selected && !is_quote(anchor) && !is_quote(self.next(anchor)));
            Some((if moves { last } else { anchor }, start))
        }
    }

    // MARK: Vim の単語の動き（`inc` `dec` `incl` `decl` は文の動きと同じもの）

    /// 空白か（Vim の `cls()` が 0。行末とテキストの終わりも空白）
    fn is_white(&self, at: usize, big: bool) -> bool {
        self.word_class(at, big).is_space()
    }

    /// Vim の `cls()`: 空白（行末も）は 1 つの種類にまとめる
    fn cls(&self, at: usize, big: bool) -> CharClass {
        match self.word_class(at, big) {
            CharClass::Newline => CharClass::Blank,
            class => class,
        }
    }

    fn on_empty_line(&self, at: usize) -> bool {
        self.line_range(self.line(at)).is_empty()
    }

    /// Vim の `oneleft`: 行の中で 1 文字戻る。行頭なら動かない（false）
    fn one_left(&self, at: &mut usize) -> bool {
        if self.line_range(self.line(*at)).start == *at {
            return false;
        }
        *at = self.previous(*at);
        true
    }

    /// Vim の `back_in_line`: 行の中で、同じ種類の文字のかたまりの頭へ戻る
    fn back_in_line(&self, at: &mut usize, big: bool) {
        let class = self.cls(*at, big);
        let start = self.line_range(self.line(*at)).start;
        while *at > start {
            let before = self.previous(*at);
            if self.cls(before, big) != class {
                break;
            }
            *at = before;
        }
    }

    /// Vim の `fwd_word(1, bigword, eol = true)`: 次の単語の頭へ。行末を越えたらそこで止まる。
    /// 最後の行の最後の文字から始めたら失敗（false。それでも動く）
    fn next_word_start(&self, at: &mut usize, big: bool) -> bool {
        let class = self.cls(*at, big);
        let on_last_line = self.line(*at) >= self.last_line();
        let step = self.inc(at);
        if step == Moved::Stuck || (step != Moved::Within && on_last_line) {
            return false;
        }
        if step != Moved::Within {
            return true;
        }
        if class != CharClass::Blank {
            while self.cls(*at, big) == class {
                if self.inc(at) != Moved::Within {
                    return true;
                }
            }
        }
        while self.cls(*at, big) == CharClass::Blank {
            if self.on_empty_line(*at) {
                break;
            }
            if self.inc(at) != Moved::Within {
                return true;
            }
        }
        true
    }

    /// Vim の `end_word(1, bigword, stop = true, empty = true)`: 単語の終わりへ。単語の終わりにいれば動かない。
    /// 空白の上からは次の単語の終わりへ（空の行で止まる）。テキストの終わりに着いたら失敗（false）
    fn next_word_end(&self, at: &mut usize, big: bool) -> bool {
        let class = self.cls(*at, big);
        if self.inc(at) == Moved::Stuck {
            return false;
        }
        if self.cls(*at, big) == class && class != CharClass::Blank {
            if self.skip_forward(at, class, big) {
                return false;
            }
        } else if class == CharClass::Blank {
            while self.cls(*at, big) == CharClass::Blank {
                if self.on_empty_line(*at) {
                    return true;
                }
                if self.inc(at) == Moved::Stuck {
                    return false;
                }
            }
            let class = self.cls(*at, big);
            if self.skip_forward(at, class, big) {
                return false;
            }
        }
        self.dec(at);
        true
    }

    /// Vim の `bck_word(1, bigword, stop = true)`: 単語の頭へ戻る。単語の頭にいれば動かない。
    /// 空白の上からは前の単語の頭へ（空の行で止まる）。テキストの先頭から始めたら失敗（false）
    fn word_start_backward(&self, at: &mut usize, big: bool) -> bool {
        let class = self.cls(*at, big);
        if self.dec(at) == Moved::Stuck {
            return false;
        }
        if class == self.cls(*at, big) || class == CharClass::Blank {
            while self.cls(*at, big) == CharClass::Blank {
                if self.on_empty_line(*at) {
                    return true;
                }
                if self.dec(at) == Moved::Stuck {
                    return true;
                }
            }
            let class = self.cls(*at, big);
            if self.skip_backward(at, class, big) {
                return true;
            }
        }
        self.inc(at);
        true
    }

    /// Vim の `bckend_word(1, bigword, eol = true)`: 前の単語の終わりへ戻る。行頭を越えたらそこ（前の行の行末）で
    /// 止まる。テキストの先頭から始めたら失敗（false）
    fn word_end_before(&self, at: &mut usize, big: bool) -> bool {
        let class = self.cls(*at, big);
        match self.dec(at) {
            Moved::Stuck => return false,
            Moved::OtherLine => return true,
            Moved::Within | Moved::OntoLineEnd => {}
        }
        if class != CharClass::Blank {
            while self.cls(*at, big) == class {
                if self.dec(at) != Moved::Within {
                    return true;
                }
            }
        }
        while self.cls(*at, big) == CharClass::Blank {
            if self.on_empty_line(*at) {
                break;
            }
            if self.dec(at) != Moved::Within {
                return true;
            }
        }
        true
    }

    /// 同じ種類の文字を進む。テキストの終わりに着いたら true
    fn skip_forward(&self, at: &mut usize, class: CharClass, big: bool) -> bool {
        while self.cls(*at, big) == class {
            if self.inc(at) == Moved::Stuck {
                return true;
            }
        }
        false
    }

    /// 同じ種類の文字を戻る。テキストの先頭に着いたら true
    fn skip_backward(&self, at: &mut usize, class: CharClass, big: bool) -> bool {
        while self.cls(*at, big) == class {
            if self.dec(at) == Moved::Stuck {
                return true;
            }
        }
        false
    }
}
