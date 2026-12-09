//! オペレータを使わない小さな編集（`r` `~` `J` `gJ` `]<Space>` `[<Space>`）
//!
//! Visual モードの `r` `~` は `visual.rs`、矩形選択では `block.rs`。

use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::comments;
use crate::vim::ex::Joining;
use crate::vim::state::{Inserted, Operator};

use super::Step;

/// 行をつないだ文字列と、最後につないだ所（行頭からのバイト数。カーソルを置く）。
///
/// `Spaced` なら、つなぐ行の行頭の空白は消し、空白 1 つでつなぐ。ただし、つなぐ行かここまでつないだものが空、
/// 前の行が空白で終わる、次の行が `)` で始まるときは空白を入れない（前の行が空白だけなら、その前の行の終わりは
/// 見ない。Neovim の `do_join` の `endcurr1`）。
///
/// 前の行がコメントの中で終わるなら、つなぐ行の先頭のコメントの記号を消す（Neovim の既定の `formatoptions` の
/// `j`。`Spaced` なら記号の後ろの空白も）。
fn join(
    first: String,
    rest: impl IntoIterator<Item = String>,
    joining: Joining,
) -> (String, usize) {
    let mut previous_in_comment = comments::ends_in_comment(&first);
    let mut previous_end = first.chars().next_back();
    let mut result = first;
    let mut join_point = 0;
    for line in rest {
        let leader = if previous_in_comment {
            comments::leader_to_remove(&line, joining == Joining::Spaced)
        } else {
            0
        };
        previous_in_comment = comments::ends_in_comment(&line);
        let line = line.get(leader..).unwrap_or_default();
        if joining == Joining::Raw {
            join_point = result.len();
            result.push_str(line);
            continue;
        }
        let content = line.trim_start_matches([' ', '\t']);
        let needs_space = !content.is_empty()
            && !result.is_empty()
            && !matches!(previous_end, Some(' ' | '\t'))
            && !content.starts_with(')');
        previous_end = content.chars().next_back();
        join_point = result.len();
        if needs_space {
            result.push(' ');
        }
        result.push_str(content);
    }
    (result, join_point)
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `r{char}`: カーソルから回数分の文字を置き換える。行末を越えるなら何もせず失敗する（マクロが止まる。Neovim と
    /// 同じ）。置き換えた 1 文字（回数によらない）は最後に入力したもの（`".`）になる（Neovim の `set_last_insert` と同じ）
    pub(super) fn replace_chars(&mut self, replacement: char) {
        let count = self.take_count();
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let line_end = self.text.line_range(line).end;
        let mut end = cursor;
        for _ in 0..count {
            if end >= line_end {
                self.vim.failed = true;
                return;
            }
            end = self.text.next(end);
        }
        self.save_line_at(cursor);
        self.vim.memory.last_inserted = Some(Inserted {
            text: replacement.to_string(),
            ..Inserted::default()
        });
        if replacement == '\n' {
            // 改行に置き換えるときは、回数によらず 1 つだけ入れる。行を足したので、`U` で戻す行は忘れる
            // （Neovim は Insert モードの Enter で改行する）
            self.forget_line_undo();
            self.replace_and_move(cursor..end, "\n".to_string(), |after| {
                after.first_non_blank(line + 1)
            });
            return;
        }
        let content = replacement.to_string().repeat(count);
        let target = cursor + content.len() - replacement.len_utf8();
        self.replace_or_drop_redo(cursor..end, content);
        self.move_cursor(target);
    }

    /// `]<Space>` `[<Space>`: カーソルの行の下（Forward）/ 上に、回数分の空の行を足す。カーソルは同じ文字に残る
    /// （上に足したら、その分だけ後ろへずれる）。Neovim と同じく、上下に動くときの列は今の列から決め直す
    pub(super) fn add_blank_lines(&mut self, direction: Direction) {
        let count = self.take_count();
        let cursor = self.cursor();
        let line_range = self.text.line_range(self.text.line(cursor));
        let lines = "\n".repeat(count);
        let (at, target) = match direction {
            Direction::Forward => (line_range.end, cursor),
            Direction::Backward => (line_range.start, cursor + lines.len()),
        };
        self.replace(at..at, lines);
        self.move_cursor(target);
    }

    /// `~`: カーソルから回数分の文字の大文字・小文字を入れ替えて、右へ進む
    pub(super) fn toggle_case(&mut self, count: usize) {
        let cursor = self.cursor();
        let line_range = self.text.line_range(self.text.line(cursor));
        if line_range.is_empty() {
            return;
        }
        self.save_line_at(cursor);
        let end = (0..count).fold(cursor, |at, _| {
            if at < line_range.end {
                self.text.next(at)
            } else {
                at
            }
        });
        let toggled = Operator::ToggleCase.convert_case(&self.text.substring(cursor..end));
        let next = cursor + toggled.len();
        let target = self.after(cursor..end, &toggled, |after| after.clamp_normal(next));
        self.replace_or_drop_redo(cursor..end, toggled);
        self.move_cursor(target);
    }

    /// `J` `gJ`: `from_line`（なければカーソルの行）から `count` 行を 1 行につなげる（[`join`]）。
    /// つなぐ行がなければ（最後の行）何もせず `false`。カーソルは最後につないだ所（Insert モードの `Ctrl-O` の
    /// コマンドなら、行末の後ろにも置く。Neovim と同じ）
    pub(super) fn join_lines(
        &mut self,
        count: usize,
        from_line: Option<usize>,
        joining: Joining,
    ) -> bool {
        let first = from_line.unwrap_or_else(|| self.text.line(self.cursor()));
        let last = (first + count - 1).min(self.text.last_line());
        if last <= first {
            return false;
        }
        let (result, join_point) = join(
            self.text.line_text(first),
            (first + 1..=last).map(|line| self.text.line_text(line)),
            joining,
        );
        let start = self.text.line_range(first).start;
        let range = start..self.text.line_range(last).end;
        let past_end = self.vim.one_command.is_some();
        self.replace_and_move(range, result, |after| {
            if past_end {
                start + join_point
            } else {
                after.clamp_normal(start + join_point)
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn join_all(lines: &[&str]) -> (String, usize) {
        join(
            lines[0].to_string(),
            lines[1..].iter().map(ToString::to_string),
            Joining::Spaced,
        )
    }

    #[test]
    fn join_puts_one_space_between_lines_and_drops_leading_blanks() {
        assert_eq!(join_all(&["a", "  b", "\tc"]), ("a b c".to_string(), 3));
    }

    #[test]
    fn join_adds_no_space_around_empty_lines_trailing_blanks_or_closing_parens() {
        assert_eq!(join_all(&["f(x", ")"]), ("f(x)".to_string(), 3));
        assert_eq!(join_all(&["a ", "b"]), ("a b".to_string(), 2));
        assert_eq!(join_all(&["", "b"]), ("b".to_string(), 0));
        assert_eq!(join_all(&["a", "   "]), ("a".to_string(), 1));
    }

    /// 空白だけの行をはさむと、その前の行が空白で終わっていても空白を入れる（Neovim と同じ）
    #[test]
    fn join_looks_only_at_the_line_just_before() {
        assert_eq!(join_all(&["a ", "", "b"]), ("a  b".to_string(), 2));
        assert_eq!(join_all(&[" ", " ", ","]), ("  ,".to_string(), 1));
        assert_eq!(join_all(&["a", " ", ")b"]), ("a)b".to_string(), 1));
    }

    #[test]
    fn raw_joining_keeps_the_lines_as_they_are() {
        let joined = join(
            "a ".to_string(),
            ["  b".to_string(), ")".to_string()],
            Joining::Raw,
        );
        assert_eq!(joined, ("a   b)".to_string(), 5));
    }

    proptest! {
        /// つないだ行は、元の行の中身（行頭の空白を除く）を順に並べ、間に空白を高々 1 つずつ入れたもの
        #[test]
        fn join_keeps_the_contents_in_order(lines in prop::collection::vec("[ a-z)]{0,6}", 1..6)) {
            let (joined, join_point) = join(
                lines[0].clone(),
                lines[1..].iter().cloned(),
                Joining::Spaced,
            );
            let contents: Vec<&str> = lines[1..]
                .iter()
                .map(|line| line.trim_start_matches([' ', '\t']))
                .collect();
            let minimum = lines[0].len() + contents.iter().map(|c| c.len()).sum::<usize>();
            prop_assert!(joined.len() >= minimum);
            prop_assert!(joined.len() <= minimum + contents.len());
            prop_assert!(joined.starts_with(&lines[0]));
            prop_assert!(join_point <= joined.len());
            prop_assert_eq!(joined.replace(' ', ""), lines.concat().replace(' ', ""));
        }
    }
}
