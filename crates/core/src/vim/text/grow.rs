//! Visual で選んでいる所にテキストオブジェクトを重ねたとき（`viwiw` `vi(i(` `vipip` `vitit`）の広げ方。
//! Neovim の `textobject.c`（`current_word` `current_block` `current_par` `current_tagblock`）の、Visual の
//! 道を写したもの。選択が 1 文字なら、段落のほかは、ふつうのテキストオブジェクト（`object.rs`）が選ぶ
//! （括弧の中身が広くなければ外側へ広げるのは、選択が 1 文字でも同じ）。引用符は写していない。
//!
//! 位置は Vim と同じく「行と列」で考える。行末（Vim の NUL）は改行の位置（最後の行ならテキストの終わり）に
//! 当たり、Vim と同じく空白の 1 文字として数える。単語の動き（`fwd_word` など）は、モーションの `w` `e` と
//! 失敗したときの止まり方が違うので、ここに別に写す。

use crate::text::TextSource;
use crate::vim::state::Scope;

use super::sentence::Moved;
use super::{CharClass, InnerBlock, VimText};

/// 段落のテキストオブジェクトを Visual で当てた結果（[`VimText::grow_paragraph`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphGrowth {
    /// 動く側の端を、この行の頭へ動かす（反対の端と選択の種類はそのまま）。行の端で広げられなくても動く
    Extend(usize),
    /// この 2 つの行を行単位で選ぶ（反対の端は、行が変わるときだけ行の頭へ）
    Select { first: usize, last: usize },
    /// 選べない（何も変えない）
    Fail,
}

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// `iw` `aw` `iW` `aW` を、選択が 1 文字より広い Visual で重ねる（Neovim の `current_word` の回数の
    /// ループ 1 回分）: 動く側の端を、次の単語か空白のかたまりの端まで動かす（端が前にあれば前へ）。
    /// 動かした端と、広げられたか。広げられなくても、途中まで動いた端を返す（Neovim と同じく、そこに残る）
    pub fn grow_word(&self, anchor: usize, head: usize, scope: Scope, big: bool) -> (usize, bool) {
        let include = scope == Scope::Around;
        let mut at = head;
        if head < anchor {
            if self.decl(&mut at) == Moved::Stuck {
                return (at, false);
            }
            if include == self.is_white(at, big) {
                if !self.word_start_backward(&mut at, big) {
                    return (at, false);
                }
            } else {
                if !self.word_end_before(&mut at, big) {
                    return (at, false);
                }
                self.incl(&mut at);
            }
        } else {
            if self.incl(&mut at) == Moved::Stuck {
                return (at, false);
            }
            if include != self.is_white(at, big) {
                // 回数が 1 なので、テキストの終わりで止まっても失敗にしない。改行の直後に着いたら、次の行の
                // 1 文字目は含めない（行頭なら動けず、そのまま含める。Neovim と同じ）
                self.next_word_start(&mut at, big);
                self.one_left(&mut at);
            } else if !self.next_word_end(&mut at, big) {
                return (at, false);
            }
        }
        (at, true)
    }

    /// `i(` `a{` などを、選択が 1 文字より広い Visual で重ねるときの括弧の組（Neovim の `current_block`）:
    /// 選択の前の端より前で閉じていない開き括弧（前の端の文字は数えない。なければ同じ行の後ろ）の組
    pub fn visual_bracket_pair(
        &self,
        lower: usize,
        open: char,
        close: char,
    ) -> Option<(usize, usize)> {
        let open_at = self
            .unclosed_open_before(lower, open, close)
            .or_else(|| self.open_later_on_the_line(lower, open, close))?;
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
    /// 1 つ分広げる。1 行なら段落を選ぶ（行単位の Visual で、段落がカーソルの行から始まるなら、広げる）
    pub fn grow_paragraph(
        &self,
        anchor: usize,
        head: usize,
        linewise: bool,
        scope: Scope,
    ) -> ParagraphGrowth {
        let include = scope == Scope::Around;
        let last = self.last_line();
        let white = |line: usize| {
            self.with_line(line, |content| {
                content.chars().all(|ch| ch == ' ' || ch == '\t')
            })
        };
        let line = self.line(head);
        let visual_line = self.line(anchor);
        if line != visual_line {
            return ParagraphGrowth::Extend(self.extend_paragraph(line, visual_line, include));
        }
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
        if include || !white_in_front {
            if end == Some(last) {
                return ParagraphGrowth::Fail;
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
            let stop = white_in_front && include;
            if !stop && (include || do_white) {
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
        if linewise && first == line {
            return ParagraphGrowth::Extend(self.extend_paragraph(first, visual_line, include));
        }
        ParagraphGrowth::Select { first, last: end }
    }

    /// Neovim の `current_par` の `extend:` の道（回数 1）: `line` から、`visual_line` の反対へ、段落か空白の行の
    /// かたまり 1 つ分（`a` なら、続く空白の行・段落まで）進んだ行
    fn extend_paragraph(&self, line: usize, visual_line: usize, include: bool) -> usize {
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
        if line == edge {
            return line;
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
        line
    }

    /// `it` `at` を、選択が 1 文字より広い Visual で重ねる（Neovim の `current_tagblock`）: 選択の前の端より前で
    /// 始まり、閉じタグが今の選択の後ろの端より前でないタグの組。`it` で中身が今の選択と同じなら、タグごと選ぶ。
    /// 選ぶ範囲の両端（反対の端・動く側の端）
    pub fn grow_tag(&self, lower: usize, upper: usize, scope: Scope) -> Option<(usize, usize)> {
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
            let mut pair = enclosing(from)?;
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
