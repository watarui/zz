//! キーの割り当ての表で、モーションでもオペレータでもないコマンド（[`KeyCommand`]）に当たったキーを実行する
//!
//! 表が決めるのは「どのキーか」だけで、実行のあとの片付け（打ちかけのキーを捨てる）の規則はここに残す。
//! ほとんどのコマンドは実行のあとに打ちかけを捨てる。捨てないのは、次のキーを待つ `q` と、モーションとして
//! 動く `;` `,`（片付けはモーションの側がする）。

use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::{Command, Notice, Overwrite, ScreenPosition};
use crate::vim::keymap::{InsertAt, KeyCommand, Motion, PutSide, Sign, tab_requests};
use crate::vim::state::{OnLeave, RepeatPlace};

use super::Step;
use super::register::PutOver;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 表のコマンドを実行し、打ちかけのキーを捨てる
    pub(super) fn run_command(&mut self, command: KeyCommand) {
        match command {
            // 次のキー（記録先のレジスタ）を待つので、打ちかけを残す
            KeyCommand::Macro => return self.macro_q(),
            KeyCommand::RepeatFind { reversed } => return self.repeat_find(reversed),
            KeyCommand::PlayRecorded => self.play_recorded(),
            KeyCommand::Insert(at) => self.insert_at(at),
            KeyCommand::ReplaceMode => {
                let count = self.take_count();
                self.enter_replace(count);
            }
            KeyCommand::OpenLine(direction) => {
                let count = self.take_count();
                self.open_line(direction, count);
            }
            KeyCommand::Visual(kind) => self.switch_visual(kind),
            KeyCommand::SwapVisualEnds => self.swap_visual_ends(),
            KeyCommand::Reselect => self.reselect_visual(),
            KeyCommand::VisualLines { operator, block } => {
                if let Some(visual) = self.vim.mode.visual() {
                    self.apply_to_visual_lines(operator, block, visual);
                }
            }
            // `x` `X` は `dl` `dh` と同じ（空の行でも、消すものはないが上下に動くときに保つ列を忘れ、`.` で
            // 繰り返せる。Neovim と同じ）。Visual の `x` は選択を消す
            KeyCommand::Operate(operator, motion) => {
                if self.vim.mode.visual().is_some() {
                    self.apply_visual_operator(operator);
                } else {
                    self.apply_motion(motion, Some(operator));
                }
            }
            KeyCommand::OperateLines(operator) => self.apply_to_lines(operator),
            KeyCommand::ToggleCaseChar => {
                let count = self.take_count();
                self.toggle_case(count);
            }
            KeyCommand::Join(joining) => {
                if let Some(visual) = self.vim.mode.visual() {
                    self.join_visual(visual, joining);
                } else {
                    let count = self.take_count().max(2);
                    self.join_lines(count, None, joining);
                }
            }
            // 直前の置換をこの行に繰り返す（Neovim と同じく `:&&`。フラグも引き継ぐ）。`:s` と同じく `.` では繰り返さない
            KeyCommand::RepeatSubstitute => {
                let line = self.text.line(self.cursor());
                self.clear_pending();
                self.repeat_substitute(line..line + 1, true);
                self.vim.memory.recording = None;
            }
            KeyCommand::Put(side) => {
                if let Some(visual) = self.vim.mode.visual() {
                    self.put_over_visual(visual, PutOver::of(side));
                } else {
                    let count = self.take_count();
                    self.put(side == PutSide::After, count);
                }
            }
            KeyCommand::Increment { sign, progressive } => match self.vim.mode.visual() {
                Some(visual) => self.increment_visual(visual, sign == Sign::Add, progressive),
                None => self.increment(sign == Sign::Add),
            },
            KeyCommand::Undo => self.history(Command::Undo),
            KeyCommand::Redo => self.history(Command::Redo),
            KeyCommand::SearchAgain { .. }
            | KeyCommand::SearchWord(_)
            | KeyCommand::SearchWordPart(_)
            | KeyCommand::SearchSelection(_)
            | KeyCommand::SelectMatch(_) => self.run_search_command(command),
            // オペレータのあと（`d/foo` `c?bar`）なら、確定したら見つけた所までに当てる。検索は回数分探す（`3/foo`）
            KeyCommand::CommandLine(prompt) => {
                let operator = self.vim.pending.operator.map(|(operator, _)| operator);
                self.open_command_line(prompt, operator);
            }
            KeyCommand::OpenFindBar => self.out.push(Command::OpenFindBar),
            KeyCommand::ScrollPage { half, direction } => self.scroll_page(half, direction),
            KeyCommand::ScrollView(direction) => {
                self.scroll_view(direction == Direction::Forward);
            }
            KeyCommand::ScrollCursorTo(position) => self.scroll_cursor_to(position),
            KeyCommand::Tab(tab) => {
                let count = self.vim.pending.count;
                let requests = tab_requests(tab, count);
                self.out.extend(requests.into_iter().map(Command::Tabs));
            }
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
            KeyCommand::BlankLines(direction) => self.add_blank_lines(direction),
            KeyCommand::CharacterCode | KeyCommand::CharacterBytes => self.show_character(command),
        }
        self.clear_pending();
    }

    /// 元に戻す・やり直すを回数分頼む
    fn history(&mut self, step: Command) {
        let count = self.take_count();
        self.out.extend(std::iter::repeat_n(step, count));
    }

    /// 検索のコマンド（`n` `N` `*` `#` `g*` `g#` `gn` `gN`）。ほかのコマンドでは何もしない
    fn run_search_command(&mut self, command: KeyCommand) {
        match command {
            KeyCommand::SearchAgain { reversed } => self.search_again(reversed),
            KeyCommand::SearchWord(direction) => self.search_word_under_cursor(direction, true),
            KeyCommand::SearchWordPart(direction) => {
                self.search_word_under_cursor(direction, false);
            }
            KeyCommand::SearchSelection(direction) => self.search_selection(direction),
            KeyCommand::SelectMatch(direction) => self.select_match(direction),
            _ => {}
        }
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

    /// `;` `,`（`reversed`）: 直前の `f` `F` `t` `T` を繰り返す。覚えがなければ打ちかけを捨てる
    fn repeat_find(&mut self, reversed: bool) {
        let Some((find, target)) = self.vim.memory.last_find else {
            self.clear_pending();
            return;
        };
        let find = if reversed { find.reversed() } else { find };
        self.apply_motion(
            Motion::FindChar {
                find,
                target,
                repeated: true,
            },
            None,
        );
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

    /// `ga` `g8`: カーソルの見た目の 1 文字（合成する文字も含める。空の行なら空）を調べて知らせる
    fn show_character(&mut self, command: KeyCommand) {
        let cursor = self.cursor();
        let character = if cursor < self.text.line_range(self.text.line(cursor)).end {
            self.text.substring(cursor..self.text.next(cursor))
        } else {
            String::new()
        };
        self.notify(if command == KeyCommand::CharacterBytes {
            Notice::CharacterBytes(character)
        } else {
            Notice::CharacterCode(character)
        });
    }
}
