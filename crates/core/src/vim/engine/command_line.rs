//! コマンドライン（`/` `?` `:`）を開く・入力・確定・取り消し
//!
//! 入力欄そのものは Shell が持ち、打った文字列をイベントで知らせてくる。確定したら、検索は `search.rs`、
//! Ex コマンドは `execute.rs` に渡す。

use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::{Command, Prompt};
use crate::vim::state::{CommandLine, Mode, Operator, SmartCase, Typing};

use super::Step;
use super::search::Quiet;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `operator` は、オペレータのあとの `/` `?`（`d/foo`）で、確定したら見つけた所までに当てる
    pub(super) fn open_command_line(&mut self, prompt: Prompt, operator: Option<Operator>) {
        let origin = self.cursor();
        let visual = self.vim.mode.visual();
        self.vim.mode = Mode::CommandLine(CommandLine {
            prompt,
            text: String::new(),
            origin,
            visual,
            operator,
            force: self.vim.pending.force,
            typing: Typing::NotYet,
        });
        self.out.push(Command::OpenCommandLine(prompt));
    }

    /// 入力が変わった。検索なら、開いた位置から探して見つけた所を選ぶ（インクリメンタルサーチ）
    pub(super) fn command_line_changed(&mut self, input: &str) {
        let Mode::CommandLine(line) = &mut self.vim.mode else {
            return;
        };
        input.clone_into(&mut line.text);
        line.typing = Typing::Started { target: None };
        let (prompt, origin) = (line.prompt, line.origin);
        let direction = match prompt {
            Prompt::Ex => return,
            Prompt::SearchForward => Direction::Forward,
            Prompt::SearchBackward => Direction::Backward,
        };
        let found = self.find(input, SmartCase::Applies, origin, direction, Quiet::Yes);
        if let Mode::CommandLine(line) = &mut self.vim.mode {
            line.typing = Typing::Started {
                target: found.clone(),
            };
        }
        self.out
            .push(Command::Select(found.unwrap_or(origin..origin)));
    }

    pub(super) fn submit_command_line(&mut self, input: &str) {
        let Some(line) = self.close_command_line() else {
            return;
        };
        match line.prompt {
            Prompt::Ex => {
                self.submit_ex(&line, input);
                // `":` は実行したあとに変える（`:reg` は前のコマンドを出す）。`:` だけの Enter では変えない
                // （どちらも Neovim と同じ）
                if !input.is_empty() {
                    self.vim.memory.last_ex = Some(input.to_string());
                }
            }
            Prompt::SearchForward => {
                self.search_from_command_line(input, &line, Direction::Forward);
            }
            Prompt::SearchBackward => {
                self.search_from_command_line(input, &line, Direction::Backward);
            }
        }
    }

    pub(super) fn cancel_command_line(&mut self) {
        if let Some(line) = self.close_command_line() {
            self.restore_cursor(line.origin);
        }
    }

    /// コマンドラインを閉じて、開く前のモードに戻す
    fn close_command_line(&mut self) -> Option<CommandLine> {
        let Mode::CommandLine(line) = &self.vim.mode else {
            return None;
        };
        let line = line.clone();
        self.vim.mode = line.visual.map_or(Mode::Normal, Mode::Visual);
        Some(line)
    }

    /// `:` で確定した。Visual モードから開いたなら、選んでいた行を範囲にして Normal モードへ戻る
    fn submit_ex(&mut self, line: &CommandLine, input: &str) {
        let mut visual_lines = None;
        if line.visual.is_some()
            && let Some(last) = self.vim.memory.last_visual
        {
            self.vim.mode = Mode::Normal;
            let len = self.text.len();
            let first = self.text.line(last.selection.lower().min(len));
            let last = self.text.line(last.selection.upper().min(len));
            visual_lines = Some(first..last + 1);
        }
        self.restore_cursor(line.origin);
        self.execute_ex(input, visual_lines);
    }

    /// 開く前のカーソル（Visual モードなら選択）に戻す
    pub(super) fn restore_cursor(&mut self, origin: usize) {
        if self.vim.mode.visual().is_some() {
            self.show_visual();
        } else {
            let target = self.text.clamp_normal(origin);
            self.move_cursor(target);
        }
    }
}
