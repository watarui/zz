//! Insert モードに入る・抜ける
//!
//! Insert モードの文字の入力そのものはエディタコンポーネントに任せる（キーを素通しする）。
//! ここで受けるのは `Esc` と、`jk` のように 2 文字を続けて打って抜ける処理と、Tab と字下げの中の Backspace
//! （Neovim の既定の `smarttab`）と、`Ctrl-W`（単語を消す）`Ctrl-U`（行頭まで消す）だけ。
//! 素通しするキーも見て、自動で入れた字下げのあとに何か打ったかを覚えておく（何も打たずに抜けたら字下げを消す。
//! 何も打たずに改行したら、改行はエディタに任せて、その行の字下げを消す）。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::search::Direction;
use crate::text::TextSource;
use crate::vim::command::Command;
use crate::vim::input::{Key, KeyInput};
use crate::vim::state::{AutoIndent, Insert, InsertRepeat, Mode, OnLeave, Recording, RepeatPlace};
use crate::vim::text::{CharClass, DisplayColumn, VimText};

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
    /// Insert モードのキー。エディタコンポーネントに任せるなら false
    pub(super) fn insert_key(&mut self, key: Key, control: bool, input: KeyInput) -> bool {
        let cursor = self.view.selection.start;
        if key == Key::Escape {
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
                let repeat = self.insert_repeat();
                let leave_at = self.leave_insert(previous);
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
        if let Mode::Insert(insert) = &mut self.vim.mode {
            // 矢印で動いたあとは、打ち始めた所が新しい入力の始まり（Vim と同じ）
            insert.start.get_or_insert(cursor);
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
            let erase = if ch == 'w' { Erase::Word } else { Erase::Line };
            self.erase_before_cursor(cursor, erase);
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
                Key::Backspace if self.backspace_in_indent(cursor) => return true,
                _ => {}
            }
        }
        let Some(strip) = strip else {
            return false;
        };
        // 消す字下げの後ろから入力を始めていたら（`o` の直後）、`.` のために覚えた入力の始まりも一緒にずらす
        self.shift_insert_starts(&strip);
        self.out.push(Command::BreakLine { strip });
        true
    }

    /// Insert の `Ctrl-W` `Ctrl-U`（[`erased`]）。選択があるとき・消すものがないときは何もしない
    /// （どちらもキーは受け取る。Linux の Ctrl-W でタブを閉じない）。
    ///
    /// 入力を始める前の文字まで消したら、入力の始まりも消した所へずらす（`.` が繰り返すのは、そのあと打った
    /// 文字列だけ。Vim はキーを打ち直すので、消すところから繰り返す）
    fn erase_before_cursor(&mut self, cursor: usize, erase: Erase) {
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
        self.shift_insert_starts(&range);
        if let Mode::Insert(insert) = &mut self.vim.mode
            && let Some(start) = &mut insert.start
        {
            *start = (*start).min(range.start);
        }
        self.replace(range, "");
    }

    /// 入力の始まりより前を消した（`removed`）: `.` とマクロの記録・回数付きの入力・矩形の挿入で覚えた
    /// 入力の始まりを、消したあとのテキストの位置へずらす（消した中にあれば消した所へ）
    fn shift_insert_starts(&mut self, removed: &Range<usize>) {
        let shift = |start: &mut usize| {
            if *start > removed.start {
                *start = start.saturating_sub(removed.len()).max(removed.start);
            }
        };
        if let Some(Recording {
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
        self.shift_macro_insert_start(removed.clone());
    }

    /// Insert モードの Tab（`smarttab`）: 次の字下げの幅の倍数の列まで空白を入れる（タブは入れない。[`Command::InsertTab`]）
    fn insert_tab(&mut self, cursor: usize) {
        let width = self.vim.settings.shift_width.get();
        let column = self.text.display_column(cursor, width);
        self.out.push(Command::InsertTab {
            spaces: width - column % width,
        });
    }

    /// 字下げの中の Backspace（`smarttab`）: 1 つ前の字下げの幅の倍数の列まで消す（タブを消して行き過ぎたら
    /// 空白で埋める。[`Command::IndentBackspace`]）。カーソルの前が空白だけでなければ消さずに false（エディタが 1 文字消す）
    fn backspace_in_indent(&mut self, cursor: usize) -> bool {
        let line_start = self.text.line_range(self.text.line(cursor)).start;
        let in_indent = cursor > line_start
            && self
                .text
                .substring(line_start..cursor)
                .chars()
                .all(|ch| matches!(ch, ' ' | '\t'));
        if !in_indent {
            return false;
        }
        let width = self.vim.settings.shift_width.get();
        let target = (self.text.display_column(cursor, width) - 1) / width * width;
        let mut start = cursor;
        while start > line_start && self.text.display_column(start, width) > target {
            start = self.text.previous(start);
        }
        let fill = target.saturating_sub(self.text.display_column(start, width));
        self.out.push(Command::IndentBackspace { start, fill });
        true
    }

    /// 今の Insert モードが回数付きなら、抜けるときに足す回数と場所
    fn insert_repeat(&self) -> Option<InsertRepeat> {
        match &self.vim.mode {
            Mode::Insert(insert) => insert.repeat,
            _ => None,
        }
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
            start: Some(offset),
            on_leave,
            repeat: None,
        });
        self.vim.memory.desired_column = None;
        if let Some(recording) = &mut self.vim.memory.recording {
            recording.insert_start = Some(offset);
        }
        self.record_macro_insert_start(offset);
        self.move_cursor(offset);
    }

    /// `o`（`Forward`）`O`（`Backward`）: カーソルの行の下 / 上に、同じ字下げの行を足して入力を始める。
    /// 回数があれば、抜けるときに同じ行をその数だけにする
    pub(super) fn open_line(&mut self, direction: Direction, count: usize) {
        let line = self.text.line(self.cursor());
        let line_range = self.text.line_range(line);
        let indent = self.text.indentation(line);
        let at = match direction {
            Direction::Forward => {
                let at = line_range.end + 1 + indent.len();
                self.replace(line_range.end..line_range.end, format!("\n{indent}"));
                at
            }
            Direction::Backward => {
                let at = line_range.start + indent.len();
                self.replace(line_range.start..line_range.start, format!("{indent}\n"));
                at
            }
        };
        self.enter_insert(at, OnLeave::StripAutoIndent);
        self.repeat_insert_on_leave(at, count, RepeatPlace::NewLines);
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
                let indent = if typed.is_empty() {
                    String::new()
                } else {
                    self.text.indentation(self.text.line(repeat.start))
                };
                (line_end, format!("\n{indent}{typed}").repeat(repeat.times))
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

    /// Insert モードを抜ける前に、入力した文字列を記録し、矩形選択の挿入をほかの行にも入れる。
    /// 矩形の `I` `A` なら、抜けたあとのカーソルの位置（矩形の左上）を返す
    fn leave_insert(&mut self, end: usize) -> Option<usize> {
        self.remember_insert(end);
        self.record_macro_insert(end);
        self.record_inserted_text(end);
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
    use crate::text::Buffer;
    use crate::vim::Modifier;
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
        let buffer = Buffer::new("ab\ncd");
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
            ("a|bc\ndef", "<C-v>jIx<CR>y<Esc>j.", "ax\nybc\nx\n|ydef"),
            ("|ab\ncd", "<C-v>jIx<CR><BS>y<Esc>", "|xyab\nxycd"),
            // 1 行だけの矩形の `c` はふつうの Insert なので、改行のあと何も打たずに抜けたら自動の字下げを消す
            ("  x|a", "<C-v>cy<CR><Esc>", "  xy\n|"),
        ]);
    }
}
