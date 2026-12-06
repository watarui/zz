//! 文（`(` `)` `is` `as`）
//!
//! 文の区切りは Neovim の `:help sentence` と同じ: `.` `!` `?` のあと（`)` `]` `"` `'` がいくつ続いてもよい）に
//! 行末か空白・タブが来たら、文の終わり。段落とセクションの境目（空の行・行頭のフォームフィード・
//! `.SH` `.PP` などの nroff のマクロ。[`VimText::starts_paragraph_or_section`]）も文の境目。
//!
//! zz だけの決めごととして、全角の `。` `！` `？` も文の終わりの記号にし、後ろに空白がなくても（閉じの `」` `』`
//! `）` が続いてもよい。続く記号はまとめる）文が終わるとする。日本語は文の間に空白を置かない（Neovim は空白か
//! 行末が続くときだけ区切る）。
//!
//! 細かい振る舞い（空白の扱い、回数、端で止まるか失敗するか、Visual で選択を広げる向き）まで Neovim と
//! 合わせるため、Neovim の `findsent` と `current_sent`（`textobject.c`）の手順をそのまま移している。
//! Neovim は位置を行と列で持ち、行末の NUL（行の最後の文字の後ろ）にも位置を置く。ここでは行末の位置を
//! 改行の位置（最後の行なら中身の終わり）として同じに扱い、1 文字ずつ進む・戻る関数（`inc` `dec` など）も
//! Neovim と同じ規則にしている。
//!
//! Neovim の `findsent` は見つけるたびに直前の位置を `''` に覚える（`setpcmark`）。`is` `as` も中で何度も
//! `findsent` を呼ぶので、`''` が途中の位置になる。呼び出し側が同じに覚えられるよう、覚えた位置を `jumps` に積む。

use crate::text::TextSource;
use crate::vim::state::Scope;

use super::VimText;

/// 1 文字ずつ動かしたときの結果（Neovim の `inc()` `dec()` の戻り値）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moved {
    /// 同じ行の中で動いた（0）
    Within,
    /// 行末（NUL）に着いた（2。`inc` だけ）
    OntoLineEnd,
    /// 次・前の行へ移った（1）
    OtherLine,
    /// テキストの端で動けない（-1）
    Stuck,
}

/// `is` `as` の結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentenceObject {
    /// オペレータを当てる範囲（`start` と `end` の間。`end` が `start` より前のこともある。
    /// `inclusive` なら後ろの端の文字も含む）
    Operator {
        start: usize,
        end: usize,
        inclusive: bool,
    },
    /// Visual モードの新しい選択。`charwise` なら文字単位の Visual にする（選択を 1 文字から作り直したとき。
    /// 広げたときは今の種類のまま）
    Visual {
        anchor: usize,
        head: usize,
        charwise: bool,
    },
}

/// 空白（Vim の `ascii_iswhite`）
const fn is_white(ch: Option<char>) -> bool {
    matches!(ch, Some(' ' | '\t'))
}

/// 文の終わりの記号（全角の `。` `！` `？` も）
const fn is_end_mark(ch: Option<char>) -> bool {
    matches!(ch, Some('.' | '!' | '?')) || is_wide_end_mark(ch)
}

/// 全角の文の終わりの記号。後ろに空白がなくても文の終わり（日本語は文の間に空白を置かない）
const fn is_wide_end_mark(ch: Option<char>) -> bool {
    matches!(ch, Some('。' | '！' | '？'))
}

/// 文の終わりの記号のあとに続いてよい閉じの記号（全角の `」` `』` `）` も）
const fn is_closing(ch: Option<char>) -> bool {
    matches!(ch, Some(')' | ']' | '"' | '\'' | '」' | '』' | '）'))
}

/// Neovim の既定の 'paragraphs'（`.IP` `.LP` … の 2 文字ずつ）
const PARAGRAPHS: &[u8] = b"IPLPPPQPP TPHPLIPpLpItpplpipbp";
/// Neovim の既定の 'sections'（`.SH` `.NH` `.H` `.HU` `.nh` `.sh`）
const SECTIONS: &[u8] = b"SHNHH HUnhsh";

/// 行頭の `.` のあと（`after`）が、`macros`（2 文字ずつ）のどれかか（Neovim の `inmacro`）。
/// マクロの 2 文字目の空白は、行末か空白に当たる（`.P` と `.P x` は `P `）
fn is_macro(macros: &[u8], after: &[u8]) -> bool {
    let first = after.first().copied();
    let second = after.get(1).copied();
    macros.chunks(2).any(|pair| {
        let (m0, m1) = (pair[0], pair.get(1).copied());
        let first_matches = Some(m0) == first || (m0 == b' ' && matches!(first, None | Some(b' ')));
        let second_matches = m1 == second
            || (matches!(m1, None | Some(b' '))
                && (first.is_none() || matches!(second, None | Some(b' '))));
        first_matches && second_matches
    })
}

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// 段落かセクションの始まりの行（Neovim の `startPS(lnum, NUL, false)`）: 空の行、行頭のフォームフィード、
    /// 行頭の `.` に続く nroff のマクロ（既定の 'paragraphs' と 'sections'）。空白だけの行は含めない
    pub fn starts_paragraph_or_section(&self, line: usize) -> bool {
        self.with_line(line, |content| match content.as_bytes() {
            [] | [b'\x0c', ..] => true,
            [b'.', after @ ..] => is_macro(SECTIONS, after) || is_macro(PARAGRAPHS, after),
            _ => false,
        })
    }

    /// 位置の文字。行末（NUL）なら `None`（Neovim の `gchar_pos`）
    fn sentence_char(&self, at: usize) -> Option<char> {
        self.char_at(at).filter(|&ch| ch != '\n')
    }

    pub(super) fn is_line_start(&self, at: usize) -> bool {
        self.line_range(self.line(at)).start == at
    }

    /// 1 文字進める。行末（NUL）にも止まる（Neovim の `inc`）
    pub(super) fn inc(&self, at: &mut usize) -> Moved {
        let line = self.line(*at);
        let end = self.line_range(line).end;
        if *at < end {
            *at = self.next(*at).min(end);
            return if *at == end {
                Moved::OntoLineEnd
            } else {
                Moved::Within
            };
        }
        if line < self.last_line() {
            *at = self.line_range(line + 1).start;
            Moved::OtherLine
        } else {
            Moved::Stuck
        }
    }

    /// 1 文字進める。空でない行の行末（NUL）は飛ばす（Neovim の `incl`）
    pub(super) fn incl(&self, at: &mut usize) -> Moved {
        match self.inc(at) {
            Moved::OntoLineEnd => self.inc(at),
            moved => moved,
        }
    }

    /// 1 文字戻す。前の行へ移ったら、その行末（NUL）に止まる（Neovim の `dec`）
    pub(super) fn dec(&self, at: &mut usize) -> Moved {
        let line = self.line(*at);
        let start = self.line_range(line).start;
        if *at > start {
            *at = self.previous(*at).max(start);
            return Moved::Within;
        }
        if line > 0 {
            *at = self.line_range(line - 1).end;
            Moved::OtherLine
        } else {
            Moved::Stuck
        }
    }

    /// 1 文字戻す。空でない行の行末（NUL）は飛ばす（Neovim の `decl`）
    pub(super) fn decl(&self, at: &mut usize) -> Moved {
        match self.dec(at) {
            Moved::OtherLine if !self.is_line_start(*at) => self.dec(at),
            moved => moved,
        }
    }

    fn step(&self, at: &mut usize, forward: bool) -> Moved {
        if forward {
            self.incl(at)
        } else {
            self.decl(at)
        }
    }

    /// `(` `)`: `count` 個先（前）の文の始まり（Neovim の `findsent`）。端まで来て回数が残っていれば `None`。
    ///
    /// 最後の文の後ろへ進むと、最後の行の行末（NUL）を返すことがある（Normal モードなら呼び出し側が最後の
    /// 文字に戻し、オペレータは最後の文字まで当てる）
    pub fn sentence_start(&self, from: usize, forward: bool, count: usize) -> Option<usize> {
        let mut at = from;
        let mut count = count;
        // 一度立てたら下ろさない（Neovim と同じく、関数の中で 1 つの変数）
        let mut no_skip = false;
        while count > 0 {
            count -= 1;
            let previous = at;
            self.go_to_sentence_end(&mut at, forward, count, &mut no_skip)?;
            // 空白を飛ばす
            while !no_skip && is_white(self.sentence_char(at)) {
                if self.incl(&mut at) == Moved::Stuck {
                    break;
                }
            }
            if at == previous {
                // 動かなかったら 1 文字進めて（戻して）探し直す
                if self.step(&mut at, forward) == Moved::Stuck {
                    if count > 0 {
                        return None;
                    }
                    break;
                }
                count += 1;
            }
        }
        Some(at)
    }

    /// [`Self::sentence_start`] の 1 回分のうち、空白を飛ばす前まで（Neovim の `findsent` の `found:` の前）。
    /// 端まで来て回数（`count`。この回を除いた残り）が残っていれば `None`。端まで来て止まったら、
    /// そのあと空白を飛ばさないよう `no_skip` を立てる
    fn go_to_sentence_end(
        &self,
        at: &mut usize,
        forward: bool,
        count: usize,
        no_skip: &mut bool,
    ) -> Option<()> {
        if self.sentence_char(*at).is_none() {
            // 空の行（行末）にいるなら、空でない行まで進む（戻る）
            loop {
                if self.step(at, forward) == Moved::Stuck || self.sentence_char(*at).is_some() {
                    break;
                }
            }
            if forward {
                return Some(());
            }
        } else if forward
            && self.is_line_start(*at)
            && self.starts_paragraph_or_section(self.line(*at))
        {
            // 段落・セクションの始まりから前へ探すなら、次の行へ
            let line = self.line(*at);
            if line == self.last_line() {
                return None;
            }
            *at = self.line_range(line + 1).start;
            return Some(());
        } else if !forward {
            self.decl(at);
        }
        // 前の、空白でも記号でもない文字まで戻る
        let mut found_dot = false;
        loop {
            let ch = self.sentence_char(*at);
            if !(is_white(ch) || is_end_mark(ch) || is_closing(ch)) {
                break;
            }
            let mut before = *at;
            if self.decl(&mut before) == Moved::Stuck
                || (self.line_range(self.line(before)).is_empty() && forward)
            {
                break;
            }
            if found_dot {
                break;
            }
            if is_end_mark(ch) {
                found_dot = true;
            }
            let before_ch = self.sentence_char(before);
            if is_closing(ch) && !(is_end_mark(before_ch) || is_closing(before_ch)) {
                break;
            }
            self.decl(at);
        }
        // 文の終わりを探す
        let start_line = self.line(*at);
        loop {
            let ch = self.sentence_char(*at);
            if ch.is_none()
                || (self.is_line_start(*at) && self.starts_paragraph_or_section(self.line(*at)))
            {
                let line = self.line(*at);
                if !forward && line != start_line {
                    let column = *at - self.line_range(line).start;
                    let next = self.line_range(line + 1);
                    *at = (next.start + column).min(next.end);
                }
                break;
            }
            if is_end_mark(ch) {
                let mut after = *at;
                let moved = loop {
                    let moved = self.inc(&mut after);
                    if moved == Moved::Stuck || !is_closing(self.sentence_char(after)) {
                        break moved;
                    }
                };
                let next = self.sentence_char(after);
                // 全角の記号なら、空白がなくても（続く記号の後ろで）文が終わる
                if moved == Moved::Stuck
                    || is_white(next)
                    || next.is_none()
                    || (is_wide_end_mark(ch) && !is_end_mark(next))
                {
                    *at = after;
                    // 行末なら次の行へ
                    if self.sentence_char(*at).is_none() {
                        self.inc(at);
                    }
                    break;
                }
            }
            if self.step(at, forward) == Moved::Stuck {
                if count > 0 {
                    return None;
                }
                *no_skip = true;
                break;
            }
        }
        Some(())
    }

    /// 空白の並びの最初の空白へ戻る（空白の後ろにいなければ動かない。Neovim の `find_first_blank`）
    fn first_blank(&self, at: &mut usize) {
        while self.decl(at) != Moved::Stuck {
            if !is_white(self.sentence_char(*at)) {
                self.incl(at);
                break;
            }
        }
    }

    /// `findsent(dir, 1)` をカーソル（`cursor`）に当てる。見つかれば動かす前の位置を `jumps` に積む
    fn move_by_sentence(&self, cursor: &mut usize, forward: bool, jumps: &mut Vec<usize>) {
        if let Some(target) = self.sentence_start(*cursor, forward, 1) {
            jumps.push(*cursor);
            *cursor = target;
        }
    }

    /// 文と、文の間の空白を交互に `count` 個進む（Neovim の `findsent_forward`）
    fn sentences_forward(
        &self,
        cursor: &mut usize,
        count: usize,
        at_start: bool,
        jumps: &mut Vec<usize>,
    ) {
        let mut at_start = at_start;
        for remaining in (0..count).rev() {
            self.move_by_sentence(cursor, true, jumps);
            if at_start {
                self.first_blank(cursor);
            }
            if remaining == 0 || at_start {
                self.decl(cursor);
            }
            at_start = !at_start;
        }
    }

    /// `is` `as`（`scope`）: カーソル（`cursor`）の文を `count` 個。Visual モードなら `anchor` は選択の
    /// 動かない側の端（Neovim の `current_sent`）。動かす前の位置を覚えた順に `jumps` に積む
    pub fn sentence_object(
        &self,
        cursor: usize,
        anchor: Option<usize>,
        count: usize,
        scope: Scope,
        jumps: &mut Vec<usize>,
    ) -> SentenceObject {
        let mut start = cursor;
        let mut at = start;
        let mut cursor = cursor;
        // 次の文の始まり
        self.move_by_sentence(&mut cursor, true, jumps);
        // Visual の選択が 1 文字より大きければ広げる
        if let Some(anchor) = anchor
            && anchor != start
        {
            return self.extend_sentence_selection(start, at, cursor, anchor, count, scope, jumps);
        }
        // 空白の上から始めたなら、次の文のすぐ前の空白か
        while is_white(self.sentence_char(at)) {
            if self.incl(&mut at) == Moved::Stuck {
                break;
            }
        }
        let start_blank = at == cursor;
        if start_blank {
            self.first_blank(&mut start);
        } else {
            self.move_by_sentence(&mut cursor, false, jumps);
            start = cursor;
        }
        let steps = if scope == Scope::Around {
            count * 2
        } else {
            count - usize::from(start_blank)
        };
        if steps > 0 {
            self.sentences_forward(&mut cursor, steps, true, jumps);
        } else {
            self.decl(&mut cursor);
        }
        if scope == Scope::Around {
            // 前の空白を含めたなら、後ろの空白は含めない。後ろに空白がなければ、前の空白を含める
            if start_blank {
                self.first_blank(&mut cursor);
                if is_white(self.sentence_char(cursor)) {
                    self.decl(&mut cursor);
                }
            } else if !is_white(self.sentence_char(cursor)) {
                self.first_blank(&mut start);
            }
        }
        if let Some(anchor) = anchor {
            // 文の前の 1 つの空白の上の `is` で止まらない
            if start == cursor {
                return self
                    .extend_sentence_selection(cursor, at, cursor, anchor, count, scope, jumps);
            }
            return SentenceObject::Visual {
                anchor: start,
                head: cursor,
                charwise: true,
            };
        }
        // 文の後ろの改行も含める。テキストの終わりなら最後の文字まで含める（行末から 1 文字戻す。
        // `!` だけの行のように始まりが行末のときは、戻した文字が始まりより前になり、その文字を含める）
        let inclusive = self.incl(&mut cursor) == Moved::Stuck;
        if inclusive && self.sentence_char(cursor).is_none() && !self.is_line_start(cursor) {
            cursor = self.previous(cursor);
        }
        SentenceObject::Operator {
            start,
            end: cursor,
            inclusive,
        }
    }

    /// Visual の選択を文で広げる（[`Self::sentence_object`] の続き。Neovim の `current_sent` の `extend:`）。
    /// `start` は選択の動く側の端、`at` は調べ始める位置、`cursor` は次の文の始まり
    #[expect(
        clippy::too_many_arguments,
        reason = "Neovim の current_sent の途中の変数をそのまま受け取る"
    )]
    fn extend_sentence_selection(
        &self,
        start: usize,
        at: usize,
        cursor: usize,
        anchor: usize,
        count: usize,
        scope: Scope,
        jumps: &mut Vec<usize>,
    ) -> SentenceObject {
        let mut at = at;
        let mut cursor = cursor;
        let count = if scope == Scope::Around {
            count * 2
        } else {
            count
        };
        if start < anchor {
            // 動く側の端が選択の前: 前へ広げる。どこにいるか（文の前の空白・文の中かすぐ後ろ・文の始まり）
            let mut at_start = true;
            self.decl(&mut at);
            while at < cursor {
                if !is_white(self.sentence_char(at)) {
                    at_start = false;
                    break;
                }
                if self.incl(&mut at) == Moved::Stuck {
                    break;
                }
            }
            if !at_start {
                self.move_by_sentence(&mut cursor, false, jumps);
                if cursor == start {
                    at_start = true;
                } else {
                    // 文の中なら、その終わり（次の文の始まり）へ
                    self.move_by_sentence(&mut cursor, true, jumps);
                }
            }
            for _ in 0..count {
                if at_start {
                    self.first_blank(&mut cursor);
                }
                let white = is_white(self.sentence_char(cursor));
                if !at_start || (scope == Scope::Inner && !white) {
                    self.move_by_sentence(&mut cursor, false, jumps);
                }
                at_start = !at_start;
            }
        } else {
            // 動く側の端が選択の後ろ: 後ろへ広げる。どこにいるか（文のすぐ前・文の前の空白の中かその前・文の中）
            self.incl(&mut at);
            let mut at_start = true;
            if at != cursor {
                at_start = false;
                while at < cursor {
                    if !is_white(self.sentence_char(at)) {
                        at_start = true;
                        break;
                    }
                    if self.incl(&mut at) == Moved::Stuck {
                        break;
                    }
                }
                if at_start {
                    self.move_by_sentence(&mut cursor, false, jumps);
                } else {
                    cursor = start;
                }
            }
            self.sentences_forward(&mut cursor, count, at_start, jumps);
        }
        SentenceObject::Visual {
            anchor,
            head: cursor,
            charwise: false,
        }
    }
}
