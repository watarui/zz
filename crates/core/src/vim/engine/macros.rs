//! マクロ（`q{a-z}` で記録を始め、`q` で止める。`@{a-z}` で再生、`@@` で直前のマクロ、`@:` で直前の Ex コマンド）
//!
//! 記録は [`MacroStep`] の並び。Normal / Visual モードのキーはそのまま、Insert モードで打った文字列は抜けるときに
//! まとめて、コマンドラインは確定した文字列で残す。再生は `.` と同じく、写したテキストに順に当てる
//! （[`Replay`]）。キーが失敗したら（モーションが動けない・検索で見つからないなど）、そこで止める
//! （Vim と同じ。`100@a` で、行が尽きるまで繰り返せる）。

use crate::key::{Key, KeyInput, Millis};
use crate::text::TextSource;
use crate::vim::command::Command;
use crate::vim::input::Event;
use crate::vim::state::{CharCommand, MacroRecording, MacroStep, Prefix};

use super::Step;
use super::insert::shifted;
use super::repeat::Replay;

/// マクロの中から再生できるマクロの深さ（自分を呼ぶマクロで止まらなくならないように）
const MAX_DEPTH: usize = 32;

/// 1 回の再生で処理する歩の上限（`99999@a` のように回数が大きくても止まるように）
const MAX_STEPS: usize = 1_000_000;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 記録しているか（再生中に当て直すキーは記録しない）
    fn recording_macro(&self) -> bool {
        self.vim.memory.macro_recording.is_some() && self.vim.macro_depth == 0
    }

    /// 記録中なら 1 歩を足す
    pub(super) fn record_macro_step(&mut self, step: MacroStep) {
        if !self.recording_macro() {
            return;
        }
        if let Some(recording) = &mut self.vim.memory.macro_recording {
            recording.steps.push(step);
        }
    }

    /// 記録中に Insert モードに入った位置を覚える（抜けるときに、打った文字列を読む）
    pub(super) fn record_macro_insert_start(&mut self, offset: usize) {
        if !self.recording_macro() {
            return;
        }
        if let Some(recording) = &mut self.vim.memory.macro_recording {
            recording.insert_start = Some(offset);
        }
    }

    /// 記録中に入った Insert モードの始まりを、入力の始まりより前の置き換え（`replaced` を長さ `inserted` の
    /// 文字列に。消した字下げなら 0）の分だけずらす（[`shifted`]）
    pub(super) fn shift_macro_insert_start(
        &mut self,
        replaced: &std::ops::Range<usize>,
        inserted: usize,
    ) {
        if let Some(MacroRecording {
            insert_start: Some(start),
            ..
        }) = &mut self.vim.memory.macro_recording
        {
            *start = shifted(*start, replaced, inserted);
        }
    }

    /// 記録中に Insert モードを抜けた: 打った文字列と、抜ける Esc を足す（`jk` で抜けても Esc にする）
    pub(super) fn record_macro_insert(&mut self, end: usize) {
        if !self.recording_macro() {
            return;
        }
        let Some(start) = self
            .vim
            .memory
            .macro_recording
            .as_mut()
            .and_then(|recording| recording.insert_start.take())
        else {
            return;
        };
        // 範囲が逆さま・テキストの外なら空になる（`slice` が切り詰める）
        let typed = self.text.substring(start..end);
        self.record_macro_step(MacroStep::Typed(typed));
        self.record_macro_step(MacroStep::Key(KeyInput::plain(Key::Escape, Millis(0))));
    }

    /// 記録中に Insert モードの `Ctrl-R` でレジスタを入れる（`keys` は `Ctrl-R` からレジスタの名前まで）前: ここまでに
    /// 打った文字列（入力の始まりから `cursor` まで）とキーを足す。再生ではキーを打ち直し、そのときのレジスタを
    /// 入れる（Neovim と同じ）。入れたあとで、入力の始まりを入れたものの後ろへ置き直す
    /// （[`Self::record_macro_insert_start`]）
    pub(super) fn record_macro_insert_keys(&mut self, cursor: usize, keys: &[KeyInput]) {
        if !self.recording_macro() {
            return;
        }
        let Some(start) = self
            .vim
            .memory
            .macro_recording
            .as_ref()
            .and_then(|recording| recording.insert_start)
        else {
            return;
        };
        let typed = self.text.substring(start..cursor);
        self.record_macro_step(MacroStep::Typed(typed));
        for key in keys {
            self.record_macro_step(MacroStep::Key(*key));
        }
    }

    /// `q`: 記録中なら止める（止める `q` は記録に入れない）。でなければ、記録先のレジスタを待つ
    pub(super) fn macro_q(&mut self) {
        if self.vim.macro_depth > 0 {
            self.clear_pending();
            return;
        }
        match self.vim.memory.macro_recording.take() {
            Some(MacroRecording {
                register,
                mut steps,
                ..
            }) => {
                if matches!(steps.last(), Some(MacroStep::Key(input)) if input.key == Key::Char('q'))
                {
                    steps.pop();
                }
                self.vim.memory.macros.insert(register, steps);
                self.clear_pending();
            }
            None => self.vim.pending.prefix = Some(Prefix::Char(CharCommand::Record)),
        }
    }

    /// `q{a-z}` で記録を始める。`q{A-Z}` なら、そのマクロの後ろに足す（Vim と同じ）。ほかの文字は何もしない
    pub(super) fn start_macro(&mut self, name: char) {
        let register = name.to_ascii_lowercase();
        if !register.is_ascii_lowercase() {
            return;
        }
        let steps = if name.is_ascii_uppercase() {
            self.vim
                .memory
                .macros
                .get(&register)
                .cloned()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.vim.memory.macro_recording = Some(MacroRecording {
            register,
            steps,
            insert_start: None,
        });
    }

    /// `@{a-z}` `@@` `@:`: マクロを回数分だけ再生する。途中でキーが失敗したら止める
    pub(super) fn play_macro(&mut self, name: char) {
        let count = self.take_count();
        self.clear_pending();
        let name = if name == '@' {
            self.vim.memory.last_macro
        } else {
            Some(name)
        };
        let steps = name.and_then(|name| self.macro_steps(name));
        let (Some(name), Some(steps)) = (name, steps) else {
            self.vim.failed = true;
            return;
        };
        self.vim.memory.last_macro = Some(name);
        if self.vim.macro_depth >= MAX_DEPTH {
            self.vim.failed = true;
            return;
        }
        self.vim.macro_depth += 1;
        let mut replay = Replay::new(self);
        let mut out = Vec::new();
        let mut played = 0;
        'times: for _ in 0..count {
            for step in &steps {
                let commands = match step {
                    MacroStep::Key(input) => replay.run(self.vim, Event::Key(*input)),
                    MacroStep::Typed(text) => replay.type_text(self.vim, text),
                    MacroStep::Submitted(text) => {
                        replay.run(self.vim, Event::CommandLineSubmitted(text))
                    }
                    MacroStep::Cancelled => replay.run(self.vim, Event::CommandLineCancelled),
                };
                // コマンドラインは確定した文字列で当て直すので、入力欄は開かない
                out.extend(
                    commands
                        .into_iter()
                        .filter(|command| !matches!(command, Command::OpenCommandLine(_))),
                );
                played += 1;
                if self.vim.failed || played >= MAX_STEPS {
                    break 'times;
                }
            }
        }
        self.vim.macro_depth -= 1;
        let visual = self.vim.mode.visual().is_some();
        self.out.extend(replay.coalesce(out, visual));
        // マクロの中の変更が `.` の直前の変更（`@a` そのものは `.` で繰り返さない。Vim と同じ）
        self.vim.memory.recording = None;
    }

    /// 再生する歩。`:` なら直前の Ex コマンド。記録がなければ `None`
    fn macro_steps(&self, name: char) -> Option<Vec<MacroStep>> {
        if name == ':' {
            let command = self.vim.memory.last_ex.clone()?;
            return Some(vec![
                MacroStep::Key(KeyInput::plain(Key::Char(':'), Millis(0))),
                MacroStep::Submitted(command),
            ]);
        }
        self.vim
            .memory
            .macros
            .get(&name.to_ascii_lowercase())
            .cloned()
    }
}
