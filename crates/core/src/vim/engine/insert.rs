//! Insert モードに入る・抜ける
//!
//! Insert モードの文字の入力そのものはエディタコンポーネントに任せる（キーを素通しする）。
//! ここで受けるのは `Esc` と、`jk` のように 2 文字を続けて打って抜ける処理だけ。
//! 素通しするキーも見て、自動で入れた字下げのあとに何か打ったかを覚えておく（何も打たずに抜けたら字下げを消す。
//! 何も打たずに改行したら、改行はエディタに任せて、その行の字下げを消す）。

use std::ops::Range;

use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::Command;
use crate::vim::input::{Key, KeyInput};
use crate::vim::state::{Insert, Mode, OnLeave, Recording};
use crate::vim::text::VimText;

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
    if !matches!(on_leave, OnLeave::StripAutoIndent) {
        return None;
    }
    let line = text.line_range(text.line(cursor));
    let indent = line.start..end;
    let blank = text.substring(indent.clone());
    (cursor == line.end && end > line.start && blank.chars().all(|ch| ch == ' ' || ch == '\t'))
        .then_some(indent)
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Insert モードのキー。エディタコンポーネントに任せるなら false
    pub(super) fn insert_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let cursor = self.view.selection.start;
        if key == Key::Escape {
            let cursor = match self.untouched_auto_indent(cursor, cursor) {
                Some(indent) => {
                    let start = indent.start;
                    self.replace(indent, "");
                    start
                }
                None => cursor,
            };
            self.leave_insert(cursor);
            self.exit_insert(cursor);
            return true;
        }
        let (Key::Char(ch), false) = (key, control) else {
            return self.insert_other_key(key, control, cursor);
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
                let indent = self.untouched_auto_indent(previous, cursor);
                self.leave_insert(previous);
                if block {
                    // 矩形の挿入をほかの行にも入れた（エディタのカーソルが動いた）ので、打った文字の後ろに戻す。
                    // ほかの行は下にあるので、この行の位置は変わっていない
                    self.move_cursor(cursor);
                }
                self.vim.mode = Mode::Normal;
                self.vim.memory.desired_column = None;
                self.out.push(Command::EraseTypedEscape);
                // 1 文字目を消したあとの字下げを消す（字下げは 1 文字目の前なので、消しても位置は変わらない）。
                // 置き換えたあとのカーソルは置き換えた所（行頭）
                if let Some(indent) = indent {
                    self.replace(indent, "");
                }
                return true;
            }
        }
        let starts_sequence = settings
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch);
        if let Mode::Insert(insert) = &mut self.vim.mode {
            // 脱出シーケンスの 1 文字目かもしれない文字は、続けて抜けたら消えるので、まだ打ったことにしない
            if !starts_sequence || insert.pending_escape.is_some() {
                insert.typed();
            }
            insert.pending_escape = starts_sequence.then_some((ch, input.at));
        }
        false
    }

    /// Insert モードの、文字でないキー（と Ctrl 付きの文字）。ふつうはエディタに任せる（false）。
    ///
    /// 自動で入れた字下げに何も打たずに Enter を押したら、改行はエディタに任せ（[`Command::BreakLine`]）、
    /// その行の字下げを消す。字下げは新しい行へ移る（Vim と同じ）
    fn insert_other_key(&mut self, key: Key, control: bool, cursor: usize) -> bool {
        let strip = if key == Key::Enter && !control {
            self.untouched_auto_indent(cursor, cursor)
        } else {
            None
        };
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return false;
        };
        insert.pending_escape = None;
        match key {
            // エディタが改行して、次の行に字下げを入れる
            Key::Enter if !matches!(insert.on_leave, OnLeave::ReplicateBlock(_)) => {
                insert.on_leave = OnLeave::StripAutoIndent;
            }
            // 字下げを消すだけなら、まだ何も打っていない（Vim と同じ）
            Key::Backspace => {}
            _ => insert.typed(),
        }
        let Some(strip) = strip else {
            return false;
        };
        // 消す字下げの後ろから入力を始めていたら（`o` の直後）、`.` のために覚えた入力の始まりも一緒にずらす
        if let Some(Recording {
            insert_start: Some(start),
            ..
        }) = &mut self.vim.memory.recording
            && *start > strip.start
        {
            *start = start.saturating_sub(strip.len()).max(strip.start);
        }
        self.out.push(Command::BreakLine { strip });
        true
    }

    /// 今の Insert モードで、自動で入れた字下げに何も打たずに抜けるなら、消す字下げの範囲（[`untouched_indent`]）
    fn untouched_auto_indent(&self, end: usize, cursor: usize) -> Option<Range<usize>> {
        let Mode::Insert(Insert { on_leave, .. }) = &self.vim.mode else {
            return None;
        };
        untouched_indent(&self.text, on_leave, end, cursor)
    }

    /// `offset` から入力を始める。`on_leave` は抜けるときの後始末
    pub(super) fn enter_insert(&mut self, offset: usize, on_leave: OnLeave) {
        self.vim.mode = Mode::Insert(Insert {
            pending_escape: None,
            on_leave,
        });
        self.vim.memory.desired_column = None;
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start = Some(offset);
        }
        self.move_cursor(offset);
    }

    /// `o`（`Forward`）`O`（`Backward`）: カーソルの行の下 / 上に、同じ字下げの行を足して入力を始める
    pub(super) fn open_line(&mut self, direction: Direction) {
        let line = self.text.line(self.cursor());
        let line_range = self.text.line_range(line);
        let indent = self.text.indentation(line);
        match direction {
            Direction::Forward => {
                let at = line_range.end + 1 + indent.len();
                self.replace(line_range.end..line_range.end, format!("\n{indent}"));
                self.enter_insert(at, OnLeave::StripAutoIndent);
            }
            Direction::Backward => {
                let at = line_range.start + indent.len();
                self.replace(line_range.start..line_range.start, format!("{indent}\n"));
                self.enter_insert(at, OnLeave::StripAutoIndent);
            }
        }
    }

    /// Insert モードを抜ける前に、入力した文字列を記録し、矩形選択の挿入をほかの行にも入れる
    fn leave_insert(&mut self, end: usize) {
        self.record_inserted_text(end);
        self.replicate_block_insert(end);
    }

    /// Normal モードに戻り、カーソルを 1 文字左へ（行頭ならそのまま）
    fn exit_insert(&mut self, offset: usize) {
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let target = self.text.cursor_leaving_insert(offset);
        self.move_cursor(target);
    }
}
