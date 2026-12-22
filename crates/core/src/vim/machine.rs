//! キーを 1 つ受ける入口（[`Vim::press`]）と、コマンドを当てた値（`Step`）を Vim と本文の型に当てる所。
//!
//! Normal と Visual のキーは [`parse`] で読んで `execute` が値（`Step`）にし、打つモードのキーは `typed` が
//! 値にする。どちらも Vim もテキストも書き換えない。Vim と本文の型（[`TextBuffer`]）を書き換えるのは、ここ
//! （`impl Vim` の `&mut self` の関数）だけ。
//!
//! `Step` が続けて流すもの（`.`・マクロ・回数付きの入力の残り・`:g`・`:norm`・`@:`）は、`press` の中の待ち行列
//! （`queue.rs` の `Queue`）に積み、打ったキーと同じく当てる。元に戻す 1 段は `press` 1 回で、打つモードの間は
//! つなぐ（本文の型のまとまり）。編集を当てるたびに、待ち行列の行ごとの枠のまだ流していない行と、印の行を追う
//! （`renumber.rs`）。
//!
//! Vim の位置（カーソルと Visual の両端、打つモードの全部のカーソル）は Vim が持ち、キーを受けるたびに、位置から
//! 作った選択を本文の型に書く（`Vim::show`）。Vim の外で選択が変わったら、呼ぶ側が [`Vim::follow`] で知らせる。
//! 本文の型に複数の選択があるとき、Normal と Visual のコマンドは主の選択だけに当て、選択を 1 つにする。
//!
//! コマンドライン（`/` `?` `:`）は、キーで打つ（`press`）ほかに、呼ぶ側の入力欄で打って [`Vim::command_line`] で
//! 渡せる。どちらの入口も同じ `run` を通り、`run` の前と後のモードを比べて、コマンドラインを開く・閉じる頼みを出す。

use std::ops::Range;

use super::command::{Command, CommandLineKind, RegisterName, VisualKind};
use super::command_line::{cancelled, changed, ex, keyed, recorded_keys, submitted};
use super::ex::AppRequest;
use super::execute::{escape, execute};
use super::follow::followed;
use super::incoming::AskedText;
use super::insert::{rejoined, typed};
use super::mark::Mark;
use super::motion::Screen;
use super::parse::{Parsed, Pending, parse};
use super::queue::{Next, Queue, Source};
use super::renumber::Renumbering;
use super::repeat::{reselect, sized};
use super::state::{Caret, CommandLine, LastChange, Mode, Resume, SearchReading, Settings, Vim};
use super::step::{Change, Effect, Feed, GlobalInner, GlobalRun, Queued, Remember, Seam, Step};
use super::text::{DisplayColumn, VimText};
use crate::key::{Key, KeyInput, Millis};
use crate::text::{Edit, RopeText, Selection, Selections, TextBuffer, TextSource as _};
use crate::transform::command_output::moved_through;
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

/// 呼ぶ側の入力欄で打ったコマンドライン（検索バー・パレット）。改行を含む文字列（貼り付け）は、最初の行だけを読む
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandLineInput {
    /// 打った文字列が変わった（読み方は、検索バーのボタンで決めたもの）
    Changed {
        text: String,
        reading: SearchReading,
    },
    /// Enter で確定した
    Submitted {
        text: String,
        reading: SearchReading,
    },
    /// Esc で閉じた
    Cancelled,
}

/// `run` に渡すもの
enum Entry {
    Key(KeyInput),
    /// 入力欄で打ったコマンドラインと、その時刻
    Line(CommandLineInput, Millis),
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
        self.run(buffer, screen, Entry::Key(key), editing)
    }

    /// 呼ぶ側の入力欄で打ったコマンドラインを受ける（`at` は受けた時刻）。キーで打ったのと同じく当てる。コマンド
    /// ラインを開いていなければ受けない（`Passed`）。マクロの記録には、確定した文字列を文字のキーの列と Enter として
    /// （取り消したら Esc を）足す
    pub fn command_line(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        input: CommandLineInput,
        at: Millis,
        editing: Editing,
    ) -> Outcome {
        self.run(buffer, screen, Entry::Line(input, at), editing)
    }

    /// 入口（`press` と `command_line`）が受けたものを当て、続けて流すものを流す。元に戻す段は、打つモードの
    /// 間のほかは、ここで区切る。前と後でコマンドラインを開いた・閉じたなら、その頼みを出す
    fn run(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        entry: Entry,
        editing: Editing,
    ) -> Outcome {
        if !buffer.history().is_open() {
            buffer.history_mut().begin_group();
        }
        // キーとキーの間にテキストが変わっていても、置ける所から始める
        self.settle(buffer.text());
        let before = self.command_line_kind();
        let mut queue = Queue::default();
        let recording = self.memory.recording.is_some();
        let (done, keys) = match entry {
            Entry::Key(key) => {
                let item = Queued::Key(key);
                let done = self.item(buffer, screen, item, Source::Pressed, editing, &mut queue);
                (done, vec![key])
            }
            Entry::Line(input, at) => self.line(buffer, &input, at, editing, &mut queue),
        };
        // 記録には、受けたキーを足す（記録を始めた・止めたキーは足さない）
        if recording
            && done.taken != Taken::Passed
            && let Some((_, recorded)) = &mut self.memory.recording
        {
            recorded.extend(keys);
        }
        let passed = done.taken == Taken::Passed;
        let mut outcome = Outcome {
            taken: done.taken,
            effects: done.effects,
        };
        let fed = self.drain(buffer, screen, editing, &mut queue, &mut outcome);
        // 流し終えてもコマンドラインが開いたままなら、閉じる
        if fed && matches!(self.mode, Mode::CommandLine(_)) {
            self.leave_rest(buffer, screen, Source::Macro, editing, &mut queue);
        }
        if !matches!(self.mode, Mode::Typing(_)) {
            buffer.history_mut().end_group();
        }
        self.settle(buffer.text());
        if !passed {
            self.show(buffer);
        }
        for effect in &mut outcome.effects {
            if let Effect::AppAsOf { request, asked } = effect
                && asked.revision() == buffer.revision()
            {
                *effect = Effect::App(request.clone());
            }
        }
        match (before, &self.mode) {
            (None, Mode::CommandLine(line)) => outcome.effects.push(Effect::OpenCommandLine {
                kind: line.kind(),
                text: UserText::new(line.text().to_string()),
            }),
            (Some(_), mode) if !matches!(mode, Mode::CommandLine(_)) => {
                outcome.effects.push(Effect::CloseCommandLine);
            }
            _ => {}
        }
        outcome
    }

    /// 開いているコマンドラインの種類
    fn command_line_kind(&self) -> Option<CommandLineKind> {
        match &self.mode {
            Mode::CommandLine(line) => Some(line.kind()),
            _ => None,
        }
    }

    /// 入力欄で打ったコマンドラインを当てる。当てた結果と、マクロの記録に足すキーを返す
    fn line(
        &mut self,
        buffer: &mut TextBuffer,
        input: &CommandLineInput,
        at: Millis,
        editing: Editing,
        queue: &mut Queue,
    ) -> (Done, Vec<KeyInput>) {
        let Mode::CommandLine(line) = &self.mode else {
            return (Done::only(Taken::Passed), Vec::new());
        };
        let keys = recorded_keys(line, input, at);
        let paused = self.paused();
        let text = buffer.text();
        let step = match input {
            CommandLineInput::Changed {
                text: typed,
                reading,
            } => changed(self, line, typed, *reading, text),
            CommandLineInput::Submitted {
                text: typed,
                reading,
            } => submitted(self, line, typed, *reading, at, text),
            CommandLineInput::Cancelled => cancelled(self, line, text),
        };
        let done = self.take(step, buffer, Source::Pressed, editing, None, queue);
        (
            self.proceed(done, buffer, Source::Pressed, editing, queue, paused),
            keys,
        )
    }

    /// 待ち行列が空になるまで当てる。流したものが失敗したら枠を捨て、全部を捨てたら失敗にする（読み取り専用で
    /// 断ったなら `Blocked`）。何か流したら true
    fn drain(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        editing: Editing,
        queue: &mut Queue,
        outcome: &mut Outcome,
    ) -> bool {
        let mut fed = false;
        while let Some(next) = queue.next() {
            fed = true;
            self.settle(buffer.text());
            match next {
                Next::Item(item, source) => {
                    let was_typing = matches!(self.mode, Mode::Typing(_));
                    let done = self.item(buffer, screen, item, source, editing, queue);
                    outcome.effects.extend(done.effects);
                    self.check_first_normal(buffer.text(), queue);
                    if done.taken == Taken::Done {
                        continue;
                    }
                    // `.` が途中で止まったら、残った Visual と打つモードを抜ける（選び直しに失敗した Visual と、
                    // 読み取り専用で断った回数付きの入力の残り）。失敗しても打つモードに入るコマンド（`"/cw`）なら、
                    // 入ったところで止まる（Neovim は残りのキーを捨てる）
                    let entered = !was_typing && matches!(self.mode, Mode::Typing(_));
                    if source == Source::Repeat && !entered {
                        self.leave_rest(buffer, screen, source, editing, queue);
                    }
                    if done.taken == Taken::Blocked {
                        outcome.taken = Taken::Blocked;
                    }
                    if queue.fail() && outcome.taken != Taken::Blocked {
                        outcome.taken = Taken::Failed;
                    }
                }
                Next::Line(line, _) => {
                    if !self.start_line(buffer.text(), line) && queue.fail() {
                        outcome.taken = Taken::Failed;
                    }
                }
                Next::RoundDone(source) => {
                    self.leave_rest(buffer, screen, source, editing, queue);
                    if queue.ends_global_normal() {
                        self.settle(buffer.text());
                        self.check_first_normal(buffer.text(), queue);
                        self.column = Some(self.kept_column(&VimText::new(buffer.text())));
                    }
                }
                Next::GlobalDone(run) => self.global_done(buffer.text(), run),
                Next::Rejoin(resume, source) => {
                    self.resume = resume;
                    self.rejoin(buffer, source, editing, queue);
                }
                Next::Limit => outcome.taken = Taken::Failed,
            }
        }
        fed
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
        let done = match item {
            Queued::Key(key) => self.key(buffer, screen, key, source, editing, queue),
            Queued::Command(command) => {
                let step = execute(self, command, buffer.text(), screen);
                self.take(step, buffer, source, editing, Some(command), queue)
            }
            Queued::Ex(input, within) => {
                let step = ex(self, &input, within, buffer.text());
                self.take(step, buffer, source, editing, None, queue)
            }
        };
        self.proceed(done, buffer, source, editing, queue, paused)
    }

    /// 当てた結果 `done` が積むものを待ち行列に積む。`paused` は、当てる前に `Ctrl-O` のあとだったか
    fn proceed(
        &mut self,
        mut done: Done,
        buffer: &mut TextBuffer,
        source: Source,
        editing: Editing,
        queue: &mut Queue,
        paused: bool,
    ) -> Done {
        let feeds = std::mem::take(&mut done.feeds);
        // タブを替える・閉じる・アプリのコマンドを呼んだら、その先は別のタブに当てるものかもしれない
        let leaves = done.effects.iter().any(|effect| match effect {
            Effect::RunApp(_) => true,
            Effect::App(request) => request.leaves(),
            _ => false,
        });
        if leaves {
            queue.clear();
        } else if paused && done.taken != Taken::Passed && !feeds.is_empty() {
            let resume = std::mem::replace(&mut self.resume, Resume::No);
            queue.push(feeds, source, Some(resume));
        } else {
            queue.push(feeds, source, None);
            if paused && done.taken != Taken::Passed {
                self.rejoin(buffer, source, editing, queue);
            }
        }
        done
    }

    /// キーを 1 つ当てる: 打つモードなら `typed`、コマンドラインなら `keyed`、Normal と Visual なら `parse` で読む
    fn key(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        key: KeyInput,
        source: Source,
        editing: Editing,
        queue: &mut Queue,
    ) -> Done {
        let step = match &self.mode {
            Mode::Typing(typing) => Some(typed(self, typing, key, source, buffer.text())),
            Mode::CommandLine(line) => Some(keyed(self, line, key, buffer.text())),
            Mode::Normal | Mode::Visual(_) => None,
        };
        if let Some(step) = step {
            return match step {
                Some(step) => self.take(step, buffer, source, editing, None, queue),
                None => Done::only(Taken::Passed),
            };
        }
        let parsed = parse(&self.context(), self.pending, key);
        self.pending = match parsed {
            Parsed::Incomplete(pending) => pending,
            Parsed::Passed => self.pending,
            _ => Pending::default(),
        };
        match parsed {
            Parsed::Complete(command) => {
                let step = execute(self, command, buffer.text(), screen);
                self.take(step, buffer, source, editing, Some(command), queue)
            }
            Parsed::Escaped => {
                let step = escape(self, buffer.text());
                self.take(step, buffer, source, editing, None, queue)
            }
            Parsed::Refused => Done::only(Taken::Failed),
            Parsed::Passed => Done::only(Taken::Passed),
            Parsed::Incomplete(_) | Parsed::Cancelled => Done::only(Taken::Done),
        }
    }

    /// コマンドを当てた結果を、自分と本文の型に当てる。テキストを先に変え、当てられなければ（編集の範囲が今の
    /// テキストに合わない）ほかは何も当てずに失敗する。当てられたら、編集に合わせて印と待ち行列の行を追い、覚える
    /// ことを書き（位置は当てたあとのテキストのもの）、モード・列・位置を書く。`command` は parse を通したか流した
    /// コマンド（`.` と Visual の選び直しのために覚える）
    fn take(
        &mut self,
        mut step: Step,
        buffer: &mut TextBuffer,
        source: Source,
        editing: Editing,
        command: Option<Command>,
        queue: &mut Queue,
    ) -> Done {
        if let Some(refused) = self.refused(&mut step, source, editing) {
            // コマンドラインからなら、閉じることだけを当てる（断られた `:d` のあとに、コマンドラインのまま
            // 残らないように）。テキストに触れずに覚えること（直前の検索・`":`）は覚える。知らせと Shell への
            // 頼みごとは出さない（変えていないのに「2 substitutions」などと知らせないように）
            if let (Taken::Blocked, Mode::CommandLine(line)) = (refused, &self.mode) {
                let mut closing = cancelled(self, line, buffer.text());
                closing.remember = step
                    .remember
                    .into_iter()
                    .filter(|remember| {
                        matches!(
                            remember,
                            Remember::Search(_)
                                | Remember::Highlight(_)
                                | Remember::Case(_)
                                | Remember::Ex(_)
                        )
                    })
                    .collect();
                let done = self.take(closing, buffer, source, editing, None, queue);
                return Done {
                    taken: Taken::Blocked,
                    ..done
                };
            }
            return Done::only(refused);
        }
        let pressed = source == Source::Pressed;
        if step.seam == Seam::Cut && pressed {
            buffer.history_mut().cut();
        }
        let renumbering = match &step.change {
            Change::Edits(edits) => {
                Renumbering::new(edits.as_slice(), buffer.text()).with_moved(step.moved)
            }
            Change::None | Change::Undo(_) | Change::Redo(_) => Renumbering::default(),
        };
        let (change_start, rewound) = match change_text(buffer, step.change) {
            Changed::Refused => return Done::only(Taken::Failed),
            Changed::Done(at) => (at, true),
            Changed::RanOut(at) => (at, false),
        };
        if !renumbering.is_empty() {
            self.memory.renumber(&renumbering);
            queue.renumber(&renumbering);
        }
        if step.seam == Seam::CutAfter && pressed {
            buffer.history_mut().cut();
        }
        if step.substituted {
            queue.note_substituted();
        }
        let mut effects = Vec::new();
        for remember in step.remember {
            self.remember(remember, source, &step.yanked, &mut effects);
        }
        effects.extend(step.effects.into_iter().map(|effect| match effect {
            // 流したものなら、このあとの残りのキーがテキストを変えるかもしれない（変えなければ `run` が戻す）
            Effect::App(request) if !pressed && request.writes_text() => Effect::AppAsOf {
                request,
                asked: AskedText::of(buffer),
            },
            effect => effect,
        }));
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

    /// `step` を当てないわけ: 読み取り専用なのにテキストを変えるか打つモードに入るか、テキストを変える頼みごと
    /// （`:r` `:{範囲}!`）を出す（打つモードの途中で読み取り専用になったら、抜けられるように編集だけを捨てる）か、
    /// マクロと `.` の途中の `u` `Ctrl-R`
    fn refused(&self, step: &mut Step, source: Source, editing: Editing) -> Option<Taken> {
        let was_typing = matches!(self.mode, Mode::Typing(_));
        let typing = matches!(step.mode, Mode::Typing(_));
        let requests_edit = step.effects.iter().any(|effect| {
            matches!(
                effect,
                Effect::App(AppRequest::InsertLines { .. } | AppRequest::Filter { .. })
            )
        });
        if editing == Editing::Blocked
            && (step.change != Change::None || (typing && !was_typing) || requests_edit)
        {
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
        let done = self.take(
            step,
            buffer,
            Source::Pressed,
            Editing::Allowed,
            None,
            &mut Queue::default(),
        );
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
    fn rejoin(
        &mut self,
        buffer: &mut TextBuffer,
        source: Source,
        editing: Editing,
        queue: &mut Queue,
    ) {
        let Resume::After { kind, at } = self.resume.clone() else {
            return;
        };
        match self.mode {
            Mode::Typing(_) => self.resume = Resume::No,
            Mode::Normal if self.pending.is_idle() => {
                // 入り直す前に、Normal のカーソルを文字の上へ（最後の語での `w` は行末に置く）
                self.settle(buffer.text());
                let step = rejoined(self, kind, at, buffer.text());
                if self.take(step, buffer, source, editing, None, queue).taken == Taken::Blocked {
                    self.resume = Resume::No;
                }
            }
            Mode::Normal | Mode::Visual(_) | Mode::CommandLine(_) => {}
        }
    }

    /// 行ごとの枠の回を始める: この行の頭へ動く（上下に動くときに保つ列は変えない。Neovim と同じ）。行がなければ false
    fn start_line(&mut self, text: &RopeText, line: usize) -> bool {
        let text = VimText::new(text);
        if line > text.last_line() {
            return false;
        }
        self.cursor = text.line_range(line).start;
        true
    }

    /// 中が `:norm` の `:g` で、最初の Normal のコマンドを終えたら、飛ぶ前の位置を確かめる
    fn check_first_normal(&mut self, text: &RopeText, queue: &mut Queue) {
        if matches!(self.mode, Mode::Typing(_) | Mode::CommandLine(_))
            || !self.pending.ends_normal_command()
        {
            return;
        }
        if let Some(run) = queue.global()
            && run.inner == GlobalInner::Normal
        {
            self.check_context(text, run.previous.take());
        }
    }

    /// `:g` を流し終えた: 中の `:s` が置き換えたなら、今の行の最初の空白でない文字へ動く。飛ぶ前の位置を確かめる
    fn global_done(&mut self, text: &RopeText, run: GlobalRun) {
        if run.substituted {
            let text = VimText::new(text);
            self.cursor = text.first_non_blank(text.line(self.cursor));
            self.column = None;
            self.settle(text.source());
        }
        self.check_context(text, run.previous);
    }

    /// `''` がカーソルと同じ所か、`''` の行が消えていたら、`:g` の前の `''` に戻す（Neovim の `checkpcmark`）
    fn check_context(&mut self, text: &RopeText, previous: Option<Mark>) {
        let Some(previous) = previous else {
            return;
        };
        let cursor = Mark::at(&VimText::new(text), self.cursor);
        let marks = &mut self.memory.marks;
        if marks.context().is_none_or(|mark| mark == cursor) {
            marks.set_context(previous);
        }
    }

    /// 残った打ちかけ・打つモード・Visual と `Ctrl-O` のあとを、Esc と同じく抜ける（`:norm` と行単位の Visual の
    /// `@` の回の終わりと、止まった `.`）。Esc が積むもの（回数付きの入力の残り）は流さない。Esc の編集（打つモード
    /// を抜けるときに消す字下げ）でも、待ち行列の行を追う
    fn leave_rest(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        source: Source,
        editing: Editing,
        queue: &mut Queue,
    ) {
        // `Ctrl-O` のあとの Visual は、Esc で入り直してからもう 1 度 Esc で抜ける
        for _ in 0..3 {
            if matches!(self.mode, Mode::Normal) && self.pending.is_idle() && !self.paused() {
                return;
            }
            let paused = self.paused();
            let escape = KeyInput::plain(Key::Escape, Millis(0));
            let mut done = self.key(buffer, screen, escape, source, editing, queue);
            done.feeds.clear();
            self.proceed(done, buffer, source, editing, queue, paused);
        }
    }

    /// Vim の外で選択が変わった（クリック・ドラッグ・すべてを選択）。打つモードなら、入力を区切って全部の選択の
    /// 位置で打ち続ける（空でない選択なら、入力を終えて Visual に移り、抜けたら入り直す）。ほかのモードでは、選択が
    /// 空なら Normal、空でなければ Visual にする。コマンドラインを開いていたら、閉じてから選択に合わせる。`Ctrl-O` の
    /// あと（打つモードの間に作った選択も）なら、選択が空になったところで打つモードに入り直す
    pub fn follow(&mut self, buffer: &mut TextBuffer) {
        let mut queue = Queue::default();
        if let Mode::CommandLine(line) = &self.mode {
            let step = cancelled(self, line, buffer.text());
            self.take(
                step,
                buffer,
                Source::Pressed,
                Editing::Allowed,
                None,
                &mut queue,
            );
        }
        let step = followed(self, buffer.text(), buffer.selections());
        self.pending = Pending::default();
        self.take(
            step,
            buffer,
            Source::Pressed,
            Editing::Allowed,
            None,
            &mut queue,
        );
        if let Some(visual) = self.visual() {
            let text = VimText::new(buffer.text());
            self.memory.reselect = sized(&text, visual, self.cursor, None, self.settings.tab_width);
        }
        self.show(buffer);
    }

    /// 全部の行を行単位の Visual で選ぶ（`ggVG` と同じ）。`buffer` で全部を選んで [`Self::follow`] したあとに
    /// 呼ぶ。空のテキストなら、選ぶものがないので Visual にしない
    pub(super) fn select_all_lines(&mut self, buffer: &mut TextBuffer) {
        let Mode::Visual(visual) = &mut self.mode else {
            return;
        };
        visual.kind = VisualKind::Line;
        let visual = *visual;
        let text = VimText::new(buffer.text());
        self.cursor = text.line_range(text.last_line()).start;
        self.memory.reselect = sized(&text, visual, self.cursor, None, self.settings.tab_width);
        self.show(buffer);
    }

    /// Vim の外の操作のあと: `Ctrl-O` のあとなら打つモードに入り直し、打つモードでなければ元に戻す段を閉じて、位置を
    /// 本文の型に書く
    fn settle_outside(&mut self, buffer: &mut TextBuffer) {
        self.rejoin(
            buffer,
            Source::Pressed,
            Editing::Allowed,
            &mut Queue::default(),
        );
        if !matches!(self.mode, Mode::Typing(_)) {
            buffer.history_mut().end_group();
        }
        self.settle(buffer.text());
        self.show(buffer);
    }

    /// Vim の外の編集（貼り付け・一致の置き換え・届いた行・OS の編集のキー）を当てる。`edit` は、本文の型の編集を
    /// 1 回だけ当て、当てた編集（当てる前のテキストの位置。後ろから並べる）を返す。
    ///
    /// 打った分ともあとで打つ分とも別の、元に戻す 1 段にする。Visual なら抜け（`gv` のために選択を覚える）、印を
    /// 編集に合わせて動かしてから、`edit` が置いた選択に合わせる（[`Self::follow`]。打つモードなら入力を区切って
    /// 続ける）。コマンドラインを開いていたら、開いたまま、カーソルを編集に合わせて動かすだけにする
    pub(super) fn edit_outside(
        &mut self,
        buffer: &mut TextBuffer,
        edit: impl FnOnce(&mut TextBuffer) -> Vec<Edit>,
    ) {
        let before = buffer.snapshot();
        self.leave_visual_outside(&before);
        buffer.history_mut().cut();
        let edits = edit(buffer);
        buffer.history_mut().cut();
        self.memory.renumber(&Renumbering::new(&edits, &before));
        let Mode::CommandLine(line) = &mut self.mode else {
            self.follow(buffer);
            return;
        };
        let moved = |at: usize| {
            edits.iter().fold(at, |at, edit| {
                moved_through(at, &edit.range, edit.text.len())
            })
        };
        self.cursor = moved(self.cursor);
        let (CommandLine::Search { visual, .. } | CommandLine::Ex { visual, .. }) = line;
        if let Some(visual) = visual {
            visual.anchor = moved(visual.anchor);
        }
        if let CommandLine::Search { found, .. } = line {
            *found = None;
        }
        self.settle(buffer.text());
        self.show(buffer);
    }

    /// 打つモードで、選択として見せている `selected`（検索バーの一致・次の同じ語）を消し、それぞれの頭で打ち続ける。
    /// 消したのは、続けて打つ分と同じ段（元に戻す 1 回で、消したものも戻る）
    pub(super) fn erase_while_typing(&mut self, buffer: &mut TextBuffer, selected: &Selections) {
        let before = buffer.snapshot();
        let starts = selected.map(|one| Selection::cursor(one.start()));
        buffer.select(&starts);
        self.follow(buffer);
        if !buffer.history().is_open() {
            buffer.history_mut().begin_group();
        }
        let mut erased: Vec<Edit> = selected
            .as_slice()
            .iter()
            .map(|one| Edit::new(one.range(), ""))
            .collect();
        erased.reverse();
        // 今のテキストの選択の範囲なので、当たらないことはない（当たらなければ何も変えない）
        if buffer.edit(erased.clone(), &starts).is_ok() {
            self.memory.renumber(&Renumbering::new(&erased, &before));
            let moved = |at: usize| {
                erased
                    .iter()
                    .fold(at, |at, edit| moved_through(at, &edit.range, 0))
            };
            self.cursor = moved(self.cursor);
            if let Mode::Typing(typing) = &mut self.mode {
                typing.start = moved(typing.start);
                for other in &mut typing.others {
                    *other = Caret::at(moved(other.at));
                }
            }
        }
        self.show(buffer);
    }

    /// Vim の外（アプリの元に戻す・やり直す）で `rewind` を 1 回当て、戻した変更の頭にカーソルを置く。戻す段が
    /// なければ何も変えずに false
    pub(super) fn rewind_outside(
        &mut self,
        buffer: &mut TextBuffer,
        rewind: fn(&mut TextBuffer) -> Option<usize>,
    ) -> bool {
        let before = buffer.snapshot();
        let Some(at) = rewind(buffer) else {
            return false;
        };
        self.leave_visual_outside(&before);
        buffer.select(&Selections::cursor(at));
        self.follow(buffer);
        true
    }

    /// Visual なら、`text` での選択を `gv` のために覚えて、打ちかけごと抜ける（カーソルは動く側の端のまま）
    fn leave_visual_outside(&mut self, text: &RopeText) {
        if let Some(last) = self.left_visual(&VimText::new(text)) {
            self.memory.last_visual = Some(last);
            self.mode = Mode::Normal;
            self.pending = Pending::default();
        }
    }

    /// ほかのタブへ移ったので、Visual を抜ける（Visual の `gt` と同じく、カーソルは動く側の端で、上下に動くときに保つ
    /// 列は変えない）。Visual でなければ何もしない
    pub(super) fn leave_visual_for_tab(&mut self, buffer: &mut TextBuffer) {
        if self.visual().is_some() {
            self.leave_visual_outside(buffer.text());
            self.settle_outside(buffer);
        }
    }

    /// カーソルを `at` に置く。[`Self::follow`] と違い、コマンドラインを開いていたら開いたままにする（打っている途中に
    /// ファイルを読み直したとき）
    pub(super) fn place_cursor(&mut self, buffer: &mut TextBuffer, at: usize) {
        if let Mode::CommandLine(line) = &mut self.mode {
            if let CommandLine::Search { found, .. } = line {
                *found = None;
            }
            self.cursor = at;
            self.settle(buffer.text());
            self.show(buffer);
        } else {
            buffer.select(&Selections::cursor(at));
            self.follow(buffer);
        }
    }

    /// 終わりに改行を足す（保存で書いたテキストにそろえる）。位置もモードも変えず、打つモードの途中なら打っている段に
    /// 入れる
    pub(super) fn append_newline(&self, buffer: &mut TextBuffer) {
        let (end, selections) = (buffer.text().len(), buffer.selections().clone());
        // 終わりへの挿入なので、当たらないことはない（当たらなければ何も変えない）
        let _ = buffer.edit(vec![Edit::new(end..end, "\n")], &selections);
        self.show(buffer);
    }

    /// Esc を続けて打ったのと同じく、打ちかけ・打つモード・Visual・コマンドラインを抜けて Normal にする（回数付きの
    /// 入力の残りは打たない）。`editing` が止めているなら、抜けるときの編集（`o` が入れた字下げを消す）はしない
    pub(super) fn return_to_normal(
        &mut self,
        buffer: &mut TextBuffer,
        screen: Screen<'_>,
        editing: Editing,
    ) {
        self.leave_rest(
            buffer,
            screen,
            Source::Pressed,
            editing,
            &mut Queue::default(),
        );
        self.settle_outside(buffer);
    }

    /// 上下に動くときに保つ列を決める（呼ぶ側が上下に動かしたとき）
    pub(super) const fn keep_column(&mut self, column: DisplayColumn) {
        self.column = Some(column);
    }

    /// 設定を替える（次のキーから効く）
    pub(super) fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// アプリのコピー・切り取りで Visual の選択を写した: Vim のキーで写したときと同じ種類（文字・行・矩形）で `"+` に
    /// 入れる（つなぐ設定なら、名前のないレジスタにも）。呼ぶ側が次に読むクリップボードがこの中身なら、
    /// [`Self::clipboard_read`] はこのまま残す
    pub(super) fn selection_copied(&mut self, text: &RopeText) {
        if let Some(visual) = self.visual() {
            let text = VimText::new(text);
            let span = self.selected(&text, visual).span;
            let register = span.register(&text, self.settings.tab_width);
            self.memory
                .registers
                .clipboard_known(register, self.settings.clipboard);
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
    /// 持たずに入り直すので、回数のないものでは回数を消さない）。`yanked` は、ヤンクした範囲
    fn remember(
        &mut self,
        remember: Remember,
        source: Source,
        yanked: &[Range<usize>],
        effects: &mut Vec<Effect>,
    ) {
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
                effects.extend(copied.map(|copied| Effect::CopyToClipboard {
                    text: UserText::new(copied.text),
                    from: yanked.to_vec(),
                }));
            }
            Remember::Mark(letter, mark) => memory.marks.set_letter(letter, mark),
            Remember::Context(mark) => memory.marks.set_context(mark),
            Remember::Jump(mark) => memory.jumps.push(mark),
            Remember::Jumps(jumps) => memory.jumps = jumps,
            Remember::Find(find, target) => memory.last_find = Some((find, target)),
            Remember::Visual(last) => memory.last_visual = Some(last),
            Remember::Size(size) => memory.last_size = Some(size),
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
            Remember::Reselect(items) => memory.reselect.extend(items),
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
            Remember::Search(search) => memory.last_search = Some(search),
            Remember::Substitution(substitution) => memory.last_substitution = Some(substitution),
            Remember::Ex(input) => memory.last_ex = Some(input),
            Remember::Highlight(highlight) => {
                if let Some(last) = &mut memory.last_search {
                    last.highlight = highlight;
                }
            }
            Remember::Case(case) => {
                memory.case = case;
                if let Some(last) = &mut memory.last_search {
                    last.pattern = last.pattern.with_case(case);
                }
            }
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
            Mode::CommandLine(line) => {
                self.cursor = clamp(self.cursor);
                let (CommandLine::Search { visual, .. } | CommandLine::Ex { visual, .. }) = line;
                if let Some(visual) = visual {
                    visual.anchor = clamp(visual.anchor);
                }
                if let CommandLine::Search {
                    found: found @ Some(_),
                    ..
                } = line
                {
                    *found = found
                        .take()
                        .filter(|found| found.end <= text.len())
                        .map(|found| clamp(found.start)..clamp(found.end));
                }
            }
        }
    }

    /// Vim の位置から作った選択を本文の型に書く（同じなら書かない）
    pub(super) fn show(&self, buffer: &mut TextBuffer) {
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
        Change::Undo(times) => rewind(buffer, times, TextBuffer::undo),
        Change::Redo(times) => rewind(buffer, times, TextBuffer::redo),
    }
}
