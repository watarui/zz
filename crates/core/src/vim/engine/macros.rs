//! マクロ（`q{a-z}` で記録を始め、`q` で止める。`@{a-z}` で再生、`@@` で直前のマクロ、`@:` で直前の Ex コマンド）
//!
//! 記録は [`ReplayStep`] の並び。Normal / Visual モードのキーはそのまま、Insert モードで打った文字列は抜けるときに
//! まとめて、コマンドラインは確定した文字列で残す。再生は `.` と同じく、写したテキストに順に当てる
//! （[`Replay`]）。キーが失敗したら（モーションが動けない・検索で見つからないなど）、そこで止める
//! （Vim と同じ。`100@a` で、行が尽きるまで繰り返せる）。

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::TextSource;
use crate::vim::Vim;
use crate::vim::effect::VimEffect;
use crate::vim::input::Event;
use crate::vim::state::{
    CharCommand, Continuation, MacroRecording, Mode, Pending, ReplayStep, Visual, VisualKind,
};
use crate::vim::text::DisplayColumn;

use super::Step;
use super::insert::shifted;
use super::repeat::Replay;

/// マクロの中から再生できるマクロの深さ（自分を呼ぶマクロで止まらなくならないように）
const MAX_DEPTH: usize = 32;

/// 1 回の再生で処理する歩の上限（`99999@a` のように回数が大きくても止まるように）
const MAX_STEPS: usize = 1_000_000;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 記録しているか（再生中に当て直すキーと、`:norm` が押すキーは記録しない）
    pub(super) fn recording_macro(&self) -> bool {
        self.vim.memory.macro_recording.is_some()
            && self.vim.macro_depth == 0
            && self.vim.pressing_normal == 0
    }

    /// 記録中なら 1 歩を足す
    pub(super) fn record_macro_step(&mut self, step: ReplayStep) {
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
        self.record_macro_insert_then(end, KeyInput::plain(Key::Escape, Millis(0)));
    }

    /// 記録中に Insert モードを抜けた: 打った文字列と、抜けたキー（Esc か `Ctrl-O`）を足す。
    /// `Ctrl-O` から戻った Insert モードで何も打っていなければ、入力の始まりがないので、キーだけ足す
    pub(super) fn record_macro_insert_then(&mut self, end: usize, key: KeyInput) {
        if !self.recording_macro() {
            return;
        }
        let start = self
            .vim
            .memory
            .macro_recording
            .as_mut()
            .and_then(|recording| recording.insert_start.take());
        if let Some(start) = start {
            // 範囲が逆さま・テキストの外なら空になる（`slice` が切り詰める）
            let typed = self.text.substring(start..end);
            self.record_macro_step(ReplayStep::Typed(typed));
        }
        self.record_macro_step(ReplayStep::Key(key));
    }

    /// 記録中に Insert モードの `Ctrl-R` でレジスタを入れる（`keys` は `Ctrl-R` からレジスタの名前まで）前: ここまでに
    /// 打った文字列（入力の始まりから `cursor` まで）とキーを足す。再生ではキーを打ち直し、そのときのレジスタを
    /// 入れる（Neovim と同じ）。入れたあとで、入力の始まりを入れたものの後ろへ置き直す
    /// （[`Self::record_macro_insert_start`]）。`Ctrl-O` から戻ってまだ何も打っていなければ、このキーから残す
    pub(super) fn record_macro_insert_keys(&mut self, cursor: usize, keys: &[KeyInput]) {
        if !self.recording_macro() {
            return;
        }
        let Some(start) = self
            .vim
            .memory
            .macro_recording
            .as_mut()
            .map(|recording| *recording.insert_start.get_or_insert(cursor))
        else {
            return;
        };
        let typed = self.text.substring(start..cursor);
        self.record_macro_step(ReplayStep::Typed(typed));
        for key in keys {
            self.record_macro_step(ReplayStep::Key(*key));
        }
    }

    /// `q`: 記録中なら止める（止める `q` は記録に入れない）。でなければ、記録先のレジスタを待つ
    pub(super) fn record_or_stop(&mut self) {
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
                if matches!(steps.last(), Some(ReplayStep::Key(input)) if input.key == Key::Char('q'))
                {
                    steps.pop();
                }
                // Insert モードの `Ctrl-O` のあとの `q` で止めたなら、その `Ctrl-O` も入れない（Neovim と同じ。
                // 入れると、再生のあとに打ったキーを `Ctrl-O` のコマンドとして読む）
                if self.vim.one_command.is_some()
                    && matches!(steps.last(), Some(ReplayStep::Key(input))
                        if input.key == Key::Char('o') && input.modifier == Modifier::Control)
                {
                    steps.pop();
                }
                self.vim.memory.macros.insert(register, steps);
                self.clear_pending();
            }
            None => self.vim.pending.continuation = Some(Continuation::Char(CharCommand::Record)),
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
        let name = if name == '@' {
            self.vim.memory.last_macro
        } else {
            Some(name)
        };
        self.play(name);
    }

    /// マクロ `name` を回数分だけ再生する（ないなら失敗）。Visual Line なら、選んだ各行で 1 回ずつ
    /// （[`Self::play_on_lines`]）。文字・矩形の Visual では、Neovim と同じく Visual モードのまま再生する。
    /// ラベルジャンプの途中で再生が終わったら（止まったら）、跳ぶ途中をやめる
    fn play(&mut self, name: Option<char>) {
        if let Some(visual) = self.vim.mode.visual()
            && visual.kind == VisualKind::Line
        {
            self.play_on_lines(visual, name);
            return;
        }
        let count = self.take_count();
        self.clear_pending();
        let Some(steps) = self.steps_to_play(name) else {
            return;
        };
        self.vim.macro_depth += 1;
        let mut replay = Replay::new(self);
        let mut out = Vec::new();
        let mut played = 0;
        for _ in 0..count {
            if !play_once(self.vim, &mut replay, &steps, &mut out, &mut played) {
                break;
            }
        }
        self.vim.macro_depth -= 1;
        // 跳ぶ途中で終わった・止まった（探す文字がなかった）なら、やめる。残すと次に打つキーが探す文字になる
        self.vim.label_jump = None;
        let visual = self.vim.mode.visual().is_some();
        self.out.extend(replay.coalesce(out, visual));
        // マクロの中の変更が `.` の直前の変更（`@a` そのものは `.` で繰り返さない。Vim と同じ）。Insert モードで
        // 終わった（`Ctrl-O` のあとの `q` で記録を止めたマクロ）なら、マクロの中で始めた入力の記録を続け、抜けたときに
        // `.` の直前の変更にする（Neovim と同じ）
        if !matches!(self.vim.mode, Mode::Insert(_) | Mode::Replace(_)) {
            self.vim.memory.recording = None;
        }
    }

    /// Visual Line の `@{a-z}` `Q`: 選んだ行ごとに、カーソルを行頭に置いて 1 回ずつ再生する（Neovim の既定の
    /// `:'<,'>normal! @{a-z}` と同じ）。回数は使わない。
    ///
    /// Neovim の `:normal` と同じく、行は始めたときの行番号で数え（マクロが行を消したら、次の番号の行は元の
    /// 次の行ではない）、テキストより後ろの番号は最後の行にする。ある行で失敗しても次の行へ進み、終わらなかった
    /// コマンド（オペレータの待ち・ラベルジャンプの途中など）は取り消す。Visual モードで終わったら、次の行の前に
    /// 抜ける（最後の行のあとは Visual モードのまま）。`u` 1 回で全部戻る。
    ///
    /// まだ何も変えていない行で失敗したら、元に戻す段は打ち始めのカーソル（Visual モードを始めたキーの前）でなく、
    /// 最初に変えたコマンドのカーソルを覚える（Neovim は `:normal` の中で鳴らすと、マッピングの残りのキーと一緒に
    /// 打ち始めの所を捨てる）
    fn play_on_lines(&mut self, visual: Visual, name: Option<char>) {
        self.clear_pending();
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        self.vim.mode = Mode::Normal;
        self.escaped_visual = true;
        // Neovim は `:` で Visual を抜けるときに、カーソルを選択の始め（行頭）へ動かし、上下に動くときの列を
        // そこで決め直す。行ごとに行頭へ置くときは、列を決め直さない
        self.vim.memory.desired_column = Some(DisplayColumn::At(0));
        let Some(steps) = self.steps_to_play(name) else {
            // 再生するものがなくても、Neovim と同じく最後の行の頭へ動く
            let start = self.text.line_range(last).start;
            self.move_cursor(start);
            return;
        };
        self.vim.macro_depth += 1;
        let mut replay = Replay::new(self);
        let mut out = Vec::new();
        let mut played = 0;
        let escape = || Event::Key(KeyInput::plain(Key::Escape, Millis(0)));
        let mut origin_lost = false;
        for line in first..=last {
            // 前の行で Visual モードのまま終わったら抜ける
            if self.vim.mode.visual().is_some() {
                out.extend(replay.run(self.vim, escape()));
            }
            // 改行で終わるテキストの後ろの空の行は、Vim が行として数えていなければ数えない（Neovim の行は、
            // どれも改行で終わる）
            let line = line.min(replay.last_line(self.vim.remembers_trailing_line()));
            out.push(replay.move_to_line(line));
            self.vim.failed = false;
            let finished = play_once(self.vim, &mut replay, &steps, &mut out, &mut played);
            origin_lost |= !finished && !replay.changed();
            // 終わらなかったコマンドは取り消す（ラベルジャンプの途中もやめる）
            self.vim.label_jump = None;
            let unfinished = match self.vim.mode {
                Mode::CommandLine(_) => Some(Event::CommandLineCancelled),
                Mode::Insert(_) | Mode::Replace(_) => Some(escape()),
                Mode::Normal | Mode::Visual(_) if self.vim.pending.is_idle() => None,
                Mode::Normal | Mode::Visual(_) => {
                    self.vim.pending = Pending::default();
                    None
                }
            };
            if let Some(event) = unfinished {
                out.extend(replay.run(self.vim, event));
            }
            // 元に戻すを当てられなかったら、次の行へも進まない（違うテキストの上で続きを当てない）
            if played >= MAX_STEPS || replay.diverged() {
                break;
            }
        }
        self.vim.macro_depth -= 1;
        let visual = self.vim.mode.visual().is_some();
        self.out.extend(replay.coalesce(out, visual));
        self.vim.memory.recording = None;
        self.vim.failed = false;
        if origin_lost {
            self.vim.undo_origin = None;
        }
    }

    /// 再生するマクロの歩。ないか、マクロの中から深く呼びすぎたら失敗にして `None`。
    /// あれば `@@` のために名前を覚える
    fn steps_to_play(&mut self, name: Option<char>) -> Option<Vec<ReplayStep>> {
        let steps = name.and_then(|name| self.macro_steps(name));
        let (Some(name), Some(steps)) = (name, steps) else {
            self.vim.failed = true;
            return None;
        };
        self.vim.memory.last_macro = Some(name);
        if self.vim.macro_depth >= MAX_DEPTH {
            self.vim.failed = true;
            return None;
        }
        Some(steps)
    }

    /// 再生する歩。`:` なら直前の Ex コマンド。記録がなければ `None`
    fn macro_steps(&self, name: char) -> Option<Vec<ReplayStep>> {
        if name == ':' {
            let command = self.vim.memory.last_ex.clone()?;
            return Some(vec![
                ReplayStep::Key(KeyInput::plain(Key::Char(':'), Millis(0))),
                ReplayStep::Submitted(command),
            ]);
        }
        self.vim
            .memory
            .macros
            .get(&name.to_ascii_lowercase())
            .cloned()
    }
}

/// 記録した歩を 1 回だけ当て直す（出た依頼は `out` に足す。コマンドラインは確定した文字列で当て直すので、
/// 入力欄は開かない）。キーが失敗したか、歩の数が上限（`played` が数える）に達したら false
fn play_once(
    vim: &mut Vim,
    replay: &mut Replay<'_>,
    steps: &[ReplayStep],
    out: &mut Vec<VimEffect>,
    played: &mut usize,
) -> bool {
    for step in steps {
        let effects = match step {
            ReplayStep::Key(input) => replay.run(vim, Event::Key(*input)),
            ReplayStep::Typed(text) => replay.type_text(vim, text),
            ReplayStep::Submitted(text) => {
                replay.run(vim, Event::CommandLineSubmitted(text.as_str().into()))
            }
            ReplayStep::Cancelled => replay.run(vim, Event::CommandLineCancelled),
        };
        out.extend(
            effects
                .into_iter()
                .filter(|effect| !matches!(effect, VimEffect::OpenCommandLine(_))),
        );
        *played += 1;
        if vim.failed || *played >= MAX_STEPS {
            return false;
        }
    }
    true
}
