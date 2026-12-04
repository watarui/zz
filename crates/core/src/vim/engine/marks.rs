//! 印（`m{a-z}` で付け、`'a` `` `a `` で飛ぶ。`:marks` で一覧）
//!
//! 印は行番号と行頭からのバイト数で覚える（テキストを編集しても動かさない）。
//! 飛ぶ移動（`G` `gg` `%` `{` `}` 検索 `:10` 印へ）の前の位置は印 `'` に覚え、`''`（またはバッククォートを 2 つ）で
//! 戻る（Vim と同じ）。

use crate::text::TextSource;
use crate::vim::command::Notice;
use crate::vim::state::{Mark, MarkJump};

use super::Step;
use super::motion::Motion;

/// 飛ぶ前の位置の印の名前
const CONTEXT_MARK: char = '\'';

/// 最後に Insert モードを抜けた位置の印の名前（`gi` で戻る）
const INSERT_MARK: char = '^';

/// バッククォートの印は `'` と同じ印（どちらで戻っても同じ位置）
const fn context_mark(name: char) -> char {
    if name == '`' { CONTEXT_MARK } else { name }
}

/// 行の `column` バイト目に一番近い、それより前の文字の頭。行が短くなっていれば行末
fn char_start_at_or_before(content: &str, column: usize) -> usize {
    let mut column = column.min(content.len());
    while !content.is_char_boundary(column) {
        column -= 1;
    }
    column
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `m{char}`: カーソルの位置に印を付ける（`a`〜`z` と、飛ぶ前の位置の `'` `` ` ``）
    pub(super) fn set_mark(&mut self, name: char) {
        let name = context_mark(name);
        if !(name.is_ascii_lowercase() || name == CONTEXT_MARK) {
            return;
        }
        let cursor = self.cursor();
        self.put_mark(name, cursor);
    }

    fn put_mark(&mut self, name: char, at: usize) {
        let line = self.text.line(at);
        let column = at - self.text.line_range(line).start;
        self.vim.memory.marks.insert(name, Mark { line, column });
    }

    /// Insert モードを抜けた位置を覚える（`gi` でそこから入力を始める）
    pub(super) fn remember_insert(&mut self, at: usize) {
        self.put_mark(INSERT_MARK, at);
    }

    /// 最後に Insert モードを抜けた位置（行が短くなっていれば行末）
    pub(super) fn last_insert_position(&self) -> Option<usize> {
        self.mark_position(INSERT_MARK, MarkJump::Exact)
    }

    /// 飛ぶ移動の前の位置を覚える（`''` で戻る）
    pub(super) fn remember_jump(&mut self, from: usize) {
        self.put_mark(CONTEXT_MARK, from);
    }

    /// `'a` `` `a ``。印がなければ知らせる（E20）。オペレータのあとならその範囲に当てる
    /// （`d'a` は行単位、`` d`a `` は文字単位。Vim と同じ）
    pub(super) fn jump_to_mark(&mut self, mark: char, jump: MarkJump) {
        let mark = context_mark(mark);
        if self.mark_position(mark, jump).is_none() {
            self.notify(Notice::MarkNotSet);
            self.clear_pending();
            return;
        }
        self.apply_motion(Motion::Mark { name: mark, jump }, None);
    }

    /// 印の位置。`'a` はその行の最初の空白でない文字、`` `a `` は付けた位置（行が短くなっていれば行末）
    pub(super) fn mark_position(&self, mark: char, jump: MarkJump) -> Option<usize> {
        let Mark { line, column } = self.vim.memory.marks.get(&mark).copied()?;
        let line = line.min(self.text.last_line());
        Some(match jump {
            MarkJump::Line => self.text.first_non_blank(line),
            MarkJump::Exact => {
                let content = self.text.line_text(line);
                self.text.line_range(line).start + char_start_at_or_before(&content, column)
            }
        })
    }

    /// `:marks`: テキストの中にある印を、行番号（1 始まり）と行の中身を添えて知らせる
    pub(super) fn list_marks(&mut self) {
        let last = self.text.last_line();
        let marks = self
            .vim
            .memory
            .marks
            .iter()
            .filter(|(_, mark)| mark.line <= last)
            .map(|(name, mark)| {
                let text = self.text.line_text(mark.line).trim().to_string();
                (*name, mark.line + 1, mark.column, text)
            })
            .collect();
        self.notify(Notice::Marks(marks));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn mark_column_moves_back_to_the_start_of_a_character() {
        // 「あ」は 3 バイト
        assert_eq!(char_start_at_or_before("aあb", 2), 1);
        assert_eq!(char_start_at_or_before("aあb", 4), 4);
        assert_eq!(char_start_at_or_before("ab", 10), 2);
    }

    proptest! {
        /// 返す位置は文字の頭で、元の位置と行末を越えない
        #[test]
        fn mark_column_is_a_char_boundary_not_after_the_column(
            content in "[aあ😀]{0,8}",
            column in 0usize..40,
        ) {
            let at = char_start_at_or_before(&content, column);
            prop_assert!(content.is_char_boundary(at));
            prop_assert!(at <= column.min(content.len()));
        }
    }
}
