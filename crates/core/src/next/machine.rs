//! キーを 1 つ受ける入口（[`Vim::press`]）と、コマンドを当てた値（`Step`）を Vim と本文の型に当てる所。
//!
//! キーは [`parse`] で読み、打ち終えたコマンドは `execute` が値（`Step`）にする。`execute` は Vim もテキストも
//! 書き換えない。Vim と本文の型（[`TextBuffer`]）を書き換えるのは、ここ（`impl Vim` の `&mut self` の関数）だけ。
//! Vim の位置（カーソルと Visual の両端）は Vim が持ち、キーを受けるたびに、位置から作った選択を本文の型に書く
//! （`Vim::show`）。Vim の外で選択が変わったら、呼ぶ側が [`Vim::follow`] で知らせる。
//!
//! 本文の型に複数の選択があるとき、Normal と Visual のコマンドは主の選択だけに当て、選択を 1 つにする。

use super::command::VisualKind;
use super::execute::{escape, execute};
use super::motion::Screen;
use super::parse::{Context, Parsed, Pending, Recording, parse};
use super::state::{Mode, Vim, Visual};
use super::step::{Change, Effect, Remember, Step};
use super::text::VimText;
use crate::key::KeyInput;
use crate::text::{RopeText, Selections, TextBuffer};
use crate::user_text::UserText;

/// キーを受けた結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub taken: Taken,
    /// 呼ぶ側（Shell）に頼むもの
    pub effects: Vec<Effect>,
}

/// キーを受けたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// 受けた（打ちかけも含む）
    Done,
    /// 受け付けない・動けない（マクロはここで止まる）
    Failed,
    /// Vim のキーでない。アプリに任せる
    Passed,
}

/// テキストを変えた結果
enum Changed {
    /// 当てた（戻した・やり直した最後の変更の頭。戻していなければ `None`）
    Done(Option<usize>),
    /// 元に戻す・やり直すが、回数の途中で尽きた（戻した分は残す）
    RanOut(Option<usize>),
    /// 編集を当てられなかった（範囲が今のテキストに合わない）。何も変えていない
    Refused,
}

impl Outcome {
    const fn only(taken: Taken) -> Self {
        Self {
            taken,
            effects: Vec::new(),
        }
    }
}

impl Vim {
    /// キーを 1 つ受ける。打ち終えたコマンドは `buffer` に当て、Vim の位置から作った選択を `buffer` に書く
    pub fn press(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        input: KeyInput,
    ) -> Outcome {
        // キーとキーの間にテキストが変わっていても、置ける所から始める
        self.settle(buffer.text());
        let context = Context {
            keymap: &self.settings.keymap,
            mode: self.command_mode(),
            recording: Recording::Stopped,
        };
        let parsed = parse(&context, self.pending, input);
        self.pending = match parsed {
            Parsed::Incomplete(pending) => pending,
            Parsed::Passed => self.pending,
            _ => Pending::default(),
        };
        let outcome = match parsed {
            Parsed::Incomplete(_) | Parsed::Cancelled => Outcome::only(Taken::Done),
            Parsed::Complete(command) => {
                let step = execute(self, command, buffer.text(), screen);
                self.take(step, buffer)
            }
            Parsed::Escaped => {
                let step = escape(self, buffer.text());
                self.take(step, buffer)
            }
            Parsed::Refused => Outcome::only(Taken::Failed),
            Parsed::Passed => Outcome::only(Taken::Passed),
        };
        self.settle(buffer.text());
        self.show(buffer);
        outcome
    }

    /// Vim の外で選択が変わった（クリック・ドラッグ・すべてを選択）。選択が空なら Normal モードでそこに置き、
    /// 空でなければ Visual モードにする。テキストの全部を選んだなら、全部の行の行単位の Visual（`ggVG` と同じ）。
    /// Visual の中なら、抜ける前の選択を `gv` のために覚える（Neovim でクリックして抜けたときと同じ）
    pub fn follow(&mut self, buffer: &TextBuffer) {
        let text = VimText::new(buffer.text());
        if let Some(last) = self.left_visual(&text) {
            self.memory.last_visual = Some(last);
        }
        let selection = buffer.selections().primary();
        self.pending = Pending::default();
        if selection.is_empty() {
            self.mode = Mode::Normal;
            self.cursor = text.clamp_normal(selection.head());
        } else if selection.start() == 0 && selection.end() >= text.content_end() {
            self.mode = Mode::Visual(Visual {
                kind: VisualKind::Line,
                anchor: 0,
            });
            self.cursor = text.line_range(text.last_line()).start;
        } else {
            // 動く側の端は選択の最後の文字（選択は終わりの文字を含まない）
            let (anchor, head) = if selection.head() >= selection.anchor() {
                (selection.anchor(), text.previous(selection.head()))
            } else {
                (text.previous(selection.anchor()), selection.head())
            };
            self.mode = Mode::Visual(Visual {
                kind: VisualKind::Char,
                anchor,
            });
            self.cursor = head;
        }
        self.column = None;
    }

    /// 呼ぶ側が読んだ OS のクリップボードの中身（キーを渡す前に読む）
    pub fn clipboard_read(&mut self, text: &str) {
        self.memory
            .registers
            .clipboard_read(text, self.settings.clipboard);
    }

    /// コマンドを当てた結果を、自分と本文の型に当てる。テキストを先に変え、当てられなければ（編集の範囲が今の
    /// テキストに合わない）ほかは何も当てずに失敗する。当てられたら、覚えることを書き、モード・列・位置を書く
    pub(super) fn take(&mut self, step: Step, buffer: &mut TextBuffer) -> Outcome {
        let (change_start, rewound) = match change_text(buffer, step.change) {
            Changed::Refused => return Outcome::only(Taken::Failed),
            Changed::Done(at) => (at, true),
            Changed::RanOut(at) => (at, false),
        };
        let mut effects = Vec::new();
        for remember in step.remember {
            self.remember(remember, &mut effects);
        }
        effects.extend(step.effects);
        self.mode = step.mode;
        self.column = step.column;
        self.cursor = step.place.offset(
            &VimText::new(buffer.text()),
            change_start.unwrap_or(self.cursor),
            self.settings.tab_width,
        );
        let taken = if rewound && step.result.is_ok() {
            Taken::Done
        } else {
            Taken::Failed
        };
        Outcome { taken, effects }
    }

    /// 覚えることを 1 つ書く。レジスタに書いて OS のクリップボードにも写すなら、それを頼む
    fn remember(&mut self, remember: Remember, effects: &mut Vec<Effect>) {
        let memory = &mut self.memory;
        match remember {
            Remember::Register {
                name,
                register,
                source,
            } => {
                let copied =
                    memory
                        .registers
                        .write(name, register, source, self.settings.clipboard);
                effects.extend(
                    copied.map(|copied| Effect::CopyToClipboard(UserText::new(copied.text))),
                );
            }
            Remember::Mark(letter, mark) => memory.marks.set_letter(letter, mark),
            Remember::Context(mark) => memory.marks.set_context(mark),
            Remember::Jump(mark) => memory.jumps.push(mark),
            Remember::Jumps(jumps) => memory.jumps = jumps,
            Remember::Find(find, target) => memory.last_find = Some((find, target)),
            Remember::Visual(last) => memory.last_visual = Some(last),
        }
    }

    /// カーソルを置ける所へ寄せる: 文字（書記素）の頭に置き、Normal なら改行の上と終わりの空の行にも置かない
    fn settle(&mut self, text: &RopeText) {
        let text = VimText::new(text);
        match &mut self.mode {
            Mode::Normal => {
                self.cursor = text.char_start(text.clamp_normal(self.cursor.min(text.len())));
            }
            Mode::Visual(visual) => {
                visual.anchor = text.char_start(visual.anchor.min(text.len()));
                let line_end = text.line_range(text.line(self.cursor)).end;
                self.cursor = text.char_start(self.cursor.min(line_end));
            }
        }
    }

    /// Vim の位置から作った選択を本文の型に書く（同じなら書かない）
    fn show(&self, buffer: &mut TextBuffer) {
        let selections = self.selections(buffer.text());
        if *buffer.selections() != selections {
            buffer.select(&selections);
        }
    }
}

/// テキストの変え方を本文の型に当てる。編集は前と後を区切って元に戻す 1 段にする（カーソルは前の方の編集の頭）。
/// 元に戻す・やり直すは回数分
fn change_text(buffer: &mut TextBuffer, change: Change) -> Changed {
    let rewind =
        |buffer: &mut TextBuffer, times: usize, one: fn(&mut TextBuffer) -> Option<usize>| {
            let mut last = None;
            for _ in 0..times {
                match one(buffer) {
                    Some(at) => last = Some(at),
                    None => return Changed::RanOut(last),
                }
            }
            Changed::Done(last)
        };
    match change {
        Change::None => Changed::Done(None),
        Change::Edits(edits) => {
            let at = edits.front();
            buffer.seal();
            let result = buffer.edit(edits.into_vec(), &Selections::cursor(at));
            buffer.seal();
            match result {
                Ok(()) => Changed::Done(None),
                Err(_) => Changed::Refused,
            }
        }
        Change::Undo(times) => rewind(buffer, times, TextBuffer::undo_to_change),
        Change::Redo(times) => rewind(buffer, times, TextBuffer::redo_to_change),
    }
}
