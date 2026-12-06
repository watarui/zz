//! 検索（`/` `?` の確定、`n` `N` `*` `#`）
//!
//! パターンは正規表現（[`crate::search`]）。入力中に探す処理（インクリメンタルサーチ）は `command_line.rs`。

use std::ops::Range;

use crate::search::{CaseSensitivity, Direction, PatternSyntax, SearchError, SearchQuery};
use crate::text::TextSource;
use crate::vim::command::Notice;
use crate::vim::state::{
    CaseOptions, CommandLine, Highlight, LastSearch, SmartCase, Visual, VisualKind,
};

use super::Step;
use super::motion::MotionKind;

/// 見つからなかったときに知らせるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Quiet {
    Yes,
    No,
}

/// Vim の検索は正規表現。`case` を指定しなければ、ignorecase と smartcase に従う
/// （既定では、大文字を含むときだけ大文字小文字を区別する）。
pub(super) fn vim_query(
    pattern: &str,
    case: Option<CaseSensitivity>,
    options: CaseOptions,
) -> Result<SearchQuery, SearchError> {
    let case = case.unwrap_or_else(|| options.sensitivity(pattern));
    SearchQuery::new(pattern, PatternSyntax::Regex, case)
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

/// Vim の検索が当てる一致を前から順に並べる（空の一致は除く）。行ごとに行頭から重ならないように探し、
/// 行をまたぐ一致のあとは次の行の行頭から探し直す（Vim の `cpoptions` の `c`）。そのため、行をまたぐ一致と
/// 次の行の一致は重なることがある（`abc\nabc\nabc` の `c\nabc` は 1 行目と 2 行目の `c` から）
fn vim_matches(regex: &regex::Regex, text: &str) -> Vec<Range<usize>> {
    let mut matches = Vec::new();
    let mut at = 0;
    while let Some(found) = regex.find_at(text, at) {
        let range = found.range();
        if range.is_empty() {
            let Some(ch) = text[range.start..].chars().next() else {
                break;
            };
            at = range.start + ch.len_utf8();
            continue;
        }
        let line_end = text[range.start..]
            .find('\n')
            .map_or(text.len(), |end| range.start + end);
        at = if range.end > line_end {
            line_end + 1
        } else {
            range.end
        };
        matches.push(range);
    }
    matches
}

const fn reversed(direction: Direction) -> Direction {
    match direction {
        Direction::Forward => Direction::Backward,
        Direction::Backward => Direction::Forward,
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `/` `?` で入力したパターンで探す。空なら直前のパターンで探す。
    /// オペレータのあとなら、開いた位置から見つけた所までに当てる（`d/foo` は排他的。Vim と同じ）
    pub(super) fn search_from_command_line(
        &mut self,
        input: &str,
        line: &CommandLine,
        direction: Direction,
    ) {
        let origin = line.origin;
        let pattern = if input.is_empty() {
            self.vim
                .memory
                .last_search
                .as_ref()
                .map(|search| search.pattern.clone())
        } else {
            Some(input.to_string())
        };
        let Some(pattern) = pattern else {
            self.restore_cursor(origin);
            self.notify(Notice::NoPreviousPattern);
            return;
        };
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
            smart_case: SmartCase::Applies,
            highlight: Highlight::Shown,
        });
        match (
            self.find(&pattern, SmartCase::Applies, origin, direction, Quiet::No),
            line.operator,
        ) {
            (Some(found), Some(operator)) => {
                self.remove_cursor_moves();
                // 行単位の `>` `<` の着地は、探す前の列（探しているあいだにカーソルは動いている）
                self.vim.memory.desired_column = Some(self.kept_column(origin));
                self.apply_operator(operator, origin, found.start, MotionKind::Exclusive, false);
            }
            (Some(found), None) => {
                self.remember_jump(origin);
                self.move_found(found.start);
            }
            (None, _) => self.restore_cursor(origin),
        }
    }

    /// `*` `#`: カーソルの上か後ろの単語（[`crate::vim::text::VimText::identifier_at_or_after`]）を、
    /// 単語全体として（`whole`）前後に探す。`g*` `g#` は長い単語の一部も探す
    pub(super) fn search_word_under_cursor(&mut self, direction: Direction, whole: bool) {
        let cursor = self.cursor();
        let Some(range) = self.text.identifier_at_or_after(cursor) else {
            self.notify(Notice::NoStringUnderCursor);
            return;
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
            smart_case: SmartCase::Ignored,
            highlight: Highlight::Shown,
        });
        self.search_repeatedly(&pattern, SmartCase::Ignored, range.start, direction);
    }

    /// Visual の `*` `#`: 選んだ文字列をそのまま探す（Neovim の既定の割り当て。`/` の検索と同じく smartcase が
    /// 効く）。選択を抜けて、動かしていた端から回数分探す。後ろへ探すとき、端が選択の始まりにないなら、
    /// 選択そのものを数えないように 1 回多く探す（Neovim と同じ）
    pub(super) fn search_selection(&mut self, direction: Direction) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        let pattern = self.selection_pattern(visual);
        let mut count = self.take_count();
        self.exit_visual();
        if pattern.is_empty() {
            self.notify(Notice::NoStringUnderCursor);
            return;
        }
        if direction == Direction::Backward && self.head_after_selection_start(visual) {
            count += 1;
        }
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
            smart_case: SmartCase::Applies,
            highlight: Highlight::Shown,
        });
        // 選択を抜けたカーソル（行末の改行の上なら、その前の文字）から探す
        let cursor = self.text.clamp_normal(visual.head);
        let mut offset = cursor;
        for _ in 0..count {
            let Some(found) = self.find(&pattern, SmartCase::Applies, offset, direction, Quiet::No)
            else {
                return;
            };
            offset = found.start;
        }
        self.remember_jump(cursor);
        self.move_found(offset);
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

    /// `n` `N`（`reverse`）: 直前の検索を同じ向き / 逆向きに繰り返す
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
        self.search_repeatedly(&search.pattern, search.smart_case, from, direction);
    }

    /// `from` から回数分探して、最後に見つけた所へ動く。途中で見つからなければ動かない。
    /// オペレータのあと（`dn`）なら、カーソルから見つけた所までに当てる（排他的。Vim と同じ）
    fn search_repeatedly(
        &mut self,
        pattern: &str,
        smart_case: SmartCase,
        from: usize,
        direction: Direction,
    ) {
        let mut offset = from;
        for _ in 0..self.take_count() {
            let Some(found) = self.find(pattern, smart_case, offset, direction, Quiet::No) else {
                self.clear_pending();
                return;
            };
            offset = found.start;
        }
        if let Some((operator, _)) = self.vim.pending.operator {
            let cursor = self.cursor();
            self.apply_operator(operator, cursor, offset, MotionKind::Exclusive, false);
        } else {
            let cursor = self.cursor();
            self.remember_jump(cursor);
            self.move_found(offset);
        }
    }

    /// 見つけた所へ動く。上下に動くときの列は決め直す（`:2` などで覚えた列を忘れる。Vim と同じ）
    fn move_found(&mut self, offset: usize) {
        self.vim.memory.desired_column = None;
        self.move_cursor_or_head(offset);
    }

    /// 大文字小文字の扱い（`:set ic scs`）。smartcase を使わない検索（`*` から）なら外す
    pub(super) fn case_options(&self, smart_case: SmartCase) -> CaseOptions {
        self.vim.memory.case.applying(smart_case)
    }

    /// `from` の次の位置から（後方なら前の位置から）探す。
    ///
    /// 今は検索のたびにテキスト全体を写す（`regex` は連続した文字列を探すため）。
    pub(super) fn find(
        &mut self,
        pattern: &str,
        smart_case: SmartCase,
        from: usize,
        direction: Direction,
        quiet: Quiet,
    ) -> Option<Range<usize>> {
        if pattern.is_empty() {
            return None;
        }
        let start = match direction {
            Direction::Forward => self.text.next(from).min(self.text.len()),
            Direction::Backward => from,
        };
        let line_end = self.text.line_range(self.text.line(from)).end;
        let Ok(query) = vim_query(pattern, None, self.case_options(smart_case)) else {
            if quiet == Quiet::No {
                self.notify(Notice::InvalidPattern(pattern.to_string()));
            }
            return None;
        };
        // Vim の行は最後の行も改行で終わる（`\n` は最後の行の行末にも当たる）。一致の終わりはテキストの中に丸める
        let mut text = self.text.substring(0..self.text.len());
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let len = self.text.len();
        let matches = query.regex().map(|regex| {
            let mut matches = vim_matches(regex, &text);
            for range in &mut matches {
                range.end = range.end.min(len);
            }
            matches
        });
        let found = matches.and_then(|matches| {
            let found = match direction {
                // 行末（改行の上）で始まる一致は、カーソルの行では 1 つ前の位置で始まるとみなす（Vim と同じ。
                // 行末の文字の上から `/\n` で次の行へ進む）
                Direction::Forward => matches.iter().find(|range| {
                    if range.start == line_end {
                        range.start > start
                    } else {
                        range.start >= start
                    }
                }),
                Direction::Backward => matches.iter().rev().find(|range| range.start < start),
            };
            let wrapped = match direction {
                Direction::Forward => matches.first(),
                Direction::Backward => matches.last(),
            };
            found.or(wrapped).cloned()
        });
        if found.is_none() && quiet == Quiet::No {
            self.notify(Notice::PatternNotFound(pattern.to_string()));
        }
        found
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
        vim_query(pattern, explicit, options)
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

    #[test]
    fn reversing_a_direction_twice_gives_it_back() {
        for direction in [Direction::Forward, Direction::Backward] {
            assert_ne!(reversed(direction), direction);
            assert_eq!(reversed(reversed(direction)), direction);
        }
    }
}
