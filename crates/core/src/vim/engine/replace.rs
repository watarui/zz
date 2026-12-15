//! 置換モード（`R`）
//!
//! Insert モードと違い、打った文字は画面のないエディタ（`HeadlessEditor`）の打鍵に任せず、ここでカーソルの文字を
//! 上書きする（画面のないエディタの打鍵は入れるだけで、上書きしない。上書きした文字は、Backspace で戻すために
//! ここで覚える）。行末では足し、改行は上書きしない。
//! Backspace は上書きした文字を元に戻し、足した文字を消す（Vim の replace stack。[`Replaced`]。積んだものが
//! なくなったら動くだけ）。Enter・Tab・`Ctrl-W`・`Ctrl-U`・Esc・`jk` もここで受ける。矢印などほかのキーは
//! エディタに任せ、カーソルが Vim の置いた所から動いていたら、そこから入力を始め直す。
//!
//! 日本語入力の変換中はキーが Vim に届かず、変換中の文字は上書きせずに入れて見せる。確定した文字列は 1 文字ずつ
//! 打ったことにして、ここで上書きする。
//! 期待値は Neovim（`nvim --clean --headless`。zz の設定の 'autoindent' 'smarttab' 'expandtab'）で確かめた。

use std::ops::Range;

use crate::key::{Key, KeyInput, Millis};
use crate::text::TextSource;
use crate::vim::input::Event;
use crate::vim::state::{
    AutoIndent, ChangeRecording, ESCAPE_TIMEOUT_MS, Inserted, Mode, Replace, ReplaceStart, Replaced,
};
use crate::vim::text::DisplayColumn;
use crate::vim::undo_groups::StepCut;

use super::Step;
use super::insert::{Erase, blank_indent, erased};
use super::repeat::Replay;

/// 置換モードでキーを受け取るか（[`Step::replace_takes`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Taking {
    /// 受け取って処理する
    Key,
    /// 受け取るが、何もしない（テキストの先頭での Backspace。エディタにも渡さない）
    Nothing,
    /// エディタに任せる
    Pass,
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// `R`: 置換モードに入る。回数があれば、抜けるときに打ったキーを残りの回数だけ打ち直す（`3Rab<Esc>`）
    pub(super) fn enter_replace(&mut self, count: usize) {
        let cursor = self.cursor();
        let start = self.replace_start(cursor);
        self.vim.mode = Mode::Replace(Replace {
            stack: Vec::new(),
            start,
            stop: None,
            cursor,
            pending_escape: None,
            count,
            keys: Vec::new(),
            indent: AutoIndent::Kept,
        });
        self.vim.memory.desired_column = None;
        self.save_line_on_next_change();
        // 何も打たずに抜けても直前の変更にする（`i<Esc>` と同じ）
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.operated = true;
        }
        self.move_cursor(cursor);
    }

    /// 置換モードでキーを受け取るか。受け取らないキー（矢印など）はエディタに任せる。受け取るなら、カーソルが
    /// 外で動いていないかをここで確かめる（`.` の記録をこのキーから始め直すため、記録より先に）
    pub(super) fn replace_takes(&mut self, key: Key, control: bool) -> Taking {
        let cursor = self.view.selection.start;
        let erases = matches!(
            (key, control),
            (Key::Backspace, false) | (Key::Char('w' | 'u'), true)
        );
        let taking = match (key, control) {
            _ if erases && cursor == 0 && self.view.selection.is_empty() => Taking::Nothing,
            (Key::Escape | Key::Char(_) | Key::Backspace | Key::Enter | Key::Tab, false) => {
                Taking::Key
            }
            (Key::Char('w' | 'u'), true) => Taking::Key,
            _ => Taking::Pass,
        };
        match taking {
            Taking::Key => self.follow_outside_moves(cursor),
            Taking::Pass | Taking::Nothing => {
                if let Mode::Replace(replace) = &mut self.vim.mode {
                    replace.pending_escape = None;
                }
            }
        }
        taking
    }

    /// 置換モードのキー（[`Self::replace_takes`] で受け取ったもの）
    pub(super) fn replace_key(&mut self, key: Key, control: bool, input: KeyInput) {
        let cursor = self.view.selection.start;
        match (key, control) {
            (Key::Escape, _) => self.vim.memory.line_undo.before_escape = None,
            (Key::Char(_), false) => {}
            _ => self.save_line_before_key(key, control, cursor),
        }
        match (key, control) {
            (Key::Escape, _) => self.leave_replace(cursor, None, input),
            (Key::Char(ch), false) => {
                if self.replace_char(ch, cursor, input) {
                    return;
                }
            }
            (Key::Backspace, _) => {
                self.replace_backspace(cursor);
                self.pull_stop();
            }
            (Key::Enter, _) => self.replace_enter(cursor),
            (Key::Tab, _) => self.replace_tab(cursor),
            (Key::Char('w'), true) => self.replace_erase(cursor, Erase::Word),
            (Key::Char(_), true) => self.replace_erase(cursor, Erase::Line),
            _ => {}
        }
        if let Mode::Replace(replace) = &mut self.vim.mode {
            if !matches!(key, Key::Char(_)) || control {
                replace.pending_escape = None;
            }
            replace.keys.push(input);
        }
    }

    /// エディタのカーソルが Vim の置いた所にない（矢印・マウス・日本語入力の確定・元に戻すで動いた）なら、
    /// 戻すものを捨て、今の位置から入力を始め直す。`.` で繰り返すのも、ここから打ったものだけにする
    /// （Vim も矢印で動くと入力を区切る）。回数も捨てる
    fn follow_outside_moves(&mut self, cursor: usize) {
        let Mode::Replace(replace) = &self.vim.mode else {
            return;
        };
        if cursor == replace.cursor && self.view.selection.is_empty() {
            return;
        }
        self.restart_replace(cursor);
    }

    /// 置換モードで、Vim の外でカーソルが `cursor` へ動いた: 戻すものと回数を捨て、そこから入力を始め直す
    /// （[`Self::follow_outside_moves`] と、Shell が知らせる [`Event::InsertCursorMoved`](crate::vim::Event)。
    /// 動いて元の所へ戻っても始め直す。Neovim も矢印で動くと入力を区切る）
    pub(super) fn restart_replace(&mut self, cursor: usize) {
        let start = self.replace_start(cursor);
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return;
        };
        // 外で動いた（矢印など）ので、次に打つときにその行を覚える（Neovim の `arrow_used`）
        self.vim.memory.line_undo.on_next_change = true;
        *replace = Replace {
            stack: Vec::new(),
            start,
            stop: None,
            cursor,
            pending_escape: None,
            count: 1,
            keys: Vec::new(),
            indent: AutoIndent::Kept,
        };
        if let Some(recording) = &mut self.vim.memory.recording {
            *recording = ChangeRecording {
                keys: vec![KeyInput::plain(Key::Char('R'), Millis(0))],
                operated: true,
                ..ChangeRecording::default()
            };
        }
    }

    /// 文字を打った。`jk` の 2 文字目なら、1 文字目を戻して抜ける（true）
    fn replace_char(&mut self, ch: char, cursor: usize, input: KeyInput) -> bool {
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return false;
        };
        let settings = &self.vim.settings;
        let completes = replace.pending_escape.is_some_and(|(first, at)| {
            input.at.0.saturating_sub(at.0) <= ESCAPE_TIMEOUT_MS
                && settings
                    .escape_sequences
                    .iter()
                    .any(|sequence| sequence.first() == first && sequence.second() == ch)
        });
        if let Some((first, _)) = replace.pending_escape
            && completes
        {
            let previous = self.text.previous(cursor);
            if self.text.char_at(previous) == Some(first)
                && let Some(entry) = replace.stack.pop()
            {
                // 打った 1 文字目は打たなかったことにする（回数で打ち直すキーからも外す）
                replace.keys.pop();
                let restored = match entry {
                    Replaced::Char(original) => original,
                    Replaced::Added | Replaced::LineBreak { .. } => String::new(),
                };
                self.undo_escape_save();
                self.leave_replace(previous, Some((previous..cursor, restored)), input);
                return true;
            }
        }
        let starts_sequence = settings
            .escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch);
        self.save_line_before_char(cursor, starts_sequence);
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return false;
        };
        // 脱出シーケンスの 1 文字目かもしれない文字は、続けて抜けたら戻すので、まだ打ったことにしない
        if !starts_sequence || replace.pending_escape.is_some() {
            replace.indent = AutoIndent::Kept;
        }
        replace.pending_escape = starts_sequence.then_some((ch, input.at));
        self.overwrite(cursor, &ch.to_string());
        false
    }

    /// カーソルの文字を `typed` で上書きする（行末なら足す）。`typed` の 2 文字目からは足したものとして積む
    /// （Tab の空白。Vim と同じく、Tab は 1 文字を空白に置き換える）
    fn overwrite(&mut self, cursor: usize, typed: &str) {
        let line_end = self.text.line_range(self.text.line(cursor)).end;
        let (range, first) = if cursor < line_end {
            let next = self.text.next(cursor);
            (
                cursor..next,
                Replaced::Char(self.text.substring(cursor..next)),
            )
        } else {
            (cursor..cursor, Replaced::Added)
        };
        let target = cursor + typed.len();
        // 同じ文字で上書きしても、Neovim は段を作り、やり直せる段を捨てる（zz は段を作らないが、同じく捨てる）
        if self.text.substring(range.clone()) == typed {
            self.drop_redo();
        }
        self.replace(range, typed);
        self.move_cursor(target);
        if let Mode::Replace(replace) = &mut self.vim.mode {
            replace.stack.push(first);
            let more = typed.chars().count().saturating_sub(1);
            replace
                .stack
                .extend(std::iter::repeat_n(Replaced::Added, more));
            replace.cursor = target;
        }
    }

    /// Tab: 次の字下げの幅の倍数の列まで、空白で上書きする（`smarttab` と `expandtab`）
    fn replace_tab(&mut self, cursor: usize) {
        let width = self.tab_width();
        let column = self.text.display_column(cursor, width);
        self.overwrite(cursor, &" ".repeat(width.get() - column % width.get()));
        if let Mode::Replace(replace) = &mut self.vim.mode {
            replace.indent = AutoIndent::Kept;
        }
    }

    /// Enter: 上書きせずに改行し、カーソルより前の字下げを入れる（'autoindent'）。改行の後ろへ移る文字の頭の
    /// 空白は消す（行をつなぎ直したら戻す）。何も打っていない自動の字下げの行で改行したら、その行の空白を消す
    fn replace_enter(&mut self, cursor: usize) {
        let Mode::Replace(replace) = &self.vim.mode else {
            return;
        };
        let line = self.text.line(cursor);
        let line_range = self.text.line_range(line);
        let before = self.text.substring(line_range.start..cursor);
        let blank = |ch: char| ch == ' ' || ch == '\t';
        let strip = (replace.indent == AutoIndent::Untouched
            && !before.is_empty()
            && before.chars().all(blank))
        .then_some(line_range.start..cursor);
        let indent: String = before.chars().take_while(|&ch| blank(ch)).collect();
        let removed: String = self
            .text
            .substring(cursor..line_range.end)
            .chars()
            .take_while(|&ch| blank(ch))
            .collect();
        let start = strip.as_ref().map_or(cursor, |strip| strip.start);
        let inserted = format!("\n{indent}");
        let target = start + inserted.len();
        self.replace(start..cursor + removed.len(), inserted);
        self.move_cursor(target);
        if let Mode::Replace(replace) = &mut self.vim.mode {
            // 消した字下げの分は、もう戻すものがない
            if let Some(strip) = &strip {
                for _ in 0..strip.len() {
                    if replace.stack.last() == Some(&Replaced::Added) {
                        replace.stack.pop();
                    }
                }
            }
            replace.stack.push(Replaced::LineBreak { removed });
            replace
                .stack
                .extend(std::iter::repeat_n(Replaced::Added, indent.chars().count()));
            replace.indent = if indent.is_empty() {
                AutoIndent::Kept
            } else {
                AutoIndent::Untouched
            };
            replace.pending_escape = None;
            replace.cursor = target;
        }
    }

    /// Backspace: 1 文字戻る（字下げの中なら、前の字下げの幅の倍数の列まで。`smarttab`。入力を始めた行の、
    /// 始めた列より左は戻さずに動くだけ。Neovim と同じ）。行頭なら前の行とつなぐ（入力を始めた行なら、前の行の
    /// 行末へ動くだけ）
    fn replace_backspace(&mut self, cursor: usize) {
        let line_start = self.text.line_range(self.text.line(cursor)).start;
        if cursor == line_start {
            self.replace_line_start_back(cursor);
            return;
        }
        let in_indent = self
            .text
            .substring(line_start..cursor)
            .chars()
            .all(|ch| ch == ' ' || ch == '\t');
        if in_indent {
            let width = self.tab_width();
            let target = (self.text.display_column(cursor, width) - 1) / width.get() * width.get();
            let mut to = cursor;
            while to > line_start && self.text.display_column(to, width) > target {
                to = self.text.previous(to);
            }
            let floor = match &self.vim.mode {
                Mode::Replace(replace) if replace.start.line == self.text.line(cursor) => {
                    line_start + replace.start.column
                }
                _ => 0,
            };
            self.step_back_above(cursor, to, floor);
        } else {
            self.step_back(cursor, self.text.previous(cursor));
        }
    }

    /// `Ctrl-W`（前の 1 語）`Ctrl-U`（行頭か字下げの終わりまで）: 戻るのは Insert と同じ所まで（[`erased`]。
    /// [`Replace::stop`] で 1 度止まる）。戻り方は Backspace と同じ。打ったキーなら、その前に Neovim の既定の
    /// 割り当ての `Ctrl-G u` で入力を区切る（止まる所を決め、入力の始まりをカーソルへ。元に戻す段も切る。打ち直す
    /// キーではしない）。行頭では Backspace と同じく前の行へ（打ったキーなら入力の始まりの行なので、つながずに
    /// 前の行の行末へ動くだけ。改行の分の戻すものは残る）
    fn replace_erase(&mut self, cursor: usize, erase: Erase) {
        let here = self.replace_start(cursor);
        let retyping = self.vim.retyping;
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return;
        };
        if !retyping {
            replace.stop.get_or_insert(replace.start);
            replace.start = here;
            self.vim.step_cut = Some(StepCut::Before);
        }
        let stop = replace.stop.unwrap_or(replace.start);
        let line_start = self.text.line_range(self.text.line(cursor)).start;
        if cursor == line_start {
            self.replace_line_start_back(cursor);
        } else if let Some(range) = erased(&self.text, cursor, self.start_offset(stop), erase) {
            self.step_back(cursor, range.start);
        }
        self.pull_stop();
    }

    /// 止まる所（[`Replace::stop`]）の行で、それより左へ戻ったら、止まる所もそこへ（Vim の `Insstart_orig`）
    fn pull_stop(&mut self) {
        let Mode::Replace(replace) = &self.vim.mode else {
            return;
        };
        let at = self.replace_start(replace.cursor);
        if let Mode::Replace(replace) = &mut self.vim.mode
            && let Some(stop) = &mut replace.stop
            && stop.line == at.line
            && at.column < stop.column
        {
            stop.column = at.column;
        }
    }

    /// 行頭から前の行の行末へ動くだけ（入力を始めた行なら、入力の始まりも前の行の行末へ。Vim と同じ）
    fn move_to_previous_line(&mut self, cursor: usize) {
        let Some(previous) = cursor.checked_sub(1) else {
            return;
        };
        let line = self.text.line(cursor);
        let moved = self.replace_start(previous);
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return;
        };
        if line == replace.start.line {
            replace.start = moved;
        }
        replace.cursor = previous;
        replace.pending_escape = None;
        self.move_cursor(previous);
    }

    /// 行頭での Backspace（と `Ctrl-W` `Ctrl-U`）。改行は入力を始めた行より下でだけ消す（つないだら、改行の後ろから消した空白を戻す）。
    /// 入力を始めた行では、前の行の行末へ動くだけ
    fn replace_line_start_back(&mut self, cursor: usize) {
        let line = self.text.line(cursor);
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return;
        };
        if cursor == 0 || line <= replace.start.line {
            self.move_to_previous_line(cursor);
            return;
        }
        let previous = cursor - 1;
        replace.cursor = previous;
        replace.pending_escape = None;
        let removed = match replace.stack.pop() {
            Some(Replaced::LineBreak { removed }) => removed,
            _ => String::new(),
        };
        self.replace(previous..cursor, removed);
        self.move_cursor(previous);
    }

    /// カーソルから `to` まで 1 文字ずつ戻る。積んだものがあれば戻す（上書きした文字は元に、足した文字は消す）。
    /// なくなったら動くだけ（Vim と同じ。入力を始めた位置より前でも、そこで打った文字は戻す）
    fn step_back(&mut self, cursor: usize, to: usize) {
        self.step_back_above(cursor, to, 0);
    }

    /// [`Self::step_back`] と同じ。ただし `floor` より前の文字は戻さずに動くだけ
    fn step_back_above(&mut self, cursor: usize, to: usize, floor: usize) {
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return;
        };
        let mut pieces = Vec::new();
        let mut at = cursor;
        while at > to {
            let previous = self.text.previous(at);
            let restore = if previous < floor {
                None
            } else {
                replace.stack.pop()
            };
            let piece = match restore {
                Some(Replaced::Char(original)) => original,
                // 改行の分が残っているのは、行頭の `Ctrl-W` `Ctrl-U` で前の行へ動いたあと。Vim と同じく、
                // 足したものとして消す
                Some(Replaced::Added | Replaced::LineBreak { .. }) => String::new(),
                None => self.text.substring(previous..at),
            };
            pieces.push(piece);
            at = previous;
        }
        replace.cursor = to;
        replace.pending_escape = None;
        let restored: String = pieces.into_iter().rev().collect();
        if restored != self.text.substring(to..cursor) {
            self.replace(to..cursor, restored);
        }
        self.move_cursor(to);
    }

    /// 位置を、入力の始まりとして持つ形（行と、行頭からのバイト数）に
    fn replace_start(&self, offset: usize) -> ReplaceStart {
        let line = self.text.line(offset);
        ReplaceStart {
            line,
            column: offset - self.text.line_range(line).start,
        }
    }

    /// 入力の始まりの今のテキストでの位置。行が短くなって列がなければ `None`
    fn start_offset(&self, start: ReplaceStart) -> Option<usize> {
        if start.line > self.text.line(self.text.len()) {
            return None;
        }
        let range = self.text.line_range(start.line);
        (start.column <= range.len()).then_some(range.start + start.column)
    }

    /// 置換モードを抜ける（Esc と `jk`）。`undo` は `jk` の `j` を戻す編集（範囲と、戻す文字列。`cursor` は
    /// その前）。回数があれば、打ったキーを残りの回数だけ打ち直してから抜ける。何も打っていない自動の字下げは
    /// 消す。カーソルは 1 文字左へ（Insert と同じ）
    fn leave_replace(
        &mut self,
        cursor: usize,
        undo: Option<(Range<usize>, String)>,
        input: KeyInput,
    ) {
        let Mode::Replace(replace) = &mut self.vim.mode else {
            return;
        };
        replace.pending_escape = None;
        replace.cursor = cursor;
        let (count, indent, start) = (replace.count, replace.indent, replace.start);
        let keys = std::mem::take(&mut replace.keys);
        // `".` は上書きした文字列（回数の分は含めない）。Neovim は置換モードで打ったものも入力として覚え、`".p` は
        // Insert モードで打ち直す（打ったキーを打ち直すので、Backspace などを打っていれば違う）
        let typed = self
            .start_offset(start)
            .filter(|&from| from <= cursor)
            .map_or_else(String::new, |from| self.text.substring(from..cursor));
        let inserted = Inserted {
            pieces: Vec::new(),
            text: typed,
        };
        if let Some((range, text)) = &undo {
            self.replace(range.clone(), text.clone());
            self.move_cursor(cursor);
        }
        if count > 1 && !keys.is_empty() {
            if let Mode::Replace(replace) = &mut self.vim.mode {
                replace.count = 1;
            }
            self.repeat_replace(&keys, count, input);
            // 打ち直した回の Esc が覚えたもの（回数の分）を戻す
            self.vim.memory.last_inserted = Some(inserted);
            return;
        }
        self.vim.memory.last_inserted = Some(inserted);
        let (range, text) = undo.unwrap_or((cursor..cursor, String::new()));
        let strip = match indent {
            AutoIndent::Untouched => {
                self.after(range, &text, |after| blank_indent(after, cursor, cursor))
            }
            AutoIndent::Kept => None,
        };
        // 消す字下げは `cursor` より前なので、`j` を戻したあとも位置は変わらない
        let cursor = match &strip {
            Some(strip) => {
                self.replace(strip.clone(), "");
                strip.start
            }
            None => cursor,
        };
        self.vim.mode = Mode::Normal;
        self.vim.memory.desired_column = None;
        let target = self.text.cursor_leaving_insert(cursor);
        self.move_cursor(target);
        if let Some(strip) = strip {
            self.vim.memory.desired_column = Some(DisplayColumn::At(
                self.text.display_column(strip.end, self.tab_width()),
            ));
        }
    }

    /// 回数付きの置換モード（`3Rab<Esc>`）: 打ったキーを残りの回数だけ打ち直し（上書きも同じく続ける）、
    /// 最後に Esc で抜ける。打ち直したキーは `.` とマクロに記録しない（`.` は `3Rab<Esc>` を繰り返す）
    fn repeat_replace(&mut self, keys: &[KeyInput], count: usize, input: KeyInput) {
        let earlier = std::mem::take(&mut self.out);
        let recording = self.vim.memory.recording.take();
        let retyping = std::mem::replace(&mut self.vim.retyping, true);
        self.vim.macro_depth += 1;
        let mut replay = Replay::new(self);
        replay.apply(&earlier);
        let mut out = earlier;
        for _ in 1..count {
            // 前の回の最後の `j` と、次の回の頭の `k` で抜けないように
            if let Mode::Replace(replace) = &mut self.vim.mode {
                replace.pending_escape = None;
            }
            for key in keys {
                out.extend(replay.run(self.vim, Event::Key(*key)));
            }
        }
        let escape = KeyInput::plain(Key::Escape, input.at);
        out.extend(replay.run(self.vim, Event::Key(escape)));
        self.vim.macro_depth -= 1;
        self.vim.retyping = retyping;
        self.vim.memory.recording = recording;
        self.out = replay.coalesce(out, false);
    }
}
