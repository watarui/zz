//! `.` の記録と繰り返し
//!
//! Normal / Visual モードで入力途中のキーがないところからキーを記録し、テキストを変えたら直前の変更として残す。
//! Insert モードに入ったなら、抜けるときに入力した文字列も加える。`.` は記録したキーを処理し直す。
//! Visual モードの選択に当てた変更は、選択を作り直すキーを頭に足して残す（[`Step::record_visual_selection`]）。

use std::ops::Range;

use crate::text::{Buffer, TextSource};
use crate::vim::Vim;
use crate::vim::command::{Command, Reaction};
use crate::vim::input::{Event, Key, KeyInput, Millis, Modifier, View, Viewport};
use crate::vim::state::{Change, Mode, Recording, Visual, VisualKind};
use crate::vim::text::VimText;

use super::Step;
use super::insert::untouched_indent;

/// 記録したキーの頭の回数を `count` に差し替える（`3dw` を `5.` で繰り返すと `5dw`）。
///
/// 記録は入力途中のキーがないところから始まり、テキストを変えたものだけが残る。`0` だけでは
/// 行頭へ動くだけで変更にならないので、記録が `0` で始まることはなく、頭の数字はいつも回数。
fn with_count(keys: &[KeyInput], count: usize, at: Millis) -> Vec<KeyInput> {
    let is_digit = |key: &KeyInput| {
        matches!(key.key, Key::Char(ch) if ch.is_ascii_digit()) && key.modifier == Modifier::None
    };
    let digits = keys.iter().take_while(|key| is_digit(key)).count();
    let rest = &keys[digits..];
    count
        .to_string()
        .chars()
        .map(|digit| KeyInput::plain(Key::Char(digit), at))
        .chain(rest.iter().copied())
        .collect()
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Normal モードの `.`（回数のほかに入力途中のキーがないとき）なら、直前の変更を繰り返して true
    pub(super) fn repeat_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let pending = self.vim.pending;
        let is_repeat = matches!(self.vim.mode, Mode::Normal)
            && !control
            && key == Key::Char('.')
            && pending.operator.is_none()
            && pending.prefix.is_none();
        if is_repeat {
            self.vim.pending.count = None;
            self.repeat_last_change(pending.count, input);
        }
        is_repeat
    }

    /// 変更を `.` で繰り返せるよう、Normal / Visual モードで入力途中のキーがないところからキーを記録する
    pub(super) fn record_key(&mut self, key: Key, control: bool, input: KeyInput) {
        if matches!(self.vim.mode, Mode::Normal | Mode::Visual(_)) && self.vim.pending.is_idle() {
            self.vim.memory.recording = Some(Recording::default());
        }
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.keys.push(KeyInput {
                key,
                modifier: if control {
                    Modifier::Control
                } else {
                    Modifier::None
                },
                at: input.at,
            });
        }
    }

    /// Visual モードの選択に当てた変更（`Vj>` `vd` `Vjc` …）を `.` で繰り返せるよう、選択を作り直すキー。Vim と同じく、`.` はカーソルの位置から同じ大きさを選び直す（行単位なら同じ行数、
    /// 文字単位の 1 行なら同じ文字数、複数行なら同じ行数で最後の行の同じ列まで、矩形なら同じ行数と幅）
    ///
    /// オペレータが上下に動くときの列（矩形の `$`）を忘れる前に作るので、キーを処理する前に呼ぶ
    pub(super) fn visual_selection_keys(&self, visual: Visual, at: Millis) -> Vec<KeyInput> {
        let key = |ch: char| KeyInput::plain(Key::Char(ch), at);
        let repeat = |times: usize, ch: char| -> Vec<KeyInput> {
            if times == 0 {
                return Vec::new();
            }
            times.to_string().chars().chain([ch]).map(key).collect()
        };
        let (lower, upper) = (visual.lower(), visual.upper());
        let lines = self.text.line(upper) - self.text.line(lower);
        let mut keys = vec![match visual.kind {
            VisualKind::Char => key('v'),
            VisualKind::Line => key('V'),
            VisualKind::Block => KeyInput {
                key: Key::Char('v'),
                modifier: Modifier::Control,
                at,
            },
        }];
        keys.extend(repeat(lines, 'j'));
        match visual.kind {
            VisualKind::Line => {}
            VisualKind::Char if lines == 0 => {
                let width = self.text.column(upper) - self.text.column(lower);
                keys.extend(repeat(width, 'l'));
            }
            VisualKind::Char => {
                keys.push(key('0'));
                keys.extend(repeat(self.text.column(upper), 'l'));
            }
            VisualKind::Block => match self.block_columns(visual) {
                (left, Some(right)) => keys.extend(repeat(right - left, 'l')),
                (_, None) => keys.push(key('$')),
            },
        }
        keys
    }

    /// 選択に当てた変更の記録の頭に、選択を作り直すキー（[`Self::visual_selection_keys`]）を足す
    pub(super) fn record_visual_selection(&mut self, keys: Vec<KeyInput>) {
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.keys.splice(0..0, keys);
        }
    }

    /// キーを処理したあと、記録中の変更を確定するか捨てる
    pub(super) fn finish_recording(&mut self) {
        let memory = &mut self.vim.memory;
        let Some(recording) = &memory.recording else {
            return;
        };
        match self.vim.mode {
            Mode::Normal if self.vim.pending.is_idle() => {
                let changed = recording.operated
                    || self
                        .out
                        .iter()
                        .any(|command| matches!(command, Command::Replace { .. }));
                if changed {
                    memory.last_change = Some(Change {
                        keys: recording.keys.clone(),
                        inserted: None,
                    });
                }
                memory.recording = None;
            }
            // 入力途中のキーがある間（`V3>` の `3`）と、Insert モードを抜けるまでは記録を続ける
            Mode::Normal | Mode::Insert(_) => {}
            Mode::Visual(_) if !self.vim.pending.is_idle() => {}
            Mode::Visual(_) | Mode::CommandLine(_) => memory.recording = None,
        }
    }

    /// Insert モードを抜けるときに、記録中の変更に入力した文字列を加えて確定する
    pub(super) fn record_inserted_text(&mut self, end: usize) {
        let Some(Recording {
            keys,
            insert_start: Some(start),
            ..
        }) = self.vim.memory.recording.take()
        else {
            return;
        };
        let inserted = if end > start && end <= self.text.len() {
            self.text.substring(start..end)
        } else {
            String::new()
        };
        self.vim.memory.last_change = Some(Change {
            keys,
            inserted: Some(inserted),
        });
    }

    /// `.`: 記録したキーを、テキストに当てながら順に処理し直す。
    /// 回数を付けたら、元の回数の代わりに使う（`s<Esc>2.` は `2s`、`ix<Esc>3.` は `3ix<Esc>`。Vim と同じ）。
    ///
    /// キーごとに前のキーの編集を当てたテキストが要るので、ここだけはテキストを写す。
    fn repeat_last_change(&mut self, count: Option<usize>, input: KeyInput) {
        let Some(mut change) = self.vim.memory.last_change.clone() else {
            return;
        };
        if let Some(count) = count {
            change.keys = with_count(&change.keys, count, input.at);
        }
        let mut replay = Replay::new(self);
        for key in &change.keys {
            self.out.extend(replay.run(self.vim, Event::Key(*key)));
        }
        if matches!(self.vim.mode, Mode::Insert(_)) {
            let inserted = change.inserted.unwrap_or_default();
            self.out.extend(replay.type_text(self.vim, &inserted));
            let escape = KeyInput::plain(Key::Escape, input.at);
            self.out.extend(replay.run(self.vim, Event::Key(escape)));
        }
    }
}

/// `.` とマクロの再生で、キーごとに依頼を当てていくテキスト（エディタの代わり）。
///
/// キーごとに前のキーの編集を当てたテキストが要るので、テキストを写して持つ
pub(super) struct Replay {
    buffer: Buffer,
    selection: Range<usize>,
    viewport: Viewport,
}

impl Replay {
    pub(super) fn new<T: TextSource + ?Sized>(step: &Step<'_, '_, T>) -> Self {
        Self {
            buffer: Buffer::new(step.text.substring(0..step.text.len())),
            selection: step.view.selection.clone(),
            viewport: step.view.viewport.clone(),
        }
    }

    /// Insert モードで打った文字列を、キーを通さずにまとめて入れる（Insert モードでなければ何もしない）
    pub(super) fn type_text(&mut self, vim: &mut Vim, inserted: &str) -> Vec<Command> {
        let Mode::Insert(insert) = &mut vim.mode else {
            return Vec::new();
        };
        let at = self.selection.start;
        // 改行から始まる入力（`o` のすぐあとの Enter）なら、打ったときと同じく、何も打っていない字下げを消して入れる
        let start = if inserted.starts_with('\n') {
            let text = VimText::new(&self.buffer);
            untouched_indent(&text, &insert.on_leave, at, at).map_or(at, |indent| indent.start)
        } else {
            at
        };
        // 打ったので、自動の字下げはもう消さない
        if !inserted.is_empty() {
            insert.typed();
        }
        let commands = vec![
            Command::Replace {
                range: start..at,
                text: inserted.to_string(),
            },
            Command::MoveCursor(start + inserted.len()),
        ];
        self.apply(&commands);
        commands
    }

    pub(super) fn run(&mut self, vim: &mut Vim, event: Event<'_>) -> Vec<Command> {
        let view = View {
            text: &self.buffer,
            selection: self.selection.clone(),
            viewport: self.viewport.clone(),
        };
        let commands = match vim.handle(event, &view) {
            Reaction::Handled(commands) => commands,
            Reaction::PassThrough => Vec::new(),
        };
        self.apply(&commands);
        commands
    }

    fn apply(&mut self, commands: &[Command]) {
        for command in commands {
            match command {
                Command::MoveCursor(offset) => self.selection = *offset..*offset,
                Command::Select(range) => self.selection = range.clone(),
                Command::Replace { range, text } => {
                    self.buffer.replace(range.clone(), text);
                    let end = range.start + text.len();
                    self.selection = end..end;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn keys(text: &str) -> Vec<KeyInput> {
        text.chars()
            .map(|ch| KeyInput::plain(Key::Char(ch), Millis(0)))
            .collect()
    }

    #[test]
    fn count_replaces_the_recorded_count() {
        assert_eq!(with_count(&keys("3dw"), 5, Millis(0)), keys("5dw"));
        assert_eq!(with_count(&keys("12x"), 2, Millis(0)), keys("2x"));
    }

    #[test]
    fn count_is_put_in_front_when_none_was_recorded() {
        assert_eq!(with_count(&keys("dw"), 5, Millis(0)), keys("5dw"));
    }

    proptest! {
        /// 同じ回数で差し替え直しても変わらない
        #[test]
        fn replacing_the_count_is_idempotent(recorded in "([1-9][0-9]{0,2})?[a-z]{1,4}", count in 1usize..1000) {
            let once = with_count(&keys(&recorded), count, Millis(0));
            prop_assert_eq!(with_count(&once, count, Millis(0)), once.clone());
        }
    }
}
