//! 検索（`/` `?` の確定とオフセット、`n` `N` `*` `#` `gn` `gN`）
//!
//! パターンは正規表現（[`crate::pattern`]）。入力中に探す処理（インクリメンタルサーチ）は `command_line.rs`。
//! 一致はテキスト全体から集め（[`vim_matches`]）、その並びから要る 1 つを選ぶ（[`next_match`]）。

use std::ops::Range;

use regex::Regex;

use crate::pattern::{CaseSensitivity, Direction, Pattern, PatternError};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::state::{
    BuiltPattern, CaseOptions, CommandLine, Highlight, LastSearch, Operator, SearchOffset,
    SearchSource, SmartCase, VimSearchReading, Visual, VisualKind,
};
use crate::vim::text::VimText;

use super::Step;
use super::motion::MotionKind;

/// 見つからなかったときに知らせるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Quiet {
    Yes,
    No,
}

/// Vim の検索のパターン。読み方は `reading`（Vim の読み方なら正規表現で、大文字小文字は ignorecase と smartcase に
/// 従う。既定では、大文字を含むときだけ大文字小文字を区別する）。`case` を指定すれば、大文字小文字はそれにする
pub(super) fn vim_query(
    pattern: &str,
    reading: VimSearchReading,
    case: Option<CaseSensitivity>,
    options: CaseOptions,
) -> Result<Pattern, PatternError> {
    let (kind, case) = reading.resolve(pattern, options, case);
    Pattern::new(pattern, kind, case)
}

/// [`vim_query`] と同じパターン。前に組み立てたものと同じなら、組み立て直さずに使い回す（[`BuiltPattern`]）
pub(super) fn built_vim_query<'b>(
    built: &'b mut BuiltPattern,
    pattern: &str,
    reading: VimSearchReading,
    case: Option<CaseSensitivity>,
    options: CaseOptions,
) -> Result<&'b Pattern, PatternError> {
    let (kind, case) = reading.resolve(pattern, options, case);
    built.build(pattern, kind, case)
}

/// `*` `#` で探すパターン。英数字の単語だけ単語境界を付ける（日本語の単語に `\b` は効かない）
fn word_pattern(word: &str) -> String {
    let escaped = regex::escape(word);
    let is_ascii_word = word
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    // 境目は ASCII の語の文字かどうかで決める（Unicode の `\b` では、漢字やかなも語の文字なので `zzは` の
    // `zz` が見つからない。Vim も漢字と英字は別の語として分ける）
    if is_ascii_word {
        format!(r"(?-u:\b){escaped}(?-u:\b)")
    } else {
        escaped
    }
}

/// Vim の検索が当てる一致を、テキストの頭から順に（空の一致は除く）。
///
/// Vim の行は最後の行も改行で終わる（`\n` は最後の行の行末にも当たる）ので、改行で終わらないテキストには番兵の改行を
/// 足して探し、一致の終わりは元のテキストの中に丸める。行ごとに行頭から重ならないように探し、行をまたぐ一致の
/// あとは次の行の行頭から探し直す（Vim の `cpoptions` の `c`）。そのため、行をまたぐ一致と次の行の一致は重なる
/// ことがある（`abc\nabc\nabc` の `c\nabc` は 1 行目と 2 行目の `c` から）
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

/// `/` `?` で打った文字列を、パターンと、区切り（`/` なら `/`、`?` なら `?`）の後ろのオフセット
/// （[`SearchOffset`]）に分ける。区切りを打たなければオフセットはない。`\` の後ろと `[…]` の中の区切りは
/// パターンのうち（Vim と同じ。パターンは `regex` の書き方なので、`\/` `\?` はそのまま `regex` に渡す）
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

/// `/` `?` で打った文字列のうち、パターンの所（区切りの後ろのオフセットを除く。[`split_search`]）
pub(crate) fn typed_pattern(input: &str, direction: Direction) -> &str {
    split_search(input, direction).0
}

/// 区切りの後ろのオフセット（`e+1` `s-2` `b` `+3` `-`。Vim の `:help search-offset`）。読めない文字から先は捨てる
fn parse_offset(text: &str) -> SearchOffset {
    let mut offset = SearchOffset::default();
    let rest = match text.chars().next() {
        Some('+' | '-' | '0'..='9') => {
            offset.line = true;
            text
        }
        Some(ch @ ('e' | 's' | 'b')) => {
            offset.end = ch == 'e';
            &text[1..]
        }
        _ => return offset,
    };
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
    offset.amount = if rest.starts_with('-') {
        -amount
    } else {
        amount
    };
    offset
}

const fn reversed(direction: Direction) -> Direction {
    match direction {
        Direction::Forward => Direction::Backward,
        Direction::Backward => Direction::Forward,
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `/` `?` で入力したパターンで探す。空なら直前のパターンで探す。区切りの後ろはオフセット（`/foo/e`。
    /// 何も打たずに確定したら前のオフセットのまま）。回数分探す（`3/foo`）。オペレータのあとなら、開いた位置から
    /// 行き先までに当てる（`d/foo` は排他的、`d/foo/e` は包含的、`d/foo/+1` は行単位。Vim と同じ）。打ったパターンは
    /// `/` `?` の読み方（[`crate::vim::state::Memory::typed_search`]）で読み、直前のパターンなら、その読み方のまま
    pub(super) fn search_from_command_line(
        &mut self,
        input: &str,
        line: &CommandLine,
        direction: Direction,
    ) {
        let origin = line.origin;
        let (typed, offset) = split_search(input, direction);
        // 前のパターンで探し直したなら、パターンの作り方も前のまま。読み方も前のままだが、Vim の読み方なら
        // smartcase を使う（`*` のあとの `/` Enter も、打った検索と同じく smartcase が効く）
        let found = if typed.is_empty() {
            self.vim.memory.last_search.as_ref().map(|search| {
                let reading = match search.reading {
                    VimSearchReading::Options(_) => VimSearchReading::Options(SmartCase::Applies),
                    fixed @ VimSearchReading::Fixed { .. } => fixed,
                };
                (search.pattern.clone(), reading, search.source)
            })
        } else {
            let reading = self.vim.memory.typed_search;
            Some((typed.to_string(), reading, SearchSource::Typed))
        };
        let Some((pattern, reading, source)) = found else {
            self.restore_cursor(origin);
            self.notify(Notice::NoPreviousPattern);
            return;
        };
        if !input.is_empty() {
            self.vim.memory.search_offset = offset;
        }
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
            reading,
            highlight: Highlight::Shown,
            source,
        });
        let offset = self.vim.memory.search_offset;
        let found = self.search_target(&pattern, reading, origin, direction, line.count, offset);
        match (found, line.operator) {
            (Some((target, kind)), Some(operator)) => {
                self.remove_cursor_moves();
                // 行単位の `>` `<` の着地は、探す前の列（探しているあいだにカーソルは動いている）
                self.vim.memory.desired_column = Some(self.kept_column(origin));
                // 開く前に `dv` などで決めた範囲の形
                self.force = line.force;
                // 探して消したものは、1 行の中でも `"1` へ（Neovim の `use_reg_one`）
                self.register_one = true;
                let since = self.out.len();
                self.apply_operator(operator, origin, target, kind, false);
                self.remember_search_jump(origin, since, Some((operator, kind)));
            }
            (Some((target, _)), None) => {
                let since = self.out.len();
                self.move_found(target);
                self.remember_search_jump(origin, since, None);
            }
            (None, _) => {
                self.restore_cursor(origin);
            }
        }
    }

    /// 見つけた所へ動いた（`since` から後ろの依頼）あとで、探す前の位置 `from` を飛ぶ前の位置として覚える
    /// （Neovim は見つけたら `setpcmark` する）。行単位の `d` `c` のあとはジャンプリストにだけ足す（探す前の行ごと
    /// 消えるので、Neovim は `''` を前のものに戻す。[`Self::apply_motion`] と同じ）
    fn remember_search_jump(
        &mut self,
        from: usize,
        since: usize,
        operator: Option<(Operator, MotionKind)>,
    ) {
        match operator {
            Some((Operator::Delete | Operator::Change, MotionKind::Linewise)) => {
                self.record_jumps(&[from]);
            }
            _ => self.settle_jumps(&[from], since),
        }
    }

    /// `*` `#`: カーソルの上か後ろの単語（[`crate::vim::text::VimText::identifier_at_or_after`]）を、
    /// 単語全体として（`whole`）前後に探す。`g*` `g#` は長い単語の一部も探す。オフセットは外す（Vim と同じ）
    pub(super) fn search_word_under_cursor(&mut self, direction: Direction, whole: bool) {
        let Some((pattern, word)) = self.search_for_word(direction, whole) else {
            return;
        };
        let reading = VimSearchReading::Options(SmartCase::Ignored);
        self.search_repeatedly(&pattern, reading, word.start, direction);
    }

    /// `*` `#` `g*` `g#`: カーソルの上か後ろの単語（[`crate::vim::text::VimText::identifier_at_or_after`]）を、
    /// 直前の検索にする（強調も出し、オフセットは外す）。`whole` なら単語全体として探すパターン。単語がなければ
    /// 知らせて `None`。探すパターンと、単語の範囲を返す
    pub(super) fn search_for_word(
        &mut self,
        direction: Direction,
        whole: bool,
    ) -> Option<(String, Range<usize>)> {
        let cursor = self.cursor();
        let Some(range) = self.text.identifier_at_or_after(cursor) else {
            self.notify(Notice::NoStringUnderCursor);
            return None;
        };
        let word = self.text.substring(range.clone());
        let pattern = if whole {
            word_pattern(&word)
        } else {
            regex::escape(&word)
        };
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
            reading: VimSearchReading::Options(SmartCase::Ignored),
            highlight: Highlight::Shown,
            source: if whole {
                SearchSource::Word
            } else {
                SearchSource::WordPart
            },
        });
        self.vim.memory.search_offset = SearchOffset::default();
        Some((pattern, range))
    }

    /// Visual の `*` `#`: 選んだ文字列をそのまま探す（Neovim の既定の割り当て。`/` の検索と同じく smartcase が
    /// 効き、オフセットは外す）。選択を抜けて、動かしていた端から回数分探す。後ろへ探すとき、端が選択の始まりに
    /// ないなら、選択そのものを数えないように 1 回多く探す（Neovim と同じ）
    pub(super) fn search_selection(&mut self, direction: Direction) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        let pattern = self.selection_pattern(visual);
        let mut count = self.take_count();
        self.escape_visual();
        if pattern.is_empty() {
            self.notify(Notice::NoStringUnderCursor);
            return;
        }
        if direction == Direction::Backward && self.head_after_selection_start(visual) {
            count += 1;
        }
        let reading = VimSearchReading::Options(SmartCase::Applies);
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
            reading,
            highlight: Highlight::Shown,
            source: SearchSource::Selection,
        });
        self.vim.memory.search_offset = SearchOffset::default();
        // 選択を抜けたカーソル（行末の改行の上なら、その前の文字）から探す
        let cursor = self.text.clamp_normal(visual.head);
        let Some(found) = self.find(&pattern, reading, cursor, direction, count, Quiet::No) else {
            return;
        };
        let since = self.out.len();
        self.move_found(found.start);
        self.remember_search_jump(cursor, since, None);
    }

    /// 選んだ文字列を探すパターン。行をまたぐなら行ごとに改行でつなぐ（行単位なら行末の改行を含めない。
    /// 文字単位で行末まで選んでいても、最後の改行は含めない）
    fn selection_pattern(&self, visual: Visual) -> String {
        let text = match visual.kind {
            VisualKind::Char => {
                let upper = visual.upper();
                let end = if self.text.char_at(upper) == Some('\n') {
                    upper
                } else {
                    self.text.next(upper).min(self.text.len())
                };
                self.text.substring(visual.lower()..end.max(visual.lower()))
            }
            VisualKind::Line => {
                let start = self.text.line_range(self.text.line(visual.lower())).start;
                let end = self.text.line_range(self.text.line(visual.upper())).end;
                self.text.substring(start..end)
            }
            VisualKind::Block => self
                .block_ranges(visual)
                .into_iter()
                .map(|range| self.text.substring(range))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        regex::escape(&text)
    }

    /// 動かしていた端が、選んだ文字列の始まりより後ろにあるか（Neovim の `#` が数を 1 増やす条件）
    fn head_after_selection_start(&self, visual: Visual) -> bool {
        let line = |offset| self.text.line(offset);
        let column = |offset| offset - self.text.line_range(line(offset)).start;
        let (head, anchor) = (visual.head, visual.anchor);
        line(head) > line(anchor)
            || match visual.kind {
                VisualKind::Char => line(head) == line(anchor) && head > anchor,
                VisualKind::Line => column(head) != 0,
                VisualKind::Block => column(head) > column(anchor),
            }
    }

    /// `n` `N`（`reverse`）: 直前の検索を同じ向き / 逆向きに繰り返す（オフセットも同じ）
    pub(super) fn search_again(&mut self, reverse: bool) {
        let Some(search) = self.vim.memory.last_search.as_mut() else {
            self.notify(Notice::NoPreviousPattern);
            return;
        };
        // `:noh` で消していても、探し直したらまた出す
        search.highlight = Highlight::Shown;
        let search = search.clone();
        let direction = if reverse {
            reversed(search.direction)
        } else {
            search.direction
        };
        let from = self.cursor();
        self.search_repeatedly(&search.pattern, search.reading, from, direction);
    }

    /// `from` から回数分探し、オフセット（[`SearchOffset`]）を当てた所へ動く。見つからなければ動かない。
    /// オペレータのあと（`dn`）なら、カーソルから行き先までに当てる（排他的。オフセットで包含的・行単位にもなる。
    /// Vim と同じ）
    fn search_repeatedly(
        &mut self,
        pattern: &str,
        reading: VimSearchReading,
        from: usize,
        direction: Direction,
    ) {
        let count = self.take_count();
        let offset = self.vim.memory.search_offset;
        let Some((target, kind)) =
            self.search_target(pattern, reading, from, direction, count, offset)
        else {
            self.clear_pending();
            return;
        };
        let cursor = self.cursor();
        let since = self.out.len();
        if let Some((operator, _)) = self.vim.pending.operator {
            self.register_one = true;
            self.apply_operator(operator, cursor, target, kind, false);
            self.remember_search_jump(cursor, since, Some((operator, kind)));
        } else {
            self.move_found(target);
            self.remember_search_jump(cursor, since, None);
        }
    }

    /// 見つけた所へ動く（Normal モードなら、行末（改行の上）は最後の文字へ）。上下に動くときの列は決め直す
    /// （`:2` などで覚えた列を忘れる。Vim と同じ）
    fn move_found(&mut self, offset: usize) {
        self.vim.memory.desired_column = None;
        let offset = if self.vim.mode.visual().is_some() {
            offset
        } else {
            self.text.clamp_normal(offset)
        };
        self.move_cursor_or_head(offset);
    }

    /// `/` `?` `n` `N` の行き先と、オペレータに当てるときの種類（Vim の `do_search`）。`from` から回数分探し
    /// （オフセットが `e` なら一致の最後の文字で比べる）、オフセットの分だけ動かす。文字数のオフセットなら、
    /// その分だけ戻った（進んだ）所から探す（`n` でまた同じ一致に当たらないように）。見つからなければ `None`
    /// （知らせる）
    fn search_target(
        &mut self,
        pattern: &str,
        reading: VimSearchReading,
        from: usize,
        direction: Direction,
        count: usize,
        offset: SearchOffset,
    ) -> Option<(usize, MotionKind)> {
        let matches = self.search_matches(pattern, reading, Quiet::No)?;
        // 戻り切れなければテキストの外から探す（Vim と同じ）
        let mut at = if offset.line || offset.amount == 0 {
            Some(from)
        } else {
            self.step_chars(from, -offset.amount).ok()
        };
        for _ in 0..count {
            let found = next_match(&self.text, &matches, at, direction, offset.end, true);
            let Some(found) = found else {
                self.notify(Notice::PatternNotFound(pattern.into()));
                return None;
            };
            at = Some(if offset.end {
                self.last_char(&found)
            } else {
                found.start
            });
        }
        let found = at?;
        if offset.line {
            let line = self
                .text
                .line(found)
                .saturating_add_signed(offset.amount)
                .min(self.text.last_line());
            return Some((self.text.line_range(line).start, MotionKind::Linewise));
        }
        let (Ok(target) | Err(target)) = self.step_chars(found, offset.amount);
        // 行末（改行の上）に着いたら、Visual モードでなければ最後の文字へ（オペレータのあとも。Neovim の
        // `normal_search` の `check_cursor`）
        let target = if self.vim.mode.visual().is_some() {
            target
        } else {
            self.text.clamp_normal(target)
        };
        let kind = if offset.end {
            MotionKind::Inclusive
        } else {
            MotionKind::Exclusive
        };
        Some((target, kind))
    }

    /// `amount` 文字だけ後ろ（負なら前）へ（Vim の `incl` `decl`）。行末の改行は数えず、空の行には止まる。
    /// テキストの端に着いたら、そこで止まった位置を `Err` で返す（後ろへなら最後の行の行末）
    fn step_chars(&self, from: usize, amount: isize) -> Result<usize, usize> {
        let mut at = from;
        for _ in 0..amount.unsigned_abs() {
            at = if amount > 0 {
                self.char_after(at)?
            } else {
                self.char_before(at)?
            };
        }
        Ok(at)
    }

    /// 1 文字後ろ（Vim の `incl`）。行の最後の文字と行末からは次の行の頭へ。最後の行の最後の文字なら、行末に
    /// 置いて `Err`
    fn char_after(&self, at: usize) -> Result<usize, usize> {
        let line = self.text.line(at);
        let end = self.text.line_range(line).end;
        if at < end {
            let next = self.text.next(at);
            if next < end {
                return Ok(next);
            }
        }
        if line < self.text.last_line() {
            Ok(self.text.line_range(line + 1).start)
        } else {
            Err(end)
        }
    }

    /// 1 文字前（Vim の `decl`）。行頭からは前の行の最後の文字へ（空の行なら行頭）。テキストの先頭なら `Err`
    fn char_before(&self, at: usize) -> Result<usize, usize> {
        let line = self.text.line(at);
        if at > self.text.line_range(line).start {
            return Ok(self.text.previous(at));
        }
        if line == 0 {
            return Err(at);
        }
        let previous = self.text.line_range(line - 1);
        Ok(if previous.is_empty() {
            previous.start
        } else {
            self.text.previous(previous.end)
        })
    }

    /// 一致の最後の文字（Vim の `SEARCH_END` の位置。改行で終わる一致なら、その改行）
    fn last_char(&self, range: &Range<usize>) -> usize {
        last_char(&self.text, range)
    }

    /// パターンの一致の並び（[`vim_matches`]）。パターンが空・正しくなければ `None`（正しくなければ知らせる）。
    /// 全文は借りる（`regex` は連続した文字列を探す。Shell が版ごとの写しを貸すので、`/` で打つ 1 文字ごと・
    /// `n` のたびには写さない。改行で終わらないテキストだけ、番兵の改行を足すために写す）
    fn search_matches(
        &mut self,
        pattern: &str,
        reading: VimSearchReading,
        quiet: Quiet,
    ) -> Option<Vec<Range<usize>>> {
        if pattern.is_empty() {
            return None;
        }
        let options = self.vim.memory.case;
        let built = &mut self.vim.memory.built_pattern;
        let Ok(query) = built_vim_query(built, pattern, reading, None, options) else {
            if quiet == Quiet::No {
                self.notify(Notice::InvalidPattern(pattern.into()));
            }
            return None;
        };
        let regex = query.regex()?;
        Some(vim_matches(&self.text.whole(), regex))
    }

    /// `from` の次の位置から（後方なら前の位置から）回数分探す（探す用意は 1 回）。端まで見つからなければ
    /// 反対の端から続ける。見つからなければ `None`（`quiet` でなければ知らせる）
    pub(super) fn find(
        &mut self,
        pattern: &str,
        reading: VimSearchReading,
        from: usize,
        direction: Direction,
        count: usize,
        quiet: Quiet,
    ) -> Option<Range<usize>> {
        let matches = self.search_matches(pattern, reading, quiet)?;
        let mut found = None;
        let mut at = from;
        for _ in 0..count {
            found = next_match(&self.text, &matches, Some(at), direction, false, true);
            let Some(range) = &found else {
                break;
            };
            at = range.start;
        }
        if found.is_none() && quiet == Quiet::No {
            self.notify(Notice::PatternNotFound(pattern.into()));
        }
        found
    }

    /// `gn` `gN`: 直前のパターンの一致を選ぶ（Neovim の `current_search`）。カーソルの上か後ろ（`gN` は上か前）の
    /// 一致を、回数分先まで探して選ぶ。Visual モードなら、選択をその一致の端まで広げる（文字単位になる）。
    /// オペレータのあとなら、選んだ一致に当てる（`cgn` を `.` で繰り返すと、次の一致を変える）。オフセットは使わない
    pub(super) fn select_match(&mut self, direction: Direction) {
        let count = self.take_count();
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        let Some(search) = self.vim.memory.last_search.clone() else {
            self.notify(Notice::NoPreviousPattern);
            self.vim.failed = true;
            return;
        };
        let matches = self.search_matches(&search.pattern, search.reading, Quiet::No);
        let selected = matches.and_then(|matches| self.match_to_select(&matches, direction, count));
        let Some((anchor, head)) = selected else {
            self.notify(Notice::PatternNotFound(search.pattern.into()));
            self.vim.failed = true;
            return;
        };
        if let Some(operator) = operator {
            self.apply_operator(operator, anchor, head, MotionKind::Inclusive, true);
        } else {
            // 保ちたい列は動く前のまま（Neovim と同じ。`gnj` は前の列のまま下へ）
            self.vim.memory.desired_column = Some(self.kept_column(self.cursor()));
            let entered = self.vim.mode.visual().is_none();
            self.set_visual(Visual {
                kind: VisualKind::Char,
                anchor,
                head,
            });
            // Normal モードの `gn` で入った Visual モードも、`.` は `gn` から打ち直す（次の一致を選ぶ）
            if entered {
                self.keep_visual_keys();
            }
        }
    }

    /// `gn` `gN` で選ぶ範囲（動かさない端と動かす端）。見つからなければ `None`。
    ///
    /// Neovim と同じく、まず反対の向きへ 1 つ探してから（端で回り込まない。見つからなければテキストの端から）、
    /// 戻って回数分探す（カーソルの上の一致にも当たる）。Visual モードなら 1 文字先から探して選択を広げる。
    /// 後ろへ探すとき、カーソルが選択の動かさない端より前なら、最初の前への 1 つを探さない
    fn match_to_select(
        &self,
        matches: &[Range<usize>],
        direction: Direction,
        count: usize,
    ) -> Option<(usize, usize)> {
        let forward = direction == Direction::Forward;
        let visual = self.vim.mode.visual();
        let cursor = self.cursor();
        let skip_first = forward && visual.is_some_and(|visual| cursor < visual.anchor);
        let mut at = Some(match (visual, forward) {
            (None, _) => cursor,
            (Some(_), true) => self.char_after(cursor).unwrap_or_else(|stopped| stopped),
            (Some(_), false) => self.char_before(cursor).unwrap_or_else(|stopped| stopped),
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
                let next = next_match(&self.text, matches, at, search_direction, end, round == 1);
                let Some(range) = next else {
                    found = None;
                    break;
                };
                at = Some(if end {
                    self.last_char(&range)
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
                    Some(self.text.line_range(self.text.last_line()).end)
                };
            }
        }
        let range = found?;
        let (start, end) = if forward {
            (range.start, range.end)
        } else {
            (self.last_char(&range), range.start)
        };
        let anchor = visual.map_or(start, |visual| visual.anchor);
        let head = if forward && anchor < end {
            if skip_first {
                start
            } else {
                self.text.previous(end)
            }
        } else if forward && visual.is_some() && end < anchor {
            start
        } else {
            end
        };
        Some((anchor, head))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(ignore_case: bool, smart_case: bool) -> CaseOptions {
        CaseOptions {
            ignore_case,
            smart_case,
        }
    }

    fn sensitivity(
        pattern: &str,
        explicit: Option<CaseSensitivity>,
        options: CaseOptions,
    ) -> CaseSensitivity {
        vim_query(pattern, VimSearchReading::default(), explicit, options)
            .unwrap()
            .case_sensitivity()
    }

    #[test]
    fn smartcase_distinguishes_case_only_when_the_pattern_has_an_uppercase_letter() {
        let options = case(true, true);
        assert_eq!(
            sensitivity("abc", None, options),
            CaseSensitivity::Insensitive
        );
        assert_eq!(
            sensitivity("aBc", None, options),
            CaseSensitivity::Sensitive
        );
    }

    #[test]
    fn ignorecase_without_smartcase_ignores_uppercase_letters_in_the_pattern() {
        assert_eq!(
            sensitivity("aBc", None, case(true, false)),
            CaseSensitivity::Insensitive
        );
        assert_eq!(
            sensitivity("abc", None, case(false, true)),
            CaseSensitivity::Sensitive
        );
    }

    #[test]
    fn explicit_case_wins_over_the_options() {
        assert_eq!(
            sensitivity("abc", Some(CaseSensitivity::Sensitive), case(true, true)),
            CaseSensitivity::Sensitive
        );
    }

    #[test]
    fn word_pattern_adds_word_boundaries_only_to_ascii_words() {
        assert_eq!(word_pattern("foo_1"), r"(?-u:\b)foo_1(?-u:\b)");
        assert_eq!(word_pattern("日本"), "日本");
        assert_eq!(word_pattern("a.b"), r"a\.b");
    }

    /// [`vim_matches`] の決まりをそのまま書いた模型: テキストの頭から、行ごとに行頭から重ならないように探し、
    /// 行をまたぐ一致のあとは次の行の行頭から探し直す。空の一致は除く
    fn model_matches(regex: &regex::Regex, text: &str) -> Vec<Range<usize>> {
        let mut matches = Vec::new();
        let mut at = 0;
        while let Some(found) = regex.find_at(text, at) {
            let range = found.range();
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
    fn model_all_matches(regex: &regex::Regex, text: &str) -> Vec<Range<usize>> {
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
        ])
    }

    /// 同じ字の続く短いテキスト（`aaaa` の `aa` のように、どこから数えるかで一致が変わる）と、全角の字も混ぜた
    /// テキスト
    fn texts() -> impl proptest::strategy::Strategy<Value = String> {
        proptest::prop_oneof!["[aab\n]{0,16}", "[ab\nあ]{0,40}"]
    }

    fn regex_of(pattern: &str) -> Regex {
        let query = vim_query(
            pattern,
            VimSearchReading::default(),
            Some(CaseSensitivity::Sensitive),
            case(false, false),
        )
        .expect("正しいパターン");
        query.regex().expect("空でないパターン").clone()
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

    #[test]
    fn reversing_a_direction_twice_gives_it_back() {
        for direction in [Direction::Forward, Direction::Backward] {
            assert_ne!(reversed(direction), direction);
            assert_eq!(reversed(reversed(direction)), direction);
        }
    }
}
