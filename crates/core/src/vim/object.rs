//! テキストオブジェクト（`iw` `aw` `i(` `a"` `ip` `it` `il` など）を範囲にする。
//!
//! 入口は 2 つ: オペレータのあと（[`Vim::object_reach`]。範囲の形の決まりはオペレータの側が当てる）と、Visual
//! モード（[`Vim::select_object`]）。範囲を探す計算は [`VimText`] の `*_object` にある。
//!
//! - 回数: 単語・段落はその数だけ続けて選び（`3iw` `2ip`。単語は行をまたがない）、括弧・タグはその数だけ外側の
//!   組（`2i(` `2it`）、`i"` は引用符も含める（`2i"`）。行（`il` `al`）は回数を使わない
//! - Visual で選択が 1 文字なら、その範囲を選び直す。広ければ、単語・段落は動く側の端を回数分先へ、括弧は
//!   今の選択に収まらない組を内側から探し、タグは中身・タグごと・外側の中身の順に、引用符は中身・引用符も・次の
//!   文字列までの順に広げる。Neovim の細かい広げ方（`vi(` で中身が 1 文字なら外へ、単語で次の行へ、など）は写さない
//! - 括弧・タグは、選ぶ前の位置を `''` とジャンプリストに覚える（選択を広げるときは覚えない）

use std::ops::Range;

use super::command::{Count, ObjectKind, Scope, TextObject, VisualKind, WordKind};
use super::motion::{Reach, Reaching, Wanted};
use super::state::{Mode, Vim, Visual};
use super::step::{Failed, Place, Step};
use super::text::{CharClass, VimText};
use crate::text::{RopeText, TextSource};

/// テキストオブジェクトの範囲
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// 文字単位。`end` はオペレータに渡す排他的な終わり、`last` は Visual の動く側の端（中身の最後の文字。括弧の
    /// 内側で閉じ括弧の前が字下げだけなら、最後の行の改行）
    Chars {
        start: usize,
        end: usize,
        last: usize,
    },
    /// 行単位（最初と最後の行）
    Lines { first: usize, last: usize },
}

impl Found {
    fn chars<T: TextSource + ?Sized>(text: &VimText<'_, T>, range: Range<usize>) -> Self {
        Self::Chars {
            start: range.start,
            end: range.end,
            last: text.previous(range.end).max(range.start),
        }
    }
}

/// 回数（行のテキストオブジェクトは使わない）
fn times(object: TextObject, count: Option<Count>) -> usize {
    if object.kind == ObjectKind::Line {
        1
    } else {
        count.map_or(1, Count::get)
    }
}

/// `at` の位置の、内側から数えて `count` 番目のテキストオブジェクト（単語・段落は `count` 個続けたもの）
fn find<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    object: TextObject,
    at: usize,
    count: usize,
) -> Option<Found> {
    let scope = object.scope;
    let chars = |range: Range<usize>| Found::chars(text, range);
    match object.kind {
        ObjectKind::Word(kind) => words(text, at, scope, kind, count).map(chars),
        ObjectKind::Quote(quote) => {
            let range = text.quote_object(at, quote.char(), scope)?;
            // 回数を付けた `i"` は引用符も含める（空白は含めない。Neovim と同じ）
            Some(chars(if count > 1 && scope == Scope::Inner {
                text.previous(range.start)..text.next(range.end)
            } else {
                range
            }))
        }
        ObjectKind::Tag => text.tag_object(at, scope, count).map(chars),
        ObjectKind::Bracket(pair) => {
            let (open, close) = pair.chars();
            let (open_at, close_at) = text.counted_bracket_pair(at, open, close, count)?;
            if scope == Scope::Around {
                return Some(chars(open_at..text.next(close_at)));
            }
            let block = text.inner_block(open_at, close_at);
            Some(Found::Chars {
                start: block.start,
                end: block.end(text),
                last: block.visual_head(text),
            })
        }
        ObjectKind::Paragraph => paragraphs(text, text.line(at), scope, count)
            .map(|(first, last)| Found::Lines { first, last }),
        ObjectKind::Line => match scope {
            Scope::Inner => text.inner_line_object(at).map(chars),
            Scope::Around => Some(Found::Lines {
                first: 0,
                last: text.last_line(),
            }),
        },
    }
}

/// `count` 個の単語と空白のかたまり（`aw` は単語と後ろの空白）を続けた範囲。行の終わりで足りなければ `None`。
/// 単語の上からの `aw` を続けたときは、前の空白を含めるかを終わりで決める: 終わりが空白でなければ（行の最後の
/// 単語まで選んだ）、1 つの `aw` と同じく前の空白を含める（字下げは含めない。Neovim と同じ）
fn words<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    at: usize,
    scope: Scope,
    kind: WordKind,
    count: usize,
) -> Option<Range<usize>> {
    let mut range = text.word_object(at, scope, kind)?;
    for _ in 1..count {
        if range.end >= text.line_range(text.line(range.start)).end {
            return None;
        }
        range.end = text.word_object(range.end, scope, kind)?.end;
    }
    let blank = |offset: usize| text.word_class(offset, kind) == CharClass::Blank;
    if count > 1 && scope == Scope::Around && !blank(at) {
        range.start = text.word_object(at, Scope::Inner, kind)?.start;
        if !blank(text.previous(range.end)) {
            let line_start = text.line_range(text.line(range.start)).start;
            let mut leading = range.start;
            while leading > line_start && blank(text.previous(leading)) {
                leading = text.previous(leading);
            }
            if leading > line_start {
                range.start = leading;
            }
        }
    }
    Some(range)
}

/// `count` 個の段落と空白の行のかたまり（`ap` は段落と後ろの空白の行）を続けた、最初と最後の行。`ap` が段落から
/// 始まって段落で終わる（後ろに空白の行がない）なら、前の空白の行も含める（Neovim の `current_par`）。テキストの
/// 終わりで足りなければ `None`
fn paragraphs<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    line: usize,
    scope: Scope,
    count: usize,
) -> Option<(usize, usize)> {
    let (mut first, mut last) = text.paragraph_object(text.line_range(line).start, scope)?;
    for _ in 1..count {
        if last >= text.last_line() {
            return None;
        }
        (_, last) = text.paragraph_object(text.line_range(last + 1).start, scope)?;
    }
    let blank = |line: usize| text.indent_end(line) == text.line_range(line).end;
    if scope == Scope::Around && !blank(line) && !blank(last) {
        while first > 0 && blank(first - 1) {
            first -= 1;
        }
    }
    Some((first, last))
}

/// 単語 1 つ分先の動く側の端（前へ選んでいれば、行の頭の側の端）。行の端なら `None`
fn next_word<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    at: usize,
    forward: bool,
    scope: Scope,
    kind: WordKind,
) -> Option<usize> {
    let line = text.line_range(text.line(at));
    if forward {
        let next = text.next(at);
        if next >= line.end {
            return None;
        }
        Some(text.previous(text.word_object(next, scope, kind)?.end))
    } else if at > line.start {
        let blank = |at: usize| text.word_class(at, kind) == CharClass::Blank;
        let run_start = |at: usize| Some(text.word_object(at, Scope::Inner, kind)?.start);
        let before = text.previous(at);
        let start = run_start(before)?;
        // `aw` は、空白とその前の単語か、単語とその前の空白
        if scope == Scope::Around
            && start > line.start
            && (blank(before) || blank(text.previous(start)))
        {
            return run_start(text.previous(start));
        }
        Some(start)
    } else {
        None
    }
}

/// 段落 1 つ分先の行（Neovim の `current_par` で選択を広げるとき）: 隣のかたまり（段落か空白の行）の向こうの端。
/// `ap` なら、その先の別の種類のかたまりも越える。もうテキストの端なら `None`
fn next_paragraph<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    line: usize,
    forward: bool,
    scope: Scope,
) -> Option<usize> {
    let last = text.last_line();
    let at_end = |line: usize| if forward { line >= last } else { line == 0 };
    let step = |line: usize| if forward { line + 1 } else { line - 1 };
    let blank = |line: usize| text.indent_end(line) == text.line_range(line).end;
    if at_end(line) {
        return None;
    }
    let mut line = line;
    for _ in 0..2 {
        line = step(line);
        let white = blank(line);
        while !at_end(line) && blank(step(line)) == white {
            line = step(line);
        }
        if scope == Scope::Inner || at_end(line) {
            break;
        }
    }
    Some(line)
}

impl Vim {
    /// オペレータのあとのテキストオブジェクト: 範囲の頭と、そこから終わりまでの行き先（見つからなければ `None`）。
    /// 文字単位は排他的に渡す。ただしオペレータのあとの `v` `Ctrl-V`（`forced`）があり、範囲が空でなく行頭で
    /// 終わらないなら、最後の文字までの包含にする（Neovim のテキストオブジェクトは包含なので、`v` がそこから
    /// 排他的に入れ替える）。引用符は排他的のまま。段落と `al` は行単位
    pub(super) fn object_reach(
        &self,
        object: TextObject,
        count: Option<Count>,
        forced: Option<VisualKind>,
        text: &VimText<'_, RopeText>,
    ) -> Option<(usize, Reach)> {
        let reach = |to, kind| Reach {
            to,
            kind,
            column: Wanted::Cursor,
        };
        match find(text, object, self.cursor, times(object, count))? {
            Found::Lines { first, last } => Some((
                text.line_range(first).start,
                reach(text.line_range(last).start, Reaching::Lines),
            )),
            Found::Chars { start, end, .. } => {
                let inclusive = matches!(forced, Some(VisualKind::Char | VisualKind::Block))
                    && !matches!(object.kind, ObjectKind::Quote(_))
                    && end > start
                    && end != text.line_range(text.line(end)).start;
                Some(if inclusive {
                    (start, reach(text.previous(end), Reaching::Inclusive))
                } else {
                    (start, reach(end, Reaching::Exclusive))
                })
            }
        }
    }

    /// Visual の `iw` `a(` など: 選択が 1 文字ならテキストオブジェクトの範囲を選び直し、広ければ広げる。選べ
    /// なければ失敗。どちらでも、上下に動くときに保つ列は忘れる（Neovim の `nv_object`）
    pub(super) fn select_object(
        &self,
        object: TextObject,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let mut step = Step::stay(self);
        step.column = None;
        let Mode::Visual(visual) = self.mode else {
            step.result = Err(Failed);
            return step;
        };
        let count = times(object, count);
        let narrow = match object.kind {
            // 段落は行で見る: 1 行だけの選択なら選び直す。ただし行単位で、選び直す範囲がその行から始まるなら、
            // もう選んだとみて広げる（`Vipip` が広がる。Neovim の `current_par`）
            ObjectKind::Paragraph => {
                let line = text.line(self.cursor);
                let starts_here = || {
                    matches!(
                        find(text, object, self.cursor, count),
                        Some(Found::Lines { first, .. }) if first == line
                    )
                };
                text.line(visual.anchor) == line
                    && !(visual.kind == VisualKind::Line && starts_here())
            }
            _ => visual.anchor == self.cursor,
        };
        let selected = if narrow {
            self.reselected(object, count, visual, text)
                .map(|(visual, head)| (visual, head, Ok(())))
        } else {
            self.widened(object, count, visual, text)
        };
        let Some((visual, head, result)) = selected else {
            step.result = Err(Failed);
            // 括弧・タグは、見つからなくても探す前の位置を覚える（Neovim と同じ）
            if narrow && object.kind.is_jump() {
                step.remember
                    .extend(self.jumped(text, self.cursor, self.cursor));
            }
            return step;
        };
        step.result = result;
        if narrow && object.kind.is_jump() {
            step.remember.extend(self.jumped(text, self.cursor, head));
        }
        step.mode = Mode::Visual(visual);
        step.place = Place::At(head);
        step
    }

    /// 選択が 1 文字のとき: テキストオブジェクトの範囲を選び直す（単語・引用符は矩形のまま、ほかは文字単位。
    /// 段落と `al` は行単位）。選び直した Visual と動く側の端
    fn reselected(
        &self,
        object: TextObject,
        count: usize,
        visual: Visual,
        text: &VimText<'_, RopeText>,
    ) -> Option<(Visual, usize)> {
        match find(text, object, self.cursor, count)? {
            Found::Lines { first, last } => {
                // 動かない側の端は、段落なら行が変わるときだけ行の頭へ（Neovim の `current_par`）、`al` ならいつも
                // テキストの頭へ
                let anchor =
                    if object.kind == ObjectKind::Paragraph && text.line(visual.anchor) == first {
                        visual.anchor
                    } else {
                        text.line_range(first).start
                    };
                let kind = VisualKind::Line;
                Some((Visual { kind, anchor }, text.line_range(last).start))
            }
            Found::Chars { start, end, last } => {
                let kind = match (visual.kind, object.kind) {
                    (VisualKind::Block, ObjectKind::Word(_) | ObjectKind::Quote(_)) => {
                        VisualKind::Block
                    }
                    _ => VisualKind::Char,
                };
                let (anchor, head) = match object.kind {
                    // 空の行の `iw` は、その行の改行を選ぶ
                    ObjectKind::Word(_) if end == start => (start, start),
                    ObjectKind::Tag if object.scope == Scope::Inner => {
                        self.inner_tag(text, start..end, count)?
                    }
                    // 空の引用符は、引用符の 2 つを選ぶ（カーソルは開く方。Neovim の `current_quote`）
                    ObjectKind::Quote(_) if end == start => (start, text.previous(start)),
                    // 中身がなければ選ばない
                    _ if end == start || last < start => return None,
                    _ => (start, last),
                };
                Some((Visual { kind, anchor }, head))
            }
        }
    }

    /// 選択が 1 文字のときの `it`（中身は `inner`）: 中身がカーソルの 1 文字だけなら（中身がなく、カーソルが
    /// 閉じタグの頭でも）タグごと、中身がなければ閉じタグの頭の 1 文字（Neovim の `current_tagblock`）
    fn inner_tag(
        &self,
        text: &VimText<'_, RopeText>,
        inner: Range<usize>,
        count: usize,
    ) -> Option<(usize, usize)> {
        let cursor = self.cursor;
        if inner.start == cursor && (inner.is_empty() || inner.end == text.next(cursor)) {
            let around = text.tag_object(cursor, Scope::Around, count)?;
            return Some((around.start, text.previous(around.end)));
        }
        Some((inner.start, text.previous(inner.end).max(inner.start)))
    }

    /// 選択が 1 文字より広いとき: 単語・段落は動く側の端を回数分先へ（行単位の選択は、単語なら文字単位に。段落は、
    /// テキストの端に着いたら、そこまで広げて失敗する）、括弧は、今の選択に収まらない組を内側から
    /// 探して文字単位で選ぶ。タグと引用符は [`VimText::wider_tag_object`] と [`VimText::wider_quote_object`]。行は選び直す。選んだ Visual と動く側の端と、回数分を
    /// たどれたか
    fn widened(
        &self,
        object: TextObject,
        count: usize,
        visual: Visual,
        text: &VimText<'_, RopeText>,
    ) -> Option<(Visual, usize, Result<(), Failed>)> {
        let head = self.cursor;
        let forward = head >= visual.anchor;
        let scope = object.scope;
        match object.kind {
            ObjectKind::Word(kind) => {
                let head =
                    (0..count).try_fold(head, |at, _| next_word(text, at, forward, scope, kind))?;
                let kind = match visual.kind {
                    VisualKind::Line => VisualKind::Char,
                    other => other,
                };
                Some((Visual { kind, ..visual }, head, Ok(())))
            }
            ObjectKind::Paragraph => {
                // 向きは行で決める（同じ行なら後ろへ）。広げられなくても、カーソルは着いた行の頭へ動く
                let forward = text.line(head) >= text.line(visual.anchor);
                let mut line = text.line(head);
                let mut result = Ok(());
                for _ in 0..count {
                    let Some(next) = next_paragraph(text, line, forward, scope) else {
                        result = Err(Failed);
                        break;
                    };
                    line = next;
                }
                Some((visual, text.line_range(line).start, result))
            }
            ObjectKind::Line => self
                .reselected(object, count, visual, text)
                .map(|(visual, head)| (visual, head, Ok(()))),
            ObjectKind::Tag => {
                let (lower, upper) = (visual.anchor.min(head), visual.anchor.max(head));
                let range = text.wider_tag_object(lower, upper, scope, count)?;
                let visual = Visual {
                    kind: VisualKind::Char,
                    anchor: range.start,
                };
                Some((visual, text.previous(range.end).max(range.start), Ok(())))
            }
            ObjectKind::Quote(quote) => {
                let ends = (visual.anchor, head);
                let (anchor, head) = text.wider_quote_object(ends, quote.char(), scope, count)?;
                let kind = match visual.kind {
                    VisualKind::Block => VisualKind::Block,
                    VisualKind::Char | VisualKind::Line => VisualKind::Char,
                };
                Some((Visual { kind, anchor }, head, Ok(())))
            }
            ObjectKind::Bracket(_) => {
                let (lower, upper) = (visual.anchor.min(head), visual.anchor.max(head));
                let mut previous = None;
                for nth in count.. {
                    let found = find(text, object, lower, nth)?;
                    if previous == Some(found) {
                        return None;
                    }
                    previous = Some(found);
                    if let Found::Chars { start, last, .. } = found
                        && (start < lower || last > upper)
                    {
                        return Some((
                            Visual {
                                kind: VisualKind::Char,
                                anchor: start,
                            },
                            last,
                            Ok(()),
                        ));
                    }
                }
                None
            }
        }
    }
}
