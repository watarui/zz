//! キーを 1 つ受ける入口（[`Vim::press`]）と、コマンドを当てた値（`Step`）を Vim と本文の型に当てる所。
//!
//! Normal と Visual のキーは [`parse`] で読んで `execute` が値（`Step`）にし、打つモードのキーは `typed` が
//! 値にする。どちらも Vim もテキストも書き換えない。Vim と本文の型（[`TextBuffer`]）を書き換えるのは、ここ
//! （`impl Vim` の `&mut self` の関数）だけ。
//!
//! `Step` が続けて流すもの（`.`・マクロ・回数付きの入力の残り）は、`press` の中の待ち行列（`queue.rs` の `Queue`）に積み、
//! 打ったキーと同じ道を通す。元に戻す 1 段は `press` 1 回で、打つモードの間はつなぐ（本文の型のまとまり）。
//!
//! Vim の位置（カーソルと Visual の両端、打つモードの全部のカーソル）は Vim が持ち、キーを受けるたびに、位置から
//! 作った選択を本文の型に書く（`Vim::show`）。Vim の外で選択が変わったら、呼ぶ側が [`Vim::follow`] で知らせる。
//! 本文の型に複数の選択があるとき、Normal と Visual のコマンドは主の選択だけに当て、選択を 1 つにする。

use super::command::{Command, RegisterName};
use super::execute::{escape, execute};
use super::follow::followed;
use super::insert::{rejoined, typed};
use super::motion::Screen;
use super::parse::{Context, Parsed, Pending, Recording, parse};
use super::queue::{Next, Queue, Source};
use super::repeat::{reselect, sized};
use super::state::{LastChange, Mode, Resume, Vim};
use super::step::{Change, Effect, Feed, Queued, Remember, Seam, Step};
use super::text::VimText;
use crate::key::{Key, KeyInput, Millis};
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
    /// 受け付けない・動けない（マクロはここで止まる）。流している途中で止まったときも
    Failed,
    /// Vim のキーでない。アプリに任せる
    Passed,
    /// テキストを変える・打つモードに入るコマンドを、読み取り専用なので断った（流している途中で断ったときも）
    Blocked,
}

/// テキストを変えるコマンドを通すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editing {
    Allowed,
    /// 読み取り専用: テキストを変えるコマンドと、打つモードに入るコマンドを断る
    Blocked,
}

/// 1 つ当てた結果
struct Done {
    taken: Taken,
    effects: Vec<Effect>,
    feeds: Vec<Feed>,
}

impl Done {
    const fn only(taken: Taken) -> Self {
        Self {
            taken,
            effects: Vec::new(),
            feeds: Vec::new(),
        }
    }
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

impl Vim {
    /// キーを 1 つ受ける。打ち終えたコマンドと、続けて流すものを `buffer` に当て、Vim の位置から作った選択を
    /// `buffer` に書く（Vim のキーでなければ書かない）
    pub fn press(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        key: KeyInput,
        editing: Editing,
    ) -> Outcome {
        if !buffer.history().is_open() {
            buffer.history_mut().begin_group();
        }
        // キーとキーの間にテキストが変わっていても、置ける所から始める
        self.settle(buffer.text());
        let mut queue = Queue::default();
        let recording = self.memory.recording.is_some();
        let done = self.item(
            buffer,
            screen,
            Queued::Key(key),
            Source::Pressed,
            editing,
            &mut queue,
        );
        // 記録には、受けたキーを足す（記録を始めた・止めたキーは足さない）
        if recording
            && done.taken != Taken::Passed
            && let Some((_, keys)) = &mut self.memory.recording
        {
            keys.push(key);
        }
        let passed = done.taken == Taken::Passed;
        let mut outcome = Outcome {
            taken: done.taken,
            effects: done.effects,
        };
        self.drain(buffer, screen, editing, &mut queue, &mut outcome);
        if !matches!(self.mode, Mode::Typing(_)) {
            buffer.history_mut().end_group();
        }
        self.settle(buffer.text());
        if !passed {
            self.show(buffer);
        }
        outcome
    }

    /// 待ち行列が空になるまで当てる。流したものが失敗したら枠を捨て、全部を捨てたら失敗にする（読み取り専用で
    /// 断ったなら `Blocked`）
    fn drain(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        editing: Editing,
        queue: &mut Queue,
        outcome: &mut Outcome,
    ) {
        while let Some(next) = queue.next() {
            self.settle(buffer.text());
            match next {
                Next::Item(item, source) => {
                    let done = self.item(buffer, screen, item, source, editing, queue);
                    outcome.effects.extend(done.effects);
                    if done.taken == Taken::Done {
                        continue;
                    }
                    // `.` が途中で止まったら、残った Visual と打つモードを抜ける（選び直しに失敗した Visual と、
                    // 読み取り専用で断った回数付きの入力の残り）
                    if source == Source::Repeat {
                        self.leave_rest(buffer, screen, source, editing);
                    }
                    if done.taken == Taken::Blocked {
                        outcome.taken = Taken::Blocked;
                    }
                    if queue.fail() && outcome.taken != Taken::Blocked {
                        outcome.taken = Taken::Failed;
                    }
                }
                Next::Line(line, _) => {
                    if !self.start_line(buffer.text(), line) {
                        queue.fail();
                    }
                }
                Next::LineDone(source) => self.leave_rest(buffer, screen, source, editing),
                Next::Rejoin(resume, source) => {
                    self.resume = resume;
                    self.rejoin(buffer, source, editing);
                }
                Next::Limit => outcome.taken = Taken::Failed,
            }
        }
    }

    /// 1 つ当て、積むものを待ち行列に積む。`Ctrl-O` のあとのコマンドなら、それが積んだ枠を流し終えてから
    /// （積まなければ今）打つモードに入り直す。Vim が受けなかったキーのあとは入り直さない（マクロに記録しないキー
    /// なので、流したときと同じになるように）
    fn item(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        item: Queued,
        source: Source,
        editing: Editing,
        queue: &mut Queue,
    ) -> Done {
        let paused = self.paused();
        let mut done = match item {
            Queued::Key(key) => self.key(buffer, screen, key, source, editing),
            Queued::Command(command) => {
                let step = execute(self, command, buffer.text(), screen);
                self.take(step, buffer, source, editing, Some(command))
            }
        };
        let feeds = std::mem::take(&mut done.feeds);
        // タブを替える・閉じる・アプリのコマンドを呼んだら、その先は別のタブに当てるものかもしれない
        let leaves = done.effects.iter().any(|effect| {
            matches!(
                effect,
                Effect::Tab(_)
                    | Effect::SaveAndClose
                    | Effect::CloseWithoutSaving
                    | Effect::RunApp(_)
            )
        });
        if leaves {
            queue.clear();
        } else if paused && done.taken != Taken::Passed && !feeds.is_empty() {
            let resume = std::mem::replace(&mut self.resume, Resume::No);
            queue.push(feeds, source, Some(resume));
        } else {
            queue.push(feeds, source, None);
            if paused && done.taken != Taken::Passed {
                self.rejoin(buffer, source, editing);
            }
        }
        done
    }

    /// キーを 1 つ当てる: 打つモードなら `typed`、Normal と Visual なら `parse` で読む
    fn key(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        key: KeyInput,
        source: Source,
        editing: Editing,
    ) -> Done {
        if let Mode::Typing(typing) = &self.mode {
            return match typed(self, typing, key, buffer.text()) {
                Some(step) => self.take(step, buffer, source, editing, None),
                None => Done::only(Taken::Passed),
            };
        }
        let recording = if self.memory.recording.is_some() {
            Recording::Running
        } else {
            Recording::Stopped
        };
        let context = Context {
            keymap: &self.settings.keymap,
            mode: self.command_mode(),
            recording,
        };
        let parsed = parse(&context, self.pending, key);
        self.pending = match parsed {
            Parsed::Incomplete(pending) => pending,
            Parsed::Passed => self.pending,
            _ => Pending::default(),
        };
        match parsed {
            Parsed::Complete(command) => {
                let step = execute(self, command, buffer.text(), screen);
                self.take(step, buffer, source, editing, Some(command))
            }
            Parsed::Escaped => {
                let step = escape(self, buffer.text());
                self.take(step, buffer, source, editing, None)
            }
            Parsed::Refused => Done::only(Taken::Failed),
            Parsed::Passed => Done::only(Taken::Passed),
            Parsed::Incomplete(_) | Parsed::Cancelled => Done::only(Taken::Done),
        }
    }

    /// コマンドを当てた結果を、自分と本文の型に当てる。テキストを先に変え、当てられなければ（編集の範囲が今の
    /// テキストに合わない）ほかは何も当てずに失敗する。当てられたら、覚えることを書き、モード・列・位置を書く。
    /// `command` は parse を通したか流したコマンド（`.` と Visual の選び直しのために覚える）
    fn take(
        &mut self,
        mut step: Step,
        buffer: &mut TextBuffer,
        source: Source,
        editing: Editing,
        command: Option<Command>,
    ) -> Done {
        if let Some(refused) = self.refused(&mut step, source, editing) {
            return Done::only(refused);
        }
        let pressed = source == Source::Pressed;
        if step.seam == Seam::Cut && pressed {
            buffer.history_mut().cut();
        }
        let (change_start, rewound) = match change_text(buffer, step.change) {
            Changed::Refused => return Done::only(Taken::Failed),
            Changed::Done(at) => (at, true),
            Changed::RanOut(at) => (at, false),
        };
        if step.seam == Seam::CutAfter && pressed {
            buffer.history_mut().cut();
        }
        let mut effects = Vec::new();
        for remember in step.remember {
            self.remember(remember, source, &mut effects);
        }
        effects.extend(step.effects);
        let was_visual = self.visual().is_some();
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
        if let Some(command) = command {
            self.note(buffer.text(), command, was_visual, taken, source);
        }
        let feeds = if taken == Taken::Done {
            step.feeds
        } else {
            Vec::new()
        };
        Done {
            taken,
            effects,
            feeds,
        }
    }

    /// `step` を当てないわけ: 読み取り専用なのにテキストを変えるか打つモードに入る（打つモードの途中で読み取り
    /// 専用になったら、抜けられるように編集だけを捨てる）か、マクロと `.` の途中の `u` `Ctrl-R`
    fn refused(&self, step: &mut Step, source: Source, editing: Editing) -> Option<Taken> {
        let was_typing = matches!(self.mode, Mode::Typing(_));
        let typing = matches!(step.mode, Mode::Typing(_));
        if editing == Editing::Blocked && (step.change != Change::None || (typing && !was_typing)) {
            if was_typing && !typing {
                step.change = Change::None;
            } else {
                return Some(Taken::Blocked);
            }
        }
        (source != Source::Pressed && matches!(step.change, Change::Undo(_) | Change::Redo(_)))
            .then_some(Taken::Failed)
    }

    /// 打ったキーのコマンドとして `step` を当てる（テストで、作った値を当てる）
    #[cfg(test)]
    pub(super) fn apply(&mut self, step: Step, buffer: &mut TextBuffer) -> Outcome {
        let done = self.take(step, buffer, Source::Pressed, Editing::Allowed, None);
        Outcome {
            taken: done.taken,
            effects: done.effects,
        }
    }

    /// 選択を作り直すコマンドを覚え、繰り返すコマンドを直前の変更として覚える（成功したとき）。`.` が流した
    /// コマンドは、回数とレジスタだけを残す（`3.` と `"1p` の `.` の、成功したもの）
    fn note(
        &mut self,
        text: &RopeText,
        command: Command,
        was_visual: bool,
        taken: Taken,
        source: Source,
    ) {
        let done = taken == Taken::Done;
        if let Some(commands) = reselect(self, &VimText::new(text), command, was_visual, done) {
            self.memory.reselect = commands;
        }
        if !done || !command.kind.repeats() {
            return;
        }
        match (&mut self.memory.last_change, source) {
            (Some(last), Source::Repeat) if last.command.kind == command.kind => {
                last.command = command;
            }
            (_, Source::Repeat) => {}
            (_, Source::Pressed | Source::Macro) => {
                self.memory.last_change = Some(LastChange {
                    command,
                    visual: was_visual.then(|| self.memory.reselect.as_slice().into()),
                    keys: Vec::new(),
                });
            }
        }
    }

    /// `Ctrl-O` のあとのコマンドを終えた: 打つモードに入ったなら入り直すのをやめ、Normal で打ちかけがなければ
    /// 入り直す。Visual の途中とオペレータ待ちなら持ち越す
    fn rejoin(&mut self, buffer: &mut TextBuffer, source: Source, editing: Editing) {
        let Resume::After { kind, at } = self.resume.clone() else {
            return;
        };
        match self.mode {
            Mode::Typing(_) => self.resume = Resume::No,
            Mode::Normal if self.pending.is_idle() => {
                // 入り直す前に、Normal のカーソルを文字の上へ（最後の語での `w` は行末に置く）
                self.settle(buffer.text());
                let step = rejoined(self, kind, at, buffer.text());
                if self.take(step, buffer, source, editing, None).taken == Taken::Blocked {
                    self.resume = Resume::No;
                }
            }
            Mode::Normal | Mode::Visual(_) => {}
        }
    }

    /// 行ごとの枠を始める: この行の頭へ動く。行がなければ false
    fn start_line(&mut self, text: &RopeText, line: usize) -> bool {
        let text = VimText::new(text);
        if line > text.last_line() {
            return false;
        }
        self.cursor = text.line_range(line).start;
        self.column = None;
        true
    }

    /// 残った打ちかけ・打つモード・Visual と `Ctrl-O` のあとを、Esc と同じ道で抜ける（行ごとの枠の終わりと、
    /// 止まった `.`）。Esc が積むもの（回数付きの入力の残り）は流さない
    fn leave_rest(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        source: Source,
        editing: Editing,
    ) {
        // `Ctrl-O` のあとの Visual は、Esc で入り直してからもう 1 度 Esc で抜ける
        for _ in 0..3 {
            if matches!(self.mode, Mode::Normal) && self.pending.is_idle() && !self.paused() {
                return;
            }
            let escape = Queued::Key(KeyInput::plain(Key::Escape, Millis(0)));
            self.item(
                buffer,
                screen,
                escape,
                source,
                editing,
                &mut Queue::default(),
            );
        }
    }

    /// Vim の外で選択が変わった（クリック・ドラッグ・すべてを選択）。打つモードなら、入力を区切って全部の選択の
    /// 位置で打ち続ける（空でない選択なら、入力を終えて Visual に移り、抜けたら入り直す）。ほかのモードでは、選択が
    /// 空なら Normal、空でなければ Visual にする
    pub fn follow(&mut self, buffer: &mut TextBuffer) {
        let step = followed(self, buffer.text(), buffer.selections());
        self.pending = Pending::default();
        self.take(step, buffer, Source::Pressed, Editing::Allowed, None);
        if let Some(visual) = self.visual() {
            let text = VimText::new(buffer.text());
            self.memory.reselect = sized(&text, visual, self.cursor, None, self.settings.tab_width);
        }
    }

    /// 呼ぶ側が読んだ OS のクリップボードの中身（キーを渡す前に読む）
    pub fn clipboard_read(&mut self, text: &str) {
        self.memory
            .registers
            .clipboard_read(text, self.settings.clipboard);
    }

    /// 覚えることを 1 つ書く。レジスタに書いて OS のクリップボードにも写すなら、それを頼む。`.` の中では、
    /// `".` を書かず、直前の変更は回数とレジスタだけを残す（`3.` の `.` も 3 回打つ。回数の 2 回目からは回数を
    /// 持たずに入り直すので、回数のないものでは回数を消さない）
    fn remember(&mut self, remember: Remember, source: Source, effects: &mut Vec<Effect>) {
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
            Remember::Change(change) if source == Source::Repeat => {
                if let Some(last) = &mut memory.last_change
                    && last.command.kind == change.command.kind
                {
                    last.command = Command {
                        count: change.command.count.or(last.command.count),
                        ..change.command
                    };
                }
            }
            Remember::Change(last) => memory.last_change = Some(last),
            Remember::Inserted(_) if source == Source::Repeat => {}
            Remember::Inserted(inserted) => memory.last_inserted = inserted,
            Remember::InsertMark(mark) => memory.last_insert = Some(mark),
            Remember::Key(key) => memory.typing_keys.push(key),
            Remember::ResetKeys => memory.typing_keys.clear(),
            Remember::Record(name) => {
                let (letter, keys) = match name {
                    RegisterName::Named(letter) => (letter, Vec::new()),
                    RegisterName::Append(letter) => (
                        letter,
                        memory.macros.get(&letter).cloned().unwrap_or_default(),
                    ),
                    _ => return,
                };
                memory.recording = Some((letter, keys));
            }
            Remember::StopRecording => {
                if let Some((letter, keys)) = memory.recording.take() {
                    memory.macros.insert(letter, keys);
                }
            }
            Remember::Played(name) => memory.last_macro = Some(name),
            Remember::Resume(resume) => self.resume = resume,
        }
    }

    /// カーソルを置ける所へ寄せる: 文字（書記素）の頭に置き、Normal なら改行の上と終わりの空の行にも置かない
    fn settle(&mut self, text: &RopeText) {
        let text = VimText::new(text);
        let clamp = |at: usize| text.char_start(at.min(text.len()));
        match &mut self.mode {
            Mode::Normal => {
                self.cursor = text.char_start(text.clamp_normal(self.cursor.min(text.len())));
            }
            Mode::Visual(visual) => {
                visual.anchor = clamp(visual.anchor);
                let line_end = text.line_range(text.line(self.cursor)).end;
                self.cursor = text.char_start(self.cursor.min(line_end));
            }
            Mode::Typing(typing) => {
                self.cursor = clamp(self.cursor);
                typing.start = typing.start.min(text.len());
                for caret in &mut typing.others {
                    caret.at = clamp(caret.at);
                    caret.start = caret.start.min(text.len());
                }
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

/// テキストの変え方を本文の型に当てる（カーソルは前の方の編集の頭）。元に戻す・やり直すは回数分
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
            match buffer.edit(edits.into_vec(), &Selections::cursor(at)) {
                Ok(()) => Changed::Done(None),
                Err(_) => Changed::Refused,
            }
        }
        Change::Undo(times) => rewind(buffer, times, TextBuffer::undo_to_change),
        Change::Redo(times) => rewind(buffer, times, TextBuffer::redo_to_change),
    }
}
