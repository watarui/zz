//! テキストオブジェクト（`ip` `iw` `i"` `it` `i(` など）と、`*` `#` で探す単語

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::text::TextSource;
use crate::vim::state::Scope;

use super::{CharClass, VimText};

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
    pub fn word_object(&self, offset: usize, scope: Scope, big: bool) -> Option<Range<usize>> {
        let line = self.line_range(self.line(offset));
        if line.is_empty() {
            // 空の行の `iw` は空の範囲（`ciw` は入力に入る。Vim と同じ）。`aw` は見送る（Vim は次の行まで広げる）
            return (scope == Scope::Inner).then_some(line);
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
        if scope == Scope::Inner {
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
    pub fn quote_object(&self, offset: usize, quote: char, scope: Scope) -> Option<Range<usize>> {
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
        if scope == Scope::Inner {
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
    pub fn tag_object(&self, offset: usize, scope: Scope) -> Option<Range<usize>> {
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
                return Some(if scope == Scope::Around {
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
        scope: Scope,
    ) -> Option<Range<usize>> {
        self.enclosing_bracket_object(offset, open, close, scope)
            .or_else(|| {
                let end = self.line_range(self.line(offset)).end;
                let mut position = offset;
                while position < end {
                    if self.char_at(position) == Some(open) {
                        return self.enclosing_bracket_object(position, open, close, scope);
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
        scope: Scope,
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
        if scope == Scope::Around {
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
