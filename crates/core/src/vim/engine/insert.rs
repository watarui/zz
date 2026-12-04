//! Insert モードに入る・抜ける
//!
//! Insert モードの文字の入力そのものはエディタコンポーネントに任せる（キーを素通しする）。
//! ここで受けるのは `Esc` と、`jk` のように 2 文字を続けて打って抜ける処理だけ。

use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::Command;
use crate::vim::input::{Key, KeyInput};
use crate::vim::state::{BlockInsert, Insert, Mode};

use super::Step;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Insert モードのキー。エディタコンポーネントに任せるなら false
    pub(super) fn insert_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let cursor = self.view.selection.start;
        if key == Key::Escape {
            self.leave_insert(cursor);
            self.exit_insert(cursor);
            return true;
        }
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return false;
        };
        let (Key::Char(ch), false) = (key, control) else {
            insert.pending_escape = None;
            return false;
        };
        let settings = &self.vim.settings;
        let completes = insert.pending_escape.is_some_and(|(first, at)| {
            input.at.0.saturating_sub(at.0) <= settings.escape_timeout_ms
                && settings
                    .escape_sequences
                    .iter()
                    .any(|sequence| sequence.first() == first && sequence.second() == ch)
        });
        if let Some((first, _)) = insert.pending_escape
            && completes
        {
            // 直前に入力した 1 文字目を消して Normal モードへ
            let previous = self.text.previous(cursor);
            if self.text.char_at(previous) == Some(first) {
                let block = insert.block.is_some();
                self.leave_insert(previous);
                if block {
                    // 矩形の挿入をほかの行にも入れた（エディタのカーソルが動いた）ので、打った文字の後ろに戻す。
                    // ほかの行は下にあるので、この行の位置は変わっていない
                    self.move_cursor(cursor);
                }
                self.vim.mode = Mode::Normal;
                self.vim.memory.desired_column = None;
                self.out.push(Command::EraseTypedEscape);
                return true;
            }
        }
        let starts_sequence = settings
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch);
        if let Mode::Insert(insert) = &mut self.vim.mode {
            insert.pending_escape = starts_sequence.then_some((ch, input.at));
        }
        false
    }

    /// `offset` から入力を始める。`block` は矩形選択の `I` `A` `c` で、抜けるときにほかの行にも入れる指定
    pub(super) fn enter_insert(&mut self, offset: usize, block: Option<BlockInsert>) {
        self.vim.mode = Mode::Insert(Insert {
            pending_escape: None,
            block,
        });
        self.vim.memory.desired_column = None;
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start = Some(offset);
        }
        self.move_cursor(offset);
    }

    /// `o`（`Forward`）`O`（`Backward`）: カーソルの行の下 / 上に、同じ字下げの行を足して入力を始める
    pub(super) fn open_line(&mut self, direction: Direction) {
        let line = self.text.line(self.cursor());
        let line_range = self.text.line_range(line);
        let indent = self.text.indentation(line);
        match direction {
            Direction::Forward => {
                let at = line_range.end + 1 + indent.len();
                self.replace(line_range.end..line_range.end, format!("\n{indent}"));
                self.enter_insert(at, None);
            }
            Direction::Backward => {
                let at = line_range.start + indent.len();
                self.replace(line_range.start..line_range.start, format!("{indent}\n"));
                self.enter_insert(at, None);
            }
        }
    }

    /// Insert モードを抜ける前に、入力した文字列を記録し、矩形選択の挿入をほかの行にも入れる
    fn leave_insert(&mut self, end: usize) {
        self.record_inserted_text(end);
        self.replicate_block_insert(end);
    }

    /// Normal モードに戻り、カーソルを 1 文字左へ（行頭ならそのまま）
    fn exit_insert(&mut self, offset: usize) {
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let target = self.text.cursor_leaving_insert(offset);
        self.move_cursor(target);
    }
}
