//! Normal / Visual モードのキーの振り分けと、Normal モードのコマンド
//!
//! 回数・次のキーを待つ前置き（`g` `r` `f` `m` `'` `i` `a` `]` `[`）・オペレータの組み立てをここで受け、
//! 動きそのものは機能ごとのファイル（モーション・オペレータ・Visual など）に渡す。

use crate::key::{Key, MAX_COUNT};
use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::{Command, Prompt};
use crate::vim::ex::Joining;
use crate::vim::keymap::{self, Bound, Chord, Lead, Motion};
use crate::vim::state::{
    CharCommand, Find, MarkJump, Mode, OnLeave, Operator, Prefix, RegisterName, RepeatPlace, Scope,
    Visual, VisualKind,
};

use super::Step;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 今の場所でキーの割り当ての表を引く（Insert などでは `None`）
    fn lookup(&self, lead: Option<Lead>, chord: Chord) -> Option<Bound> {
        let place = keymap::place(&self.vim.mode, &self.vim.pending)?;
        keymap::lookup(keymap::VIM, lead, chord, place)
    }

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
        if let Some(Bound::Motion(motion)) = self.lookup(None, Chord::Char(ch)) {
            let motion = self.placed(motion);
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

    /// 前置き（`g` `Z` `z` `]` `[` `i` `a`）のあとのキー。前置きがなければ何もせず false
    fn prefixed_key(&mut self, ch: char) -> bool {
        match self.vim.pending.prefix {
            Some(Prefix::Lead(lead)) => self.lead_key(lead, ch),
            Some(Prefix::TextObject(scope)) => self.text_object(scope, ch),
            Some(Prefix::Char(_)) | None => return false,
        }
        true
    }

    /// `g` `Z` `z` `]` `[` のあとのキー: 表で引いて実行する。表にないキーは前置きごと捨てる。
    /// `Z` `z` のあとは、何を打っても打ちかけごと終える（Vim と同じく、次のキーは別のコマンドにならない。
    /// オペレータのあとの `dzt` も捨てる）
    fn lead_key(&mut self, lead: Lead, ch: char) {
        self.vim.pending.prefix = None;
        let bound = self.lookup(Some(lead), Chord::Char(ch));
        self.run_bound(bound);
        match lead {
            Lead::Z | Lead::Scroll => self.clear_pending(),
            Lead::G | Lead::Bracket(_) => {}
        }
    }

    /// 表で引いた割り当て先を実行する。表になければ打ちかけを捨てる
    pub(super) fn run_bound(&mut self, bound: Option<Bound>) {
        match bound {
            Some(Bound::Motion(motion)) => {
                let motion = self.placed(motion);
                self.apply_motion(motion, None);
            }
            // Visual なら選択に当てる（`operator_key` が振り分ける）
            Some(Bound::Operator(operator)) => self.operator_key(operator),
            Some(Bound::Lead(lead)) => self.vim.pending.prefix = Some(Prefix::Lead(lead)),
            Some(Bound::Char(command)) => self.vim.pending.prefix = Some(Prefix::Char(command)),
            Some(Bound::TextObject(scope)) => {
                self.vim.pending.prefix = Some(Prefix::TextObject(scope));
            }
            Some(Bound::Command(command)) => self.run_command(command),
            None => self.clear_pending(),
        }
    }

    /// 次のキーを待つキー（`g` `r` `m` `'` `` ` `` `f` `q` `@` `"` `]` `[`）・`;` `,`・オペレータ。処理したら true。
    fn prefix_or_operator_key(&mut self, ch: char, operator: Option<Operator>) -> bool {
        match ch {
            'g' => self.vim.pending.prefix = Some(Prefix::Lead(Lead::G)),
            ']' => {
                self.vim.pending.prefix = Some(Prefix::Lead(Lead::Bracket(Direction::Forward)));
            }
            '[' => {
                self.vim.pending.prefix = Some(Prefix::Lead(Lead::Bracket(Direction::Backward)));
            }
            'Z' if operator.is_none() && self.vim.mode.visual().is_none() => {
                self.vim.pending.prefix = Some(Prefix::Lead(Lead::Z));
            }
            // オペレータのあと（`dzt`）も次のキーまで読み、打ちかけごと捨てる
            'z' => self.vim.pending.prefix = Some(Prefix::Lead(Lead::Scroll)),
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
                    let progressive = self.vim.pending.prefix == Some(Prefix::Lead(Lead::G));
                    self.increment_visual(visual, ch == 'a', progressive);
                }
                None => self.increment(ch == 'a'),
            },
            'd' | 'u' | 'f' | 'b' if no_operator => self.scroll_page(ch),
            'e' | 'y' if no_operator => self.scroll_view(ch == 'e'),
            _ => {}
        }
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
