//! テキストオブジェクト（`ip` `iw` `i"` `it` `i(` など）の範囲

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::{CharClass, VimText};
use crate::next::command::{Scope, WordKind};
use crate::text::TextSource;

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// `ip` `ap`: 段落（空白だけの行で区切った、行のかたまり）の最初と最後の行。
    ///
    /// Vim（`current_par`）と同じく、段落の上の `ap` は後ろの空白の行も含め、後ろになければ前の空白の行を
    /// 含める。空白だけの行の上なら、`ip` はその空白の行のかたまり、`ap` はそれと後ろの段落
    /// （後ろに段落がなければ `None`）
    pub fn paragraph_object(&self, offset: usize, scope: Scope) -> Option<(usize, usize)> {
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
        if scope == Scope::Inner {
            return Some((first, end));
        }
        if on_blank {
            if end == last {
                return None;
            }
            // 空白の行のかたまりは `end` で終わるので、次の行は段落の行（下のループが 1 行目から入れる）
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

    /// `il`: `offset` の行から、前後の空白（空白とタブ）を除いた中身。空の行・空白だけの行は `None`
    /// （Neovim の `current_line`）
    pub fn inner_line_object(&self, offset: usize) -> Option<Range<usize>> {
        let line = self.line(offset);
        let start = self.indent_end(line);
        let end = self.line_range(line).start
            + self.with_line(line, |content| content.trim_end_matches([' ', '\t']).len());
        (start < end).then_some(start..end)
    }

    /// `iw` `aw` `iW` `aW`。行をまたがない。
    pub fn word_object(&self, offset: usize, scope: Scope, kind: WordKind) -> Option<Range<usize>> {
        let line = self.line_range(self.line(offset));
        if line.is_empty() {
            // 空の行の `iw` は空の範囲（`ciw` は入力に入る。Vim と同じ）。`aw` は見送る（Vim は次の行まで広げる）
            return (scope == Scope::Inner).then_some(line);
        }
        let cursor = offset.min(self.previous(line.end));
        let target = self.word_class(cursor, kind);
        let mut lower = cursor;
        while lower > line.start && self.word_class(self.previous(lower), kind) == target {
            lower = self.previous(lower);
        }
        let mut upper = self.next(cursor);
        while upper < line.end && self.word_class(upper, kind) == target {
            upper = self.next(upper);
        }
        if scope == Scope::Inner {
            return Some(lower..upper);
        }
        if target == CharClass::Blank {
            // 空白の上の aw は、空白とその後ろの単語
            if upper < line.end {
                let after = self.word_class(upper, kind);
                while upper < line.end && self.word_class(upper, kind) == after {
                    upper = self.next(upper);
                }
            }
            return Some(lower..upper);
        }
        // 後ろの空白を含める。なければ前の空白を含める。
        let mut trailing = upper;
        while trailing < line.end && self.word_class(trailing, kind) == CharClass::Blank {
            trailing = self.next(trailing);
        }
        if trailing > upper {
            return Some(lower..trailing);
        }
        // ただし行頭からの空白（字下げ）は含めない（字下げした行の `daw` は字下げを残す。Vim と同じ）
        let mut leading = lower;
        while leading > line.start
            && self.word_class(self.previous(leading), kind) == CharClass::Blank
        {
            leading = self.previous(leading);
        }
        if leading == line.start {
            leading = lower;
        }
        Some(leading..upper)
    }

    /// `i"` `a"` など。同じ行の中で、カーソルを囲む（なければカーソルより後ろの）引用符の組を探す。
    pub fn quote_object(&self, offset: usize, quote: char, scope: Scope) -> Option<Range<usize>> {
        let line = self.line_range(self.line(offset));
        let quotes = self.quotes_on(&line, quote);
        // 組は前から順に作る。カーソルを囲む組か、カーソルより後ろの最初の組（どちらも閉じ側がカーソル以降）
        let &[open, close] = quotes
            .as_chunks::<2>()
            .0
            .iter()
            .find(|[_, close]| offset <= *close)?;
        Some(if scope == Scope::Inner {
            self.next(open)..close
        } else {
            self.around_quotes(open, close)
        })
    }

    /// 引用符 `open` から `close` までと、後ろの空白。なければ前の空白（`aw` と違い、字下げも含める。Vim と同じ）
    fn around_quotes(&self, open: usize, close: usize) -> Range<usize> {
        let line = self.line_range(self.line(open));
        let mut upper = self.next(close);
        while upper < line.end && self.word_class(upper, WordKind::Word) == CharClass::Blank {
            upper = self.next(upper);
        }
        let mut lower = open;
        if upper == self.next(close) {
            while lower > line.start
                && self.word_class(self.previous(lower), WordKind::Word) == CharClass::Blank
            {
                lower = self.previous(lower);
            }
        }
        lower..upper
    }

    /// 1 文字より広い選択（動かない側の端の文字は `anchor`、動く側は `head`）を `i"` `a"` で広げた、新しい両端
    /// （`anchor` の側が先。Neovim の `current_quote`）。動く側の端が引用符ならその先の文字列まで、そうでなければ
    /// その先の最初の引用符の組まで。中身を選んでいるときの `i"` と、回数付きの `i"` は引用符も含める。引用符に
    /// かかっていない選択だけ、動かない側の端も組の端に替える。1 行の中だけ
    ///
    /// 中身を選んでいるかは文字で確かめる（Neovim はバイトで確かめるので、中身が複数バイトの文字で終わると違う）
    pub fn wider_quote_object(
        &self,
        (anchor, head): (usize, usize),
        quote: char,
        scope: Scope,
        count: usize,
    ) -> Option<(usize, usize)> {
        let forward = head >= anchor;
        let (lower, upper) = (anchor.min(head), anchor.max(head));
        if self.line(lower) != self.line(upper) {
            return None;
        }
        let line = self.line_range(self.line(lower));
        let quotes = self.quotes_on(&line, quote);
        // 動く側の端から先へ、近い順に 2 つ
        let (near, far) = if forward {
            let mut later = quotes.iter().copied().filter(|&at| at > head);
            (later.next()?, later.next())
        } else {
            let mut earlier = quotes.iter().rev().copied().filter(|&at| at < head);
            (earlier.next()?, earlier.next())
        };
        let (open, close) = if quotes.contains(&head) {
            // 先に引用符が 1 つしかなければ、動く側の端の引用符と組にする
            let far = far.unwrap_or(head);
            (near.min(far), near.max(far))
        } else {
            let pairs = quotes.as_chunks::<2>().0;
            let &[open, close] = pairs
                .iter()
                .find(|[open, close]| (*open..=*close).contains(&near))?;
            (open, close)
        };
        let after_quote = lower > line.start && quotes.contains(&self.previous(lower));
        let before_quote = quotes.contains(&self.next(upper));
        let whole_text = after_quote && before_quote;
        let range = if scope == Scope::Around {
            self.around_quotes(open, close)
        } else if count > 1 || whole_text {
            open..self.next(close)
        } else {
            self.next(open)..close
        };
        let touches_quote = quotes.iter().any(|at| (lower..=upper).contains(at));
        let beside_quote = if forward { after_quote } else { before_quote };
        let replaces_anchor = !touches_quote && (whole_text || !beside_quote);
        let (first, last) = (range.start, self.previous(range.end));
        let (near_anchor, near_head) = if forward {
            (first, last)
        } else {
            (last, first)
        };
        Some((
            if replaces_anchor { near_anchor } else { anchor },
            near_head,
        ))
    }

    /// 行 `line` の中の引用符 `quote` の位置（前から順。`\\` のあとの引用符は数えない）
    fn quotes_on(&self, line: &Range<usize>, quote: char) -> Vec<usize> {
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
        quotes
    }

    /// `it` `at`: カーソルを囲むタグの組の、内側から数えて `count` 番目（1 なら一番内側。足りなければ `None`。
    /// Neovim の `current_tagblock`）。`it` はタグの中身、`at` はタグごと。
    ///
    /// カーソルが字下げの中なら、最初の空白でない文字から探す（行頭の字下げの後ろのタグを選べる）。空白だけの
    /// 行なら行末から（Neovim は字下げを飛ばして進み、行末で止まる）
    pub fn tag_object(&self, offset: usize, scope: Scope, count: usize) -> Option<Range<usize>> {
        let offset = offset.max(self.indent_end(self.line(offset)));
        // 組は閉じタグの順にでき、内側の組ほど先に閉じる。カーソルを囲む最初の組が一番内側
        let (open, close) = self
            .tag_pairs()
            .into_iter()
            .filter(|(open, close)| open.start <= offset && offset < close.end)
            .nth(count.saturating_sub(1))?;
        Some(if scope == Scope::Around {
            open.start..close.end
        } else {
            open.end..close.start
        })
    }

    /// 1 文字より広い選択（両端の文字は `lower` と `upper`）を `it` `at` で広げた範囲（Neovim の
    /// `current_tagblock`）: `lower` の手前の開きタグの組の、内側から数えて `count` 番目。`it` で、もうその中身を
    /// 選んでいるなら、タグごと
    pub fn wider_tag_object(
        &self,
        lower: usize,
        upper: usize,
        scope: Scope,
        count: usize,
    ) -> Option<Range<usize>> {
        let (open, close) = self
            .tag_pairs()
            .into_iter()
            .filter(|(open, close)| open.start < lower && lower <= close.start)
            .nth(count.saturating_sub(1))?;
        let selected = open.end == lower && close.start == self.next(upper);
        Some(if scope == Scope::Around || selected {
            open.start..close.end
        } else {
            open.end..close.start
        })
    }

    /// テキストの中のタグの組（開きタグと閉じタグの範囲）。閉じタグの順に並ぶ
    fn tag_pairs(&self) -> Vec<(Range<usize>, Range<usize>)> {
        let Some(tag) = TAG.as_ref() else {
            return Vec::new();
        };
        let text = self.substring(0..self.len());
        let mut pairs = Vec::new();
        let mut open_tags: Vec<(String, Range<usize>)> = Vec::new();
        for captures in tag.captures_iter(&text) {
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
            pairs.push((open, whole.range()));
        }
        pairs
    }

    /// `i(` `a{` などの括弧の組（開き括弧と閉じ括弧の位置）。カーソルを囲む組を、行をまたいで探す
    /// （カーソルが開き括弧・閉じ括弧の上なら、その組）。
    /// 手前に閉じていない開き括弧がなければ、同じ行のカーソルの後ろにある最初の組（`foo(|a)` の手前の `f` で
    /// `ci(`。`i"` と同じく前へ探す。手前の閉じ括弧と組になる開き括弧は飛ばす: `|a)b(c)` では見つからない）。
    /// 手前の開き括弧が閉じていないなら、後ろは探さない。Neovim は次の行より後ろも探すが、離れた行を黙って
    /// 変えないよう、同じ行に限る
    pub fn bracket_pair(&self, offset: usize, open: char, close: char) -> Option<(usize, usize)> {
        // 開き括弧の上なら、その括弧も手前に数える（閉じ括弧の上なら、その括弧は数えない）
        let from = if self.char_at(offset) == Some(open) {
            self.next(offset)
        } else {
            offset
        };
        let open_position = match self.unclosed_open_before(from, open, close) {
            Some(position) => position,
            None => self.open_later_on_the_line(offset, open, close)?,
        };
        Some((
            open_position,
            self.matching_close(open_position, open, close)?,
        ))
    }

    /// `2i(` など、回数（2 以上）を付けた括弧の組（Neovim の `current_block`）: カーソルの手前の閉じていない
    /// 開き括弧から数えて `count` 番目に外側の開き括弧の組。手前になければ、同じ行の後ろへ開き括弧を `count` 回
    /// 探した組。足りなければ `None`
    pub fn counted_bracket_pair(
        &self,
        offset: usize,
        open: char,
        close: char,
        count: usize,
    ) -> Option<(usize, usize)> {
        if count <= 1 {
            return self.bracket_pair(offset, open, close);
        }
        // 開き括弧の上なら、その括弧も手前に数える（[`Self::bracket_pair`] と同じ）
        let from = if self.char_at(offset) == Some(open) {
            self.next(offset)
        } else {
            offset
        };
        let open_at = match self.unclosed_open_before(from, open, close) {
            Some(first) => self.outer_open(first, open, close, count - 1)?,
            None => self.later_open(offset, open, close, count)?,
        };
        Some((open_at, self.matching_close(open_at, open, close)?))
    }

    /// `open_at` の開き括弧から `times` 回、外側の閉じていない開き括弧へ（Neovim の `findmatch` で後ろへ探す）
    fn outer_open(&self, open_at: usize, open: char, close: char, times: usize) -> Option<usize> {
        (0..times).try_fold(open_at, |at, _| self.unclosed_open_before(at, open, close))
    }

    /// `from` から `times` 回、同じ行の後ろの開き括弧へ（[`Self::open_later_on_the_line`]）
    fn later_open(&self, from: usize, open: char, close: char, times: usize) -> Option<usize> {
        (0..times).try_fold(from, |at, _| self.open_later_on_the_line(at, open, close))
    }

    /// `open_position` の開き括弧と組になる閉じ括弧
    fn matching_close(&self, open_position: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0usize;
        let mut position = self.next(open_position);
        while position < self.len() {
            let ch = self.char_at(position);
            if ch == Some(open) {
                depth += 1;
            }
            if ch == Some(close) {
                if depth == 0 {
                    return Some(position);
                }
                depth -= 1;
            }
            position = self.next(position);
        }
        None
    }

    /// `from` より前（`from` の文字は数えない）で閉じていない開き括弧（Neovim の `findmatch` で後ろへ探す）
    fn unclosed_open_before(&self, from: usize, open: char, close: char) -> Option<usize> {
        let mut depth = 0usize;
        let mut position = from;
        while position > 0 {
            position = self.previous(position);
            let ch = self.char_at(position);
            if ch == Some(close) {
                depth += 1;
            }
            if ch == Some(open) {
                if depth == 0 {
                    return Some(position);
                }
                depth -= 1;
            }
        }
        None
    }

    /// 同じ行の `from` より後ろの、手前の閉じ括弧と組にならない最初の開き括弧（Neovim の `findmatchlimit` で
    /// 前へ探す。Neovim は次の行より後ろも探すが、[`Self::bracket_pair`] と同じく同じ行に限る）
    fn open_later_on_the_line(&self, from: usize, open: char, close: char) -> Option<usize> {
        let end = self.line_range(self.line(from)).end;
        let mut depth = 0usize;
        let mut position = self.next(from);
        while position < end {
            let ch = self.char_at(position);
            if ch == Some(close) {
                depth += 1;
            }
            if ch == Some(open) {
                if depth == 0 {
                    return Some(position);
                }
                depth -= 1;
            }
            position = self.next(position);
        }
        None
    }

    /// 括弧の組の内側（`i(` `i{`）。Neovim の `current_block` と同じ決め方:
    /// 始まりは開き括弧の次の文字（開き括弧が行末なら次の行の頭）。終わりは閉じ括弧の前の文字で、
    /// 閉じ括弧の前が字下げだけなら、字下げと、その前の空白だけの行を戻った先の行の終わりまで
    pub fn inner_block(&self, open_position: usize, close_position: usize) -> InnerBlock {
        let mut start = self.next(open_position);
        if self.char_at(start) == Some('\n') {
            start = self.next(start);
        }
        // 改行を飛ばして 1 文字戻る（行頭からは、前の行の最後の文字へ。前の行が空ならその行へ）
        let back = |at: usize| {
            let before = self.previous(at);
            let on_line_break = self.char_at(before) == Some('\n')
                && before > self.line_range(self.line(before)).start;
            if on_line_break {
                self.previous(before)
            } else {
                before
            }
        };
        let mut to_line_break = close_position == self.line_range(self.line(close_position)).start;
        let mut last = back(close_position);
        // 字下げの中にいる間は戻る（空白だけの行は丸ごと飛ばす。空の行では止まる）。開き括弧は空白でないので、
        // 戻っても開き括弧で止まり、その前へは行かない
        while last < self.indent_end(self.line(last)) {
            to_line_break = true;
            last = back(last);
        }
        InnerBlock {
            start,
            last,
            to_line_break,
        }
    }
}

/// 括弧の組の内側（[`VimText::inner_block`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InnerBlock {
    /// 中身の始まり
    pub start: usize,
    /// 中身の最後の文字（`to_line_break` で空の行ならその行の位置）。中身がなければ `start` より前（開き括弧）
    pub last: usize,
    /// 閉じ括弧の前が字下げだけ: `last` の行の改行までが中身（閉じ括弧の行は残す）
    pub to_line_break: bool,
}

impl InnerBlock {
    /// 中身がない（`{}` や、`{` の次の行が字下げだけの `}`）
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.last < self.start
    }

    /// オペレータに渡す排他的な終わり。`to_line_break` なら次の行の頭（そこから前の行の行末で終えるか、
    /// 行単位にするかは、排他的なモーションの規則が決める）
    pub fn end<T: TextSource + ?Sized>(&self, text: &VimText<'_, T>) -> usize {
        if self.is_empty() {
            self.start
        } else if self.to_line_break {
            text.next(text.line_range(text.line(self.last)).end)
        } else {
            text.next(self.last)
        }
    }

    /// Visual モードで選ぶときの動く側の端。`to_line_break` なら `last` の行の改行の位置
    pub fn visual_head<T: TextSource + ?Sized>(&self, text: &VimText<'_, T>) -> usize {
        if self.to_line_break {
            text.line_range(text.line(self.last)).end
        } else {
            self.last
        }
    }
}

/// HTML / XML の空要素（閉じタグがない）
const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// タグ（`<a>` `</a>` `<br/>`）。定数のパターンなので組み立てに失敗しない（タグのテキストオブジェクトのテストが
/// 確かめる）。失敗したら、タグの組を見つけない
static TAG: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"<(/?)([A-Za-z][A-Za-z0-9:_.-]*)(?:\s[^<>]*?)?(/?)>").ok());
