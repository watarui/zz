//! Insert モードに入る・抜ける
//!
//! Insert モードの文字の入力そのものはエディタコンポーネントに任せる（キーを素通しする）。
//! ここで受けるのは `Esc` と、`jk` のように 2 文字を続けて打って抜ける処理と、Tab と字下げの中の Backspace
//! （Neovim の既定の `smarttab`）と、`Ctrl-W`（単語を消す）`Ctrl-U`（行頭まで消す）と、`Ctrl-R`（レジスタを入れる。
//! `engine/insert_register.rs`）と、`Ctrl-T` `Ctrl-D`（字下げをずらす。`engine/insert_shift.rs`）と、`Ctrl-Y`
//! （上の行の文字を写す）だけ。
//! 素通しするキーも見て、自動で入れた字下げのあとに何か打ったかを覚えておく（何も打たずに抜けたら字下げを消す。
//! 何も打たずに改行したら、改行はエディタに任せて、その行の字下げを消す）。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::pattern::Direction;
use crate::text::TextSource;
use crate::transform::lists::{Around, Lists};
use crate::vim::effect::VimEffect;
use crate::vim::state::{
    AutoIndent, ChangeRecording, Insert, InsertRepeat, Mode, OnLeave, RepeatPlace,
};
use crate::vim::text::{CharClass, DisplayColumn, VimText};
use crate::vim::undo_groups::StepCut;

use super::Step;

/// 自動で入れた字下げに何も打たずに抜けるなら、消す字下げの範囲（行頭から `end` まで。`jk` で抜けるなら
/// `end` は打った `j` の前）。空白だけで、カーソル（`cursor`）が行末にあるときだけ
/// （Vim と同じく、ほかの行の空白には触らない）。
///
/// `.` の繰り返しは写したテキストで同じことを確かめるので、テキストを引数で受ける
pub(super) fn untouched_indent<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    on_leave: &OnLeave,
    end: usize,
    cursor: usize,
) -> Option<Range<usize>> {
    let untouched = match on_leave {
        OnLeave::StripAutoIndent => true,
        OnLeave::ReplicateBlock(block) => block.indent == AutoIndent::Untouched,
        OnLeave::Nothing => false,
    };
    untouched.then(|| blank_indent(text, end, cursor)).flatten()
}

/// 行頭から `end` までが空白だけで、カーソル（`cursor`）が行末にあるなら、その空白の範囲
/// （自動で入れた字下げに何も打たずに抜けたとき・改行したときに消す。Insert と置換モードで使う）
pub(super) fn blank_indent<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    end: usize,
    cursor: usize,
) -> Option<Range<usize>> {
    let line = text.line_range(text.line(cursor));
    let indent = line.start..end;
    let blank = text.substring(indent.clone());
    (cursor == line.end && end > line.start && blank.chars().all(|ch| ch == ' ' || ch == '\t'))
        .then_some(indent)
}

/// 入力の始まりなどの覚えていた位置も、置いたカーソルと同じく追う（頭から入力を始めていたなら、置き換えで入れた
/// 文字列も入力に含める）
pub(super) use crate::vim::placed_cursors::shifted;

/// Insert の `Ctrl-W` と `Ctrl-U` で消すもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Erase {
    /// `Ctrl-W`: カーソルの前の空白と、その前の 1 語（文字の種類が変わる所まで）
    Word,
    /// `Ctrl-U`: 行頭まで（字下げの後ろにいれば字下げは残す。Neovim の 'autoindent' のとき）
    Line,
}

/// Insert の `Ctrl-W` / `Ctrl-U` で消す範囲（Neovim の `ins_bs` と同じ。'backspace' は既定の `indent,eol,start`）。
///
/// - 行頭なら、前の行の改行を消す（行をつなぐ）。テキストの先頭では何も消さない（`None`）
/// - 1 文字ずつ前へ消していき、入力を始めた位置（`start`）に着いたら 1 度止まる（もう 1 度押せばその先も消す）
pub(super) fn erased<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    cursor: usize,
    start: Option<usize>,
    erase: Erase,
) -> Option<Range<usize>> {
    let line = text.line(cursor);
    let line_start = text.line_range(line).start;
    if cursor == line_start {
        return (cursor > 0).then(|| text.previous(cursor)..cursor);
    }
    let min = match erase {
        Erase::Line if text.indent_end(line) < cursor => text.indent_end(line),
        _ => line_start,
    };
    // `Word` は、空白を消している間は `None`、語に入ったらその文字の種類
    let mut word: Option<CharClass> = None;
    let mut at = cursor;
    loop {
        let previous = text.previous(at);
        if erase == Erase::Word {
            let class = text.class(previous);
            match word {
                None if class != CharClass::Blank => word = Some(class),
                Some(current) if class != current => break,
                _ => {}
            }
        }
        at = previous;
        if at <= min || Some(at) == start {
            break;
        }
    }
    (at < cursor).then_some(at..cursor)
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Insert モードの Esc: 触っていない自動の字下げを消し、回数の分を打ち直して Normal モードへ
    fn escape_insert(&mut self, cursor: usize) {
        self.vim.memory.line_undo.before_escape = None;
        let indent = self.untouched_auto_indent(cursor, cursor);
        let repeat = self.insert_repeat();
        let cursor = match indent.clone() {
            Some(indent) => {
                let start = indent.start;
                self.replace(indent, "");
                start
            }
            None => cursor,
        };
        let leave_at = self.leave_insert(cursor);
        self.exit_insert(cursor);
        if let Some(repeat) = repeat {
            // 字下げを消したなら何も打っていない（行は空になり、その終わりは行頭）
            let (typed, line_end) = match &indent {
                Some(indent) => (String::new(), indent.start),
                None => (
                    self.text.substring(repeat.start.min(cursor)..cursor),
                    self.text.line_range(self.text.line(cursor)).end,
                ),
            };
            self.repeat_insert(repeat, cursor, line_end, &typed);
        }
        self.after_leaving_insert(leave_at, indent);
    }

    /// Insert モードのキー。エディタコンポーネントに任せるなら false
    pub(super) fn insert_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let cursor = self.view.selection.start;
        // `Ctrl-R` のあとのキーは、Esc もレジスタの名前として受ける（Neovim と同じ）
        if let Mode::Insert(insert) = &self.vim.mode
            && let Some(how) = insert.register
        {
            self.insert_register_key(how, key, control, input);
            return true;
        }
        if key == Key::Escape {
            self.escape_insert(cursor);
            return true;
        }
        if control && let Key::Char(ch @ ('t' | 'd')) = key {
            self.shift_insert_line(ch == 't', input);
            return true;
        }
        if control && key == Key::Char('y') {
            self.insert_char_above(cursor, input);
            return true;
        }
        if key == Key::Delete && !control {
            return self.insert_delete(cursor, input);
        }
        let (Key::Char(ch), false) = (key, control) else {
            return self.insert_other_key(key, control, cursor, input.at);
        };
        let Mode::Insert(insert) = &mut self.vim.mode else {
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
                let block = matches!(insert.on_leave, OnLeave::ReplicateBlock(_));
                self.undo_escape_save();
                let indent = self.untouched_auto_indent(previous, cursor);
                let repeat = self.insert_repeat();
                let leave_at = self.leave_insert(previous);
                if block {
                    // 矩形の挿入をほかの行にも入れた（エディタのカーソルが動いた）ので、打った文字の後ろに戻す。
                    // ほかの行は下にあるので、この行の位置は変わっていない
                    self.move_cursor(cursor);
                }
                self.vim.mode = Mode::Normal;
                self.vim.memory.desired_column = None;
                if self.vim.memory.placed.is_empty() {
                    self.out.push(VimEffect::EraseTypedEscape);
                } else {
                    // 置いたカーソルがあれば、消す所を範囲で頼む（Vim が頼んだ置き換えは、置いたカーソルを Vim が
                    // 自分で追う。置いたカーソルがある間、エディタのカーソルは 1 つ）
                    self.replace(previous..cursor, "");
                    let target = self.text.cursor_leaving_insert(previous);
                    self.move_cursor(target);
                }
                // 1 文字目を消したあとの字下げを消す（字下げは 1 文字目の前なので、消しても位置は変わらない）。
                // 置き換えたあとのカーソルは置き換えた所（行頭）
                if let Some(indent) = indent.clone() {
                    self.replace(indent, "");
                }
                if let Some(repeat) = repeat {
                    // 位置は 1 文字目（`j`）を消したあとのテキストで
                    let (typed, line_end) = match &indent {
                        Some(indent) => (String::new(), indent.start),
                        None => (
                            self.text.substring(repeat.start.min(previous)..previous),
                            self.text.line_range(self.text.line(previous)).end
                                - (cursor - previous),
                        ),
                    };
                    self.repeat_insert(repeat, previous, line_end, &typed);
                }
                self.after_leaving_insert(leave_at, indent);
                return true;
            }
        }
        let starts_sequence = settings
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch);
        self.save_line_before_char(cursor, starts_sequence);
        if let Mode::Insert(insert) = &mut self.vim.mode {
            // 矢印で動いたあとは、打ち始めた所が新しい入力の始まり（Vim と同じ）
            insert.start.get_or_insert(cursor);
            // 脱出シーケンスの 1 文字目かもしれない文字は、続けて抜けたら消えるので、まだ打ったことにしない
            if !starts_sequence || insert.pending_escape.is_some() {
                insert.typed();
            }
            insert.pending_escape = starts_sequence.then_some((ch, input.at));
            insert.last_char = Some(ch);
        }
        false
    }

    /// Insert モードの、文字でないキー（と Ctrl 付きの文字）。ふつうはエディタに任せる（false）。
    ///
    /// 自動で入れた字下げに何も打たずに Enter を押したら、改行はエディタに任せ（[`VimEffect::BreakLine`]）、
    /// その行の字下げを消す。字下げは新しい行へ移る（Vim と同じ）
    fn insert_other_key(&mut self, key: Key, control: bool, cursor: usize, at: Millis) -> bool {
        if control && key == Key::Char('r') {
            self.wait_for_register();
            return true;
        }
        // 改行で終わるテキストの最後の行からは、下の矢印で後ろの空の行（行として数えていない）へ動かない
        // （Neovim にはその行がない）。エディタに渡さずに受ける
        if key == Key::Down
            && !control
            && self.text.ends_with_newline()
            && self.text.line(cursor) == self.text.last_line()
        {
            return true;
        }
        self.save_line_before_key(key, control, cursor);
        let strip = if key == Key::Enter && !control {
            self.untouched_auto_indent(cursor, cursor)
        } else {
            None
        };
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return false;
        };
        insert.pending_escape = None;
        insert.last_char = None;
        match key {
            // エディタが改行して、次の行に字下げを入れる
            Key::Enter => insert.broke_line(),
            // 字下げを消すだけなら、まだ何も打っていない（Vim と同じ）
            Key::Backspace => {}
            // 矢印で動いたら、入力の始まりは次に打った所（`Ctrl-W` がそこで止まる）
            Key::Left | Key::Right | Key::Up | Key::Down => {
                insert.start = None;
                insert.typed();
            }
            _ => insert.typed(),
        }
        if control && let Key::Char(ch @ ('w' | 'u')) = key {
            // Neovim の既定の割り当て（`<C-G>u<C-W>`）: 消す分から新しい元に戻す段
            if !self.vim.retyping {
                self.vim.step_cut = Some(StepCut::Before);
            }
            let erase = if ch == 'w' { Erase::Word } else { Erase::Line };
            let key = KeyInput {
                key,
                modifier: Modifier::Control,
                at,
            };
            self.erase_before_cursor(cursor, erase, key);
            return true;
        }
        // Markdown のリストの項目の行なら、Enter で項目を続け、Tab で字下げを深くする
        if !control && self.list_key(key, Modifier::None) {
            return true;
        }
        // Tab と、字下げの中の Backspace は `smarttab`（Neovim の既定）。選択があればエディタに任せる
        // （選んだ行をずらす・選んだところを消す）
        if !control && self.view.selection.is_empty() {
            match key {
                Key::Tab => {
                    self.insert_tab(cursor);
                    return true;
                }
                Key::Backspace if self.erases_before_typing(cursor) => {
                    self.backspace_before_typing(cursor, at);
                    return true;
                }
                Key::Backspace if self.backspace_in_indent(cursor) => return true,
                _ => {}
            }
        }
        let Some(strip) = strip else {
            return false;
        };
        // 消す字下げの後ろから入力を始めていたら（`o` の直後）、`.` のために覚えた入力の始まりも一緒にずらす
        self.shift_insert_starts(&strip, 0);
        self.out.push(VimEffect::BreakLine { strip });
        true
    }

    /// Insert の `Ctrl-W` `Ctrl-U`（[`erased`]。`key` は押したキー）。選択があるとき・消すものがないときは何もしない
    /// （どちらもキーは受け取る。Linux の Ctrl-W でタブを閉じない）。
    ///
    /// 入力の始まり（`.` かマクロが、抜けるときに打った文字列を読み始める所）より前まで消したら、`.` とマクロに、
    /// ここまでに打った文字列とこのキーを残し、入力の始まりを消した所へ置き直す。繰り返すときに打ち直すので、
    /// 消してから打った入力も、した編集と同じ結果になる（Neovim と同じ。Backspace の
    /// [`Self::backspace_before_typing`] と同じ形）。回数付きの入力は、消したあとに打った文字列だけを繰り返す
    fn erase_before_cursor(&mut self, cursor: usize, erase: Erase, key: KeyInput) {
        if !self.view.selection.is_empty() {
            return;
        }
        let start = match &self.vim.mode {
            Mode::Insert(insert) => insert.start,
            _ => None,
        };
        let Some(range) = erased(&self.text, cursor, start, erase) else {
            return;
        };
        let before_typing = self.typing_starts_after(range.start);
        if before_typing {
            self.record_insert_keys(cursor, &[key]);
            self.record_macro_insert_keys(cursor, &[key]);
        }
        self.shift_insert_starts(&range, 0);
        if let Mode::Insert(insert) = &mut self.vim.mode
            && let Some(start) = &mut insert.start
        {
            *start = (*start).min(range.start);
        }
        let landed = range.start;
        self.replace(range, "");
        if before_typing {
            self.restart_recorded_insert(landed);
            self.record_macro_insert_start(landed);
        }
    }

    /// Insert の `Ctrl-Y`: 上の行の、カーソルと同じ見た目の列にかかる文字を `cursor` に入れる（Neovim の
    /// `ins_copychar`。列がタブや全角の文字の途中ならその文字。タブは `expandtab` でもタブのまま）。上の行がない・
    /// 上の行が短い・選択があるときは何もしない（キーは受け取る。Neovim は鳴らすだけで、マクロの再生も止めない）。
    ///
    /// `.` と回数付きの入力は入れた文字を繰り返し、マクロはキーを打ち直す（再生するときの上の行を読む）。
    /// どちらも Neovim と同じ
    fn insert_char_above(&mut self, cursor: usize, input: KeyInput) {
        if let Mode::Insert(insert) = &mut self.vim.mode {
            insert.pending_escape = None;
            insert.last_char = None;
        }
        let key = KeyInput {
            key: Key::Char('y'),
            modifier: Modifier::Control,
            at: input.at,
        };
        self.record_macro_insert_keys(cursor, &[key]);
        let found = self.char_above(cursor);
        let end = match found {
            Some(ch) if self.view.selection.is_empty() => {
                self.save_line_before_typing(cursor);
                self.start_recorded_insert(cursor);
                if let Mode::Insert(insert) = &mut self.vim.mode {
                    insert.start.get_or_insert(cursor);
                    insert.typed();
                }
                let end = cursor + ch.len_utf8();
                self.replace(cursor..cursor, ch.to_string());
                self.move_cursor(end);
                end
            }
            _ => cursor,
        };
        self.record_macro_insert_start(end);
    }

    /// Insert の Delete: `cursor` の後ろの 1 文字を消す。行末なら次の行をつなぎ、最後の行の行末では何もしない（キーは
    /// 受け取る）。選択があれば受け取らず、エディタに任せる（選んだところを消す）。
    ///
    /// `.` とマクロは、ここまでに打った文字列と Delete のキーを残し、繰り返すときに消し直す（Neovim と同じ）。消した
    /// あとの入力は、カーソルから打った文字列として残す。回数付きの入力（`3i`）は打った文字列だけを繰り返し、Delete は
    /// 繰り返さない（Neovim と違う。台帳に書いた）
    fn insert_delete(&mut self, cursor: usize, input: KeyInput) -> bool {
        if !self.view.selection.is_empty() {
            return false;
        }
        if let Mode::Insert(insert) = &mut self.vim.mode {
            insert.pending_escape = None;
            insert.last_char = None;
            insert.typed();
        }
        let key = KeyInput {
            key: Key::Delete,
            modifier: Modifier::None,
            at: input.at,
        };
        self.record_insert_keys(cursor, &[key]);
        self.record_macro_insert_keys(cursor, &[key]);
        let line = self.text.line(cursor);
        let end = if cursor < self.text.line_range(line).end {
            self.text.next(cursor)
        } else if line < self.text.last_line() {
            self.text.line_range(line + 1).start
        } else {
            cursor
        };
        if end > cursor {
            self.save_line_before_typing(cursor);
            self.replace(cursor..end, String::new());
            self.move_cursor(cursor);
        }
        self.restart_recorded_insert(cursor);
        self.record_macro_insert_start(cursor);
        true
    }

    /// 上の行の、`cursor` と同じ見た目の列にかかる文字（Insert の `Ctrl-Y` で入れるもの）。なければ `None`
    fn char_above(&self, cursor: usize) -> Option<char> {
        let line = self.text.line(cursor).checked_sub(1)?;
        let width = self.tab_width();
        let column = self.text.display_column(cursor, width);
        let at = self
            .text
            .display_offset(line, DisplayColumn::At(column), width);
        (at < self.text.line_range(line).end)
            .then(|| self.text.char_at(at))
            .flatten()
    }

    /// Insert モードで、Vim の外（矢印キー・マウス）でテキストを変えずにカーソルが `from` から動いた（Neovim の
    /// `start_arrow` と `stop_arrow`）: 回数付きの入力の残りはもう足さず、`.` の記録と `".` を `from` までの入力で
    /// 確定する。そのあと打ち始めたら、そこから `i` の入力として記録し直す（何も打たずに抜けたら、確定したもの
    /// のまま）。何も打たずに続けて動いたなら、確定し直さない。置換モードなら、動いた先から入力を始め直す
    /// （[`Self::restart_replace`]）
    pub(super) fn insert_cursor_moved(&mut self, from: usize) {
        if matches!(self.vim.mode, Mode::Replace(_)) {
            self.restart_replace(self.view.selection.start);
            return;
        }
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return;
        };
        insert.repeat = None;
        insert.start = None;
        insert.pending_escape = None;
        insert.last_char = None;
        let started = matches!(
            self.vim.memory.recording,
            Some(ChangeRecording {
                insert_start: Some(_),
                ..
            })
        );
        if started {
            self.record_inserted_text(from);
        }
        if started || self.vim.memory.recording.is_none() {
            self.vim.memory.recording = Some(ChangeRecording {
                keys: vec![KeyInput::plain(Key::Char('i'), Millis(0))],
                ..ChangeRecording::default()
            });
        }
        // 動いたあとの入力は、置いたカーソルでは繰り返さない（何も打たずに動いた `cw` の記録も）
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.resumed = true;
        }
    }

    /// 入力の始まりより前を置き換えた（`replaced` を長さ `inserted` の文字列に。消しただけなら 0）: `.` とマクロの
    /// 記録・回数付きの入力・矩形の挿入で覚えた入力の始まりを、置き換えたあとのテキストの位置へずらす（[`shifted`]）
    pub(super) fn shift_insert_starts(&mut self, replaced: &Range<usize>, inserted: usize) {
        let shift = |start: &mut usize| *start = shifted(*start, replaced, inserted);
        if let Some(ChangeRecording {
            insert_start: Some(start),
            ..
        }) = &mut self.vim.memory.recording
        {
            shift(start);
        }
        if let Mode::Insert(insert) = &mut self.vim.mode {
            if let Some(repeat) = &mut insert.repeat {
                shift(&mut repeat.start);
            }
            if let OnLeave::ReplicateBlock(block) = &mut insert.on_leave {
                shift(&mut block.start);
            }
        }
        self.shift_macro_insert_start(replaced, inserted);
    }

    /// Insert モードの Enter・Tab・Shift-Tab（`modifier`）: リストの項目の行なら、項目を続ける・終える・字下げを
    /// 変える（[`Lists::key_edit`]。言語が Markdown のときだけ）。当てたら true。選択があればエディタに任せる。
    ///
    /// 置き換えは 1 つの [`VimEffect::Replace`] にする（元に戻す 1 回で戻る）。入力の始まりより前を変えたら
    /// （字下げ・中身のない項目の印）、`.` とマクロのために覚えた入力の始まりもずらす
    pub(super) fn list_key(&mut self, key: Key, modifier: Modifier) -> bool {
        let lists = self.vim.settings.lists;
        if matches!(lists, Lists::Off)
            || !matches!(self.vim.mode, Mode::Insert(_))
            || !self.view.selection.is_empty()
        {
            return false;
        }
        let cursor = self.view.selection.start;
        let number = self.text.line(cursor);
        let line = self.text.line_range(number);
        let width = self.vim.settings.shift_width;
        let text = self.text.substring(line.clone());
        // 柵で囲んだコードブロックの中なら、項目に見える行でもふつうのキー
        let lists = lists.at(&text, self.lines_around(number).above);
        let around = self.lines_around(number);
        let Some(edit) = lists.key_edit(key, modifier, &text, cursor - line.start, around, width)
        else {
            return false;
        };
        let range = line.start + edit.range.start..line.start + edit.range.end;
        let inserted = edit.text.len();
        self.shift_insert_starts(&range, inserted);
        // 項目の行は印があって空白だけにならないので、自動の字下げとして消すこと（`OnLeave`）は考えなくてよい
        if let Mode::Insert(insert) = &mut self.vim.mode {
            // Shift-Tab は `insert_other_key` を通らないので、ここで `jk` の待ちを捨てる
            insert.pending_escape = None;
            if let Some(start) = &mut insert.start {
                *start = shifted(*start, &range, inserted);
            }
        }
        self.replace(range, edit.text);
        self.move_cursor(line.start + edit.cursor);
        true
    }

    /// `number` の行の上と下の行（どちらも近い順）。リストの字下げの行き先と、続ける番号を決める項目を探すのに使う
    /// （リストの終わりで探すのをやめるので、遅れて読む）
    fn lines_around(
        &self,
        number: usize,
    ) -> Around<impl Iterator<Item = String> + '_, impl Iterator<Item = String> + '_> {
        Around {
            above: (0..number).rev().map(|above| self.text.line_text(above)),
            below: (number + 1..=self.text.raw_last_line()).map(|below| self.text.line_text(below)),
        }
    }

    /// Insert モードの Tab（`smarttab`）: 次の字下げの幅の倍数の列まで空白を入れる（タブは入れない。[`VimEffect::InsertTab`]）
    fn insert_tab(&mut self, cursor: usize) {
        let width = self.vim.settings.shift_width;
        let column = self.text.display_column(cursor, width);
        self.out.push(VimEffect::InsertTab {
            spaces: width.get() - column % width.get(),
        });
    }

    /// 字下げの中の Backspace（`smarttab`）: 1 つ前の字下げの幅の倍数の列まで消す（タブを消して行き過ぎたら
    /// 空白で埋める。[`VimEffect::IndentBackspace`]）。カーソルの前が空白だけでなければ消さずに false（エディタが 1 文字消す）
    fn backspace_in_indent(&mut self, cursor: usize) -> bool {
        let Some((start, fill)) = self.indent_backspace(cursor) else {
            return false;
        };
        self.out.push(VimEffect::IndentBackspace { start, fill });
        true
    }

    /// 字下げの中の Backspace（`smarttab`）で消す所: 消す範囲の頭と、行き過ぎたら埋める空白の数（[`Self::backspace_in_indent`]）。
    /// カーソルの前が空白だけでなければ `None`
    fn indent_backspace(&self, cursor: usize) -> Option<(usize, usize)> {
        let line_start = self.text.line_range(self.text.line(cursor)).start;
        let in_indent = cursor > line_start
            && self
                .text
                .substring(line_start..cursor)
                .chars()
                .all(|ch| matches!(ch, ' ' | '\t'));
        if !in_indent {
            return None;
        }
        let width = self.vim.settings.shift_width;
        let target = (self.text.display_column(cursor, width) - 1) / width.get() * width.get();
        let mut start = cursor;
        while start > line_start && self.text.display_column(start, width) > target {
            start = self.text.previous(start);
        }
        Some((
            start,
            target.saturating_sub(self.text.display_column(start, width)),
        ))
    }

    /// Insert の Backspace が、入力の始まり（`.` かマクロが、抜けるときに打った文字列を読み始める所）より前を消すか。
    /// カーソルが始まりにあって、前に字があるとき
    fn erases_before_typing(&self, cursor: usize) -> bool {
        cursor > 0 && self.typing_starts_after(self.text.previous(cursor))
    }

    /// 入力の始まり（`.` かマクロが、抜けるときに打った文字列を読み始める所）が `offset` より後ろにあるか（`offset`
    /// から消すと、始まりより前も消す）
    fn typing_starts_after(&self, offset: usize) -> bool {
        let after = |start: Option<usize>| start.is_some_and(|start| offset < start);
        let dot = self
            .vim
            .memory
            .recording
            .as_ref()
            .and_then(|recording| recording.insert_start);
        let in_macro = self
            .vim
            .memory
            .macro_recording
            .as_ref()
            .filter(|_| self.recording_macro())
            .and_then(|recording| recording.insert_start);
        after(dot) || after(in_macro)
    }

    /// Insert の Backspace で、入力の始まりより前（入る前からあった字・`o` `O` が入れた字下げとリストの印・改行）を
    /// 消す: エディタに任せずに消し（字下げの中なら [`Self::backspace_in_indent`] と同じく）、`.` とマクロに、ここまでに
    /// 打った文字列と Backspace のキーを残す。繰り返すときに打ち直すので、消してから打った入力も、した編集と同じ
    /// 結果になる（Neovim と同じ。エディタに任せると、抜けるときに読む範囲が逆さまになり、打った文字列が空になる）。
    /// 入力の始まりは、消したあとのカーソルへ置き直す
    fn backspace_before_typing(&mut self, cursor: usize, at: Millis) {
        let key = KeyInput {
            key: Key::Backspace,
            modifier: Modifier::None,
            at,
        };
        self.record_insert_keys(cursor, &[key]);
        self.record_macro_insert_keys(cursor, &[key]);
        let (start, fill) = if let Some((start, fill)) = self.indent_backspace(cursor) {
            self.out.push(VimEffect::IndentBackspace { start, fill });
            (start, fill)
        } else {
            let start = self.text.previous(cursor);
            self.replace(start..cursor, String::new());
            self.move_cursor(start);
            (start, 0)
        };
        self.shift_insert_starts(&(start..cursor), fill);
        let landed = start + fill;
        self.restart_recorded_insert(landed);
        self.record_macro_insert_start(landed);
        if let Mode::Insert(insert) = &mut self.vim.mode
            && let Some(start) = &mut insert.start
        {
            *start = (*start).min(landed);
        }
    }

    /// 今の Insert モードが回数付きなら、抜けるときに足す回数と場所
    fn insert_repeat(&self) -> Option<InsertRepeat> {
        match &self.vim.mode {
            Mode::Insert(insert) => insert.repeat,
            _ => None,
        }
    }

    /// 今の Insert モードで、自動で入れた字下げに何も打たずに抜けるなら、消す字下げの範囲（[`untouched_indent`]）
    pub(super) fn untouched_auto_indent(&self, end: usize, cursor: usize) -> Option<Range<usize>> {
        let Mode::Insert(Insert { on_leave, .. }) = &self.vim.mode else {
            return None;
        };
        untouched_indent(&self.text, on_leave, end, cursor)
    }

    /// `offset` から入力を始める。`on_leave` は抜けるときの後始末
    pub(super) fn enter_insert(&mut self, offset: usize, on_leave: OnLeave) {
        self.vim.mode = Mode::Insert(Insert {
            pending_escape: None,
            start: Some(offset),
            on_leave,
            repeat: None,
            register: None,
            last_char: None,
        });
        self.vim.memory.desired_column = None;
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start = Some(offset);
        }
        self.record_macro_insert_start(offset);
        self.save_line_on_next_change();
        self.move_cursor(offset);
    }

    /// `o`（`Forward`）`O`（`Backward`）: カーソルの行の下 / 上に、同じ字下げの行を足して入力を始める。
    /// Markdown のリストの項目の行なら、字下げのあとに項目の印も入れる（[`Lists::open_below`] [`Lists::open_above`]。
    /// 設定で切れる）。回数があれば、抜けるときに同じ行（項目なら続きの項目）をその数だけにする
    pub(super) fn open_line(&mut self, direction: Direction, count: usize) {
        let line = self.text.line(self.cursor());
        let line_range = self.text.line_range(line);
        let item = self.opened_item(line, direction);
        let (head, place) = match item {
            Some(item) => (item, RepeatPlace::NewItems),
            None => (self.text.indentation(line), RepeatPlace::NewLines),
        };
        // 行を足すので、`U` で戻す行は忘れる（Neovim と同じ。足した行で打てば、その行を覚える）
        self.forget_line_undo();
        let at = match direction {
            Direction::Forward => {
                let at = line_range.end + 1 + head.len();
                self.replace(line_range.end..line_range.end, format!("\n{head}"));
                at
            }
            Direction::Backward => {
                let at = line_range.start + head.len();
                self.replace(line_range.start..line_range.start, format!("{head}\n"));
                at
            }
        };
        // 何も打たずに抜けたら自動の字下げを消す（項目の頭は印があって空白だけにならないので、消さない）
        self.enter_insert(at, OnLeave::StripAutoIndent);
        self.repeat_insert_on_leave(at, count, place);
    }

    /// `o` `O` で `line` の下 / 上に開く行に入れる、リストの項目の頭（字下げ・印・空白）。項目を続けないなら `None`
    fn opened_item(&self, line: usize, direction: Direction) -> Option<String> {
        let lists = self.vim.settings.open_lists;
        if matches!(lists, Lists::Off) {
            return None;
        }
        let text = self.text.line_text(line);
        // 柵で囲んだコードブロックの中なら、項目に見える行でもふつうの `o` `O`
        let lists = lists.at(&text, self.lines_around(line).above);
        match direction {
            Direction::Forward => lists.open_below(
                &text,
                self.lines_around(line),
                self.vim.settings.shift_width,
            ),
            Direction::Backward => lists.open_above(&text),
        }
    }

    /// 回数付きで入ったなら、抜けるときに足す回数と場所を覚える
    pub(super) fn repeat_insert_on_leave(
        &mut self,
        start: usize,
        count: usize,
        place: RepeatPlace,
    ) {
        if let Mode::Insert(insert) = &mut self.vim.mode
            && count > 1
        {
            insert.repeat = Some(InsertRepeat {
                start,
                times: count - 1,
                place,
            });
        }
    }

    /// 回数付きの入力の残りを足す。`end` は入力の終わり、`line_end` はその行の終わり、`typed` は入力した
    /// 文字列（いずれも抜けるときの編集を当てたあとのテキストで）。足したあとのカーソルの位置へ動く
    fn repeat_insert(&mut self, repeat: InsertRepeat, end: usize, line_end: usize, typed: &str) {
        let (at, added) = match repeat.place {
            RepeatPlace::Inline if typed.is_empty() => return,
            RepeatPlace::Inline => (end, typed.repeat(repeat.times)),
            RepeatPlace::NewLines => {
                // 行を足すので、`U` で戻す行は忘れる（Neovim は 1 行ずつ開く）
                self.forget_line_undo();
                (line_end, self.repeated_lines(repeat, typed))
            }
            RepeatPlace::NewItems => {
                self.forget_line_undo();
                let added = self
                    .repeated_items(repeat.times, self.text.line(end), typed)
                    .unwrap_or_else(|| self.repeated_lines(repeat, typed));
                (line_end, added)
            }
        };
        // 抜けたあとは足した最後の文字の上（空行を足したなら、最後の空行）
        let tail = added.graphemes(true).next_back().unwrap_or_default();
        let last = at + added.len();
        let target = if tail == "\n" {
            last
        } else {
            last - tail.len()
        };
        self.replace(at..at, added);
        self.move_cursor(target);
    }

    /// 回数付きの `o` `O` で足す行: 入力を始めた行と同じ字下げで打った文字列を、改行のあとに回数の分だけ（何も
    /// 打っていなければ空行）
    fn repeated_lines(&self, repeat: InsertRepeat, typed: &str) -> String {
        let indent = if typed.is_empty() {
            String::new()
        } else {
            self.text.indentation(self.text.line(repeat.start))
        };
        format!("\n{indent}{typed}").repeat(repeat.times)
    }

    /// 回数付きの `o` `O` でリストの項目を開いたときに足す行: `times` 個の項目で、どれも改行のあとに、前の項目の
    /// 行末で Enter を打ったときの頭（[`Lists::next_item`]。番号は進む）と打った文字列。前の項目は、入力を終えた
    /// 行（`last`）から始まる。その行がもう項目でない（打っている間に印を消した）なら `None`
    fn repeated_items(&self, times: usize, last: usize, typed: &str) -> Option<String> {
        let lists = self.vim.settings.open_lists;
        let width = self.vim.settings.shift_width;
        // 入力を終えた行と、そのあとに足す行（上から）。いちばん下の行が前の項目
        let mut lines = vec![self.text.line_text(last)];
        for _ in 0..times {
            let (previous, above) = lines.split_last()?;
            let around = Around {
                above: above
                    .iter()
                    .rev()
                    .cloned()
                    .chain((0..last).rev().map(|line| self.text.line_text(line))),
                below: self.lines_around(last).below,
            };
            let head = lists.next_item(previous, around, width)?;
            lines.extend(format!("{head}{typed}").split('\n').map(str::to_string));
        }
        let mut added = String::new();
        for line in lines.iter().skip(1) {
            added.push('\n');
            added.push_str(line);
        }
        Some(added)
    }

    /// Insert モードを抜ける前に、入力した文字列を記録し、矩形選択の挿入をほかの行にも入れる。
    /// 矩形の `I` `A` なら、抜けたあとのカーソルの位置（矩形の左上）を返す
    fn leave_insert(&mut self, end: usize) -> Option<usize> {
        self.remember_insert(end);
        self.record_macro_insert(end);
        let start = self
            .vim
            .memory
            .recording
            .as_ref()
            .and_then(|recording| recording.insert_start);
        if self.record_inserted_text(end) {
            self.finished_change = true;
            self.left_insert = start.map(|start| start..end);
        }
        self.replicate_block_insert(end)
    }

    /// 抜けたあとの仕上げ。矩形の `I` `A` は矩形の左上へ戻る。自動の字下げを消したなら、上下に動くときの列は
    /// 消した字下げの後ろのまま（`O<Esc>j` で下の行の字下げの後ろへ。Vim と同じ）
    fn after_leaving_insert(&mut self, leave_at: Option<usize>, stripped: Option<Range<usize>>) {
        if let Some(at) = leave_at {
            self.move_cursor(at);
        }
        if let Some(indent) = stripped {
            self.vim.memory.desired_column = Some(DisplayColumn::At(
                self.text.display_column(indent.end, self.tab_width()),
            ));
        }
    }

    /// Normal モードに戻り、カーソルを 1 文字左へ（行頭ならそのまま）
    fn exit_insert(&mut self, offset: usize) {
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let target = self.text.cursor_leaving_insert(offset);
        self.move_cursor(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::Modifier;
    use crate::text::StringText;
    use crate::vim::harness::Harness;

    /// （前のテキスト, キー, あとのテキスト）。カーソルは `|`。期待値は Neovim（`nvim --clean --headless`。
    /// zz の設定の 'autoindent' 'smarttab' 'expandtab' 'shiftwidth=4'）で確かめた
    fn check(cases: &[(&str, &str, &str)]) {
        for &(before, keys, after) in cases {
            let mut vim = Harness::new(before);
            vim.keys(keys);
            assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
        }
    }

    /// 行頭では前の行の改行を消し、テキストの先頭では何も消さない（空の範囲も返さない）
    #[test]
    fn erasing_at_a_line_start_takes_the_newline_before_it() {
        let buffer = StringText::new("ab\ncd");
        let text = VimText::new(&buffer);
        for erase in [Erase::Word, Erase::Line] {
            assert_eq!(erased(&text, 3, None, erase), Some(2..3));
            assert_eq!(erased(&text, 0, None, erase), None);
        }
    }

    /// 字下げの中の Backspace は、1 つ前の字下げの幅の倍数の列まで戻る（タブは列で数え、消しすぎない）。
    /// 行頭ではエディタに任せて前の行とつなぐ
    #[test]
    fn backspace_in_the_indent_goes_back_to_the_previous_stop() {
        check(&[
            ("\t    |x", "i<BS>y<Esc>", "\t|yx"),
            ("\t\t|x", "i<BS>y<Esc>", "\t|yx"),
            ("a\n|b", "i<BS>x<Esc>", "a|xb"),
        ]);
    }

    /// Ctrl 付きの Backspace・Tab と、選択があるときの Tab は、字下げの幅で扱わずにエディタに任せる
    #[test]
    fn modified_keys_and_selections_are_left_to_the_editor() {
        let mut vim = Harness::new("    |ab");
        vim.keys("i");
        vim.press((Key::Backspace, Modifier::Control), 10);
        assert!(!vim.last_handled);
        vim.press((Key::Tab, Modifier::Control), 10);
        assert!(!vim.last_handled);
        vim.selection = 4..6;
        vim.keys("<Tab>");
        assert!(!vim.last_handled);
        assert_eq!(vim.text.as_str(), "    ab");
    }

    /// 矩形の `I` `A` で改行したら、ほかの行には入れず、カーソルもふつうの Insert と同じく打った所に残る。
    /// Backspace で入力を始めた行に戻ってから抜けたら、ほかの行にも入れる
    #[test]
    fn breaking_a_line_in_a_block_insert_inserts_it_only_once() {
        check(&[
            ("|ab\ncd", "<C-v>jIx<CR>y<Esc>", "x\n|yab\ncd"),
            ("|ab\ncd", "<C-v>jAx<CR>y<Esc>", "ax\n|yb\ncd"),
            ("a|bc\ndef", "<C-v>jIx<CR><Esc>", "ax\n|bc\ndef"),
            ("  |ab\n  cd", "<C-v>jA<CR><Esc>", "  a\n | b\n  cd"),
            (
                "a|bc\ndef\nghi",
                "<C-v>jIx<CR>y<Esc>j.",
                "ax\nybc\nx\n|ydef\nghi",
            ),
            ("|ab\ncd", "<C-v>jIx<CR><BS>y<Esc>", "|xyab\nxycd"),
            // 1 行だけの矩形の `c` はふつうの Insert なので、改行のあと何も打たずに抜けたら自動の字下げを消す
            ("  x|a", "<C-v>cy<CR><Esc>", "  xy\n|"),
        ]);
    }
}
