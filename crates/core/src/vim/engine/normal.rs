//! Normal / Visual モードのキーの振り分けと、Normal モードのコマンド
//!
//! 回数・次のキーを待つ前置き（`g` `r` `f` `m` `'` `i` `a` `]` `[`）・オペレータの組み立てをここで受け、
//! 動きそのものは機能ごとのファイル（モーション・オペレータ・Visual など）に渡す。

use crate::key::{Key, MAX_COUNT};
use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::{Command, Overwrite, Prompt, ScreenPosition, TabRequest};
use crate::vim::ex::Joining;
use crate::vim::input::Wrap;
use crate::vim::state::{
    CharCommand, Find, MarkJump, Mode, OnLeave, Operator, Prefix, RegisterName, RepeatPlace, Scope,
    Visual, VisualKind,
};

use super::Step;
use super::motion::Motion;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    pub(super) fn normal_key(&mut self, key: Key, control: bool) {
        if control {
            self.control_key(key);
            self.clear_pending();
            return;
        }
        let visual = self.vim.mode.visual();
        if key == Key::Escape {
            let waiting_char = matches!(
                self.vim.pending.prefix,
                Some(Prefix::Char(_) | Prefix::TextObject(_))
            );
            if visual.is_some() && !waiting_char {
                self.exit_visual();
            }
            self.clear_pending();
            return;
        }
        if let Some(Prefix::Char(command)) = self.vim.pending.prefix {
            self.vim.pending.prefix = None;
            self.char_command(command, key);
            return;
        }
        let ch = match key {
            Key::Left | Key::Backspace => 'h',
            Key::Right => 'l',
            Key::Up => 'k',
            Key::Down => 'j',
            // Enter は `+`（次の行の最初の空白でない文字。Vim と同じ）
            Key::Enter => '+',
            Key::Char(ch) => ch,
            // Esc は上で済ませた。表のためのキー（Delete など）は入口（`Step::key`）で受け取らないので来ない
            Key::Escape
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::F2 => return,
            // `Ctrl-I`（新しい位置へ戻る）は持っていないので、何もしない（打ちかけのコマンドはやめる）
            Key::Tab => return self.clear_pending(),
        };
        if self.prefixed_key(ch) {
            return;
        }
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        if (operator.is_some() || visual.is_some()) && matches!(ch, 'i' | 'a') {
            let scope = if ch == 'i' {
                Scope::Inner
            } else {
                Scope::Around
            };
            self.vim.pending.prefix = Some(Prefix::TextObject(scope));
            return;
        }
        if let Some(digit) = ch.to_digit(10)
            && (digit > 0 || self.vim.pending.count.is_some())
        {
            let count = self.vim.pending.count.unwrap_or(0) * 10 + digit as usize;
            self.vim.pending.count = Some(count.min(MAX_COUNT));
            return;
        }
        // `guu` `gUU` `g~~`（`gugu` などは `g` の処理で受ける）
        if let Some(operator) = operator
            && operator.case_key() == Some(ch)
        {
            self.operator_key(operator);
            return;
        }
        if let Some(motion) = self.motion_for(ch) {
            self.apply_motion(motion, None);
            return;
        }
        if self.prefix_or_operator_key(ch, operator) {
            return;
        }
        // `dn` `cN`: 直前の検索で見つけた所までに当てる
        if operator.is_some() && matches!(ch, 'n' | 'N') {
            self.search_again(ch == 'N');
            self.clear_pending();
            return;
        }
        if let Some(operator) = operator {
            self.clear_pending();
            // `d/foo` `c?bar`: 確定したら見つけた所までに当てる
            if matches!(ch, '/' | '?')
                && let Some(prompt) = Prompt::from_key(ch)
            {
                self.open_command_line(prompt, Some(operator));
            }
            return;
        }
        match visual {
            Some(visual) => self.visual_command(ch, visual),
            None => self.normal_command(ch),
        }
        self.clear_pending();
    }

    /// 前置き（`g` `Z` `i` `a` `]` `[`）のあとのキー。前置きがなければ何もせず false
    fn prefixed_key(&mut self, ch: char) -> bool {
        match self.vim.pending.prefix {
            Some(Prefix::G) => {
                self.vim.pending.prefix = None;
                self.g_key(ch);
            }
            Some(Prefix::Z) => {
                self.z_key(ch);
                self.clear_pending();
            }
            Some(Prefix::Scroll) => {
                self.scroll_key(ch);
                self.clear_pending();
            }
            Some(Prefix::TextObject(scope)) => self.text_object(scope, ch),
            // `]c` `[c`: 次 / 前の変更へ。ほかのキーは `]` `[` ごと捨てる
            Some(Prefix::Bracket(direction)) => {
                self.vim.pending.prefix = None;
                if ch == 'c' {
                    self.apply_motion(Motion::Change(direction), None);
                } else {
                    self.clear_pending();
                }
            }
            Some(Prefix::Char(_)) | None => return false,
        }
        true
    }

    /// 次のキーを待つキー（`g` `r` `m` `'` `` ` `` `f` `q` `@` `"` `]` `[`）・`;` `,`・オペレータ。処理したら true。
    fn prefix_or_operator_key(&mut self, ch: char, operator: Option<Operator>) -> bool {
        match ch {
            'g' => self.vim.pending.prefix = Some(Prefix::G),
            ']' => self.vim.pending.prefix = Some(Prefix::Bracket(Direction::Forward)),
            '[' => self.vim.pending.prefix = Some(Prefix::Bracket(Direction::Backward)),
            'Z' if operator.is_none() && self.vim.mode.visual().is_none() => {
                self.vim.pending.prefix = Some(Prefix::Z);
            }
            // オペレータのあと（`dzt`）も次のキーまで読み、打ちかけごと捨てる
            'z' => self.vim.pending.prefix = Some(Prefix::Scroll),
            'r' if operator.is_none() => {
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::Replace));
            }
            'm' if operator.is_none() => {
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::SetMark));
            }
            'q' if operator.is_none() => self.macro_q(),
            '@' if operator.is_none() && self.vim.mode.visual().is_none() => {
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::Play));
            }
            // `"a`: 次のオペレータ・`p` `P` のレジスタ。オペレータのあと（`d"a`）は Vim と同じく打ちかけごと捨てる
            '"' if operator.is_none() => {
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::Register));
            }
            '\'' | '`' => {
                let jump = if ch == '`' {
                    MarkJump::Exact
                } else {
                    MarkJump::Line
                };
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::JumpMark(jump)));
            }
            ';' | ',' => match self.vim.memory.last_find {
                Some((find, target)) => {
                    let find = if ch == ',' { find.reversed() } else { find };
                    self.apply_motion(
                        Motion::FindChar {
                            find,
                            target,
                            repeated: true,
                        },
                        None,
                    );
                }
                None => self.clear_pending(),
            },
            _ => {
                if let Some(find) = Find::from_key(ch) {
                    self.vim.pending.prefix = Some(Prefix::Char(CharCommand::Find(find)));
                } else if let Some(operator) = Operator::from_key(ch) {
                    self.operator_key(operator);
                } else {
                    return false;
                }
            }
        }
        true
    }

    /// Ctrl を押したキー
    fn control_key(&mut self, key: Key) {
        let Key::Char(ch) = key else {
            return;
        };
        let no_operator = self.vim.pending.operator.is_none();
        match ch {
            'r' if matches!(self.vim.mode, Mode::Normal) => {
                let count = self.take_count();
                self.out.extend(std::iter::repeat_n(Command::Redo, count));
            }
            'v' if no_operator => self.toggle_block_visual(),
            'a' | 'x' if no_operator => match self.vim.mode.visual() {
                Some(visual) => {
                    let progressive = self.vim.pending.prefix == Some(Prefix::G);
                    self.increment_visual(visual, ch == 'a', progressive);
                }
                None => self.increment(ch == 'a'),
            },
            'd' | 'u' | 'f' | 'b' if no_operator => self.scroll_page(ch),
            'e' | 'y' if no_operator => self.scroll_view(ch == 'e'),
            _ => {}
        }
    }

    /// `g` のあとのキー
    fn g_key(&mut self, ch: char) {
        match ch {
            'g' => {
                let line = self.line_number();
                self.apply_motion(Motion::FirstLine(line), None);
            }
            'e' | 'E' => self.apply_motion(Motion::WordEndBackward { big: ch == 'E' }, None),
            '_' => self.apply_motion(Motion::LastNonBlank, None),
            // `gj` `gk`: 折り返していれば段で、折り返さないなら `j` `k` と同じ（Neovim の `nowrap` と同じ）
            'j' | 'k' => {
                let motion = match (self.view.wrap, ch) {
                    (Wrap::Off, 'j') => Motion::Down,
                    (Wrap::Off, _) => Motion::Up,
                    (Wrap::On(_), 'j') => Motion::ScreenRow(Direction::Forward),
                    (Wrap::On(_), _) => Motion::ScreenRow(Direction::Backward),
                };
                self.apply_motion(motion, None);
            }
            'J' if self.vim.pending.operator.is_none() => {
                if let Some(visual) = self.vim.mode.visual() {
                    self.join_visual(visual, Joining::Raw);
                } else {
                    let count = self.take_count().max(2);
                    self.join_lines(count, None, Joining::Raw);
                }
                self.clear_pending();
            }
            // `gI` は行頭（字下げの前）から、`gi` は最後に入力を終えた所から入力を始める
            'I' | 'i'
                if self.vim.pending.operator.is_none() && self.vim.mode.visual().is_none() =>
            {
                let cursor = self.cursor();
                let line_start = self.text.line_range(self.text.line(cursor)).start;
                let at = if ch == 'I' {
                    line_start
                } else {
                    self.last_insert_position().unwrap_or(cursor)
                };
                let count = self.take_count();
                self.clear_pending();
                self.enter_insert(at, OnLeave::Nothing);
                self.repeat_insert_on_leave(at, count, RepeatPlace::Inline);
            }
            // オペレータのあと・Visual モードの `gI` は入力に入らないが、行頭へは動く
            // （Neovim は先に行頭へ動いてから、打ちかけを捨てる）
            'I' => {
                let line_start = self.text.line_range(self.text.line(self.cursor())).start;
                self.clear_pending();
                self.vim.memory.desired_column = None;
                self.move_cursor_or_head(line_start);
            }
            'v' if self.vim.pending.operator.is_none() => {
                self.reselect_visual();
                self.clear_pending();
            }
            // `gt` は次のタブ（`{N}gt` は N 番目）、`gT` は前のタブ（`{N}gT` は N 個前。端で反対へ回る）
            't' | 'T'
                if self.vim.pending.operator.is_none() && self.vim.mode.visual().is_none() =>
            {
                let count = self.vim.pending.count;
                self.clear_pending();
                let requests = match (ch, count) {
                    ('t', Some(number)) => vec![TabRequest::Go(number - 1)],
                    ('t', None) => vec![TabRequest::Next],
                    (_, count) => vec![TabRequest::Previous; count.unwrap_or(1)],
                };
                self.out.extend(requests.into_iter().map(Command::Tabs));
            }
            // `g/`: 検索バーを開く（Vim の `/` はコマンドラインのまま）
            '/' if self.vim.pending.operator.is_none() && self.vim.mode.visual().is_none() => {
                self.clear_pending();
                self.out.push(Command::OpenFindBar);
            }
            // Visual モードなら選択に当てる（`operator_key` が振り分ける）
            _ => match Operator::from_g_key(ch) {
                Some(operator) => self.operator_key(operator),
                None => self.clear_pending(),
            },
        }
    }

    /// `Z` のあとのキー: `ZZ` は書いて閉じる（`:x`）、`ZQ` は閉じる（`:q!`）。ほかのキーは `Z` ごと捨てる
    /// （Vim と同じく、次のキーは別のコマンドにならない）
    fn z_key(&mut self, ch: char) {
        match ch {
            'Z' => self
                .out
                .extend([Command::Write(Overwrite::Guarded), Command::Close]),
            'Q' => self.out.push(Command::Close),
            _ => {}
        }
    }

    /// `z` のあとのキー: `zt` `zz` `zb` はカーソルの行を画面の上・真ん中・下へ（回数があれば、その行へ動いてから。
    /// 列は保つ）。ほかのキーと、オペレータのあと（`dzt`）は `z` ごと捨てる
    fn scroll_key(&mut self, ch: char) {
        if self.vim.pending.operator.is_some() {
            return;
        }
        let position = match ch {
            't' => ScreenPosition::Top,
            'z' => ScreenPosition::Center,
            'b' => ScreenPosition::Bottom,
            _ => return,
        };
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

    /// `r` `f` `F` `t` `T` `m` `'` `` ` `` `q` `@` `"` のあとの 1 文字
    fn char_command(&mut self, command: CharCommand, key: Key) {
        let ch = match (key, command) {
            (Key::Char(ch), _) => ch,
            (Key::Enter, CharCommand::Replace) => '\n',
            _ => {
                self.clear_pending();
                return;
            }
        };
        match command {
            CharCommand::Replace => {
                if self.vim.mode.visual().is_some() {
                    self.replace_visual(ch);
                } else {
                    self.replace_chars(ch);
                }
                self.clear_pending();
            }
            CharCommand::SetMark => {
                self.set_mark(ch);
                self.clear_pending();
            }
            CharCommand::JumpMark(jump) => {
                self.jump_to_mark(ch, jump);
                self.clear_pending();
            }
            CharCommand::Record => {
                self.start_macro(ch);
                self.clear_pending();
            }
            CharCommand::Play => self.play_macro(ch),
            // Vim にもない名前なら、Vim と同じく打ちかけのコマンドごと捨てる
            CharCommand::Register => match RegisterName::parse(ch) {
                Some(name) => self.vim.pending.register = Some(name),
                None => self.clear_pending(),
            },
            CharCommand::Find(find) => {
                self.vim.memory.last_find = Some((find, ch));
                self.apply_motion(
                    Motion::FindChar {
                        find,
                        target: ch,
                        repeated: false,
                    },
                    None,
                );
            }
        }
    }

    /// Normal モードで、モーション・前置き・オペレータのどれでもなかったキー
    fn normal_command(&mut self, ch: char) {
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let line_range = self.text.line_range(line);
        match ch {
            // 回数があれば、抜けるときに入力した文字列をその回数にする（`80i-<Esc>`。Vim と同じ）
            'i' | 'a' | 'I' | 'A' => {
                let at = match ch {
                    'i' => cursor,
                    'a' if line_range.is_empty() => cursor,
                    'a' => self.text.next(cursor),
                    // 空白だけの行では、最後の空白の後ろに入る（Vim の既定。`cpoptions` の `H` がないとき）
                    'I' => self.text.indent_end(line),
                    _ => line_range.end,
                };
                let count = self.take_count();
                self.enter_insert(at, OnLeave::Nothing);
                self.repeat_insert_on_leave(at, count, RepeatPlace::Inline);
            }
            'R' => {
                let count = self.take_count();
                self.enter_replace(count);
            }
            'o' | 'O' => {
                let count = self.take_count();
                let direction = if ch == 'o' {
                    Direction::Forward
                } else {
                    Direction::Backward
                };
                self.open_line(direction, count);
            }
            'v' | 'V' => self.set_visual(Visual {
                kind: if ch == 'v' {
                    VisualKind::Char
                } else {
                    VisualKind::Line
                },
                anchor: cursor,
                head: cursor,
            }),
            'x' | 'X' => {
                if !line_range.is_empty() {
                    let motion = if ch == 'x' {
                        Motion::Right
                    } else {
                        Motion::Left
                    };
                    self.apply_motion(motion, Some(Operator::Delete));
                }
            }
            // カーソル位置の文字（回数分）を消して Insert モードへ
            's' => self.apply_motion(Motion::Right, Some(Operator::Change)),
            'S' => self.apply_to_lines(Operator::Change),
            // Neovim と同じく `y$`（Vim の `yy` ではない）
            'Y' => self.apply_motion(Motion::LineEnd, Some(Operator::Yank)),
            '~' => {
                let count = self.take_count();
                self.toggle_case(count);
            }
            'J' => {
                let count = self.take_count().max(2);
                self.join_lines(count, None, Joining::Spaced);
            }
            // 直前の置換をこの行に繰り返す（Neovim と同じく `:&&`。フラグも引き継ぐ）。`:s` と同じく `.` では繰り返さない
            '&' => {
                let line = self.text.line(self.cursor());
                self.clear_pending();
                self.repeat_substitute(line..line + 1, true);
                self.vim.memory.recording = None;
            }
            'D' => self.apply_motion(Motion::LineEnd, Some(Operator::Delete)),
            'C' => self.apply_motion(Motion::LineEnd, Some(Operator::Change)),
            'p' | 'P' => {
                let count = self.take_count();
                self.put(ch == 'p', count);
            }
            'u' => {
                let count = self.take_count();
                self.out.extend(std::iter::repeat_n(Command::Undo, count));
            }
            'n' | 'N' => self.search_again(ch == 'N'),
            '*' => self.search_word_under_cursor(Direction::Forward),
            '#' => self.search_word_under_cursor(Direction::Backward),
            _ => {
                if let Some(prompt) = Prompt::from_key(ch) {
                    self.open_command_line(prompt, None);
                }
            }
        }
    }
}
