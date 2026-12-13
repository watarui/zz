//! コマンドライン（`/` `?` `:`）を開く・入力・確定・取り消し
//!
//! 入力欄そのものは Shell が持ち、打った文字列をイベントで知らせてくる。確定したら、検索は `search.rs`、
//! Ex コマンドは `execute.rs` に渡す。

use crate::key::{Key, KeyInput, Millis};
use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::effect::{CommandLineKind, VimEffect};
use crate::vim::ex_catalog;
use crate::vim::state::{CommandLine, CommandLineEdit, Mode, Operator, SmartCase};

use super::Step;
use super::search::{Quiet, split_search};

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `operator` は、オペレータのあとの `/` `?`（`d/foo`）で、確定したら見つけた所までに当てる。`/` `?` は
    /// 前に打った回数を取っておく（`3/foo`）。`:` は前に打った回数を範囲にして入力に入れておく（`3:` は `.,.+2`。
    /// Shell は開いた入力欄に入れる）
    pub(super) fn open_command_line(
        &mut self,
        prompt: CommandLineKind,
        operator: Option<Operator>,
    ) {
        let visual = self.vim.mode.visual();
        let (count, text) = match prompt {
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward => {
                (self.take_count(), String::new())
            }
            // Visual モードからは回数を使わず、選んだ行に当てる（Neovim も回数によらず `'<,'>`）
            CommandLineKind::Ex => {
                let range = match (self.vim.pending.count, visual) {
                    (Some(count), None) => counted_range(count),
                    _ => String::new(),
                };
                (1, range)
            }
        };
        let origin = self.cursor();
        self.vim.mode = Mode::CommandLine(CommandLine {
            prompt,
            text,
            origin,
            visual,
            operator,
            force: self.vim.pending.force,
            count,
            typing: CommandLineEdit::NotYet,
        });
        self.out.push(VimEffect::OpenCommandLine(prompt));
    }

    /// 入力が変わった。検索なら、開いた位置から探して見つけた所を選ぶ（インクリメンタルサーチ。回数分探す。
    /// オフセット（`/foo/e`）は当てない）
    pub(super) fn command_line_changed(&mut self, input: &str) {
        let Mode::CommandLine(line) = &mut self.vim.mode else {
            return;
        };
        input.clone_into(&mut line.text);
        line.typing = CommandLineEdit::Started { target: None };
        let (prompt, origin, count) = (line.prompt, line.origin, line.count);
        let direction = match prompt {
            CommandLineKind::Ex => return,
            CommandLineKind::SearchForward => Direction::Forward,
            CommandLineKind::SearchBackward => Direction::Backward,
        };
        let (pattern, _) = split_search(input, direction);
        let found = self.find(
            pattern,
            SmartCase::Applies,
            origin,
            direction,
            count,
            Quiet::Yes,
        );
        if let Mode::CommandLine(line) = &mut self.vim.mode {
            line.typing = CommandLineEdit::Started {
                target: found.clone(),
            };
        }
        self.out
            .push(VimEffect::Select(found.unwrap_or(origin..origin)));
    }

    pub(super) fn submit_command_line(&mut self, input: &str) {
        let Some(line) = self.close_command_line() else {
            return;
        };
        // オペレータのあとの検索（`d/foo<CR>`）を `.` で繰り返せるよう、打った文字と Enter を記録に足す
        // （記録が続いているのはそのときだけ。[`Self::finish_recording`]）
        if let Some(recording) = &mut self.vim.memory.recording {
            let at = recording.keys.last().map_or(Millis(0), |key| key.at);
            let keys = input.chars().map(Key::Char).chain([Key::Enter]);
            recording
                .keys
                .extend(keys.map(|key| KeyInput::plain(key, at)));
        }
        match line.prompt {
            CommandLineKind::Ex => {
                self.submit_ex(&line, input);
                // `":` は実行したあとに変える（`:reg` は前のコマンドを出す）。`:` だけの Enter では変えない
                // （どちらも Neovim と同じ）
                if !input.is_empty() {
                    self.vim.memory.last_ex = Some(remembered_ex(&line, input));
                }
            }
            CommandLineKind::SearchForward => {
                self.search_from_command_line(input, &line, Direction::Forward);
            }
            CommandLineKind::SearchBackward => {
                self.search_from_command_line(input, &line, Direction::Backward);
            }
        }
        self.finish_visual_command_line(&line, true);
    }

    pub(super) fn cancel_command_line(&mut self) {
        if let Some(line) = self.close_command_line() {
            self.restore_cursor(line.origin);
            self.finish_visual_command_line(&line, false);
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
            let last_line = self.text.raw_last_line();
            let first = last.anchor.line.min(last.head.line).min(last_line);
            let last = last.anchor.line.max(last.head.line).min(last_line);
            visual_lines = Some(first..last + 1);
        }
        // Ex コマンドが飛ぶ前の位置として覚えるのは、ここで戻したカーソル（[`Self::ex_cursor`]）
        self.ex_origin = Some(self.restore_cursor(line.origin));
        self.execute_ex(input, visual_lines);
    }

    /// 開く前のカーソル（Visual モードなら選択）に戻す。戻したカーソルを返す
    pub(super) fn restore_cursor(&mut self, origin: usize) -> usize {
        if self.vim.mode.visual().is_some() {
            self.show_visual();
            self.cursor()
        } else {
            let target = self.text.clamp_normal(origin);
            self.move_cursor(target);
            target
        }
    }
}

/// `":` に覚える Ex コマンド（`@:` が実行し直すもの）。Visual モードから開いて範囲を書かずに実行したら、選んでいた
/// 行を指す `'<,'>` を前に付ける。Neovim は `:` でコマンドラインに `'<,'>` を入れるので、`":` にもそれが残り、`@:` は
/// 直前の Visual モードの選択の行にもう一度当たる（zz はコマンドラインに `'<,'>` を書かずに選んだ行に当てるので、
/// 覚えるときに足す）。範囲を書いていれば（`%s/a/b/`）選んだ行を使わずに実行したので、打ったまま覚える
fn remembered_ex(line: &CommandLine, input: &str) -> String {
    if line.visual.is_some() && ex_catalog::typed_range(input).is_empty() {
        format!("'<,'>{input}")
    } else {
        input.to_string()
    }
}

/// 回数 `count` を付けた `:` で入れておく範囲: 今の行から `count` 行（Neovim の `N:` と同じ書き方。`1:` は `.`、
/// `3:` は `.,.+2`）
fn counted_range(count: usize) -> String {
    match count.saturating_sub(1) {
        0 => ".".to_string(),
        more => format!(".,.+{more}"),
    }
}
