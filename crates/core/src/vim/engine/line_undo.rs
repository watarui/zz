//! `U`: 最後に変えた 1 行を、変える前に戻す（Neovim の `u_saveline` `u_clearline` `u_undoline`）
//!
//! 1 行だけを変えるコマンドは、変える前の行を覚える（[`Step::save_line_for_undo`]）。続けて同じ行を変えても、
//! 最初に変える前のまま。ほかの行を変えたら、その行を覚え直す。Insert・置換モードは、入ってから（矢印で
//! 動いてから）最初にテキストを変えるときに覚える。`:s` は最初に置き換える行だけを覚える。
//!
//! 何行かにまたがるコマンド（`J`、行をまたぐ `d` `>`、行単位の `p` …）は覚えも忘れもしない。行を足すか消す
//! コマンドのうち、Neovim が忘れるもの（`dd` などの行単位の `d`、`2cc`、`o` `O`、Insert の Enter、`r<CR>`、
//! 折り返した `gq`、`:m` `:t` `:d` `:retab`）は忘れる（[`Step::forget_line_undo`]）。
//!
//! 覚えた行番号は、あとで上に行を足したり消したりしても動かさない。`u` で戻しても忘れない。どちらも Neovim と
//! 同じで、`U` はそのときその番号にある行を、覚えた中身にする。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::key::Key;
use crate::text::TextSource;
use crate::vim::state::{
    LineUndo, Operator, RegisterKind, Remembered, SavedLine, Visual, VisualKind,
};
use crate::vim::text::VimText;

use super::Step;
use super::motion::MotionKind;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// 行 `line` を変える前に覚える（もう覚えている行なら何もしない）。`column` は `U` のあとのカーソルの列
    /// （行頭からのバイト数。Neovim は覚えたときのカーソルの列）
    pub(super) fn save_line_for_undo(&mut self, line: usize, column: usize) {
        let text = self.text.line_text(line);
        self.save_line_as(line, text, column);
    }

    /// [`Self::save_line_for_undo`] で、覚える中身を渡すもの（`:s` が置き換える前の行、Visual の `p` が選択を
    /// 消したあとの行）
    pub(super) fn save_line_as(&mut self, line: usize, text: String, column: usize) {
        let line_undo = &mut self.vim.memory.line_undo;
        if line_undo
            .saved
            .as_ref()
            .is_some_and(|saved| saved.line == line)
        {
            return;
        }
        line_undo.saved = Some(SavedLine { line, text, column });
    }

    /// `at`（テキストの位置）の行を変える前に覚える。`U` のあとのカーソルは `at` の列
    pub(super) fn save_line_at(&mut self, at: usize) {
        save_line(&mut self.vim.memory.line_undo, &self.text, at);
    }

    /// 覚えた行を忘れる（`U` は何もしない）
    pub(super) fn forget_line_undo(&mut self) {
        self.vim.memory.line_undo.saved = None;
    }

    /// オペレータを `first`〜`last` 行に当てる前。1 行だけなら覚え、行単位の `d` と、何行かにまたがる行単位の `c`
    /// は忘れる（Neovim の `op_delete`。`2cc` も変えたあとの行を覚えず、そのあと打ったときに覚える）。
    ///
    /// 範囲は `lower..upper` で、終わりの行は `last`。Visual の包含の範囲が行末にかかるなら、改行も消すので
    /// 次の行まで（空の行の `vd`）。`U` のあとのカーソルは範囲の始まり `lower`（Neovim は当てる前にカーソルを
    /// そこへ動かす）。整形だけはオペレータを打った所（その行なら。Neovim の `op_format` は `u` のためにそこへ
    /// 戻してから覚える）
    pub(super) fn save_line_for_operator(
        &mut self,
        operator: Operator,
        kind: MotionKind,
        (lower, upper): (usize, usize),
        last: usize,
        visual: bool,
    ) {
        let first = self.text.line(lower);
        let takes_newline = visual
            && kind == MotionKind::Inclusive
            && upper == self.text.line_range(last).end
            && upper < self.text.len();
        let last = last + usize::from(takes_newline);
        let linewise = kind == MotionKind::Linewise;
        match operator {
            Operator::Yank => {}
            Operator::Delete if linewise => self.forget_line_undo(),
            // 空の行で文字を消す（`D` `d$` `vd`）なら何もしないので覚えない。幅のない範囲（空の行の `x`、
            // 行頭の `X`）は覚える（Neovim の `op_delete`）
            Operator::Delete
                if kind == MotionKind::Inclusive && self.text.line_range(first).is_empty() => {}
            Operator::Change if linewise && first < last => self.forget_line_undo(),
            _ if first < last => {}
            Operator::Format | Operator::FormatKeepCursor => {
                let cursor = self.cursor();
                if self.text.line(cursor) == first {
                    self.save_line_at(cursor);
                } else {
                    self.save_line_for_undo(first, 0);
                }
            }
            _ => self.save_line_at(lower),
        }
    }

    /// Visual モードの選択を変える前（`>` `r` `~` `u` `U` `Ctrl-A` …）。1 行だけなら覚える。`U` のあとのカーソルは
    /// 選択の始まり（行単位なら行頭、矩形なら左の列。Neovim のオペレータの始まり）
    pub(super) fn save_line_for_visual(&mut self, visual: Visual) {
        let first = self.text.line(visual.lower());
        if first != self.text.line(visual.upper()) {
            return;
        }
        let at = match visual.kind {
            VisualKind::Line => self.text.line_range(first).start,
            VisualKind::Char => visual.lower(),
            VisualKind::Block => self
                .block_ranges(visual)
                .first()
                .map_or(visual.lower(), |range| range.start),
        };
        self.save_line_at(at);
    }

    /// Visual モードの `p` `P`（文字・行の選択）で、選択 `range` を貼り替える前。Neovim は選択を消してから貼る:
    /// 行の選択なら忘れ（`dd` と同じ）、1 行の中の選択ならその行を覚え、行をまたぐ文字の選択なら、消したあとの
    /// 最初の行を貼る前に覚える
    pub(super) fn save_line_for_put_over(&mut self, visual: Visual, range: &Range<usize>) {
        let first = self.text.line(range.start);
        let last = self.text.line(range.end);
        if visual.kind == VisualKind::Line {
            self.forget_line_undo();
        } else if first == last {
            self.save_line_at(range.start);
        } else {
            let start = self.text.line_range(first).start;
            let end = self.text.line_range(last).end;
            let text =
                self.text.substring(start..range.start) + &self.text.substring(range.end..end);
            self.save_line_as(first, text, range.start - start);
        }
    }

    /// `p` `P`（と Insert モードの `Ctrl-R` で貼るとき）で、種類が `kind` のレジスタを `cursor` に貼る前。文字単位なら
    /// 貼る行を覚える。行単位なら覚えず（空のテキストに貼るときだけ、その空の行）、矩形なら最後の行に貼るときだけ
    /// （Neovim が変える前に覚える行の範囲が 1 行になるとき）
    pub(super) fn save_line_for_put(&mut self, kind: RegisterKind, cursor: usize) {
        let last_line = self.text.last_line();
        let saves = match kind {
            RegisterKind::Charwise => true,
            RegisterKind::Linewise => last_line == 0 && self.text.line_range(0).is_empty(),
            RegisterKind::Blockwise => self.text.line(cursor) == last_line,
        };
        if saves {
            self.save_line_at(cursor);
        }
    }

    /// Insert・置換モードに入った・矢印で動いた: 次にテキストを変える前に、そのときの行を覚える
    pub(super) fn save_line_on_next_change(&mut self) {
        let line_undo = &mut self.vim.memory.line_undo;
        line_undo.on_next_change = true;
        line_undo.before_escape = None;
    }

    /// Insert・置換モードでテキストを変える前。入ってから（矢印で動いてから）最初なら、カーソルの行を覚える
    pub(super) fn save_line_before_typing(&mut self, cursor: usize) {
        let line_undo = &mut self.vim.memory.line_undo;
        line_undo.before_escape = None;
        if std::mem::take(&mut line_undo.on_next_change) {
            self.save_line_at(cursor);
        }
    }

    /// Insert・置換モードで文字を打つ前（[`Self::save_line_before_typing`]）。`may_escape` は脱出シーケンス
    /// （`jk`）の 1 文字目かもしれない文字で、続けて抜けたら（[`Self::undo_escape_save`]）覚える前に戻す
    pub(super) fn save_line_before_char(&mut self, cursor: usize, may_escape: bool) {
        let before = self.vim.memory.line_undo.saved.clone();
        let saves = self.vim.memory.line_undo.on_next_change;
        self.save_line_before_typing(cursor);
        if saves && may_escape {
            self.vim.memory.line_undo.before_escape = Some(Remembered(before));
        }
    }

    /// 脱出シーケンスで抜けた: その 1 文字目を打つ前の覚えに戻す
    pub(super) fn undo_escape_save(&mut self) {
        let line_undo = &mut self.vim.memory.line_undo;
        if let Some(Remembered(before)) = line_undo.before_escape.take() {
            line_undo.saved = before;
        }
    }

    /// Insert・置換モードの文字でないキー（と Ctrl 付きの文字）の前: 矢印などで動くなら次に変えるときに覚え、
    /// テキストを変えるキーなら変える前に覚える。Enter は行を足すので、覚えた行を忘れる（Neovim の
    /// `open_line`。そのあと打っても覚えない）。テキストの先頭での Backspace・`Ctrl-W`・`Ctrl-U` は何も消さない
    /// ので覚えない（Neovim と同じ）
    pub(super) fn save_line_before_key(&mut self, key: Key, control: bool, cursor: usize) {
        match (key, control) {
            (
                Key::Left
                | Key::Right
                | Key::Up
                | Key::Down
                | Key::Home
                | Key::End
                | Key::PageUp
                | Key::PageDown,
                _,
            ) => self.save_line_on_next_change(),
            (Key::Enter, false) => {
                self.save_line_before_typing(cursor);
                self.forget_line_undo();
            }
            (Key::Backspace, false) | (Key::Char('w' | 'u'), true) if cursor == 0 => {}
            (Key::Backspace | Key::Delete | Key::Tab, false) | (Key::Char('w' | 'u'), true) => {
                self.save_line_before_typing(cursor);
            }
            _ => {}
        }
    }

    /// `U`: 覚えた行を、覚えた中身と入れ替える（もう 1 度 `U` で戻る。`u` でも戻せる）。カーソルは覚えた列へ。
    /// その行にカーソルがあったなら、次の `U` のカーソルはその列。覚えがないか、その行がもうなければ何もしない
    pub(super) fn undo_line(&mut self) {
        let cursor = self.cursor();
        let cursor_line = self.text.line(cursor);
        let last_line = self.text.last_line();
        let Some(saved) = self
            .vim
            .memory
            .line_undo
            .saved
            .as_mut()
            .filter(|saved| saved.line <= last_line)
        else {
            self.vim.failed = true;
            return;
        };
        let line = saved.line;
        let range = self.text.line_range(line);
        let current = self.text.substring(range.clone());
        let text = std::mem::replace(&mut saved.text, current);
        let column = saved.column;
        if cursor_line == line {
            saved.column = cursor - range.start;
        }
        self.replace_and_move(range, text, |after| {
            let start = after.line_range(line).start;
            let content = after.line_text(line);
            after.clamp_normal(start + grapheme_start(&content, column))
        });
        // `.` で繰り返す変更ではない（Neovim と同じ）
        self.vim.memory.recording = None;
    }
}

/// [`Step::save_line_at`] の中身（`.` の再生は写したテキストで使う）
pub(super) fn save_line<T: TextSource + ?Sized>(
    line_undo: &mut LineUndo,
    text: &VimText<'_, T>,
    at: usize,
) {
    let line = text.line(at);
    if line_undo
        .saved
        .as_ref()
        .is_some_and(|saved| saved.line == line)
    {
        return;
    }
    line_undo.saved = Some(SavedLine {
        line,
        text: text.line_text(line),
        column: at - text.line_range(line).start,
    });
}

/// `.` の再生で、Insert モードで打った文字列 `inserted` を `at` に入れる前（[`Step::save_line_before_typing`] と、
/// 改行なら [`Step::save_line_before_key`] の Enter）
pub(super) fn save_line_before_inserting<T: TextSource + ?Sized>(
    line_undo: &mut LineUndo,
    text: &VimText<'_, T>,
    at: usize,
    inserted: &str,
) {
    if inserted.is_empty() {
        return;
    }
    line_undo.before_escape = None;
    if std::mem::take(&mut line_undo.on_next_change) {
        save_line(line_undo, text, at);
    }
    if inserted.contains('\n') {
        line_undo.saved = None;
    }
}

/// `column` バイト目を含む書記素の頭（行より長ければ行末）
fn grapheme_start(line: &str, column: usize) -> usize {
    line.grapheme_indices(true)
        .map(|(at, _)| at)
        .take_while(|&at| at <= column)
        .last()
        .map_or(0, |at| if column >= line.len() { line.len() } else { at })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grapheme_start_rounds_down_inside_a_character() {
        assert_eq!(grapheme_start("aあb", 0), 0);
        assert_eq!(grapheme_start("aあb", 2), 1);
        assert_eq!(grapheme_start("aあb", 4), 4);
        assert_eq!(grapheme_start("aあb", 9), 5);
        assert_eq!(grapheme_start("", 3), 0);
    }
}
