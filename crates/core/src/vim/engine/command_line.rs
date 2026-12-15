//! コマンドライン（`/` `?` `:`）を開く・入力・確定・取り消し
//!
//! 入力欄そのものは Shell が持ち、打った文字列をイベントで知らせてくる。確定したら、検索は `search.rs`、
//! Ex コマンドは `execute.rs` に渡す。

use crate::key::{Key, KeyInput, Millis};
use crate::pattern::Direction;
use crate::text::TextSource;
use crate::vim::effect::{CommandLineKind, VimEffect};
use crate::vim::state::{CommandLine, CommandLineEdit, Mode, Operator, VimSearchReading};

use super::Step;
use super::search::{Quiet, split_search};

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `operator` は、オペレータのあとの `/` `?`（`d/foo`）で、確定したら見つけた所までに当てる。`/` `?` は
    /// 前に打った回数を取っておく（`3/foo`）。`:` は範囲を入力に入れておく: Visual モードからなら選んだ行の `'<,'>`、
    /// ほかは前に打った回数（`3:` は `.,.+2`）。Shell は開いた入力欄に入れる（どれも Neovim と同じ）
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
            // Visual モードからは回数を使わない（Neovim も回数によらず `'<,'>`）
            CommandLineKind::Ex => {
                let range = match (self.vim.pending.count, visual) {
                    (_, Some(_)) => "'<,'>".to_string(),
                    (Some(count), None) => counted_range(count),
                    (None, None) => String::new(),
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
            reading: VimSearchReading::default(),
        });
        self.out.push(VimEffect::OpenCommandLine(prompt));
    }

    /// 入力が変わった。検索なら、開いた位置から探して見つけた所を選ぶ（インクリメンタルサーチ。回数分探す。
    /// オフセット（`/foo/e`）は当てない。パターンは開いている `/` `?` の読み方で読む）
    pub(super) fn command_line_changed(&mut self, input: &str) {
        let Mode::CommandLine(line) = &mut self.vim.mode else {
            return;
        };
        input.clone_into(&mut line.text);
        line.typing = CommandLineEdit::Started { target: None };
        let (prompt, origin, count, reading) = (line.prompt, line.origin, line.count, line.reading);
        let direction = match prompt {
            CommandLineKind::Ex => return,
            CommandLineKind::SearchForward => Direction::Forward,
            CommandLineKind::SearchBackward => Direction::Backward,
        };
        let (pattern, _) = split_search(input, direction);
        let found = self.find(pattern, reading, origin, direction, count, Quiet::Yes);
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
                // `":` は打ったとおりの文字で、実行したあとに変える（`:reg` は前のコマンドを出す）。何も打たない
                // Enter では変えない（どれも Neovim と同じ。Visual モードから開いた `:` だけの Enter は `'<,'>`）
                if !input.is_empty() {
                    self.vim.memory.last_ex = Some(input.to_string());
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

    /// コマンドラインを閉じる（Esc・空の入力欄での Backspace）。開いた所へ戻る。Visual モードから開いた `/` `?` は
    /// Visual モードに戻る。Visual モードから開いた `:` は、確定したときと同じく Normal モードになり、カーソルは
    /// 選択の始まり（Neovim と同じ。Neovim は Visual モードの `:` をオペレータとして扱うので、`:` を打った時点で
    /// Visual モードを抜けている）
    pub(super) fn cancel_command_line(&mut self) {
        let Some(line) = self.close_command_line() else {
            return;
        };
        match (line.prompt, line.visual) {
            (CommandLineKind::Ex, Some(visual)) => {
                let start = self.visual_change_from(visual);
                self.vim.mode = Mode::Normal;
                self.restore_cursor(start);
            }
            _ => {
                self.restore_cursor(line.origin);
            }
        }
        self.finish_visual_command_line(&line, false);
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

    /// `:` で確定した。Visual モードから開いたなら、Normal モードへ戻り、カーソルを選択の始まり（行単位なら起点の行の
    /// 行頭とカーソルの前の方、矩形なら左上の角）に置いてから実行する。範囲を書かないコマンド（`'<,'>` を消して
    /// 打ったもの）はその行に当たり、カーソルを動かさないコマンド（`:y`）のあともそこに残る（Neovim は Visual モードの
    /// `:` をオペレータとして扱うので、ほかのオペレータと同じく選択の始まりへ動く）
    fn submit_ex(&mut self, line: &CommandLine, input: &str) {
        let origin = match line.visual {
            Some(visual) => {
                let start = self.visual_change_from(visual);
                self.vim.mode = Mode::Normal;
                start
            }
            None => line.origin,
        };
        // Ex コマンドが飛ぶ前の位置として覚えるのは、ここで戻したカーソル（[`Self::ex_cursor`]）
        self.ex_origin = Some(self.restore_cursor(origin));
        self.execute_ex(input);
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

/// 回数 `count` を付けた `:` で入れておく範囲: 今の行から `count` 行（Neovim の `N:` と同じ書き方。`1:` は `.`、
/// `3:` は `.,.+2`）
fn counted_range(count: usize) -> String {
    match count.saturating_sub(1) {
        0 => ".".to_string(),
        more => format!(".,.+{more}"),
    }
}
