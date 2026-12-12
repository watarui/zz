//! 行をまとめて書き換える Ex コマンド（`:m` `:t` `:sort` `:g` `:retab`）
//!
//! どれも新しい行の並びを作り、[`Step::replace_lines`] で 1 つの置き換えにする。

use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::config::TabWidth;
use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::effect::Notice;
use crate::vim::ex::{Matching, SortOptions};
use crate::vim::state::Mode;

use super::Step;
use super::operator::Landing;
use super::search::vim_query;
use crate::vim::state::{Removal, Taken};

/// `:sort n`: 行の中の最初の数
fn first_number(line: &str) -> Option<f64> {
    static NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"-?\d+(\.\d+)?").ok());
    NUMBER
        .as_ref()?
        .find(line)
        .and_then(|found| found.as_str().parse().ok())
}

/// `:sort` で並べ替えた行
fn sorted(mut lines: Vec<String>, options: SortOptions) -> Vec<String> {
    let key = |line: &str| {
        if options.ignore_case {
            line.to_lowercase()
        } else {
            line.to_string()
        }
    };
    if options.numeric {
        // 数のない行は一番前（安定ソートなので、同じ値の行は元の順）
        lines.sort_by(|a, b| {
            let (a, b) = (first_number(a), first_number(b));
            a.unwrap_or(f64::NEG_INFINITY)
                .total_cmp(&b.unwrap_or(f64::NEG_INFINITY))
        });
    } else {
        lines.sort_by_key(|line| key(line));
    }
    if options.reverse {
        lines.reverse();
    }
    if options.unique {
        let mut seen = HashSet::new();
        lines.retain(|line| {
            let identity = if options.numeric {
                first_number(line).map_or_else(|| "nan".to_string(), |n| n.to_string())
            } else {
                key(line)
            };
            seen.insert(identity)
        });
    }
    lines
}

/// タブを `width` ごとの位置までの空白に直す（列は文字の数で数える）
fn expand_tabs(line: &str, width: TabWidth) -> String {
    let width = width.get();
    let mut result = String::with_capacity(line.len());
    let mut column = 0;
    for ch in line.chars() {
        if ch == '\t' {
            let spaces = width - column % width;
            result.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            result.push(ch);
            column += 1;
        }
    }
    result
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    fn line_contents(&self, lines: Range<usize>) -> Vec<String> {
        lines.map(|line| self.text.line_text(line)).collect()
    }

    /// 行 `lines`（空でない）の中身を、間の改行でつないだもの（最後の行の改行は含まない）。行ごとに写さずに、
    /// テキストから 1 回で写す
    fn joined_lines(&self, lines: Range<usize>) -> String {
        let start = self.text.line_range(lines.start).start;
        let end = self.text.line_range(lines.end - 1).end;
        self.text.substring(start..end)
    }

    /// 行をまとめて置き換え、`cursor_line` 行の `landing` にカーソルを置く（`saved` は元に戻す段が保存する行）
    fn replace_lines(
        &mut self,
        lines: Range<usize>,
        new_lines: &[String],
        saved: SavedLines,
        cursor_line: usize,
        landing: Landing,
    ) {
        self.vim.mode = Mode::Normal;
        let last = lines.end - 1;
        let start = self.text.line_range_with_newline(lines.start).start;
        let end = self.text.line_range_with_newline(last).end;
        // 範囲の最後の行のあとに改行があるか（最終行でなければある）
        let ends_with_newline = end > self.text.line_range(last).end;
        let mut replacement = new_lines.join("\n");
        if ends_with_newline && !new_lines.is_empty() {
            replacement.push('\n');
        }
        // すべて消して最後の行に改行がなければ、前の行の改行を消す
        let range = if new_lines.is_empty() && !ends_with_newline && start > 0 {
            start - 1..end
        } else {
            start..end
        };
        self.remove_cursor_moves();
        let ended_with_newline = self.text.ends_with_newline();
        self.replace_changed_and_move(range, replacement, saved, |after| {
            landing.on(
                after,
                cursor_line.min(after.last_line_for_cursor(ended_with_newline)),
            )
        });
    }

    /// `:m`。`to` は移した先の上にある行の数。カーソルは移した最後の行の、保っていた列へ（Neovim と同じ）。
    ///
    /// 動かす行と飛び越える行を入れ替えた、1 つの置き換えにする。飛び越える行は多い（`:g/x/m0` では、印の行ごとに
    /// 先頭までの全部の行）ので、行ごとに写さず、テキストからまとめて写す
    pub(super) fn move_lines(&mut self, lines: Range<usize>, to: usize) {
        // `:m` `:t` `:retab` `:d` のあとは `U` で戻さない（Neovim と同じ）
        self.forget_line_undo();
        let landing = self.kept_landing(self.cursor());
        // 同じ中身の行どうしを入れ替えて何も変わらなくても、動かしたなら Neovim は段を作り、やり直せる段を捨てる
        // （動かない `:m` は段を作らない）
        let goes_elsewhere = to < lines.start || to > lines.end;
        let (region, first, second, cursor_line) = if to <= lines.start {
            let count = lines.len();
            (
                to..lines.end,
                lines.clone(),
                to..lines.start,
                to + count - 1,
            )
        } else {
            (lines.start..to, lines.end..to, lines.clone(), to - 1)
        };
        // 動かない `:m` では、片方が空の範囲になる（空の範囲を読んで改行でつなぐと、空の行が 1 つ増える）
        let mut new_lines = String::new();
        let parts = [first, second].into_iter().filter(|part| !part.is_empty());
        for (index, part) in parts.enumerate() {
            if index > 0 {
                new_lines.push('\n');
            }
            new_lines.push_str(&self.joined_lines(part));
        }
        if goes_elsewhere && new_lines == self.joined_lines(region.clone()) {
            self.drop_redo();
        }
        self.replace_lines(
            region,
            std::slice::from_ref(&new_lines),
            SavedLines::Changed,
            cursor_line,
            landing,
        );
    }

    /// `:t` `:co`。カーソルは写した最後の行の、保っていた列へ（Neovim と同じ）
    pub(super) fn copy_lines(&mut self, lines: Range<usize>, to: usize) {
        self.forget_line_undo();
        let landing = self.kept_landing(self.cursor());
        let copied = self.line_contents(lines);
        let count = copied.len();
        if to == 0 {
            let mut new_lines = copied;
            new_lines.extend(self.line_contents(0..1));
            self.replace_lines(0..1, &new_lines, SavedLines::Changed, count - 1, landing);
        } else {
            let mut new_lines = self.line_contents(to - 1..to);
            new_lines.extend(copied);
            self.replace_lines(
                to - 1..to,
                &new_lines,
                SavedLines::Changed,
                to - 1 + count,
                landing,
            );
        }
    }

    /// `:retab`。タブを、次のタブの位置までの空白に直す（`width` を書いたら、先に字下げの幅を変える）
    pub(super) fn retab(&mut self, lines: Range<usize>, width: Option<TabWidth>) {
        if let Some(width) = width {
            self.set_tab_width(width);
        }
        self.forget_line_undo();
        let width = self.vim.settings.shift_width;
        let contents = self.line_contents(lines.clone());
        let expanded: Vec<String> = contents
            .iter()
            .map(|line| expand_tabs(line, width))
            .collect();
        if expanded != contents {
            let cursor = self
                .text
                .line(self.cursor())
                .clamp(lines.start, lines.end - 1);
            self.replace_lines(
                lines,
                &expanded,
                SavedLines::Changed,
                cursor,
                Landing::FirstNonBlank,
            );
        }
    }

    /// `:sort`
    pub(super) fn sort_lines(&mut self, lines: Range<usize>, options: SortOptions) {
        let sorted = sorted(self.line_contents(lines.clone()), options);
        // Neovim の `:sort` は範囲の全部を保存する（並びの変わらない頭の行も）
        self.replace_lines(
            lines.clone(),
            &sorted,
            SavedLines::Range,
            lines.start,
            Landing::FirstNonBlank,
        );
    }

    /// `:g/pattern/d` `:v/pattern/d`（空のパターンは直前の検索のパターン）
    pub(super) fn delete_matching_lines(
        &mut self,
        lines: Range<usize>,
        pattern: &str,
        delete: Matching,
    ) {
        let Some((pattern, smart_case)) = self.ex_pattern(pattern) else {
            return;
        };
        let pattern = pattern.as_str();
        let Ok(query) = vim_query(pattern, None, self.case_options(smart_case)) else {
            self.notify(Notice::InvalidPattern(pattern.into()));
            return;
        };
        let contents = self.line_contents(lines.clone());
        let total = contents.len();
        let mut kept: Vec<String> = Vec::new();
        // カーソルは最後に消した行の位置（そこへ詰まった次の行。Vim と同じ）
        let mut cursor_line = lines.start;
        let mut deleted = Vec::new();
        for (line, content) in lines.clone().zip(contents) {
            let matched = query.regex().is_some_and(|regex| regex.is_match(&content));
            if matched == (delete == Matching::Matching) {
                cursor_line = lines.start + kept.len();
                deleted.push(line);
            } else {
                kept.push(content);
            }
        }
        if deleted.is_empty() {
            self.notify(Notice::PatternNotFound(pattern.into()));
            return;
        }
        // Vim が数える行を全部消すとき、最後の行が空なら、その行は残す（Neovim は行ごとに `:d` を当て、空の 1 行
        // だけになったバッファの `:d` は何もしない。レジスタには入る）
        let last_line = self.text.last_line();
        let keeps_last = kept.is_empty()
            && lines.start == 0
            && lines.end > last_line
            && self.text.line_range(last_line).is_empty();
        if keeps_last {
            kept.push(String::new());
            cursor_line = 0;
            // 空の 1 行だけのテキストなら、何も変えない
            if last_line == 0 {
                let register = self.linewise_register(0, 0);
                let from = self.lines_span(0, 0);
                self.store_register(register, Taken::Delete(Removal::LINES), vec![from]);
                self.vim.mode = Mode::Normal;
                self.move_cursor(0);
                return;
            }
        }
        self.forget_line_undo();
        let from = self.ex_cursor();
        let cursor_deleted = deleted.contains(&self.text.line(from));
        // 元に戻す段が覚えるカーソルは、最初に消した行の保ちたい列（Neovim は行ごとの `:d` の前にそこへ動く）
        if let Some(&first) = deleted.first() {
            let kept = self.kept_landing(self.cursor()).on(&self.text, first);
            self.change_from(kept);
        }
        // 行ごとの `:d` と同じく、消した行を順に番号のレジスタへ入れる（名前のないレジスタには最後に消した行が
        // 残る。Vim と同じ）
        for line in deleted {
            let register = self.linewise_register(line, line);
            let from = self.lines_span(line, line);
            self.store_register(register, Taken::Delete(Removal::LINES), vec![from]);
        }
        let since = self.out.len();
        self.replace_lines(
            lines,
            &kept,
            SavedLines::Changed,
            cursor_line,
            Landing::FirstNonBlank,
        );
        // `:g` は始める前の位置を飛ぶ前の位置として覚える（その行を消したなら、`:d` と同じくジャンプリストにだけ）
        if cursor_deleted {
            self.record_jumps(&[from]);
        } else {
            self.settle_jumps(&[from], since);
        }
        self.notify(Notice::FewerLines(total - kept.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// `:sort` に付けるのと同じ文字で指定する（`!` `n` `u` `i`）
    fn options(flags: &str) -> SortOptions {
        SortOptions {
            reverse: flags.contains('!'),
            numeric: flags.contains('n'),
            unique: flags.contains('u'),
            ignore_case: flags.contains('i'),
        }
    }

    fn strings(lines: &[&str]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn first_number_finds_signed_and_decimal_numbers() {
        assert_eq!(first_number("x-1.5y 3"), Some(-1.5));
        assert_eq!(first_number("item 42"), Some(42.0));
        assert_eq!(first_number("none"), None);
    }

    #[test]
    fn numeric_sort_puts_lines_without_numbers_first() {
        let lines = strings(&["b10", "x", "a2", "c-1"]);
        assert_eq!(
            sorted(lines, options("n")),
            strings(&["x", "c-1", "a2", "b10"])
        );
    }

    #[test]
    fn unique_ignoring_case_keeps_the_first_of_equal_lines() {
        let lines = strings(&["B", "a", "b", "A"]);
        assert_eq!(sorted(lines, options("ui")), strings(&["a", "B"]));
    }

    #[test]
    fn expand_tabs_fills_to_the_next_tab_stop() {
        let four = TabWidth::DEFAULT;
        assert_eq!(expand_tabs("\ta", four), "    a");
        assert_eq!(expand_tabs("ab\tc", four), "ab  c");
        assert_eq!(expand_tabs("あ\tc", four), "あ   c");
        // 続くタブは、前のタブで進んだ列から数える
        assert_eq!(expand_tabs("a\t\tb", four), "a       b");
    }

    proptest! {
        /// 逆順でなければ、重ねて並べ替えても変わらない
        #[test]
        fn sorting_is_idempotent(
            lines in prop::collection::vec("[a-cA-C0-9 -]{0,4}", 0..8),
            flags in "[nui]{0,3}",
        ) {
            let options = options(&flags);
            let once = sorted(lines, options);
            prop_assert_eq!(sorted(once.clone(), options), once);
        }

        /// 重複を除かなければ、並べ替えは行を入れ替えるだけ
        #[test]
        fn sorting_without_unique_keeps_every_line(
            lines in prop::collection::vec("[a-cA-C0-9 -]{0,4}", 0..8),
            flags in "[!ni]{0,3}",
        ) {
            let mut result = sorted(lines.clone(), options(&flags));
            let mut original = lines;
            result.sort();
            original.sort();
            prop_assert_eq!(result, original);
        }

        /// タブを直した行にはタブが残らず、タブ以外の文字は順に残る
        #[test]
        fn expanded_lines_have_no_tabs(line in "[\ta-cあ ]{0,12}", width in 1usize..=16) {
            let expanded = expand_tabs(&line, TabWidth::new(width).unwrap());
            prop_assert!(!expanded.contains('\t'));
            prop_assert_eq!(expanded.replace(' ', ""), line.replace(['\t', ' '], ""));
        }
    }
}
