//! キーの割り当ての表で、モーションでもオペレータでもないコマンド（[`KeyCommand`]）に当たったキーを実行する
//!
//! 表が決めるのは「どのキーか」だけで、実行のあとの片付け（打ちかけのキーを捨てる）の規則はここに残す。
//! ほとんどのコマンドは実行のあとに打ちかけを捨てる。

use crate::text::TextSource;
use crate::vim::command::{Command, Overwrite, ScreenPosition};
use crate::vim::keymap::{InsertAt, KeyCommand, tab_requests};
use crate::vim::state::{OnLeave, RepeatPlace};

use super::Step;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 表のコマンドを実行し、打ちかけのキーを捨てる
    pub(super) fn run_command(&mut self, command: KeyCommand) {
        match command {
            KeyCommand::Insert(at) => self.insert_at(at),
            KeyCommand::Reselect => self.reselect_visual(),
            KeyCommand::Join(joining) => {
                if let Some(visual) = self.vim.mode.visual() {
                    self.join_visual(visual, joining);
                } else {
                    let count = self.take_count().max(2);
                    self.join_lines(count, None, joining);
                }
            }
            KeyCommand::Tab(direction) => {
                let count = self.vim.pending.count;
                let requests = tab_requests(direction, count);
                self.out.extend(requests.into_iter().map(Command::Tabs));
            }
            KeyCommand::OpenFindBar => self.out.push(Command::OpenFindBar),
            KeyCommand::ScrollCursorTo(position) => self.scroll_cursor_to(position),
            KeyCommand::SaveAndClose => self
                .out
                .extend([Command::Write(Overwrite::Guarded), Command::Close]),
            KeyCommand::CloseWithoutSaving => self.out.push(Command::Close),
            // Neovim は先に行頭へ動いてから、打ちかけを捨てる
            KeyCommand::LineStartOnly => {
                let line_start = self.text.line_range(self.text.line(self.cursor())).start;
                self.clear_pending();
                self.vim.memory.desired_column = None;
                self.move_cursor_or_head(line_start);
            }
        }
        self.clear_pending();
    }

    /// 入力を始める。回数があれば、抜けるときに入力した文字列をその回数にする（`80i-<Esc>`。Vim と同じ）
    fn insert_at(&mut self, at: InsertAt) {
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let line_range = self.text.line_range(line);
        let at = match at {
            InsertAt::Cursor => cursor,
            InsertAt::After if line_range.is_empty() => cursor,
            InsertAt::After => self.text.next(cursor),
            // 空白だけの行では、最後の空白の後ろに入る（Vim の既定。`cpoptions` の `H` がないとき）
            InsertAt::FirstNonBlank => self.text.indent_end(line),
            InsertAt::LineEnd => line_range.end,
            InsertAt::LineStart => line_range.start,
            InsertAt::LastInsert => self.last_insert_position().unwrap_or(cursor),
        };
        let count = self.take_count();
        self.clear_pending();
        self.enter_insert(at, OnLeave::Nothing);
        self.repeat_insert_on_leave(at, count, RepeatPlace::Inline);
    }

    /// `zt` `zz` `zb`: カーソルの行を画面の上・真ん中・下へ（回数があれば、その行へ動いてから。列は保つ）
    fn scroll_cursor_to(&mut self, position: ScreenPosition) {
        if let Some(number) = self.vim.pending.count {
            let from = self.cursor();
            let column = self.kept_column(from);
            let line = number.saturating_sub(1).min(self.text.last_line());
            let target = self.text.display_offset(line, column, self.tab_width());
            self.vim.memory.desired_column = Some(column);
            self.move_cursor_or_head(target);
        }
        self.out.push(Command::ScrollCursorTo(position));
    }
}
