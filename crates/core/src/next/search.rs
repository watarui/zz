//! 検索: パターンを組み立て（[`Pattern`]）、テキストの一致を探す（[`find`]）。`/` `?` `n` `N` の行き先と
//! オフセット、`*` `#` のパターン、Visual の `*` `#`、`gn` `gN` で選ぶ範囲、検索の強調で塗る一致もここで決める。
//!
//! 一致はテキスト全体から集め（[`vim_matches`]）、その並びから要る 1 つを選ぶ（[`next_match`]）。どの関数も Vim と
//! テキストを読むだけで、Vim に覚えさせることは [`Step`] か `Remember` で返す。

use std::ops::Range;

use regex::Regex;
use unicode_segmentation::GraphemeCursor;

use super::command::{Count, VisualKind, Way, WordKind, WordMatch};
use super::motion::{Reach, Reaching, Wanted};
use super::notice::Notice;
use super::reach::reversed;
use super::state::{
    CaseOptions, CaseRule, CommandLine, Highlight, LastSearch, Mode, OffsetFrom, SearchOffset,
    SearchReading, Syntax, Vim, Visual,
};
use super::step::{Failed, Place, Remember, Step};
use super::text::{CharClass, CursorEnd, VimText};
use crate::pattern::match_marks::{self, MatchMark};
use crate::pattern::{Direction, PatternKind};
use crate::text::{RopeText, TextSource};

/// 強調で塗る一致の数の上限
const HIGHLIGHT_LIMIT: usize = 10_000;

/// 読んだパターン。比べるのは元の文字列と読み方（と、それで決まる大文字小文字の区別）。組み立てた正規表現を
/// 持ち回る（`Debug` は検索語を伏せる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pattern {
    reading: SearchReading,
    built: crate::pattern::Pattern,
}

impl Pattern {
    /// `source` を `reading` で読む（大文字小文字は、設定 `case` も見て決める）。正規表現として読めなければ E383
    pub(super) fn new(
        source: &str,
        reading: SearchReading,
        case: CaseOptions,
    ) -> Result<Self, Notice> {
        let kind = match reading.syntax {
            Syntax::Regex => PatternKind::Regex,
            Syntax::Literal => PatternKind::Literal,
        };
        let sensitivity = case.sensitivity(reading.case, source);
        crate::pattern::Pattern::new(source, kind, sensitivity)
            .map(|built| Self { reading, built })
            .map_err(|_| Notice::InvalidPattern(source.into()))
    }

    /// 打ったとおりの文字列（`"/` の中身）
    pub(super) fn source(&self) -> &str {
        self.built.text()
    }

    /// 読み方
    pub(super) const fn reading(&self) -> SearchReading {
        self.reading
    }

    /// 組み立てたパターン（`:s` が置き換えに使う）
    pub(super) fn built(&self) -> &crate::pattern::Pattern {
        &self.built
    }

    /// 大文字小文字の設定 `case` で組み立て直したもの
    pub(super) fn with_case(&self, case: CaseOptions) -> Self {
        Self::new(self.source(), self.reading, case).unwrap_or_else(|_| self.clone())
    }

    /// 見つからなかった知らせ（E486）
    pub(super) fn not_found(&self) -> Notice {
        Notice::PatternNotFound(self.source().into())
    }

    fn regex(&self) -> Option<&Regex> {
        self.built.regex()
    }
}

/// Vim の検索が当てる一致を、テキストの頭から順に（空の一致は除く）。
///
/// Vim の行は最後の行も改行で終わる（`\n` は最後の行の行末にも当たる）ので、改行で終わらないテキストには番兵の改行を
/// 足して探し、一致の終わりは元のテキストの中に丸める。行ごとに行頭から重ならないように探し、行をまたぐ一致の
/// あとは次の行の行頭から探し直す（Vim の `cpoptions` の `c`）。そのため、行をまたぐ一致と次の行の一致は重なる
/// ことがある（`abc\nabc\nabc` の `c\nabc` は 1 行目と 2 行目の `c` から）。書記素の途中から始まる一致は取らず、
/// その書記素の後ろから探し直す（旗の絵文字の 2 つ目の文字など。終わりは書記素の途中でもよい。Neovim と同じ）
fn vim_matches(text: &str, regex: &Regex) -> Vec<Range<usize>> {
    let len = text.len();
    let ended;
    let text = if text.ends_with('\n') {
        text
    } else {
        ended = format!("{text}\n");
        ended.as_str()
    };
    let mut matches = Vec::new();
    let mut at = 0;
    // 最後に探した行の終わり（改行の位置）。一致の行がそこを越えたときだけ探し直す（一致ごとに探すと、改行のない
    // 長い 1 行では一致の数 × 行の長さになる）
    let mut line_end = None;
    while let Some(found) = regex.find_at(text, at) {
        let range = found.range();
        if !grapheme_start(text, range.start) {
            at = next_grapheme_start(text, range.start);
            continue;
        }
        if range.is_empty() {
            let Some(ch) = text[range.start..].chars().next() else {
                break;
            };
            at = range.start + ch.len_utf8();
            continue;
        }
        let end = match line_end {
            Some(end) if range.start <= end => end,
            _ => text[range.start..]
                .find('\n')
                .map_or(text.len(), |end| range.start + end),
        };
        line_end = Some(end);
        at = if range.end > end { end + 1 } else { range.end };
        matches.push(range.start..range.end.min(len));
        if at > text.len() {
            break;
        }
    }
    matches
}

/// `at` が書記素の頭（テキストの頭と終わりも）
fn grapheme_start(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true)
        .is_boundary(text, 0)
        .unwrap_or(true)
}

/// `at` より後ろの、次の書記素の頭（なければテキストの終わり）
fn next_grapheme_start(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len())
}

/// テキストの全部の一致（[`vim_matches`]。空のパターンなら空）。全文は、1 つの塊なら写さずに借りる
fn all_matches(text: &VimText<'_, RopeText>, pattern: &Pattern) -> Vec<Range<usize>> {
    pattern
        .regex()
        .map_or_else(Vec::new, |regex| vim_matches(&text.whole(), regex))
}

/// 一致の並び `matches`（[`vim_matches`]）のうち、`from` の後ろ（前）で最初に当たるもの（Vim の `searchit` の
/// 1 回分）。`from` が `None` ならテキストの外から（後ろへなら最初の、前へなら最後の一致）。`end` なら一致の
/// 最後の文字で比べる（`SEARCH_END`。後ろへなら カーソルの行より前で始まる一致は数えない）。`wrap` なら、端まで
/// 見つからなければ反対の端から続ける
fn next_match<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    matches: &[Range<usize>],
    from: Option<usize>,
    direction: Direction,
    end: bool,
    wrap: bool,
) -> Option<Range<usize>> {
    let edge = || match direction {
        Direction::Forward => matches.first(),
        Direction::Backward => matches.last(),
    };
    let Some(from) = from else {
        return edge().cloned();
    };
    let found = match direction {
        Direction::Forward => {
            let line = text.line(from);
            let next = text.next(from);
            let line_end = text.line_range(line).end;
            matches.iter().find(|range| {
                if end {
                    text.line(range.start) >= line && last_char(text, range) > from
                } else {
                    // 行末（改行の上）で始まる一致は、1 つ前の位置で始まるとみなす（Vim と同じ。行末の文字の
                    // 上から `/\n` で次の行へ進む）
                    range.start > next || range.start == next && next != line_end
                }
            })
        }
        Direction::Backward => matches.iter().rev().find(|range| {
            if end {
                last_char(text, range) < from
            } else {
                range.start < from
            }
        }),
    };
    found.or_else(|| if wrap { edge() } else { None }).cloned()
}

/// 一致の最後の文字（Vim の `SEARCH_END` の位置。改行で終わる一致なら、その改行）
fn last_char<T: TextSource + ?Sized>(text: &VimText<'_, T>, range: &Range<usize>) -> usize {
    text.previous(range.end).max(range.start)
}

/// `from` の後ろ（前）で `count` 個目の一致。端まで行ったら反対の端から続ける（Vim の 'wrapscan'。いつも入）。
/// 見つからなければ `None`
pub(super) fn find(
    text: &VimText<'_, RopeText>,
    pattern: &Pattern,
    from: usize,
    count: usize,
    direction: Direction,
) -> Option<Range<usize>> {
    let matches = all_matches(text, pattern);
    let mut found = None;
    let mut at = from;
    for _ in 0..count.max(1) {
        let range = next_match(text, &matches, Some(at), direction, false, true)?;
        at = range.start;
        found = Some(range);
    }
    found
}

/// `/` `?` で打った文字列を、パターンと、区切り（`/` なら `/`、`?` なら `?`）の後ろのオフセットに分ける。区切りを
/// 打たなければオフセットはない。`\` の後ろと `[…]` の中の区切りはパターンのうち（Vim と同じ。パターンは `regex`
/// の書き方なので、`\/` `\?` はそのまま `regex` に渡す）
pub(super) fn split_search(input: &str, direction: Direction) -> (&str, SearchOffset) {
    let delimiter = match direction {
        Direction::Forward => '/',
        Direction::Backward => '?',
    };
    // `[…]` の深さ（`regex` の入れ子の文字クラスも数える）と、`]` を文字として読む位置（`[]` `[^]` の `]`）
    let mut depth = 0_usize;
    let mut literal_close = None;
    let mut chars = input.char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '[' => {
                depth += 1;
                let mut after = at + 1;
                if input[after..].starts_with('^') {
                    chars.next();
                    after += 1;
                }
                literal_close = Some(after);
            }
            ']' if depth > 0 && literal_close != Some(at) => depth -= 1,
            _ if ch == delimiter && depth == 0 => {
                return (&input[..at], parse_offset(&input[at + 1..]));
            }
            _ => {}
        }
    }
    (input, SearchOffset::default())
}

/// 区切りの後ろのオフセット（`e+1` `s-2` `b` `+3` `-`。Vim の `:help search-offset`）。読めない文字から先は捨てる
fn parse_offset(text: &str) -> SearchOffset {
    let (from, rest) = match text.chars().next() {
        Some('+' | '-' | '0'..='9') => (OffsetFrom::Line, text),
        Some('e') => (OffsetFrom::End, &text[1..]),
        Some('s' | 'b') => (OffsetFrom::Start, &text[1..]),
        _ => return SearchOffset::default(),
    };
    let offset = SearchOffset { from, amount: 0 };
    let unsigned = rest.strip_prefix(['+', '-']).unwrap_or(rest);
    let digits = &unsigned[..unsigned
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(unsigned.len())];
    // 数も符号もなければ（`e` `s` `b` だけ）動かない
    if digits.is_empty() && unsigned.len() == rest.len() {
        return offset;
    }
    // 数のない `+` `-` は 1（大きすぎる数は丸める）
    let amount = if digits.is_empty() {
        1
    } else {
        digits.parse::<isize>().unwrap_or(isize::MAX)
    };
    SearchOffset {
        amount: if rest.starts_with('-') {
            -amount
        } else {
            amount
        },
        ..offset
    }
}

/// `/` `?` `n` `N` の行き先と、オペレータに当てるときの形（Vim の `do_search`）。`from` から回数分探し（オフセット
/// が `e` なら一致の最後の文字で比べる）、オフセットの分だけ動かす。文字数のオフセットなら、その分だけ戻った
/// （進んだ）所から探す（`n` でまた同じ一致に当たらないように）。行のオフセットなら行単位で、行の頭へ。`e` なら
/// 最後の文字を含み、ほかは含まない。`end` が最後の文字までなら、行末（改行の上）に着いたら最後の文字へ寄せる
pub(super) fn search_reach(
    text: &VimText<'_, RopeText>,
    pattern: &Pattern,
    from: usize,
    direction: Direction,
    count: usize,
    offset: SearchOffset,
    end: CursorEnd,
) -> Result<Reach, Notice> {
    let matches = all_matches(text, pattern);
    let by_end = offset.from == OffsetFrom::End;
    // 戻り切れなければテキストの外から探す（Vim と同じ）
    let mut at = if offset.from == OffsetFrom::Line || offset.amount == 0 {
        Some(from)
    } else {
        step_chars(text, from, -offset.amount).ok()
    };
    for _ in 0..count.max(1) {
        let found = next_match(text, &matches, at, direction, by_end, true)
            .ok_or_else(|| pattern.not_found())?;
        at = Some(if by_end {
            last_char(text, &found)
        } else {
            found.start
        });
    }
    let found = at.ok_or_else(|| pattern.not_found())?;
    if offset.from == OffsetFrom::Line {
        let line = text
            .line(found)
            .saturating_add_signed(offset.amount)
            .min(text.last_line());
        return Ok(Reach {
            to: text.line_range(line).start,
            kind: Reaching::Lines,
            column: Wanted::Cursor,
        });
    }
    let (Ok(to) | Err(to)) = step_chars(text, found, offset.amount);
    let to = match end {
        CursorEnd::LastChar => text.clamp_normal(to),
        CursorEnd::Newline => to,
    };
    Ok(Reach {
        to,
        kind: if by_end {
            Reaching::Inclusive
        } else {
            Reaching::Exclusive
        },
        column: Wanted::Cursor,
    })
}

/// `amount` 文字だけ後ろ（負なら前）へ（Vim の `incl` `decl`）。行末の改行は数えず、空の行には止まる。テキストの
/// 端に着いたら、そこで止まった位置を `Err` で返す（後ろへなら最後の行の行末）
fn step_chars<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    from: usize,
    amount: isize,
) -> Result<usize, usize> {
    let mut at = from;
    for _ in 0..amount.unsigned_abs() {
        at = if amount > 0 {
            char_after(text, at)?
        } else {
            char_before(text, at)?
        };
    }
    Ok(at)
}

/// 1 文字後ろ（Vim の `incl`）。行の最後の文字と行末からは次の行の頭へ。最後の行の最後の文字なら、行末に置いて
/// `Err`
fn char_after<T: TextSource + ?Sized>(text: &VimText<'_, T>, at: usize) -> Result<usize, usize> {
    let line = text.line(at);
    let end = text.line_range(line).end;
    if at < end {
        let next = text.next(at);
        if next < end {
            return Ok(next);
        }
    }
    if line < text.last_line() {
        Ok(text.line_range(line + 1).start)
    } else {
        Err(end)
    }
}

/// 1 文字前（Vim の `decl`）。行頭からは前の行の最後の文字へ（空の行なら行頭）。テキストの先頭なら `Err`
fn char_before<T: TextSource + ?Sized>(text: &VimText<'_, T>, at: usize) -> Result<usize, usize> {
    let line = text.line(at);
    if at > text.line_range(line).start {
        return Ok(text.previous(at));
    }
    if line == 0 {
        return Err(at);
    }
    let previous = text.line_range(line - 1);
    Ok(if previous.is_empty() {
        previous.start
    } else {
        text.previous(previous.end)
    })
}

/// `*` `#` で探す単語: カーソルの上か後ろの、同じ行の単語（単語の文字の並び。なければ記号の並び。Vim の
/// `find_ident_under_cursor`）
fn identifier_at_or_after<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    offset: usize,
) -> Option<Range<usize>> {
    let line = text.line_range(text.line(offset));
    let class = |at: usize| text.word_class(at, WordKind::Word);
    let first = |accept: fn(CharClass) -> bool| {
        let mut at = offset;
        while at < line.end && !accept(class(at)) {
            at = text.next(at);
        }
        (at < line.end).then_some(at)
    };
    let at = first(|class| !class.is_space() && class != CharClass::Punctuation)
        .or_else(|| first(|class| class == CharClass::Punctuation))?;
    let kind = class(at);
    let mut lower = at;
    while lower > line.start && class(text.previous(lower)) == kind {
        lower = text.previous(lower);
    }
    let mut upper = text.next(at);
    while upper < line.end && class(upper) == kind {
        upper = text.next(upper);
    }
    Some(lower..upper)
}

/// `*` `#` で探すパターン。単語全体なら、英数字の単語だけ単語の境目を付ける（日本語の単語に `\b` は効かない）
fn word_pattern(word: &str, matching: WordMatch) -> String {
    let escaped = regex::escape(word);
    let is_ascii_word = word
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    // 境目は ASCII の語の文字かどうかで決める（Unicode の `\b` では、漢字やかなも語の文字なので `zzは` の
    // `zz` が見つからない。Vim も漢字と英字は別の語として分ける）
    if matching == WordMatch::Whole && is_ascii_word {
        format!(r"(?-u:\b){escaped}(?-u:\b)")
    } else {
        escaped
    }
}

impl Vim {
    /// `n` `N`: 直前の検索を同じ向き（逆向き）に、同じオフセットで繰り返す。強調を出す
    pub(super) fn search_again(
        &self,
        way: Way,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
        end: CursorEnd,
        remember: &mut Vec<Remember>,
    ) -> Result<Reach, Notice> {
        let last = self
            .memory
            .last_search
            .as_ref()
            .ok_or(Notice::NoPreviousPattern)?;
        remember.push(Remember::Highlight(Highlight::Shown));
        let direction = match way {
            Way::Same => last.direction,
            Way::Reversed => reversed(last.direction),
        };
        let count = count.map_or(1, Count::get);
        search_reach(
            text,
            &last.pattern,
            self.cursor,
            direction,
            count,
            last.offset,
            end,
        )
    }

    /// `*` `#` `g*` `g#`: カーソルの上か後ろの単語を、単語の頭から前後に探す。直前の検索にし（オフセットは
    /// 外す）、強調を出す。大文字小文字は `smartcase` を使わない（Vim と同じ）。単語がなければ E348
    pub(super) fn search_word(
        &self,
        direction: Direction,
        matching: WordMatch,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
        end: CursorEnd,
        remember: &mut Vec<Remember>,
    ) -> Result<Reach, Notice> {
        let word = identifier_at_or_after(text, self.cursor).ok_or(Notice::NoStringUnderCursor)?;
        let source = word_pattern(&text.substring(word.clone()), matching);
        let reading = SearchReading {
            case: CaseRule::IgnoreCase,
            ..SearchReading::VIM
        };
        let pattern = Pattern::new(&source, reading, self.memory.case)?;
        remember.push(Remember::Search(LastSearch {
            pattern: pattern.clone(),
            direction,
            offset: SearchOffset::default(),
            highlight: Highlight::Shown,
        }));
        let count = count.map_or(1, Count::get);
        let offset = SearchOffset::default();
        search_reach(text, &pattern, word.start, direction, count, offset, end)
    }

    /// Visual の `*` `#`: 選んだ文字列をそのまま探す（Neovim の既定の割り当て。`/` の検索と同じく `smartcase` が
    /// 効き、オフセットは外す）。選択を抜けて、動かしていた端から回数分探す。前へ探すとき、端が選択の始まりに
    /// ないなら、選択そのものを数えないように 1 回多く探す（Neovim と同じ）
    pub(super) fn search_selection(
        &self,
        direction: Direction,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let mut step = Step::stay(self);
        let Some(visual) = self.visual() else {
            step.result = Err(Failed);
            return step;
        };
        step.leave_visual(self, text);
        let selected = self.selected_string(text, visual);
        if selected.is_empty() {
            step.notify(Notice::NoStringUnderCursor);
            step.result = Err(Failed);
            return step;
        }
        let pattern = match Pattern::new(
            &regex::escape(&selected),
            SearchReading::VIM,
            self.memory.case,
        ) {
            Ok(pattern) => pattern,
            Err(notice) => {
                step.notify(notice);
                step.result = Err(Failed);
                return step;
            }
        };
        step.remember.push(Remember::Search(LastSearch {
            pattern: pattern.clone(),
            direction,
            offset: SearchOffset::default(),
            highlight: Highlight::Shown,
        }));
        let extra = usize::from(
            direction == Direction::Backward
                && head_after_selection_start(text, visual, self.cursor),
        );
        // 選択を抜けたカーソル（行末の改行の上なら、その前の文字）から探す
        let from = text.clamp_normal(self.cursor);
        let count = count.map_or(1, Count::get) + extra;
        let Some(found) = find(text, &pattern, from, count, direction) else {
            step.notify(pattern.not_found());
            step.place = Place::At(from);
            step.result = Err(Failed);
            return step;
        };
        let to = text.clamp_normal(found.start);
        step.place = Place::At(to);
        step.column = None;
        step.remember.extend(self.jumped(text, from, to));
        step
    }

    /// 選んだ文字列。行をまたぐなら行ごとに改行でつなぐ（行単位なら行末の改行を含めない。文字単位で行末まで選んで
    /// いても、最後の改行は含めない）
    fn selected_string(&self, text: &VimText<'_, RopeText>, visual: Visual) -> String {
        let (lower, upper) = (
            visual.anchor.min(self.cursor),
            visual.anchor.max(self.cursor),
        );
        match visual.kind {
            VisualKind::Char => {
                let end = if text.char_at(upper) == Some('\n') {
                    upper
                } else {
                    text.next(upper).min(text.len())
                };
                text.substring(lower..end.max(lower))
            }
            VisualKind::Line => {
                let start = text.line_range(text.line(lower)).start;
                let end = text.line_range(text.line(upper)).end;
                text.substring(start..end)
            }
            VisualKind::Block => self
                .block(text, visual.anchor, self.cursor)
                .ranges(text, self.settings.tab_width)
                .into_iter()
                .map(|range| text.substring(range))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    /// `gn` `gN`（オペレータなし）: 直前の検索の一致を Visual で選ぶ。Visual なら、選択をその一致の端まで広げる
    /// （文字単位になる）。保つ列は動く前のまま（Neovim と同じ。`gnj` は前の列のまま下へ）
    pub(super) fn select_match(
        &self,
        direction: Direction,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let mut step = Step::stay(self);
        match self.match_selection(direction, count, text) {
            Ok((anchor, head)) => {
                step.mode = Mode::Visual(Visual {
                    kind: VisualKind::Char,
                    anchor,
                });
                step.place = Place::At(head);
                step.column = Some(self.kept_column(text));
            }
            Err(notice) => {
                step.notify(notice);
                step.result = Err(Failed);
            }
        }
        step
    }

    /// `gn` `gN` で選ぶ範囲（動かない端と動く端）。カーソルの上か後ろ（`gN` は上か前）の一致を、回数分先まで探す。
    /// オフセットは使わない。まだ探していなければ E35、見つからなければ E486
    pub(super) fn match_selection(
        &self,
        direction: Direction,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Result<(usize, usize), Notice> {
        let last = self
            .memory
            .last_search
            .as_ref()
            .ok_or(Notice::NoPreviousPattern)?;
        let matches = all_matches(text, &last.pattern);
        let count = count.map_or(1, Count::get);
        match_to_select(text, &matches, self.cursor, self.visual(), direction, count)
            .ok_or_else(|| last.pattern.not_found())
    }

    /// 検索の強調で塗る一致: 見えている行 `visible`（0 始まり。終わりを含まない）と前後 1 画面分の中で、多くても
    /// 1 万個。`/` `?` を打っている途中は、打ったパターンの一致を塗り、打っている途中の検索で見つけた範囲を濃く
    /// する（何も打っていなければ、直前の検索のまま）。ほかは、直前の検索の一致（`:noh` と `Ctrl-L` のあとは、次に
    /// 探すまで塗らない）を塗り、カーソルのある一致を濃くする
    #[must_use]
    pub fn search_highlight(&self, text: &RopeText, visible: Range<usize>) -> Vec<MatchMark> {
        if let Mode::CommandLine(
            line @ CommandLine::Search {
                text: typed,
                reading,
                found,
                ..
            },
        ) = &self.mode
            && let Some(direction) = line.kind().direction()
            && let (pattern, _) = split_search(typed, direction)
            && !pattern.is_empty()
        {
            let Ok(pattern) = Pattern::new(pattern, *reading, self.memory.case) else {
                return Vec::new();
            };
            let ranges = highlight_ranges(text, &pattern, visible);
            return match_marks::marks(&ranges, found.clone());
        }
        let Some(last) = self
            .memory
            .last_search
            .as_ref()
            .filter(|last| last.highlight == Highlight::Shown)
        else {
            return Vec::new();
        };
        let ranges = highlight_ranges(text, &last.pattern, visible);
        let current = match_marks::containing(&ranges, self.cursor);
        match_marks::marks(&ranges, current)
    }
}

/// 強調で塗る一致: 見えている行 `visible` と前後 1 画面分の行の中で、多くても [`HIGHLIGHT_LIMIT`] 個（範囲は
/// テキスト全体の位置）。最後の行の改行も含めて探すので、行をまたぐパターンも、その中なら見つかる
fn highlight_ranges(
    text: &RopeText,
    pattern: &Pattern,
    visible: Range<usize>,
) -> Vec<Range<usize>> {
    let Some(span) = match_marks::line_span(text, match_marks::padded(&visible)) else {
        return Vec::new();
    };
    let start = span.start;
    let window = text.slice(span);
    pattern
        .built
        .matches(&window)
        .map(|range| range.start + start..range.end + start)
        .take(HIGHLIGHT_LIMIT)
        .collect()
}

/// 動かしていた端 `head` が、選んだ文字列の始まりより後ろにあるか（Neovim の `#` が数を 1 増やす条件）
fn head_after_selection_start<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    head: usize,
) -> bool {
    let line = |offset| text.line(offset);
    let column = |offset| offset - text.line_range(line(offset)).start;
    let anchor = visual.anchor;
    line(head) > line(anchor)
        || match visual.kind {
            VisualKind::Char => line(head) == line(anchor) && head > anchor,
            VisualKind::Line => column(head) != 0,
            VisualKind::Block => column(head) > column(anchor),
        }
}

/// `gn` `gN` で選ぶ範囲（動かない端と動く端）。見つからなければ `None`。
///
/// Neovim の `current_search` と同じく、まず反対の向きへ 1 つ探してから（端で回り込まない。見つからなければテキストの
/// 端から）、戻って回数分探す（カーソルの上の一致にも当たる）。Visual なら 1 文字先から探して選択を広げる。後ろへ
/// 探すとき、カーソルが選択の動かない端より前なら、最初の前への 1 つを探さない
fn match_to_select<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    matches: &[Range<usize>],
    cursor: usize,
    visual: Option<Visual>,
    direction: Direction,
    count: usize,
) -> Option<(usize, usize)> {
    let forward = direction == Direction::Forward;
    let skip_first = forward && visual.is_some_and(|visual| cursor < visual.anchor);
    let mut at = Some(match (visual, forward) {
        (None, _) => cursor,
        (Some(_), true) => char_after(text, cursor).unwrap_or_else(|stopped| stopped),
        (Some(_), false) => char_before(text, cursor).unwrap_or_else(|stopped| stopped),
    });
    let mut found = None;
    for round in 0..2 {
        if round == 0 && skip_first {
            continue;
        }
        // 前へ探すときは、一致の最後の文字で比べる
        let ahead = forward == (round == 1);
        let (search_direction, end) = if ahead {
            (Direction::Forward, false)
        } else {
            (Direction::Backward, true)
        };
        let times = if round == 1 { count } else { 1 };
        found = None;
        for _ in 0..times {
            let Some(range) = next_match(text, matches, at, search_direction, end, round == 1)
            else {
                found = None;
                break;
            };
            at = Some(if end {
                last_char(text, &range)
            } else {
                range.start
            });
            found = Some(range);
        }
        if found.is_none() {
            if round == 1 {
                return None;
            }
            // 端で回り込まずに見つからなければ、テキストの端から探し直す
            at = if forward {
                None
            } else {
                Some(text.line_range(text.last_line()).end)
            };
        }
    }
    let range = found?;
    let (start, end) = if forward {
        (range.start, range.end)
    } else {
        (last_char(text, &range), range.start)
    };
    let anchor = visual.map_or(start, |visual| visual.anchor);
    let head = if forward && anchor < end {
        if skip_first {
            start
        } else {
            text.previous(end)
        }
    } else if forward && visual.is_some() && end < anchor {
        start
    } else {
        end
    };
    Some((anchor, head))
}

#[cfg(test)]
mod tests {
    use unicode_segmentation::UnicodeSegmentation as _;

    use super::*;
    use crate::pattern::CaseSensitivity;

    fn case(ignore_case: bool, smart_case: bool) -> CaseOptions {
        CaseOptions {
            ignore_case,
            smart_case,
        }
    }

    #[test]
    fn smartcase_distinguishes_case_only_when_the_pattern_has_an_uppercase_letter() {
        let options = case(true, true);
        assert_eq!(
            options.sensitivity(CaseRule::Options, "abc"),
            CaseSensitivity::Insensitive
        );
        assert_eq!(
            options.sensitivity(CaseRule::Options, "aBc"),
            CaseSensitivity::Sensitive
        );
    }

    #[test]
    fn ignorecase_without_smartcase_ignores_uppercase_letters_in_the_pattern() {
        assert_eq!(
            case(true, false).sensitivity(CaseRule::Options, "aBc"),
            CaseSensitivity::Insensitive
        );
        assert_eq!(
            case(false, true).sensitivity(CaseRule::Options, "abc"),
            CaseSensitivity::Sensitive
        );
    }

    #[test]
    fn a_word_search_does_not_use_smartcase() {
        assert_eq!(
            case(true, true).sensitivity(CaseRule::IgnoreCase, "aBc"),
            CaseSensitivity::Insensitive
        );
    }

    #[test]
    fn a_fixed_case_wins_over_the_options() {
        assert_eq!(
            case(true, true).sensitivity(CaseRule::Fixed(CaseSensitivity::Sensitive), "abc"),
            CaseSensitivity::Sensitive
        );
    }

    #[test]
    fn word_pattern_adds_word_boundaries_only_to_whole_ascii_words() {
        assert_eq!(
            word_pattern("foo_1", WordMatch::Whole),
            r"(?-u:\b)foo_1(?-u:\b)"
        );
        assert_eq!(word_pattern("foo_1", WordMatch::Part), "foo_1");
        assert_eq!(word_pattern("日本", WordMatch::Whole), "日本");
        assert_eq!(word_pattern("a.b", WordMatch::Whole), r"a\.b");
    }

    #[test]
    fn offsets_read_like_vim() {
        let offset = |input: &str| split_search(input, Direction::Forward).1;
        let at = |from, amount| SearchOffset { from, amount };
        assert_eq!(offset("foo"), SearchOffset::default());
        assert_eq!(offset("foo/e"), at(OffsetFrom::End, 0));
        assert_eq!(offset("foo/e+1"), at(OffsetFrom::End, 1));
        assert_eq!(offset("foo/s-2"), at(OffsetFrom::Start, -2));
        assert_eq!(offset("foo/b+"), at(OffsetFrom::Start, 1));
        assert_eq!(offset("foo/+3"), at(OffsetFrom::Line, 3));
        assert_eq!(offset("foo/-"), at(OffsetFrom::Line, -1));
        assert_eq!(offset("foo/2"), at(OffsetFrom::Line, 2));
        assert_eq!(offset("foo/x"), SearchOffset::default());
    }

    #[test]
    fn the_delimiter_inside_brackets_or_after_a_backslash_is_part_of_the_pattern() {
        assert_eq!(split_search(r"a\/b/e", Direction::Forward).0, r"a\/b");
        assert_eq!(split_search("[/]x/e", Direction::Forward).0, "[/]x");
        assert_eq!(split_search("[]/]x/e", Direction::Forward).0, "[]/]x");
        assert_eq!(split_search("a/b?e", Direction::Backward).0, "a/b");
    }

    /// [`vim_matches`] の決まりをそのまま書いた模型: テキストの頭から、行ごとに行頭から重ならないように探し、
    /// 行をまたぐ一致のあとは次の行の行頭から探し直す。空の一致と、書記素の途中から始まる一致は除く
    fn model_matches(regex: &Regex, text: &str) -> Vec<Range<usize>> {
        let starts: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(start, _)| start)
            .chain([text.len()])
            .collect();
        let mut matches = Vec::new();
        let mut at = 0;
        while let Some(found) = regex.find_at(text, at) {
            let range = found.range();
            if !starts.contains(&range.start) {
                at = starts
                    .iter()
                    .copied()
                    .find(|&start| start > range.start)
                    .unwrap_or(text.len());
                continue;
            }
            let line_end = text[range.start..]
                .find('\n')
                .map_or(text.len(), |end| range.start + end);
            if range.is_empty() {
                at = range.start + text[range.start..].chars().next().map_or(1, char::len_utf8);
                if at > text.len() {
                    break;
                }
                continue;
            }
            at = if range.end > line_end {
                line_end + 1
            } else {
                range.end
            };
            matches.push(range);
        }
        matches
    }

    /// [`vim_matches`] の模型: 番兵の改行を足して [`model_matches`] で全部集め、終わりをテキストの中に丸める
    fn model_all_matches(regex: &Regex, text: &str) -> Vec<Range<usize>> {
        let mut ended = text.to_string();
        if !ended.ends_with('\n') {
            ended.push('\n');
        }
        model_matches(regex, &ended)
            .into_iter()
            .map(|range| range.start..range.end.min(text.len()))
            .collect()
    }

    /// 行をまたぐ・空にもなる・行頭や行末や語の境目で決まるパターン
    fn patterns() -> impl proptest::strategy::Strategy<Value = &'static str> {
        proptest::sample::select(vec![
            "a",
            "b",
            "ab",
            "aa",
            "a\nb",
            "b\na",
            "\n",
            "\n\n",
            "a*",
            "b+\n?a",
            "[ab]\n[ab]",
            "^a",
            "b$",
            "^",
            "$",
            r"(?-u:\b)a",
            "a|ab",
            "[^a]",
            "あ",
            "b[^b]*a",
            "🇯",
            "a🇯",
        ])
    }

    /// 同じ字の続く短いテキスト（`aaaa` の `aa` のように、どこから数えるかで一致が変わる）と、全角の字や旗の絵文字の
    /// 文字（2 つで 1 つの書記素になり、書記素の途中から始まる一致ができる）も混ぜたテキスト
    fn texts() -> impl proptest::strategy::Strategy<Value = String> {
        proptest::prop_oneof!["[aab\n]{0,16}", "[ab\nあ]{0,40}", "[ab\n🇯]{0,24}"]
    }

    fn regex_of(pattern: &str) -> Regex {
        let reading = SearchReading {
            case: CaseRule::Fixed(CaseSensitivity::Sensitive),
            ..SearchReading::VIM
        };
        let pattern = Pattern::new(pattern, reading, case(false, false)).expect("正しいパターン");
        pattern.regex().expect("空でないパターン").clone()
    }

    /// 番兵の改行に当たる一致も数え、終わりはテキストの中に丸める（`b\n` は `b` の上）。改行で終わるテキストには
    /// 番兵を足さない
    #[test]
    #[expect(
        clippy::single_range_in_vec_init,
        reason = "一致が 1 つだけの期待値をそのまま書く"
    )]
    fn a_match_on_the_sentinel_newline_ends_inside_the_text() {
        assert_eq!(vim_matches("ab", &regex_of("b\n")), [1..2]);
        assert_eq!(vim_matches("ab\n", &regex_of("b\n")), [1..3]);
        assert_eq!(vim_matches("ab\n", &regex_of("\n")), [2..3]);
    }

    proptest::proptest! {
        /// 行の終わりを一致ごとに探し直さなくても、決まりをそのまま書いた模型と同じ一致になる
        #[test]
        fn the_matches_follow_the_rules(text in texts(), pattern in patterns()) {
            let regex = regex_of(pattern);
            proptest::prop_assert_eq!(vim_matches(&text, &regex), model_all_matches(&regex, &text));
        }
    }
}
