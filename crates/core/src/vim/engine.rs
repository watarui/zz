//! キー入力の解釈
//!
//! 1 回の [`super::Vim::handle`] の間だけ [`Step`] を作り、状態を書き換えながら依頼（[`Command`]）を積む。
//! 編集後のテキストで位置を決めるとき（消したあとのカーソルなど）は、テキストを写さずに
//! [`crate::text::Patched`] で編集後の行だけを読む。

use std::ops::Range;

use regex::Regex;
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

use crate::config::ClipboardSync;
use crate::search::{CaseSensitivity, Direction, PatternSyntax, SearchQuery};
use crate::text::{Buffer, TextSource};

use super::Vim;
use super::command::{Command, InsertSource, Notice, Prompt, Reaction, TabRequest, Toggle};
use super::ex::{
    CaseOption, ExCommand, Lines, Matching, Occurrences, ShiftDirection, SortOptions, Substitute,
};
use super::input::{Event, Key, KeyInput, Modifier, View};
use super::state::{
    BlockInsert, CaseOptions, Change, CharCommand, CommandLine, Find, FindStop, Insert, LastSearch,
    Mark, MarkJump, Mode, Operator, Pending, Prefix, Recording, Register, RegisterKind, Scope,
    ShortLines, Visual, VisualKind, toggle_case,
};
use super::text::{CharClass, Column, VimText};

/// 回数の上限（`99999` まで）
const MAX_COUNT: usize = 99_999;

pub fn handle<T: TextSource + ?Sized>(
    vim: &mut Vim,
    event: Event<'_>,
    view: &View<'_, T>,
) -> Reaction {
    let mut step = Step {
        vim,
        text: VimText::new(view.text),
        view,
        out: Vec::new(),
    };
    let handled = match event {
        Event::Key(input) => step.key(input),
        Event::CommandLineChanged(input) => {
            step.command_line_changed(input);
            true
        }
        Event::CommandLineSubmitted(input) => {
            step.submit_command_line(input);
            true
        }
        Event::CommandLineCancelled => {
            step.cancel_command_line();
            true
        }
        Event::Activated => {
            step.activate();
            true
        }
        Event::SelectionChanged => {
            step.selection_changed();
            true
        }
        Event::ClipboardRead(text) => {
            step.clipboard_read(text);
            true
        }
    };
    if handled {
        Reaction::Handled(step.out)
    } else {
        Reaction::PassThrough
    }
}

/// モーション
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// `w` `W`
    WordForward {
        big: bool,
    },
    /// `b` `B`
    WordBackward {
        big: bool,
    },
    /// `e` `E`
    WordEnd {
        big: bool,
    },
    /// `ge` `gE`
    WordEndBackward {
        big: bool,
    },
    LineStart,
    FirstNonBlank,
    LineEnd,
    /// `gg`（行番号なしなら先頭行）
    FirstLine(Option<usize>),
    /// `G`（行番号なしなら最終行）
    LastLine(Option<usize>),
    /// `f` `F` `t` `T`。`repeated` は `;` `,` による繰り返し
    FindChar {
        find: Find,
        target: char,
        repeated: bool,
    },
    /// `H`（上から何行目か）
    ScreenTop(usize),
    ScreenMiddle,
    /// `L`（下から何行目か）
    ScreenBottom(usize),
    /// `%`
    MatchingBracket,
    /// `}` `{`
    Paragraph(Direction),
}

/// レジスタに入れた文字列の出どころ（`vim.clipboard = "yank"` ではヤンクだけクリップボードに書く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    Yank,
    /// 削除・変更・Visual モードの貼り付けで置き換えた文字列
    Delete,
}

impl Taken {
    fn of(operator: Operator) -> Self {
        if operator == Operator::Yank {
            Self::Yank
        } else {
            Self::Delete
        }
    }
}

/// モーションの範囲の扱い
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    /// 終点の文字を含まない（`w` `h` `l` など）
    Exclusive,
    /// 終点の文字を含む（`e` `$`）
    Inclusive,
    /// 行単位（`j` `k` `gg` `G`）
    Linewise,
}

struct Step<'v, 'a, T: TextSource + ?Sized> {
    vim: &'v mut Vim,
    text: VimText<'a, T>,
    view: &'v View<'a, T>,
    out: Vec<Command>,
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Normal モードのカーソル（Visual モードでは動かす側の端）
    fn cursor(&self) -> usize {
        self.vim
            .mode
            .visual()
            .map_or(self.view.selection.start, |visual| visual.head)
    }

    fn clear_pending(&mut self) {
        self.vim.pending = Pending::default();
    }

    fn set_visual(&mut self, visual: Visual) {
        self.vim.mode = Mode::Visual(visual);
        self.show_visual();
    }

    fn move_cursor(&mut self, offset: usize) {
        self.out.push(Command::MoveCursor(offset));
    }

    fn replace(&mut self, range: Range<usize>, text: impl Into<String>) {
        self.out.push(Command::Replace {
            range,
            text: text.into(),
        });
    }

    fn notify(&mut self, notice: Notice) {
        self.out.push(Command::Notify(notice));
    }

    /// ヤンク・削除した文字列をレジスタに入れる。設定に合わせて OS のクリップボードにも書いてもらう
    /// （ほかのアプリや `Cmd-V` で貼れるように）
    fn store_register(&mut self, register: Register, taken: Taken) {
        let copy = match self.vim.settings.clipboard {
            ClipboardSync::Always => true,
            ClipboardSync::Yank => taken == Taken::Yank,
            ClipboardSync::Never => false,
        };
        if copy {
            self.out
                .push(Command::CopyToClipboard(register.text.clone()));
            self.vim.memory.clipboard = Some(register.text.clone());
        }
        self.vim.memory.register = Some(register);
    }

    /// Shell が読んだクリップボードの中身。最後に知っている中身と違えば、ほかでコピーされたものなので、
    /// `p` で貼れるようレジスタに入れる（末尾が改行なら行単位）
    fn clipboard_read(&mut self, text: &str) {
        if self.vim.settings.clipboard == ClipboardSync::Never
            || self.vim.memory.clipboard.as_deref() == Some(text)
        {
            return;
        }
        self.vim.memory.clipboard = Some(text.to_string());
        if text.is_empty() {
            return;
        }
        let kind = if text.ends_with('\n') {
            RegisterKind::Linewise
        } else {
            RegisterKind::Charwise
        };
        self.vim.memory.register = Some(Register {
            text: text.to_string(),
            kind,
        });
    }

    fn remove_cursor_moves(&mut self) {
        self.out
            .retain(|command| !matches!(command, Command::MoveCursor(_)));
    }

    /// 編集を当てたあとのテキストで値を求める
    fn after<R>(
        &self,
        range: Range<usize>,
        replacement: &str,
        f: impl FnOnce(&VimText<'_, crate::text::Patched<'_, T>>) -> R,
    ) -> R {
        let patched = self.text.patched(range, replacement);
        f(&VimText::new(&patched))
    }

    // MARK: キー入力

    fn key(&mut self, input: KeyInput) -> bool {
        if input.modifier == Modifier::Shift {
            return self.shift_arrow(input);
        }
        let (key, control) = match (input.key, input.modifier) {
            (_, Modifier::Platform | Modifier::Shift) => return false,
            (Key::Char('[' | 'c'), Modifier::Control) => (Key::Escape, false),
            (key, modifier) => (key, modifier == Modifier::Control),
        };
        match self.vim.mode {
            Mode::Insert(_) => self.insert_key(key, control, input),
            Mode::CommandLine(_) => false,
            Mode::Normal | Mode::Visual(_) => {
                let pending = self.vim.pending;
                if matches!(self.vim.mode, Mode::Normal)
                    && !control
                    && key == Key::Char('.')
                    && pending.operator.is_none()
                    && pending.prefix.is_none()
                {
                    self.vim.pending.count = None;
                    self.repeat_last_change(pending.count, input);
                    return true;
                }
                // 変更を `.` で繰り返せるよう、Normal モードで入力途中のキーがないところからキーを記録する
                if matches!(self.vim.mode, Mode::Normal) && pending.is_idle() {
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
                let before = self.vim.mode.visual();
                self.normal_key(key, control);
                if let Some(before) = before
                    && self.vim.mode.visual().is_none()
                {
                    // `gv` と `:'<,'>` のために、抜ける直前の選択を覚えておく
                    self.vim.memory.last_visual = Some(before);
                }
                self.finish_recording();
                true
            }
        }
    }

    /// Shift と矢印キー: 普通のエディタと同じく範囲を選ぶ。Normal なら Visual にしてから動かし、
    /// Visual ならそのまま動かす。Insert ではエディタコンポーネントに任せる（エディタコンポーネントが選ぶ）
    fn shift_arrow(&mut self, input: KeyInput) -> bool {
        let arrow = matches!(input.key, Key::Left | Key::Right | Key::Up | Key::Down);
        let plain = KeyInput {
            modifier: Modifier::None,
            ..input
        };
        match self.vim.mode {
            Mode::Normal if arrow && self.vim.pending.is_idle() => {
                self.key(KeyInput {
                    key: Key::Char('v'),
                    ..plain
                });
                self.key(plain)
            }
            Mode::Visual(_) if arrow => self.key(plain),
            _ => false,
        }
    }

    fn insert_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let cursor = self.view.selection.start;
        if key == Key::Escape {
            self.leave_insert(cursor);
            self.exit_insert(cursor);
            return true;
        }
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return false;
        };
        let (Key::Char(ch), false) = (key, control) else {
            insert.pending_escape = None;
            return false;
        };
        let settings = &self.vim.settings;
        let completes = insert.pending_escape.is_some_and(|(first, at)| {
            input.at.0.saturating_sub(at.0) <= settings.escape_timeout_ms
                && settings
                    .escape_sequences
                    .iter()
                    .any(|sequence| sequence.first() == first && sequence.second() == ch)
        });
        if let Some((first, _)) = insert.pending_escape
            && completes
        {
            // 直前に入力した 1 文字目を消して Normal モードへ
            let previous = self.text.previous(cursor);
            if self.text.char_at(previous) == Some(first) {
                self.leave_insert(previous);
                self.replace(previous..cursor, "");
                self.exit_insert(previous);
                return true;
            }
        }
        let starts_sequence = settings
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch);
        if let Mode::Insert(insert) = &mut self.vim.mode {
            insert.pending_escape = starts_sequence.then_some((ch, input.at));
        }
        false
    }

    /// Insert モードを抜ける前に、入力した文字列を記録し、矩形選択の挿入をほかの行にも入れる
    fn leave_insert(&mut self, end: usize) {
        self.record_inserted_text(end);
        self.replicate_block_insert(end);
    }

    fn exit_insert(&mut self, offset: usize) {
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let line_start = self.text.line_range(self.text.line(offset)).start;
        let target = if offset > line_start {
            self.text.previous(offset)
        } else {
            offset
        };
        self.move_cursor(target);
    }

    // MARK: `.` の記録と繰り返し

    /// キーを処理したあと、記録中の変更を確定するか捨てる
    fn finish_recording(&mut self) {
        let memory = &mut self.vim.memory;
        let Some(recording) = &memory.recording else {
            return;
        };
        match self.vim.mode {
            Mode::Normal if self.vim.pending.is_idle() => {
                let changed = self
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
            // 入力途中のキーがある間と、Insert モードを抜けるまでは記録を続ける
            Mode::Normal | Mode::Insert(_) => {}
            Mode::Visual(_) | Mode::CommandLine(_) => memory.recording = None,
        }
    }

    /// Insert モードを抜けるときに、記録中の変更に入力した文字列を加えて確定する
    fn record_inserted_text(&mut self, end: usize) {
        let Some(Recording {
            keys,
            insert_start: Some(start),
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
    /// 回数を付けたら、元の回数の代わりに使う（入力した文字列はその回数だけ繰り返す）。
    ///
    /// キーごとに前のキーの編集を当てたテキストが要るので、ここだけはテキストを写す。
    fn repeat_last_change(&mut self, count: Option<usize>, input: KeyInput) {
        let Some(mut change) = self.vim.memory.last_change.clone() else {
            return;
        };
        if let Some(count) = count {
            if let Some(inserted) = &change.inserted {
                change.inserted = Some(inserted.repeat(count));
            } else {
                let is_digit = |key: &KeyInput| {
                    matches!(key.key, Key::Char(ch) if ch.is_ascii_digit())
                        && key.modifier == Modifier::None
                };
                let starts_with_zero =
                    change.keys.first().map(|key| key.key) == Some(Key::Char('0'));
                let rest = if starts_with_zero {
                    &change.keys[..]
                } else {
                    let digits = change.keys.iter().take_while(|key| is_digit(key)).count();
                    &change.keys[digits..]
                };
                change.keys = count
                    .to_string()
                    .chars()
                    .map(|digit| KeyInput::plain(Key::Char(digit), input.at))
                    .chain(rest.iter().copied())
                    .collect();
            }
        }
        let mut replay = Replay {
            buffer: Buffer::new(self.text.substring(0..self.text.len())),
            selection: self.view.selection.clone(),
            viewport: self.view.viewport.clone(),
        };
        for key in &change.keys {
            self.out.extend(replay.run(self.vim, Event::Key(*key)));
        }
        if matches!(self.vim.mode, Mode::Insert(_)) {
            let inserted = change.inserted.unwrap_or_default();
            let at = replay.selection.start;
            let commands = vec![
                Command::Replace {
                    range: at..at,
                    text: inserted.clone(),
                },
                Command::MoveCursor(at + inserted.len()),
            ];
            replay.apply(&commands);
            self.out.extend(commands);
            let escape = KeyInput::plain(Key::Escape, input.at);
            self.out.extend(replay.run(self.vim, Event::Key(escape)));
        }
    }

    fn normal_key(&mut self, key: Key, control: bool) {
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
            Key::Down | Key::Enter => 'j',
            Key::Char(ch) => ch,
            Key::Escape => return,
        };
        match self.vim.pending.prefix {
            Some(Prefix::G) => {
                self.vim.pending.prefix = None;
                self.g_key(ch);
                return;
            }
            Some(Prefix::TextObject(scope)) => {
                self.text_object(scope, ch);
                return;
            }
            _ => {}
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
        if let Some(motion) = self.motion_for(ch) {
            self.apply_motion(motion, None);
            return;
        }
        if self.prefix_or_operator_key(ch, operator) {
            return;
        }
        if operator.is_some() {
            self.clear_pending();
            return;
        }
        match visual {
            Some(visual) => self.visual_command(ch, visual),
            None => self.normal_command(ch),
        }
        self.clear_pending();
    }

    /// 次のキーを待つキー（`g` `r` `f`）・`;` `,`・オペレータ。処理したら true。
    fn prefix_or_operator_key(&mut self, ch: char, operator: Option<Operator>) -> bool {
        match ch {
            'g' => self.vim.pending.prefix = Some(Prefix::G),
            'r' if operator.is_none() => {
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::Replace));
            }
            'm' if operator.is_none() => {
                self.vim.pending.prefix = Some(Prefix::Char(CharCommand::SetMark));
            }
            '\'' | '`' if operator.is_none() => {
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
            'v' if no_operator => match self.vim.mode.visual() {
                Some(Visual {
                    kind: VisualKind::Block,
                    ..
                }) => self.exit_visual(),
                visual => {
                    let cursor = self.cursor();
                    let (anchor, head) = visual.map_or((cursor, cursor), |v| (v.anchor, v.head));
                    self.set_visual(Visual {
                        kind: VisualKind::Block,
                        anchor,
                        head,
                    });
                }
            },
            'd' | 'u' | 'f' | 'b' if no_operator => self.scroll_page(ch),
            _ => {}
        }
    }

    /// `g` のあとのキー
    fn g_key(&mut self, ch: char) {
        match ch {
            'g' => {
                let line = self.vim.pending.count.take();
                self.apply_motion(Motion::FirstLine(line), None);
            }
            'e' | 'E' => self.apply_motion(Motion::WordEndBackward { big: ch == 'E' }, None),
            'v' if self.vim.pending.operator.is_none() => {
                self.reselect_visual();
                self.clear_pending();
            }
            _ => match Operator::from_g_key(ch) {
                Some(operator) if self.vim.mode.visual().is_some() => {
                    self.change_visual_case(operator);
                    self.clear_pending();
                }
                Some(operator) => self.operator_key(operator),
                None => self.clear_pending(),
            },
        }
    }

    /// オペレータのキー。Visual なら選択範囲に、同じオペレータを重ねたら（`dd` `>>` `guu`）行単位で当てる。
    fn operator_key(&mut self, operator: Operator) {
        if self.vim.mode.visual().is_some() {
            self.apply_visual_operator(operator);
            return;
        }
        match self.vim.pending.operator {
            Some((pending, _)) if pending == operator => {
                let lines = self.take_count() - 1;
                let cursor = self.cursor();
                let line = (self.text.line(cursor) + lines).min(self.text.last_line());
                let target = self.text.line_range(line).start;
                self.apply_operator(operator, cursor, target, MotionKind::Linewise, false);
            }
            None => {
                let count = self.vim.pending.count.take();
                self.vim.pending.operator = Some((operator, count));
            }
            Some(_) => self.clear_pending(),
        }
    }

    /// `gv`: 直前の選択を選び直す
    fn reselect_visual(&mut self) {
        let Some(last) = self.vim.memory.last_visual else {
            return;
        };
        if let Some(current) = self.vim.mode.visual() {
            self.vim.memory.last_visual = Some(current);
        }
        let len = self.text.len();
        self.vim.memory.desired_column = None;
        self.set_visual(Visual {
            kind: last.kind,
            anchor: self.text.clamp_normal(last.anchor.min(len)),
            head: self.text.clamp_normal(last.head.min(len)),
        });
    }

    fn motion_for(&self, ch: char) -> Option<Motion> {
        let count = self.vim.pending.count;
        Some(match ch {
            'h' => Motion::Left,
            'l' | ' ' => Motion::Right,
            'k' => Motion::Up,
            'j' => Motion::Down,
            'w' | 'W' => Motion::WordForward { big: ch == 'W' },
            'b' | 'B' => Motion::WordBackward { big: ch == 'B' },
            'e' | 'E' => Motion::WordEnd { big: ch == 'E' },
            '0' => Motion::LineStart,
            '^' => Motion::FirstNonBlank,
            '$' => Motion::LineEnd,
            'G' => Motion::LastLine(count),
            '%' => Motion::MatchingBracket,
            'H' => Motion::ScreenTop(count.unwrap_or(1)),
            'M' => Motion::ScreenMiddle,
            'L' => Motion::ScreenBottom(count.unwrap_or(1)),
            '}' => Motion::Paragraph(Direction::Forward),
            '{' => Motion::Paragraph(Direction::Backward),
            _ => return None,
        })
    }

    /// `r` `f` `F` `t` `T` のあとの 1 文字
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
                if ch.is_ascii_lowercase() {
                    let cursor = self.cursor();
                    let line = self.text.line(cursor);
                    let column = cursor - self.text.line_range(line).start;
                    self.vim.memory.marks.insert(ch, Mark { line, column });
                }
                self.clear_pending();
            }
            CharCommand::JumpMark(jump) => {
                self.jump_to_mark(ch, jump);
                self.clear_pending();
            }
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

    /// `'a` `` `a ``。印がなければ知らせる（E20）
    fn jump_to_mark(&mut self, mark: char, jump: MarkJump) {
        let Some(Mark { line, column }) = self.vim.memory.marks.get(&mark).copied() else {
            self.notify(Notice::MarkNotSet);
            return;
        };
        let line = line.min(self.text.last_line());
        let target = match jump {
            MarkJump::Line => self.text.first_non_blank(line),
            MarkJump::Exact => {
                // 行が短くなっていれば行末（文字の途中なら、その文字の頭）
                let content = self.text.line_text(line);
                let mut column = column.min(content.len());
                while !content.is_char_boundary(column) {
                    column -= 1;
                }
                self.text.line_range(line).start + column
            }
        };
        self.move_cursor_or_head(target);
    }

    fn normal_command(&mut self, ch: char) {
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let line_range = self.text.line_range(line);
        match ch {
            'i' => self.enter_insert(cursor, None),
            'a' => {
                let at = if line_range.is_empty() {
                    cursor
                } else {
                    self.text.next(cursor)
                };
                self.enter_insert(at, None);
            }
            'I' => self.enter_insert(self.text.first_non_blank(line), None),
            'A' => self.enter_insert(line_range.end, None),
            'o' => {
                let indent = self.text.indentation(line);
                let at = line_range.end + 1 + indent.len();
                self.replace(line_range.end..line_range.end, format!("\n{indent}"));
                self.enter_insert(at, None);
            }
            'O' => {
                let indent = self.text.indentation(line);
                let at = line_range.start + indent.len();
                self.replace(line_range.start..line_range.start, format!("{indent}\n"));
                self.enter_insert(at, None);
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
            'S' | 'Y' => {
                let lines = self.take_count() - 1;
                let target_line = (line + lines).min(self.text.last_line());
                let target = self.text.line_range(target_line).start;
                let operator = if ch == 'S' {
                    Operator::Change
                } else {
                    Operator::Yank
                };
                self.apply_operator(operator, cursor, target, MotionKind::Linewise, false);
            }
            '~' => {
                let count = self.take_count();
                self.toggle_case(count);
            }
            'J' => {
                let count = self.take_count().max(2);
                self.join_lines(count, None);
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
            '*' | '#' => self.search_word_under_cursor(if ch == '*' {
                Direction::Forward
            } else {
                Direction::Backward
            }),
            _ => {
                if let Some(prompt) = Prompt::from_key(ch) {
                    self.open_command_line(prompt);
                }
            }
        }
    }

    fn visual_command(&mut self, ch: char, visual: Visual) {
        if visual.kind == VisualKind::Block && self.block_command(ch, visual) {
            return;
        }
        match ch {
            'v' | 'V' => {
                let kind = if ch == 'v' {
                    VisualKind::Char
                } else {
                    VisualKind::Line
                };
                if visual.kind == kind {
                    self.exit_visual();
                } else {
                    self.set_visual(Visual { kind, ..visual });
                }
            }
            'o' => self.set_visual(Visual {
                anchor: visual.head,
                head: visual.anchor,
                ..visual
            }),
            'x' => self.apply_visual_operator(Operator::Delete),
            's' => self.apply_visual_operator(Operator::Change),
            'p' | 'P' => self.put_over_visual(visual),
            '~' => self.change_visual_case(Operator::ToggleCase),
            'u' => self.change_visual_case(Operator::Lowercase),
            'U' => self.change_visual_case(Operator::Uppercase),
            'J' => {
                let lower = self.text.line(visual.lower());
                let upper = self.text.line(visual.upper());
                self.vim.mode = Mode::Normal;
                self.join_lines((upper - lower + 1).max(2), Some(lower));
            }
            'n' | 'N' => self.search_again(ch == 'N'),
            _ => {
                if let Some(prompt) = Prompt::from_key(ch) {
                    self.open_command_line(prompt);
                }
            }
        }
    }

    // MARK: 回数

    /// オペレータの前と後の回数を掛け合わせて取り出す（なければ 1）
    fn take_count(&mut self) -> usize {
        let pending = &mut self.vim.pending;
        let operator_count = pending
            .operator
            .as_mut()
            .and_then(|(_, count)| count.take());
        let count = operator_count.unwrap_or(1) * pending.count.take().unwrap_or(1);
        count.max(1)
    }

    // MARK: モーション

    fn apply_motion(&mut self, motion: Motion, explicit: Option<Operator>) {
        let operator = explicit.or(self.vim.pending.operator.map(|(operator, _)| operator));
        let count = self.take_count();
        let from = self.cursor();
        let Some((mut target, mut kind)) = self.target(motion, from, count, operator) else {
            // 見つからない（`f` の文字がない、`%` の括弧がないなど）ときは何もしない
            self.clear_pending();
            return;
        };
        if !matches!(motion, Motion::Up | Motion::Down) {
            self.vim.memory.desired_column = (motion == Motion::LineEnd).then_some(Column::End);
        }
        if let Some(operator) = operator {
            // `cw` は単語の末尾までを変更する（後ろの空白は残す）
            if operator == Operator::Change
                && let Motion::WordForward { big } = motion
                && !matches!(self.text.class(from), CharClass::Blank | CharClass::Newline)
            {
                target = if self.text.is_word_end(from, big) {
                    from
                } else {
                    self.text.word_end(from, big)
                };
                for _ in 1..count {
                    target = self.text.word_end(target, big);
                }
                kind = MotionKind::Inclusive;
            }
            self.apply_operator(operator, from, target, kind, false);
            self.clear_pending();
            return;
        }
        let clamped = self.text.clamp_normal(target);
        match self.vim.mode.visual() {
            Some(visual) => self.set_visual(Visual {
                head: clamped,
                ..visual
            }),
            None => self.move_cursor(clamped),
        }
        self.clear_pending();
    }

    // MARK: テキストオブジェクト

    /// `diw` `ci"` `ya(` `vi{` など
    fn text_object(&mut self, scope: Scope, ch: char) {
        let around = scope == Scope::Around;
        let cursor = self.cursor();
        let text = &self.text;
        let range = match ch {
            'w' | 'W' => text.word_object(cursor, around, ch == 'W'),
            '"' | '\'' | '`' => text.quote_object(cursor, ch, around),
            '(' | ')' | 'b' => text.bracket_object(cursor, '(', ')', around),
            '[' | ']' => text.bracket_object(cursor, '[', ']', around),
            '{' | '}' | 'B' => text.bracket_object(cursor, '{', '}', around),
            '<' | '>' => text.bracket_object(cursor, '<', '>', around),
            't' => text.tag_object(cursor, around),
            _ => None,
        };
        let operator = self.vim.pending.operator.map(|(operator, _)| operator);
        self.clear_pending();
        let Some(range) = range else {
            return;
        };
        if self.vim.mode.visual().is_some() {
            if !range.is_empty() {
                let head = self.text.previous(range.end);
                self.set_visual(Visual {
                    kind: VisualKind::Char,
                    anchor: range.start,
                    head,
                });
            }
            return;
        }
        if let Some(operator) = operator {
            self.apply_operator(
                operator,
                range.start,
                range.end,
                MotionKind::Exclusive,
                false,
            );
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "モーションごとの行き先を 1 つの match に並べて見比べられるようにする"
    )]
    fn target(
        &mut self,
        motion: Motion,
        from: usize,
        count: usize,
        operator: Option<Operator>,
    ) -> Option<(usize, MotionKind)> {
        let text = &self.text;
        let line = text.line(from);
        let line_range = text.line_range(line);
        let repeat =
            |start: usize, step: &dyn Fn(usize) -> usize| (0..count).fold(start, |at, _| step(at));
        Some(match motion {
            Motion::Left => (
                repeat(from, &|at| {
                    if at > line_range.start {
                        text.previous(at)
                    } else {
                        at
                    }
                }),
                MotionKind::Exclusive,
            ),
            Motion::Right => {
                let limit = if operator.is_none() {
                    text.last_char_start(line)
                } else {
                    line_range.end
                };
                let target = repeat(from, &|at| if at < limit { text.next(at) } else { at });
                (target.min(limit), MotionKind::Exclusive)
            }
            Motion::Up | Motion::Down => {
                let column = self
                    .vim
                    .memory
                    .desired_column
                    .unwrap_or_else(|| Column::At(text.column(from)));
                self.vim.memory.desired_column = Some(column);
                let target_line = if motion == Motion::Up {
                    line.saturating_sub(count)
                } else {
                    (line + count).min(text.last_line())
                };
                (text.offset(target_line, column), MotionKind::Linewise)
            }
            Motion::WordForward { big } => {
                let mut offset = from;
                for index in 0..count {
                    let next = text.word_forward(offset, big);
                    // オペレータの最後の 1 回で次の行へ進む場合は、行末で止める（`dw` で改行を消さない）
                    offset = if operator.is_some()
                        && index == count - 1
                        && text.line(next) > text.line(offset)
                    {
                        let end = text.line_range(text.line(offset)).end;
                        if end > offset { end } else { next }
                    } else {
                        next
                    };
                }
                (offset, MotionKind::Exclusive)
            }
            Motion::WordBackward { big } => (
                repeat(from, &|at| text.word_backward(at, big)),
                MotionKind::Exclusive,
            ),
            Motion::WordEnd { big } => (
                repeat(from, &|at| text.word_end(at, big)),
                MotionKind::Inclusive,
            ),
            Motion::WordEndBackward { big } => (
                repeat(from, &|at| text.word_end_backward(at, big)),
                MotionKind::Inclusive,
            ),
            Motion::LineStart => (line_range.start, MotionKind::Exclusive),
            Motion::FirstNonBlank => (text.first_non_blank(line), MotionKind::Exclusive),
            Motion::LineEnd => {
                let target_line = (line + count - 1).min(text.last_line());
                (text.last_char_start(target_line), MotionKind::Inclusive)
            }
            Motion::FirstLine(number) | Motion::LastLine(number) => {
                let default = if matches!(motion, Motion::FirstLine(_)) {
                    0
                } else {
                    text.last_line()
                };
                let target_line = number.map_or(default, |number| {
                    number.saturating_sub(1).min(text.last_line())
                });
                (text.first_non_blank(target_line), MotionKind::Linewise)
            }
            Motion::FindChar {
                find,
                target,
                repeated,
            } => {
                let forward = find.direction == Direction::Forward;
                let till = find.stop == FindStop::Before;
                let mut offset = from;
                for index in 0..count {
                    // `;` で `t` を繰り返すときは、すぐ隣の文字は飛ばす（同じ場所に止まり続けないように）
                    let skip_adjacent = till && (repeated || index > 0);
                    offset = text.find_char(target, offset, forward, skip_adjacent)?;
                }
                if till {
                    offset = if forward {
                        text.previous(offset)
                    } else {
                        text.next(offset)
                    };
                }
                let kind = if forward {
                    MotionKind::Inclusive
                } else {
                    MotionKind::Exclusive
                };
                (offset, kind)
            }
            Motion::ScreenTop(number) | Motion::ScreenBottom(number) => {
                let visible = self.view.viewport.visible_lines.clone()?;
                let top = (*visible.start()).min(text.last_line());
                let bottom = (*visible.end()).min(text.last_line());
                let target_line = if matches!(motion, Motion::ScreenTop(_)) {
                    (top + number - 1).min(bottom)
                } else {
                    (bottom + 1).saturating_sub(number).max(top)
                };
                (text.first_non_blank(target_line), MotionKind::Linewise)
            }
            Motion::ScreenMiddle => {
                let visible = self.view.viewport.visible_lines.clone()?;
                let top = (*visible.start()).min(text.last_line());
                let bottom = (*visible.end()).min(text.last_line());
                (
                    text.first_non_blank(top.midpoint(bottom)),
                    MotionKind::Linewise,
                )
            }
            Motion::MatchingBracket => (text.matching_bracket(from)?, MotionKind::Inclusive),
            Motion::Paragraph(direction) => {
                let forward = direction == Direction::Forward;
                let current =
                    (0..count).fold(line, |line, _| text.paragraph_boundary(line, forward));
                if forward && current == text.last_line() && !text.line_range(current).is_empty() {
                    // 最後の段落なら末尾まで
                    let end = if operator.is_none() {
                        text.last_char_start(current)
                    } else {
                        text.len()
                    };
                    (end, MotionKind::Exclusive)
                } else {
                    (text.line_range(current).start, MotionKind::Exclusive)
                }
            }
        })
    }

    // MARK: 1 文字の置き換え・大文字小文字・行の連結

    /// `r{char}`: カーソルから回数分の文字を置き換える。行末を越えるなら何もしない。
    fn replace_chars(&mut self, replacement: char) {
        let count = self.take_count();
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let line_end = self.text.line_range(line).end;
        let mut end = cursor;
        for _ in 0..count {
            if end >= line_end {
                return;
            }
            end = self.text.next(end);
        }
        if replacement == '\n' {
            // 改行に置き換えるときは、回数によらず 1 つだけ入れる
            let target = self.after(cursor..end, "\n", |after| after.first_non_blank(line + 1));
            self.replace(cursor..end, "\n");
            self.move_cursor(target);
            return;
        }
        let content = replacement.to_string().repeat(count);
        let target = cursor + content.len() - replacement.len_utf8();
        self.replace(cursor..end, content);
        self.move_cursor(target);
    }

    /// Visual モードの `r{char}`: 選択した文字を（改行以外）すべて置き換える
    fn replace_visual(&mut self, replacement: char) {
        if replacement == '\n' {
            return;
        }
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        let fill = |text: &str| -> String {
            text.graphemes(true)
                .map(|grapheme| if grapheme == "\n" { '\n' } else { replacement })
                .collect()
        };
        if visual.kind == VisualKind::Block {
            self.transform_block(visual, fill);
            return;
        }
        let range = self.visual_selection(visual);
        let content = fill(&self.text.substring(range.clone()));
        self.vim.mode = Mode::Normal;
        let target = self.after(range.clone(), &content, |after| {
            after.clamp_normal(range.start)
        });
        self.replace(range, content);
        self.move_cursor(target);
    }

    /// `~`: カーソルから回数分の文字の大文字・小文字を入れ替えて、右へ進む
    fn toggle_case(&mut self, count: usize) {
        let cursor = self.cursor();
        let line_range = self.text.line_range(self.text.line(cursor));
        if line_range.is_empty() {
            return;
        }
        let end = (0..count).fold(cursor, |at, _| {
            if at < line_range.end {
                self.text.next(at)
            } else {
                at
            }
        });
        let toggled = toggle_case(&self.text.substring(cursor..end));
        let target = self.after(cursor..end, &toggled, |after| {
            after.clamp_normal(cursor + toggled.len())
        });
        self.replace(cursor..end, toggled);
        self.move_cursor(target);
    }

    /// Visual モードの `~` `u` `U`
    fn change_visual_case(&mut self, operator: Operator) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if visual.kind == VisualKind::Block {
            self.transform_block(visual, |text| operator.convert_case(text));
            return;
        }
        let range = self.visual_selection(visual);
        let converted = operator.convert_case(&self.text.substring(range.clone()));
        self.vim.mode = Mode::Normal;
        let target = self.after(range.clone(), &converted, |after| {
            after.clamp_normal(range.start)
        });
        self.replace(range, converted);
        self.move_cursor(target);
    }

    /// `J`: `count` 行を 1 行につなげる。次の行の行頭の空白は消して、空白 1 つでつなぐ。
    fn join_lines(&mut self, count: usize, from_line: Option<usize>) {
        let first = from_line.unwrap_or_else(|| self.text.line(self.cursor()));
        let last = (first + count - 1).min(self.text.last_line());
        if last <= first {
            return;
        }
        let mut result = self.text.line_text(first);
        let mut join_point = 0;
        for line in first + 1..=last {
            let line_text = self.text.line_text(line);
            let content = line_text.trim_start_matches([' ', '\t']);
            let needs_space = !content.is_empty()
                && !result.is_empty()
                && !result.ends_with([' ', '\t'])
                && !content.starts_with(')');
            join_point = result.len();
            if needs_space {
                result.push(' ');
            }
            result.push_str(content);
        }
        let start = self.text.line_range(first).start;
        let range = start..self.text.line_range(last).end;
        let target = self.after(range.clone(), &result, |after| {
            after.clamp_normal(start + join_point)
        });
        self.replace(range, result);
        self.move_cursor(target);
    }

    // MARK: スクロール

    /// `Ctrl-d` `Ctrl-u`（半画面）、`Ctrl-f` `Ctrl-b`（1 画面）。表示とカーソルを同じ行数だけ動かす。
    fn scroll_page(&mut self, ch: char) {
        let page = self.view.viewport.page_lines.max(2);
        let count = self.vim.pending.count.take();
        let lines = match ch {
            'd' | 'u' => count.unwrap_or((page / 2).max(1)),
            _ => (page - 2).max(1) * count.unwrap_or(1),
        };
        let down = matches!(ch, 'd' | 'f');
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        let target_line = if down {
            (line + lines).min(self.text.last_line())
        } else {
            line.saturating_sub(lines)
        };
        if target_line == line {
            return;
        }
        let column = self
            .vim
            .memory
            .desired_column
            .unwrap_or_else(|| Column::At(self.text.column(cursor)));
        let target = self
            .text
            .clamp_normal(self.text.offset(target_line, column));
        let signed = isize::try_from(lines).unwrap_or(isize::MAX);
        self.out
            .push(Command::ScrollLines(if down { signed } else { -signed }));
        match self.vim.mode.visual() {
            Some(visual) => self.set_visual(Visual {
                head: target,
                ..visual
            }),
            None => self.move_cursor(target),
        }
    }

    // MARK: オペレータ

    fn apply_operator(
        &mut self,
        operator: Operator,
        from: usize,
        to: usize,
        kind: MotionKind,
        visual: bool,
    ) {
        self.clear_pending();
        self.vim.memory.desired_column = None;
        let (lower, upper) = (from.min(to), from.max(to));
        let (first_line, last_line) = (self.text.line(lower), self.text.line(upper));
        if let Some(direction) = shift_direction(operator) {
            self.shift_lines(first_line, last_line, direction, 1);
            return;
        }
        let is_case = operator.case_key().is_some();
        if kind == MotionKind::Linewise {
            if is_case {
                let start = self.text.line_range(first_line).start;
                let end = self.text.line_range(last_line).end;
                self.convert_case(operator, start..end, start);
            } else {
                self.apply_linewise(operator, first_line, last_line, from);
            }
            return;
        }
        let mut upper = upper;
        if kind == MotionKind::Inclusive {
            let next = self.text.next(upper);
            // Visual 以外では、包含モーションでも改行は含めない
            upper = if visual {
                next
            } else {
                next.min(self.text.line_range(last_line).end.max(upper))
            };
        }
        if is_case {
            self.convert_case(operator, lower..upper, lower);
            return;
        }
        let removed = self.text.substring(lower..upper);
        if !removed.is_empty() || operator == Operator::Yank {
            self.store_register(
                Register {
                    text: removed,
                    kind: RegisterKind::Charwise,
                },
                Taken::of(operator),
            );
        }
        let range = lower..upper;
        match operator {
            Operator::Yank => {
                self.vim.mode = Mode::Normal;
                let target = self.text.clamp_normal(lower);
                self.move_cursor(target);
            }
            Operator::Delete => {
                self.vim.mode = Mode::Normal;
                let target = self.after(range.clone(), "", |after| after.clamp_normal(lower));
                if !range.is_empty() {
                    self.replace(range, "");
                }
                self.move_cursor(target);
            }
            Operator::Change => {
                if !range.is_empty() {
                    self.replace(range, "");
                }
                self.enter_insert(lower, None);
            }
            // 先頭で処理している
            Operator::Indent
            | Operator::Outdent
            | Operator::Lowercase
            | Operator::Uppercase
            | Operator::ToggleCase => {}
        }
    }

    fn apply_linewise(&mut self, operator: Operator, first: usize, last: usize, cursor: usize) {
        let start = self.text.line_range_with_newline(first).start;
        let end = self.text.line_range_with_newline(last).end;
        let mut yanked = self.text.substring(start..end);
        if !yanked.ends_with('\n') {
            yanked.push('\n');
        }
        self.store_register(
            Register {
                text: yanked,
                kind: RegisterKind::Linewise,
            },
            Taken::of(operator),
        );
        match operator {
            Operator::Yank => {
                self.vim.mode = Mode::Normal;
                let target = if self.text.line(cursor) == first {
                    cursor
                } else {
                    let column = Column::At(self.text.column(cursor));
                    self.text.clamp_normal(self.text.offset(first, column))
                };
                self.move_cursor(target);
            }
            Operator::Delete => {
                self.vim.mode = Mode::Normal;
                // 最終行に改行がないときは、前の行の改行を消す
                let ends_without_newline = self.text.line_range(last).end == end;
                let delete_start = if ends_without_newline && start > 0 {
                    start - 1
                } else {
                    start
                };
                let range = delete_start..end;
                let target = self.after(range.clone(), "", |after| {
                    after.first_non_blank(first.min(after.last_line()))
                });
                self.replace(range, "");
                self.move_cursor(target);
            }
            Operator::Change => {
                let indent = self.text.indentation(first);
                let content_end = self.text.line_range(last).end;
                let at = start + indent.len();
                self.replace(start..content_end, indent);
                self.enter_insert(at, None);
            }
            Operator::Indent | Operator::Outdent => {
                if let Some(direction) = shift_direction(operator) {
                    self.shift_lines(first, last, direction, 1);
                }
            }
            // apply_operator で処理している
            Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase => {}
        }
    }

    /// `gu` `gU` `g~`: 範囲の大文字・小文字を変えて、範囲の先頭にカーソルを置く
    fn convert_case(&mut self, operator: Operator, range: Range<usize>, cursor: usize) {
        self.vim.mode = Mode::Normal;
        let original = self.text.substring(range.clone());
        let converted = operator.convert_case(&original);
        let target = self.after(range.clone(), &converted, |after| {
            after.clamp_normal(cursor)
        });
        if converted != original {
            self.replace(range, converted);
        }
        self.move_cursor(target);
    }

    /// `>` `<`: 行頭に空白を `shift_width` 個足す / 消す（タブで字下げした行はタブ 1 つ）。空行には足さない。
    fn shift_lines(&mut self, first: usize, last: usize, direction: ShiftDirection, times: usize) {
        self.vim.mode = Mode::Normal;
        let width = self.vim.settings.shift_width.max(1);
        let shift = |content: String| -> String {
            let uses_tab = content.starts_with('\t');
            match direction {
                ShiftDirection::Indent if content.is_empty() => content,
                ShiftDirection::Indent if uses_tab => format!("\t{content}"),
                ShiftDirection::Indent => format!("{}{content}", " ".repeat(width)),
                ShiftDirection::Outdent if uses_tab => content[1..].to_string(),
                ShiftDirection::Outdent => {
                    let spaces = content
                        .bytes()
                        .take(width)
                        .take_while(|&b| b == b' ')
                        .count();
                    content[spaces..].to_string()
                }
            }
        };
        let replacement = (first..=last)
            .map(|line| (0..times).fold(self.text.line_text(line), |content, _| shift(content)))
            .collect::<Vec<_>>()
            .join("\n");
        let start = self.text.line_range(first).start;
        let range = start..self.text.line_range(last).end;
        let target = self.after(range.clone(), &replacement, |after| {
            after.first_non_blank(first)
        });
        if replacement != self.text.substring(range.clone()) {
            self.replace(range, replacement);
        }
        self.move_cursor(target);
    }

    /// Visual モードの `p` `P`: 選択範囲をレジスタの内容で置き換え、消した文字列をレジスタに入れる
    fn put_over_visual(&mut self, visual: Visual) {
        let Some(register) = self.vim.memory.register.clone() else {
            return;
        };
        let range = self.visual_selection(visual);
        let selected = self.text.substring(range.clone());
        let linewise_selection = visual.kind == VisualKind::Line;
        let linewise_register = register.kind == RegisterKind::Linewise;
        let mut replacement = register.text;
        if linewise_register && !linewise_selection {
            replacement.insert(0, '\n');
        } else if !linewise_register && linewise_selection {
            replacement.push('\n');
        }
        // 最終行（改行なし）を選んでいたら、末尾の改行は足さない
        if !selected.ends_with('\n')
            && replacement.ends_with('\n')
            && (!linewise_register || linewise_selection)
        {
            replacement.pop();
        }
        self.vim.mode = Mode::Normal;
        self.store_register(
            Register {
                text: if linewise_selection && !selected.ends_with('\n') {
                    format!("{selected}\n")
                } else {
                    selected
                },
                kind: if linewise_selection {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                },
            },
            Taken::Delete,
        );
        let target = self.after(range.clone(), &replacement, |after| {
            if linewise_register {
                let offset = range.start + usize::from(!linewise_selection);
                after.first_non_blank(after.line(offset.min(after.len())))
            } else {
                after.clamp_normal(after.previous(range.start + replacement.len()))
            }
        });
        self.replace(range, replacement);
        self.move_cursor(target);
    }

    fn apply_visual_operator(&mut self, operator: Operator) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if operator.case_key().is_some() {
            self.change_visual_case(operator);
            return;
        }
        if visual.kind == VisualKind::Block {
            self.apply_block_operator(operator, visual);
            return;
        }
        let kind = if visual.kind == VisualKind::Line {
            MotionKind::Linewise
        } else {
            MotionKind::Inclusive
        };
        self.vim.mode = Mode::Normal;
        self.apply_operator(operator, visual.lower(), visual.upper(), kind, true);
    }

    // MARK: 貼り付け

    fn put(&mut self, after: bool, count: usize) {
        let Some(register) = self.vim.memory.register.clone() else {
            return;
        };
        if register.text.is_empty() {
            return;
        }
        if register.kind == RegisterKind::Blockwise {
            self.put_block(&register.text, after);
            return;
        }
        let content = register.text.repeat(count);
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        if register.kind == RegisterKind::Linewise {
            let range = self.text.line_range_with_newline(line);
            if !after {
                self.insert_lines(content, range.start, line);
            } else if range.end > self.text.line_range(line).end {
                self.insert_lines(content, range.end, line + 1);
            } else {
                // 最終行（改行なし）の下に貼る
                let mut content = content;
                content.pop();
                self.insert_lines(format!("\n{content}"), range.end, line + 1);
            }
            return;
        }
        let line_range = self.text.line_range(line);
        let position = if after && !line_range.is_empty() {
            self.text.next(cursor)
        } else {
            cursor
        };
        let target = self.after(position..position, &content, |after| {
            after.previous(position + content.len())
        });
        self.replace(position..position, content);
        self.move_cursor(target);
    }

    fn insert_lines(&mut self, content: String, position: usize, cursor_line: usize) {
        let target = self.after(position..position, &content, |after| {
            after.first_non_blank(cursor_line)
        });
        self.replace(position..position, content);
        self.move_cursor(target);
    }

    // MARK: モード遷移

    fn enter_insert(&mut self, offset: usize, block: Option<BlockInsert>) {
        self.vim.mode = Mode::Insert(Insert {
            pending_escape: None,
            block,
        });
        self.vim.memory.desired_column = None;
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start = Some(offset);
        }
        self.move_cursor(offset);
    }

    fn exit_visual(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        self.vim.mode = Mode::Normal;
        let target = self.text.clamp_normal(visual.head);
        self.move_cursor(target);
    }

    // MARK: Visual モードの範囲

    fn visual_selection(&self, visual: Visual) -> Range<usize> {
        visual_selection(&self.text, visual)
    }

    /// 矩形選択の列の範囲（0 始まりの文字数、両端を含む）。右端が `None` なら行末まで（`$`）。
    fn block_columns(&self, visual: Visual) -> (usize, Option<usize>) {
        block_columns(&self.text, visual, self.vim.memory.desired_column)
    }

    /// 矩形選択の行ごとの範囲（上の行から）。矩形に届かない短い行は長さ 0。
    fn block_ranges(&self, visual: Visual) -> Vec<Range<usize>> {
        block_ranges(&self.text, visual, self.vim.memory.desired_column)
    }

    /// Visual モードの選択範囲をエディタに出す（矩形選択なら行ごとの範囲）
    fn show_visual(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        if visual.kind != VisualKind::Block {
            let range = self.visual_selection(visual);
            self.out.push(Command::Select(range));
            return;
        }
        let visible: Vec<Range<usize>> = self
            .block_ranges(visual)
            .into_iter()
            .filter(|range| !range.is_empty())
            .collect();
        let ranges = if visible.is_empty() {
            std::iter::once(visual.head..visual.head).collect()
        } else {
            visible
        };
        self.out.push(Command::SelectBlock(ranges));
    }

    // MARK: 矩形選択

    /// 矩形選択だけのコマンド。処理したら true。
    fn block_command(&mut self, ch: char, visual: Visual) -> bool {
        match ch {
            'I' | 'A' => {
                let ranges = self.block_ranges(visual);
                let (left, right) = self.block_columns(visual);
                let first = self.text.line(visual.lower());
                let last = self.text.line(visual.upper());
                self.vim.mode = Mode::Normal;
                let Some(top) = ranges.first().cloned() else {
                    return true;
                };
                if ch == 'I' {
                    self.begin_block_insert(
                        top.start,
                        first,
                        last,
                        Column::At(left),
                        ShortLines::Skip,
                    );
                    return true;
                }
                let column = right.map(|right| right + 1);
                let mut start = top.end;
                if let Some(column) = column {
                    // 矩形に届かない最初の行は空白で埋める
                    let line_end = self.text.line_range(first).end;
                    let line_columns = self.text.column(line_end);
                    if line_columns < column {
                        let padding = " ".repeat(column - line_columns);
                        start = line_end + padding.len();
                        self.replace(line_end..line_end, padding);
                    }
                }
                let column = column.map_or(Column::End, Column::At);
                self.begin_block_insert(start, first, last, column, ShortLines::Pad);
                true
            }
            'O' => {
                // 同じ行のまま、左右の端を入れ替える
                let anchor_column = Column::At(self.text.column(visual.anchor));
                let head_column = Column::At(self.text.column(visual.head));
                let anchor_line = self.text.line(visual.anchor);
                let head_line = self.text.line(visual.head);
                self.set_visual(Visual {
                    anchor: self
                        .text
                        .clamp_normal(self.text.offset(anchor_line, head_column)),
                    head: self
                        .text
                        .clamp_normal(self.text.offset(head_line, anchor_column)),
                    ..visual
                });
                true
            }
            'p' | 'P' => true,
            _ => false,
        }
    }

    fn begin_block_insert(
        &mut self,
        start: usize,
        first: usize,
        last: usize,
        column: Column,
        short_lines: ShortLines,
    ) {
        let block = (last > first).then_some(BlockInsert {
            start,
            first_line: first + 1,
            last_line: last,
            column,
            short_lines,
        });
        self.enter_insert(start, block);
    }

    /// 矩形選択の `d` `x` `y` `c` `s` `>` `<`
    fn apply_block_operator(&mut self, operator: Operator, visual: Visual) {
        let ranges = self.block_ranges(visual);
        let (left, _) = self.block_columns(visual);
        let first = self.text.line(visual.lower());
        let last = self.text.line(visual.upper());
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        if let Some(direction) = shift_direction(operator) {
            self.shift_lines(first, last, direction, 1);
            return;
        }
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        let pieces: Vec<String> = ranges
            .iter()
            .map(|range| self.text.substring(range.clone()))
            .collect();
        self.store_register(
            Register {
                text: pieces.join("\n"),
                kind: RegisterKind::Blockwise,
            },
            Taken::of(operator),
        );
        if operator == Operator::Yank {
            let target = self.text.clamp_normal(top.start);
            self.move_cursor(target);
            return;
        }
        // 下の行から消すと、上の行の位置がずれない
        for range in ranges.iter().rev().filter(|range| !range.is_empty()) {
            self.replace(range.clone(), "");
        }
        if operator == Operator::Change {
            self.begin_block_insert(top.start, first, last, Column::At(left), ShortLines::Skip);
        } else {
            // 下の行の編集は上の行の位置を変えないので、最初の行の編集だけを当てて位置を決める
            let target = self.after(top.clone(), "", |after| after.clamp_normal(top.start));
            self.move_cursor(target);
        }
    }

    /// 矩形選択の各行の部分を置き換える（`r` `~` `u` `U`）
    fn transform_block(&mut self, visual: Visual, transform: impl Fn(&str) -> String) {
        let ranges = self.block_ranges(visual);
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let Some(top) = ranges.first().cloned() else {
            return;
        };
        let mut top_text = self.text.substring(top.clone());
        for range in ranges.iter().rev().filter(|range| !range.is_empty()) {
            let original = self.text.substring(range.clone());
            let replaced = transform(&original);
            if *range == top {
                top_text.clone_from(&replaced);
            }
            if replaced != original {
                self.replace(range.clone(), replaced);
            }
        }
        let target = self.after(top.clone(), &top_text, |after| {
            after.clamp_normal(top.start)
        });
        self.move_cursor(target);
    }

    /// Insert モードを抜けるときに、矩形選択の `I` `A` `c` で入力した文字列をほかの行にも入れる。
    /// 入力した行より下の行だけを書き換えるので、入力した行の位置はずれない。
    fn replicate_block_insert(&mut self, end: usize) {
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return;
        };
        let Some(block) = insert.block.take() else {
            return;
        };
        if end <= block.start || self.text.line(end) != self.text.line(block.start) {
            return;
        }
        let inserted = self.text.substring(block.start..end);
        for line in (block.first_line..=block.last_line.min(self.text.last_line())).rev() {
            let line_end = self.text.line_range(line).end;
            let line_columns = self.text.column(line_end);
            match block.column {
                Column::End => self.replace(line_end..line_end, inserted.clone()),
                Column::At(column) if line_columns < column => {
                    // `I` `c` は短い行を飛ばし、`A` は空白で埋める
                    if block.short_lines == ShortLines::Pad {
                        let padding = " ".repeat(column - line_columns);
                        self.replace(line_end..line_end, format!("{padding}{inserted}"));
                    }
                }
                Column::At(column) => {
                    let offset = self.text.offset(line, Column::At(column));
                    self.replace(offset..offset, inserted.clone());
                }
            }
        }
    }

    /// 矩形でヤンクした内容を、カーソルの列から下の行へ 1 行ずつ貼る（足りない行は増やし、短い行は空白で埋める）
    fn put_block(&mut self, content: &str, after: bool) {
        let pieces: Vec<&str> = content.split('\n').collect();
        let cursor = self.cursor();
        let first_line = self.text.line(cursor);
        let column = self.text.column(cursor)
            + usize::from(after && !self.text.line_range(first_line).is_empty());
        // 行が足りなければ末尾に空行を足す
        let missing = (first_line + pieces.len()).saturating_sub(self.text.last_line() + 1);
        let len = self.text.len();
        let newlines = "\n".repeat(missing);
        if missing > 0 {
            self.replace(len..len, newlines.clone());
        }
        let extended = self.text.patched(len..len, &newlines);
        let extended = VimText::new(&extended);
        // 下の行から入れるので、上の行の位置はずれない
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for (index, piece) in pieces.iter().enumerate().rev() {
            let line = first_line + index;
            let line_end = extended.line_range(line).end;
            let line_columns = extended.column(line_end);
            let edit = if line_columns < column {
                let padding = " ".repeat(column - line_columns);
                (line_end..line_end, format!("{padding}{piece}"))
            } else {
                let offset = extended.offset(line, Column::At(column));
                (offset..offset, (*piece).to_string())
            };
            edits.push(edit);
        }
        let target = edits.last().map(|(range, text)| {
            let patched = extended.patched(range.clone(), text);
            let after = VimText::new(&patched);
            after.clamp_normal(after.offset(first_line, Column::At(column)))
        });
        for (range, text) in edits {
            self.replace(range, text);
        }
        if let Some(target) = target {
            self.move_cursor(target);
        }
    }

    // MARK: 検索とコマンドライン

    fn open_command_line(&mut self, prompt: Prompt) {
        let origin = self.cursor();
        let visual = self.vim.mode.visual();
        self.vim.mode = Mode::CommandLine(CommandLine {
            prompt,
            text: String::new(),
            origin,
            visual,
        });
        self.out.push(Command::OpenCommandLine(prompt));
    }

    fn command_line_changed(&mut self, input: &str) {
        let Mode::CommandLine(line) = &mut self.vim.mode else {
            return;
        };
        input.clone_into(&mut line.text);
        let (prompt, origin) = (line.prompt, line.origin);
        let direction = match prompt {
            Prompt::Ex => return,
            Prompt::SearchForward => Direction::Forward,
            Prompt::SearchBackward => Direction::Backward,
        };
        let selection = self
            .find(input, origin, direction, Quiet::Yes)
            .unwrap_or(origin..origin);
        self.out.push(Command::Select(selection));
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

    fn submit_command_line(&mut self, input: &str) {
        let Some(line) = self.close_command_line() else {
            return;
        };
        let direction = match line.prompt {
            Prompt::Ex => {
                // Visual モードから `:` を押したら、選んでいた行を範囲にして Normal モードへ戻る
                let mut visual_lines = None;
                if line.visual.is_some()
                    && let Some(last) = self.vim.memory.last_visual
                {
                    self.vim.mode = Mode::Normal;
                    let len = self.text.len();
                    let first = self.text.line(last.lower().min(len));
                    let last = self.text.line(last.upper().min(len));
                    visual_lines = Some(first..last + 1);
                }
                self.restore_cursor(line.origin);
                self.execute_ex(input, visual_lines);
                return;
            }
            Prompt::SearchForward => Direction::Forward,
            Prompt::SearchBackward => Direction::Backward,
        };
        let pattern = if input.is_empty() {
            self.vim
                .memory
                .last_search
                .as_ref()
                .map(|search| search.pattern.clone())
        } else {
            Some(input.to_string())
        };
        let Some(pattern) = pattern else {
            self.restore_cursor(line.origin);
            self.notify(Notice::NoPreviousPattern);
            return;
        };
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
        });
        match self.find(&pattern, line.origin, direction, Quiet::No) {
            Some(found) => self.move_cursor_or_head(found.start),
            None => self.restore_cursor(line.origin),
        }
    }

    fn cancel_command_line(&mut self) {
        if let Some(line) = self.close_command_line() {
            self.restore_cursor(line.origin);
        }
    }

    fn restore_cursor(&mut self, origin: usize) {
        if self.vim.mode.visual().is_some() {
            self.show_visual();
        } else {
            let target = self.text.clamp_normal(origin);
            self.move_cursor(target);
        }
    }

    fn move_cursor_or_head(&mut self, offset: usize) {
        let target = self.text.clamp_normal(offset);
        match self.vim.mode.visual() {
            Some(visual) => self.set_visual(Visual {
                head: target,
                ..visual
            }),
            None => self.move_cursor(target),
        }
    }

    /// `*` `#`: カーソル下の単語を、単語全体として前後に探す
    fn search_word_under_cursor(&mut self, direction: Direction) {
        let cursor = self.cursor();
        let Some(range) = self
            .text
            .word_object(cursor, false, false)
            .filter(|range| self.text.class(range.start) != CharClass::Blank)
        else {
            self.notify(Notice::NoStringUnderCursor);
            return;
        };
        let word = self.text.substring(range.clone());
        let escaped = regex::escape(&word);
        // 英数字の単語だけ単語境界を付ける（日本語の単語に \b は効かない）
        let is_ascii_word = word
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        let pattern = if is_ascii_word {
            format!(r"\b{escaped}\b")
        } else {
            escaped
        };
        self.vim.memory.last_search = Some(LastSearch {
            pattern: pattern.clone(),
            direction,
        });
        let mut offset = range.start;
        for _ in 0..self.take_count() {
            let Some(found) = self.find(&pattern, offset, direction, Quiet::No) else {
                return;
            };
            offset = found.start;
        }
        self.move_cursor_or_head(offset);
    }

    fn search_again(&mut self, reverse: bool) {
        let Some(search) = self.vim.memory.last_search.clone() else {
            self.notify(Notice::NoPreviousPattern);
            return;
        };
        let direction = match (search.direction, reverse) {
            (direction, false) => direction,
            (Direction::Forward, true) => Direction::Backward,
            (Direction::Backward, true) => Direction::Forward,
        };
        let mut offset = self.cursor();
        for _ in 0..self.take_count() {
            let Some(found) = self.find(&search.pattern, offset, direction, Quiet::No) else {
                return;
            };
            offset = found.start;
        }
        self.move_cursor_or_head(offset);
    }

    /// `from` の次の位置から（後方なら前の位置から）探す。
    ///
    /// 今は検索のたびにテキスト全体を写す（`regex` は連続した文字列を探すため）。
    fn find(
        &mut self,
        pattern: &str,
        from: usize,
        direction: Direction,
        quiet: Quiet,
    ) -> Option<Range<usize>> {
        if pattern.is_empty() {
            return None;
        }
        let start = match direction {
            Direction::Forward => self.text.next(from).max(from + 1).min(self.text.len()),
            Direction::Backward => from,
        };
        let Ok(query) = vim_query(pattern, None, self.vim.memory.case) else {
            if quiet == Quiet::No {
                self.notify(Notice::InvalidPattern(pattern.to_string()));
            }
            return None;
        };
        let text = self.text.substring(0..self.text.len());
        let found = query.find_next(&text, start, direction);
        if found.is_none() && quiet == Quiet::No {
            self.notify(Notice::PatternNotFound(pattern.to_string()));
        }
        found
    }

    // MARK: Vim を ON にしたとき・外から選択が変わったとき

    fn activate(&mut self) {
        self.vim.mode = Mode::Normal;
        self.clear_pending();
        let target = self.text.clamp_normal(self.view.selection.start);
        self.move_cursor(target);
    }

    fn selection_changed(&mut self) {
        let selection = self.view.selection.clone();
        let current = self.vim.mode.visual();
        if matches!(self.vim.mode, Mode::Insert(_) | Mode::CommandLine(_)) {
            return;
        }
        if let Some(visual) = current
            && visual.kind == VisualKind::Block
        {
            // 矩形選択では、エディタからは表示した最初の範囲だけが届く
            let first = self
                .block_ranges(visual)
                .into_iter()
                .find(|range| !range.is_empty())
                .unwrap_or(visual.head..visual.head);
            if selection == first {
                return;
            }
        }
        if selection.is_empty() {
            self.vim.mode = Mode::Normal;
            self.clear_pending();
            let clamped = self.text.clamp_normal(selection.start);
            if clamped != selection.start {
                self.move_cursor(clamped);
            }
            return;
        }
        // ドラッグで選択したら Visual モードにする
        if let Some(visual) = current
            && selection == self.visual_selection(visual)
        {
            return;
        }
        let mut next = Visual {
            kind: VisualKind::Char,
            anchor: selection.start,
            head: self.text.previous(selection.end),
        };
        // 右端はそのままで左端だけ動いた（Shift + ← で広げた）なら、左端を動かす側にする
        if let Some(visual) = current
            && visual.kind == VisualKind::Char
        {
            let previous = self.visual_selection(visual);
            if previous.end == selection.end && previous.start != selection.start {
                next.anchor = self.text.previous(selection.end);
                next.head = selection.start;
            }
        }
        self.vim.mode = Mode::Visual(next);
    }

    // MARK: Ex コマンド

    #[expect(
        clippy::too_many_lines,
        reason = "Ex コマンドごとの分岐を 1 つの match に並べる"
    )]
    fn execute_ex(&mut self, input: &str, visual_lines: Option<Range<usize>>) {
        // テキストが改行で終わるとき、そのあとの空の行は Vim と同じく行として数えない（`:%sort` `:$` など）
        let mut last = self.text.last_line();
        if last > 0 && self.text.line_range(last).is_empty() {
            last -= 1;
        }
        let lines = Lines {
            current: self.text.line(self.view.selection.start).min(last),
            last,
            visual: visual_lines,
            marks: self
                .vim
                .memory
                .marks
                .iter()
                .map(|(name, mark)| (*name, mark.line))
                .collect(),
        };
        let Some(command) = ExCommand::parse(input, &lines) else {
            let input = input.trim_matches([' ', '\t']).to_string();
            self.notify(Notice::NotAnEditorCommand(input));
            return;
        };
        match command {
            ExCommand::NoHighlight => {}
            ExCommand::Write => self.out.push(Command::Write),
            ExCommand::Quit => self.out.push(Command::Close),
            ExCommand::Tabs(request) => self.out.push(Command::Tabs(request)),
            ExCommand::WriteQuit => self.out.extend([Command::Write, Command::Close]),
            ExCommand::Undo => self.out.push(Command::Undo),
            ExCommand::Redo => self.out.push(Command::Redo),
            ExCommand::Goto(line) => {
                self.vim.mode = Mode::Normal;
                self.remove_cursor_moves();
                let target = self.text.first_non_blank(line.min(self.text.last_line()));
                self.move_cursor(target);
            }
            ExCommand::Delete(lines) => {
                self.vim.mode = Mode::Normal;
                let cursor = self.text.line_range(lines.start).start;
                self.apply_linewise(Operator::Delete, lines.start, lines.end - 1, cursor);
            }
            ExCommand::Yank(lines) => {
                let start = self.text.line_range_with_newline(lines.start).start;
                let end = self.text.line_range_with_newline(lines.end - 1).end;
                let mut yanked = self.text.substring(start..end);
                if !yanked.ends_with('\n') {
                    yanked.push('\n');
                }
                self.store_register(
                    Register {
                        text: yanked,
                        kind: RegisterKind::Linewise,
                    },
                    Taken::Yank,
                );
                self.notify(Notice::LinesYanked(lines.len()));
            }
            ExCommand::Sort(lines, options) => self.sort_lines(lines, options),
            ExCommand::DeleteMatching {
                lines,
                pattern,
                delete,
            } => self.delete_matching_lines(lines, &pattern, delete),
            ExCommand::Shift {
                lines,
                direction,
                times,
            } => {
                self.remove_cursor_moves();
                self.shift_lines(lines.start, lines.end - 1, direction, times);
            }
            ExCommand::Join(lines) => self.join_lines(lines.len(), Some(lines.start)),
            ExCommand::Set(option, toggle) => self.out.push(Command::SetOption(option, toggle)),
            ExCommand::Substitute(substitute) => {
                self.substitute(&substitute);
                // `:&` で繰り返すのは、パターンを書いた置換（`:&` 自身はフラグを書き換えない）
                self.vim.memory.last_substitute = Some(substitute);
            }
            ExCommand::WriteQuitAll => self.out.extend([
                Command::Tabs(TabRequest::WriteAll),
                Command::Tabs(TabRequest::CloseAll),
            ]),
            ExCommand::SaveAs(name) => self.out.push(Command::SaveAs(name)),
            ExCommand::Revert => {
                self.vim.mode = Mode::Normal;
                self.out.push(Command::Revert);
            }
            ExCommand::Move { lines, to } => self.move_lines(lines, to),
            ExCommand::Copy { lines, to } => self.copy_lines(lines, to),
            ExCommand::Normal { lines, keys } => {
                self.vim.mode = Mode::Normal;
                self.out.push(Command::Normal { lines, keys });
            }
            ExCommand::Retab { lines, width } => self.retab(lines, width),
            ExCommand::Registers => {
                let text = self.vim.memory.register.as_ref().map(|r| r.text.clone());
                self.notify(Notice::Register(text));
            }
            ExCommand::Marks => self.list_marks(),
            ExCommand::WorkingDirectory => self.out.push(Command::ShowDirectory),
            ExCommand::Read { to, source } => self.read_into(to, source),
            ExCommand::Shell(command) => self.out.push(Command::RunShell(command)),
            ExCommand::Filter { lines, command } => {
                self.vim.mode = Mode::Normal;
                let start = self.text.line_range_with_newline(lines.start).start;
                let end = self.text.line_range_with_newline(lines.end - 1).end;
                self.out.push(Command::Filter {
                    range: start..end,
                    command,
                });
            }
            ExCommand::RepeatSubstitute { lines, keep_flags } => {
                let Some(previous) = self.vim.memory.last_substitute.clone() else {
                    self.notify(Notice::NoPreviousSubstitute);
                    return;
                };
                let mut command = Substitute { lines, ..previous };
                if !keep_flags {
                    command.occurrences = Occurrences::First;
                    command.case = None;
                }
                self.substitute(&command);
            }
            ExCommand::SetCase(option, toggle) => {
                let case = &mut self.vim.memory.case;
                let flag = match option {
                    CaseOption::IgnoreCase => &mut case.ignore_case,
                    CaseOption::SmartCase => &mut case.smart_case,
                };
                *flag = match toggle {
                    Toggle::On => true,
                    Toggle::Off => false,
                    Toggle::Flip => !*flag,
                };
            }
            ExCommand::SetTabStop(width) => {
                self.vim.settings.shift_width = width;
                self.out.push(Command::SetTabWidth(width));
            }
        }
    }

    /// `:m`。`to` は移した先の上にある行の数。カーソルは移した最後の行へ
    fn move_lines(&mut self, lines: Range<usize>, to: usize) {
        let moved = self.line_contents(lines.clone());
        if to <= lines.start {
            let mut new_lines = moved;
            let count = new_lines.len();
            new_lines.extend(self.line_contents(to..lines.start));
            self.replace_lines(to..lines.end, &new_lines, to + count - 1);
        } else {
            let mut new_lines = self.line_contents(lines.end..to);
            new_lines.extend(moved);
            self.replace_lines(lines.start..to, &new_lines, to - 1);
        }
    }

    /// `:t` `:co`。カーソルは写した最後の行へ
    fn copy_lines(&mut self, lines: Range<usize>, to: usize) {
        let copied = self.line_contents(lines);
        let count = copied.len();
        if to == 0 {
            let mut new_lines = copied;
            new_lines.extend(self.line_contents(0..1));
            self.replace_lines(0..1, &new_lines, count - 1);
        } else {
            let mut new_lines = self.line_contents(to - 1..to);
            new_lines.extend(copied);
            self.replace_lines(to - 1..to, &new_lines, to - 1 + count);
        }
    }

    /// `:retab`。タブを、次のタブの位置までの空白に直す
    fn retab(&mut self, lines: Range<usize>, width: Option<usize>) {
        if let Some(width) = width {
            self.vim.settings.shift_width = width;
            self.out.push(Command::SetTabWidth(width));
        }
        let width = self.vim.settings.shift_width.max(1);
        let contents = self.line_contents(lines.clone());
        let expanded: Vec<String> = contents
            .iter()
            .map(|line| expand_tabs(line, width))
            .collect();
        if expanded != contents {
            let cursor = self
                .text
                .line(self.cursor())
                .clamp(lines.start, lines.end - 1);
            self.replace_lines(lines, &expanded, cursor);
        }
    }

    /// `:marks`
    fn list_marks(&mut self) {
        let last = self.text.last_line();
        let marks = self
            .vim
            .memory
            .marks
            .iter()
            .filter(|(_, mark)| mark.line <= last)
            .map(|(name, mark)| {
                let text = self.text.line_text(mark.line).trim().to_string();
                (*name, mark.line + 1, mark.column, text)
            })
            .collect();
        self.notify(Notice::Marks(marks));
    }

    /// `:r`。`to` 行目の後ろ（行頭）に差し込むよう頼む
    fn read_into(&mut self, to: usize, source: InsertSource) {
        self.vim.mode = Mode::Normal;
        let (at, newline_before) = if to == 0 {
            (0, false)
        } else {
            let line = (to - 1).min(self.text.last_line());
            let with_newline = self.text.line_range_with_newline(line);
            let has_newline = with_newline.end > self.text.line_range(line).end;
            (with_newline.end, !has_newline)
        };
        self.out.push(Command::Insert {
            source,
            at,
            newline_before,
        });
    }

    /// 行をまとめて置き換え、指定した行の先頭（空白以外）にカーソルを置く
    fn replace_lines(&mut self, lines: Range<usize>, new_lines: &[String], cursor_line: usize) {
        self.vim.mode = Mode::Normal;
        let last = lines.end - 1;
        let start = self.text.line_range_with_newline(lines.start).start;
        let end = self.text.line_range_with_newline(last).end;
        // 範囲の最後の行のあとに改行があるか（最終行でなければある）
        let ends_with_newline = end > self.text.line_range(last).end;
        let mut replacement = new_lines.join("\n");
        if ends_with_newline && !new_lines.is_empty() {
            replacement.push('\n');
        }
        // すべて消して最後の行に改行がなければ、前の行の改行を消す
        let range = if new_lines.is_empty() && !ends_with_newline && start > 0 {
            start - 1..end
        } else {
            start..end
        };
        self.remove_cursor_moves();
        let target = self.after(range.clone(), &replacement, |after| {
            after.first_non_blank(cursor_line.min(after.last_line()))
        });
        if replacement != self.text.substring(range.clone()) {
            self.replace(range, replacement);
        }
        self.move_cursor(target);
    }

    fn line_contents(&self, lines: Range<usize>) -> Vec<String> {
        lines.map(|line| self.text.line_text(line)).collect()
    }

    /// `:sort`
    fn sort_lines(&mut self, lines: Range<usize>, options: SortOptions) {
        let contents = self.line_contents(lines.clone());
        let key = |line: &str| {
            if options.ignore_case {
                line.to_lowercase()
            } else {
                line.to_string()
            }
        };
        let mut sorted = contents;
        if options.numeric {
            // 数のない行は一番前（安定ソートなので、同じ値の行は元の順）
            sorted.sort_by(|a, b| {
                let (a, b) = (first_number(a), first_number(b));
                a.unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&b.unwrap_or(f64::NEG_INFINITY))
            });
        } else {
            sorted.sort_by_key(|line| key(line));
        }
        if options.reverse {
            sorted.reverse();
        }
        if options.unique {
            let mut seen = std::collections::HashSet::new();
            sorted.retain(|line| {
                let identity = if options.numeric {
                    first_number(line).map_or_else(|| "nan".to_string(), |n| n.to_string())
                } else {
                    key(line)
                };
                seen.insert(identity)
            });
        }
        self.replace_lines(lines.clone(), &sorted, lines.start);
    }

    /// `:g/pattern/d`
    fn delete_matching_lines(&mut self, lines: Range<usize>, pattern: &str, delete: Matching) {
        let Ok(query) = vim_query(pattern, None, self.vim.memory.case) else {
            self.notify(Notice::InvalidPattern(pattern.to_string()));
            return;
        };
        let contents = self.line_contents(lines.clone());
        let total = contents.len();
        let kept: Vec<String> = contents
            .into_iter()
            .filter(|line| {
                let matched = query.regex().is_some_and(|regex| regex.is_match(line));
                matched != (delete == Matching::Matching)
            })
            .collect();
        if kept.len() == total {
            self.notify(Notice::PatternNotFound(pattern.to_string()));
            return;
        }
        self.replace_lines(lines.clone(), &kept, lines.start);
        self.notify(Notice::FewerLines(total - kept.len()));
    }

    /// `:s`
    fn substitute(&mut self, command: &Substitute) {
        let Ok(query) = vim_query(&command.pattern, command.case, self.vim.memory.case) else {
            self.notify(Notice::InvalidPattern(command.pattern.clone()));
            return;
        };
        let replacement = query.replacement(&command.template);
        let mut replaced_lines = Vec::new();
        let mut substitutions = 0;
        let mut changed_lines = 0;
        let mut last_changed = None;
        for line in command.lines.clone() {
            let content = self.text.line_text(line);
            let (result, count) = match command.occurrences {
                Occurrences::All => {
                    let result = query.replace_all(&content, &replacement);
                    (result.text, result.count)
                }
                Occurrences::First => query
                    .regex()
                    .and_then(|regex| regex.find(&content))
                    .and_then(|found| query.replace_at(&content, found.range(), &replacement))
                    .map_or((content, 0), |replaced| (replaced.text, 1)),
            };
            if count > 0 {
                substitutions += count;
                changed_lines += 1;
                last_changed = Some(line);
            }
            replaced_lines.push(result);
        }
        let Some(last_changed) = last_changed else {
            self.notify(Notice::PatternNotFound(command.pattern.clone()));
            return;
        };
        let start = self.text.line_range(command.lines.start).start;
        let end = self.text.line_range(command.lines.end - 1).end;
        let replacement = replaced_lines.join("\n");
        self.vim.mode = Mode::Normal;
        self.remove_cursor_moves();
        let target = self.after(start..end, &replacement, |after| {
            after.first_non_blank(last_changed)
        });
        self.replace(start..end, replacement);
        self.move_cursor(target);
        if changed_lines > 1 || substitutions > 1 {
            self.notify(Notice::Substitutions {
                count: substitutions,
                lines: changed_lines,
            });
        }
    }
}

/// 見つからなかったときに知らせるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quiet {
    Yes,
    No,
}

fn shift_direction(operator: Operator) -> Option<ShiftDirection> {
    match operator {
        Operator::Indent => Some(ShiftDirection::Indent),
        Operator::Outdent => Some(ShiftDirection::Outdent),
        _ => None,
    }
}

/// Vim の検索は正規表現。既定では、大文字を含むときだけ大文字小文字を区別する（ignorecase と smartcase）。
fn vim_query(
    pattern: &str,
    case: Option<CaseSensitivity>,
    options: CaseOptions,
) -> Result<SearchQuery, crate::search::SearchError> {
    let insensitive =
        options.ignore_case && !(options.smart_case && pattern.chars().any(char::is_uppercase));
    let case = case.unwrap_or(if insensitive {
        CaseSensitivity::Insensitive
    } else {
        CaseSensitivity::Sensitive
    });
    SearchQuery::new(pattern, PatternSyntax::Regex, case)
}

/// `:sort n`: 行の中の最初の数
fn first_number(line: &str) -> Option<f64> {
    static NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"-?\d+(\.\d+)?").ok());
    NUMBER
        .as_ref()?
        .find(line)
        .and_then(|found| found.as_str().parse().ok())
}

fn visual_selection<T: TextSource + ?Sized>(text: &VimText<'_, T>, visual: Visual) -> Range<usize> {
    let (lower, upper) = (visual.lower(), visual.upper());
    if visual.kind == VisualKind::Line {
        let start = text.line_range_with_newline(text.line(lower)).start;
        let end = text.line_range_with_newline(text.line(upper)).end;
        return start..end;
    }
    lower..text.next(upper).min(text.len())
}

fn block_columns<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    desired: Option<Column>,
) -> (usize, Option<usize>) {
    let anchor = text.column(visual.anchor);
    // 短い行へ上下に動いても、動く前の列で矩形の幅を保つ
    let head = match desired {
        Some(Column::At(column)) => column,
        _ => text.column(visual.head),
    };
    let right = (desired != Some(Column::End)).then(|| anchor.max(head));
    (anchor.min(head), right)
}

fn block_ranges<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    visual: Visual,
    desired: Option<Column>,
) -> Vec<Range<usize>> {
    let first = text.line(visual.lower());
    let last = text.line(visual.upper());
    let (left, right) = block_columns(text, visual, desired);
    (first..=last)
        .map(|line| {
            let line_end = text.line_range(line).end;
            let start = text.offset(line, Column::At(left));
            let end = right.map_or(line_end, |right| {
                let right = text.offset(line, Column::At(right));
                if right < line_end {
                    text.next(right)
                } else {
                    line_end
                }
            });
            start..end.max(start)
        })
        .collect()
}

/// `.` の繰り返しで、キーごとに依頼を当てていくテキスト
struct Replay {
    buffer: Buffer,
    selection: Range<usize>,
    viewport: super::input::Viewport,
}

impl Replay {
    fn run(&mut self, vim: &mut Vim, event: Event<'_>) -> Vec<Command> {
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

/// タブを `width` ごとの位置までの空白に直す（列は文字の数で数える）
fn expand_tabs(line: &str, width: usize) -> String {
    let mut result = String::with_capacity(line.len());
    let mut column = 0;
    for ch in line.chars() {
        if ch == '\t' {
            let spaces = width - column % width;
            result.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            result.push(ch);
            column += 1;
        }
    }
    result
}
