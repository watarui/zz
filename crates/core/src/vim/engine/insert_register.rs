//! Insert モードの `Ctrl-R`: レジスタの中身を入れる（Neovim の `ins_reg` `insert_reg`）
//!
//! `Ctrl-R {レジスタ}` は、中身を打ったように入れる（[`Step::type_register`]）: 改行では、改行する前の字下げを
//! 次の行にも入れ（'autoindent'。改行の後ろに続く文字の前の空白は消す）、Tab は次の字下げの位置までの空白にする
//! （`smarttab` `expandtab`）。ただし名前付き・`"0`・`"+` のレジスタで何行かにわたるものは、打たずに貼る
//! （Neovim 0.13 と同じ。[`Step::put_register_typing`]）。`Ctrl-R Ctrl-O` はいつも貼り（行単位なら今の行の上に）、
//! `Ctrl-R Ctrl-P` は貼った行の字下げを今の行に合わせる。`Ctrl-R Ctrl-R` は `Ctrl-R` と同じ（zz は `Ctrl-R` でも
//! 制御文字を打たずに文字のまま入れるため）。
//!
//! 名前でないキー（Esc も）と空のレジスタは何もしない（Insert モードのまま。Neovim は鳴らすだけなので、マクロの
//! 再生も止めない。貼る `Ctrl-R Ctrl-O` `Ctrl-R Ctrl-P` で空なら、`p` と同じく E353 でマクロも止まる）。
//! 選択があるときも何もしない（`Ctrl-W` と同じ）。
//!
//! `.` は、打ったように入れたものは打った文字列として繰り返し、貼ったものは貼るキーを打ち直す（そのときの
//! レジスタを読む）。`Ctrl-O` から戻ってまだ何も打たないうちに貼ったものは、`.` にも `".` にも残さない。
//! マクロはどちらもキーを打ち直す。どれも Neovim と同じ。

use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Modifier};
use crate::text::TextSource;
use crate::vim::effect::Notice;
use crate::vim::format::display_width;
use crate::vim::state::{Mode, Register, RegisterInsert, RegisterKind, RegisterName};

use super::Step;
use super::insert::shifted;
use super::repeat::changed_span;

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// Insert モードの `Ctrl-R`: 次のキーでレジスタの名前を待つ
    pub(super) fn wait_for_register(&mut self) {
        if let Mode::Insert(insert) = &mut self.vim.mode {
            insert.pending_escape = None;
            insert.last_char = None;
            insert.register = Some(RegisterInsert::Typed);
        }
    }

    /// `Ctrl-R` のあとのキー（`how` は入れ方）。`Ctrl-R` `Ctrl-O` `Ctrl-P` なら、入れ方を変えてもう 1 つ待つ
    pub(super) fn insert_register_key(
        &mut self,
        how: RegisterInsert,
        key: Key,
        control: bool,
        input: KeyInput,
    ) {
        let Mode::Insert(insert) = &mut self.vim.mode else {
            return;
        };
        insert.register = None;
        match (key, control) {
            (Key::Char(ch @ ('r' | 'o' | 'p')), true) if how == RegisterInsert::Typed => {
                insert.register = Some(match ch {
                    'r' => RegisterInsert::Literally,
                    'o' => RegisterInsert::NoIndent,
                    _ => RegisterInsert::FixIndent,
                });
            }
            (Key::Char(name), false) => self.insert_register(how, name, input),
            // 名前でないキー（Esc も）は何もしない（モジュールの説明）
            _ => {}
        }
    }

    /// レジスタ `key` を入れる。マクロの記録には、ここまでに打った文字列とキーを足す
    fn insert_register(&mut self, how: RegisterInsert, key: char, input: KeyInput) {
        if !self.view.selection.is_empty() {
            return;
        }
        let control = |ch: char| KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at: input.at,
        };
        let mut keys = vec![control('r')];
        keys.extend(match how {
            RegisterInsert::Typed => None,
            RegisterInsert::Literally => Some(control('r')),
            RegisterInsert::NoIndent => Some(control('o')),
            RegisterInsert::FixIndent => Some(control('p')),
        });
        keys.push(KeyInput::plain(Key::Char(key), input.at));
        let cursor = self.view.selection.start;
        self.record_macro_insert_keys(cursor, &keys);
        let end = self.insert_register_contents(how, key, cursor, &keys);
        self.record_macro_insert_start(end);
    }

    /// レジスタ `key` の中身を `cursor` に入れ（打つか貼る）、入れたあとのカーソルを返す（入れなければ `cursor`）
    fn insert_register_contents(
        &mut self,
        how: RegisterInsert,
        key: char,
        cursor: usize,
        keys: &[KeyInput],
    ) -> usize {
        let Some(name) = RegisterName::parse(key) else {
            return cursor;
        };
        if let RegisterName::Unsupported(key) = name {
            self.notify(Notice::InvalidRegister(key));
            return cursor;
        }
        let register = match name {
            // `".` は入力し直す（`read_only.rs`）
            RegisterName::ReadOnly('.') => return self.retype_inserted(how, cursor),
            RegisterName::ReadOnly(key) => match self.read_only_register(key) {
                Some(register) => register,
                None => return cursor,
            },
            _ => match self.vim.memory.registers.get(Some(name)) {
                Some(register) if !register.text.is_empty() => register.clone(),
                _ if name == RegisterName::BlackHole => return cursor,
                // 空なら何もしない。`Ctrl-R Ctrl-O` `Ctrl-R Ctrl-P` は貼るので、`p` と同じく E353（マクロも止まる）
                _ => {
                    if matches!(how, RegisterInsert::NoIndent | RegisterInsert::FixIndent) {
                        self.notify(Notice::NothingInRegister(key.to_ascii_lowercase()));
                    }
                    return cursor;
                }
            },
        };
        if !how.puts(name, &register) {
            self.start_recorded_insert(cursor);
            return self.type_register(&register.text, cursor);
        }
        let register = Register {
            text: register.text.repeat(how.times(name, &register)),
            kind: register.kind,
        };
        // `.` は貼るキーを打ち直す（打った文字列は貼るまでと、貼ったあとに分けて残す）。`Ctrl-O` から戻ったか、
        // Insert モードの中で動いたあと、まだ何も打っていなければ残さない（`.` と `".` は、このあと打ち始めた所から。
        // 何も打たずに抜けたら前のまま）。Neovim は、次に文字を打つまで入力を記録し直さない（`arrow_used`）
        let recorded = self.insert_recorded();
        if recorded {
            self.record_insert_keys(cursor, keys);
        }
        let end = self.put_register_typing(&register, how == RegisterInsert::FixIndent, cursor);
        if recorded {
            self.restart_recorded_insert(end);
        }
        end
    }

    /// `text` を `cursor` から打ったように入れ（モジュールの説明）、入れたあとのカーソルを返す。
    ///
    /// 改行の前の行が、自動で入れた字下げに何も打っていない行なら、その字下げは消す（次の行へ移る）。最後に改行して
    /// 何も打っていなければ、その字下げはこのまま抜けたら消す（どちらも Insert モードで Enter を打ったときと同じ）
    fn type_register(&mut self, text: &str, cursor: usize) -> usize {
        self.save_line_before_typing(cursor);
        if text.contains('\n') {
            self.forget_line_undo();
        }
        let width = self.tab_width();
        let line_range = self.text.line_range(self.text.line(cursor));
        let original = self.text.substring(line_range.clone());
        let column = cursor - line_range.start;
        let mut head = original.get(..column).unwrap_or_default().to_string();
        let mut tail = original.get(column..).unwrap_or_default();
        // 改行して打ち終えた行（改行を含む）
        let mut lines = String::new();
        // 自動で入れた字下げに、まだ何も打っていないか（Neovim の `did_ai`）
        let mut untouched = self.untouched_auto_indent(cursor, cursor).is_some();
        for (index, piece) in text.split('\n').enumerate() {
            if index > 0 {
                let blank = head.len() - head.trim_start_matches([' ', '\t']).len();
                let indent = display_width(&head, blank, width);
                if untouched {
                    head.truncate(head.trim_end_matches([' ', '\t']).len());
                }
                lines.push_str(&head);
                lines.push('\n');
                head = " ".repeat(indent);
                tail = tail.trim_start_matches([' ', '\t']);
                untouched = true;
            }
            for ch in piece.chars() {
                if ch == '\t' {
                    let at = display_width(&head, head.len(), width);
                    head.push_str(&" ".repeat(width.get() - at % width.get()));
                } else {
                    head.push(ch);
                }
                untouched = false;
            }
        }
        let target = line_range.start + lines.len() + head.len();
        let typed = format!("{lines}{head}{tail}");
        // 変わった所だけを置き換える（入力の始まりより前の字下げを消したときだけ、始まりがずれる）
        let (span, replacement) = changed_span(&original, &typed);
        let range = line_range.start + span.start..line_range.start + span.end;
        self.shift_insert_starts(&range, replacement.len());
        if let Mode::Insert(insert) = &mut self.vim.mode {
            let start = insert.start.unwrap_or(cursor).min(cursor);
            insert.start = Some(shifted(start, &range, replacement.len()));
            insert.typed();
            if untouched {
                insert.broke_line();
            }
        }
        self.replace(range, replacement.to_string());
        self.move_cursor(target);
        target
    }

    /// レジスタを `cursor` に貼り（Neovim の `do_put` の `BACKWARD` `PUT_CURSEND`）、貼ったあとのカーソルを返す。
    /// 文字単位ならカーソルの位置に入れ、行単位なら今の行の上に入れ（カーソルは今の行の頭）、矩形ならカーソルの
    /// 列から下の行へ入れる（カーソルは最後の行の入れたものの後ろ）。
    ///
    /// `fix_indent`（`Ctrl-R Ctrl-P`）なら、入れた行（文字単位なら 2 行目から）の字下げを今の行に合わせる
    /// （[`reindented`]。矩形はそのまま）
    fn put_register_typing(
        &mut self,
        register: &Register,
        fix_indent: bool,
        cursor: usize,
    ) -> usize {
        self.save_line_for_put(register.kind, cursor);
        let end = match register.kind {
            RegisterKind::Blockwise => self.put_block_typing(&register.text),
            RegisterKind::Linewise => {
                let line = self.text.line(cursor);
                let start = self.text.line_range(line).start;
                let text = if fix_indent {
                    reindented(&register.text, 0, self.line_indent(line), self.tab_width())
                } else {
                    register.text.clone()
                };
                // 自動で入れた字下げに何も打っていない行（`o` の直後）なら、その字下げは消す。Neovim はカーソルを
                // 字下げの前に置いて、抜けるときに消す（そのまま打てば、打ったものの後ろに字下げが残る）
                let indent = self
                    .untouched_auto_indent(cursor, cursor)
                    .map_or(start..start, |indent| start..indent.end);
                let end = start + text.len();
                self.replace(indent, text);
                self.move_cursor(end);
                end
            }
            RegisterKind::Charwise if fix_indent => {
                // 2 行目からの字下げを合わせる。最後の行はカーソルの後ろの文字とつながるので、カーソルから行末までを
                // 置き換える
                let line = self.text.line(cursor);
                let line_end = self.text.line_range(line).end;
                let tail = self.text.substring(cursor..line_end);
                let joined = format!("{}{tail}", register.text);
                let text = reindented(&joined, 1, self.line_indent(line), self.tab_width());
                // 最後の行の字下げが変わった分だけ、最後に入れたものの後ろもずれる（Neovim と同じ）
                let last = register.text.rsplit('\n').next().unwrap_or_default();
                let last_line = text.rsplit('\n').next().unwrap_or_default();
                let shrunk =
                    (last.len() + tail.len()).cast_signed() - last_line.len().cast_signed();
                let column = (last.len().cast_signed() - shrunk).max(0).cast_unsigned();
                let end = cursor + text.len() - last_line.len() + column;
                self.replace(cursor..line_end, text);
                self.move_cursor(end);
                end
            }
            RegisterKind::Charwise => {
                let end = cursor + register.text.len();
                self.replace(cursor..cursor, register.text.clone());
                self.move_cursor(end);
                end
            }
        };
        if register.kind != RegisterKind::Charwise {
            // 今の行が下へずれた（矩形なら下の行へ動いた）ので、`Ctrl-W` が止まる所・回数付きの入力の始まりを
            // カーソルへ置き直す
            if let Mode::Insert(insert) = &mut self.vim.mode {
                insert.start = Some(end);
                if let Some(repeat) = &mut insert.repeat {
                    repeat.start = end;
                }
            }
        }
        end
    }

    /// 行 `line` の字下げの幅（見た目の列）
    fn line_indent(&self, line: usize) -> usize {
        let indent = self.text.indentation(line);
        display_width(&indent, indent.len(), self.tab_width())
    }
}

/// `Ctrl-R Ctrl-P`: `text` の `from` 行目からの字下げを、最初の行が `indent` 列になるようにずらす（ほかの行は
/// 同じだけずらす。0 列より左にはしない）。空の行はそのまま（数えもしない）。字下げは空白で入れる
/// （Neovim の `PUT_FIXINDENT`。'expandtab'）
fn reindented(text: &str, from: usize, indent: usize, width: TabWidth) -> String {
    let mut shift: Option<isize> = None;
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(index, line)| {
            if index < from || line.is_empty() {
                return line.to_string();
            }
            let body = line.trim_start_matches([' ', '\t']);
            let own = display_width(line, line.len() - body.len(), width).cast_signed();
            // 最初の行でずらす幅を決め、ほかの行も同じだけずらす
            let shift = *shift.get_or_insert(indent.cast_signed() - own);
            let new = (own + shift).max(0);
            format!("{}{body}", " ".repeat(new.cast_unsigned()))
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 最初の空でない行を `indent` 列にし、ほかの行は同じだけずらす。`from` 行目より前と空の行はそのまま
    #[test]
    fn reindenting_keeps_the_relative_indent() {
        assert_eq!(
            reindented("a\n  b\n    c\n", 0, 4, TabWidth::DEFAULT),
            "    a\n      b\n        c\n"
        );
        assert_eq!(
            reindented("  a\n\n    b", 0, 0, TabWidth::DEFAULT),
            "a\n\n  b"
        );
        assert_eq!(
            reindented("x\n\t b\nc", 1, 2, TabWidth::DEFAULT),
            "x\n  b\nc"
        );
        assert_eq!(
            reindented("x\n    b\nc", 1, 2, TabWidth::DEFAULT),
            "x\n  b\nc"
        );
        assert_eq!(
            reindented("  \n  a", 0, 4, TabWidth::DEFAULT),
            "    \n    a"
        );
    }
}
