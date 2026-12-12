//! Insert モードの `Ctrl-T` `Ctrl-D`: 今の行の字下げを 1 段深く・浅くする（Neovim の `ins_shift` `change_indent`）
//!
//! 字下げは字下げの幅の倍数にそろえる（`Ctrl-T` は次の倍数へ、`Ctrl-D` は前の倍数へ。Vim と同じ）。字下げは空白で
//! 入れ直す（'expandtab'）。カーソルは同じ文字の上に残る。字下げの中にいたら、行の最初の空白でない文字までの
//! 見た目の列の差を保つ（行頭より前へは行かない）。`0 Ctrl-D`（直前に打った `0` のあと）は、その `0` を消して
//! 字下げをすべて消す。
//!
//! 自動で入れた字下げに何も打っていない行（`o` の直後）は、ずらしても何も打っていないままで、そのまま抜けたら
//! 字下げを消す。`.` とマクロは `Ctrl-T` `Ctrl-D` のキーを打ち直す（どれも Neovim と同じ）。選択があるときは
//! 何もしない（`Ctrl-W` と同じ）。

use crate::key::{Key, KeyInput, Modifier};
use crate::text::TextSource;
use crate::vim::format::display_width;
use crate::vim::state::{Mode, OnLeave};

use super::Step;
use super::insert::shifted;
use super::repeat::changed_span;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Insert の `Ctrl-T`（`deeper`）/ `Ctrl-D`: 今の行の字下げを 1 段ずらす（モジュールの説明）
    pub(super) fn shift_insert_line(&mut self, deeper: bool, input: KeyInput) {
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return;
        };
        let zero_typed = insert.last_char == Some('0');
        insert.pending_escape = None;
        insert.last_char = None;
        if !self.view.selection.is_empty() {
            return;
        }
        let cursor = self.view.selection.start;
        let line_range = self.text.line_range(self.text.line(cursor));
        let zero = !deeper
            && zero_typed
            && cursor > line_range.start
            && self.text.char_at(self.text.previous(cursor)) == Some('0');
        // `.` とマクロは、ここまでに打った文字列のあとにキーを打ち直す。`0 Ctrl-D` は `0` も打ち直す
        let typed_end = if zero { cursor - 1 } else { cursor };
        let control = |ch: char| KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at: input.at,
        };
        let mut keys = Vec::new();
        if zero {
            keys.push(KeyInput::plain(Key::Char('0'), input.at));
        }
        keys.push(control(if deeper { 't' } else { 'd' }));
        self.record_insert_keys(typed_end, &keys);
        self.record_macro_insert_keys(typed_end, &keys);

        let original = self.text.substring(line_range.clone());
        let mut line = original.clone();
        let mut column = cursor - line_range.start;
        if zero {
            column -= 1;
            line.remove(column);
        }
        let width = self.tab_width();
        let body_start = line.len() - line.trim_start_matches([' ', '\t']).len();
        let indent = display_width(&line, body_start, width);
        let new_indent = if zero {
            0
        } else {
            shifted_indent(indent, width.get(), deeper)
        };
        let new_line = format!("{}{}", " ".repeat(new_indent), &line[body_start..]);
        // 字下げの後ろなら同じ文字の上。字下げの中なら、最初の空白でない文字までの見た目の列の差を保つ
        let in_indent = column < body_start;
        let new_column = if in_indent {
            let distance = indent - display_width(&line, column, width);
            new_indent.saturating_sub(distance)
        } else {
            column - body_start + new_indent
        };
        let target = line_range.start + new_column;
        if new_line == original {
            // 字下げのない行の `Ctrl-D` も、Neovim は段を始め、やり直せる段を捨てる
            self.drop_redo();
        } else {
            self.save_line_before_typing(cursor);
            let (span, replacement) = changed_span(&original, &new_line);
            let range = line_range.start + span.start..line_range.start + span.end;
            self.shift_insert_starts(&range, replacement.len());
            if let Mode::Insert(insert) = &mut self.vim.mode {
                if let Some(start) = &mut insert.start {
                    // 字下げの中か、最初の空白でない文字の上でずらしたら、この行の入力の始まりは行頭へ（Neovim と同じ）
                    *start = if column <= body_start && *start > line_range.start {
                        line_range.start
                    } else {
                        shifted(*start, &range, replacement.len())
                    };
                }
                // 矩形の `I` `A` で抜けたあとに戻る所（入力を始めた所）も、字下げの伸び縮みの分ずらす（ずらさないと
                // 文字の途中を指しうる。Neovim は `Ctrl-T` のあと行頭から同じバイト数の所へ戻るが、矩形の中の
                // `Ctrl-T` `Ctrl-D` は差分テストで比べない）
                if let OnLeave::ReplicateBlock(block) = &mut insert.on_leave
                    && let Some(at) = &mut block.leave_at
                {
                    *at = shifted(*at, &range, replacement.len());
                }
            }
            self.replace(range, replacement.to_string());
        }
        self.move_cursor(target);
        self.restart_recorded_insert(target);
        self.record_macro_insert_start(target);
    }
}

/// 見た目の幅 `indent` の字下げを 1 段ずらした幅。字下げの幅 `width` の倍数にそろえる: 深くするなら次の倍数、
/// 浅くするなら前の倍数（倍数でなければ、端数を落とすだけ。0 より浅くはしない）
fn shifted_indent(indent: usize, width: usize, deeper: bool) -> usize {
    let steps = indent / width;
    if deeper {
        (steps + 1) * width
    } else if !indent.is_multiple_of(width) {
        steps * width
    } else {
        steps.saturating_sub(1) * width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 深くするのも浅くするのも、字下げの幅の倍数にそろえる
    #[test]
    fn shifting_rounds_to_the_indent_width() {
        assert_eq!(shifted_indent(0, 4, true), 4);
        assert_eq!(shifted_indent(3, 4, true), 4);
        assert_eq!(shifted_indent(4, 4, true), 8);
        assert_eq!(shifted_indent(6, 4, true), 8);
        assert_eq!(shifted_indent(0, 4, false), 0);
        assert_eq!(shifted_indent(3, 4, false), 0);
        assert_eq!(shifted_indent(6, 4, false), 4);
        assert_eq!(shifted_indent(8, 4, false), 4);
    }
}
