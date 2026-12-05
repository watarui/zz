//! レジスタ・OS のクリップボード・貼り付け（`p` `P`、Visual モードの `p` `P`）
//!
//! どのレジスタに書くか・どこから読むかは、`"a` などの前置き（[`Step::register`]）で決まる。書き分けの規則は
//! [`crate::vim::state::Registers::write`]。矩形でヤンクしたものの貼り付けと、矩形選択の上への貼り付けは `block.rs`。

use std::ops::Range;

use crate::config::ClipboardSync;
use crate::text::TextSource;
use crate::vim::command::{Command, Notice};
use crate::vim::state::{Mode, Operator, Register, RegisterKind, RegisterName, Visual, VisualKind};

use super::Step;

/// レジスタに入れた文字列の出どころ（`vim.clipboard = "yank"` ではヤンクだけクリップボードに書く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Taken {
    Yank,
    /// 削除・変更・Visual モードの貼り付けで置き換えた文字列
    Delete,
}

impl Taken {
    pub(super) fn of(operator: Operator) -> Self {
        if operator == Operator::Yank {
            Self::Yank
        } else {
            Self::Delete
        }
    }
}

/// Visual モードの `p` で選択と入れ替える文字列。
/// レジスタと選択の一方だけが行単位なら、改行を足して行の区切りを合わせる。
fn put_replacement(register: Register, selected: &str, linewise_selection: bool) -> String {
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
    replacement
}

/// Visual モードの `p` と `P` の違い（Vim と同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PutOver {
    /// `p`: 置き換えた文字列をレジスタに入れる。矩形の上に行を貼るなら、矩形の下へ
    Swap,
    /// `P`: レジスタを変えない（同じものを続けて別の所に貼れる）。矩形の上に行を貼るなら、矩形の上へ
    Keep,
}

impl PutOver {
    pub(super) fn of(key: char) -> Self {
        if key == 'P' { Self::Keep } else { Self::Swap }
    }
}

/// Visual モードの `p` で選択から消した文字列を入れるレジスタ（行単位なら末尾を改行にそろえる）
fn replaced_register(selected: String, linewise_selection: bool) -> Register {
    if linewise_selection {
        let text = if selected.ends_with('\n') {
            selected
        } else {
            format!("{selected}\n")
        };
        Register {
            text,
            kind: RegisterKind::Linewise,
        }
    } else {
        Register {
            text: selected,
            kind: RegisterKind::Charwise,
        }
    }
}

impl<T: TextSource + ?Sized> Step<'_, '_, T> {
    /// ヤンク・削除した文字列をレジスタに入れる。設定に合わせて OS のクリップボードにも書いてもらう
    /// （ほかのアプリや `Cmd-V` で貼れるように）
    /// `from` は写したテキストの範囲（[`Command::CopyToClipboard`] に付ける）
    pub(super) fn store_register(
        &mut self,
        register: Register,
        taken: Taken,
        from: Vec<Range<usize>>,
    ) {
        self.store_register_to(self.register, register, taken, from);
    }

    /// [`Self::store_register`] と同じだが、書くレジスタを `name` にする（Visual の `p` で置き換えた文字列は、
    /// `"a` で貼っても名前のないレジスタへ。Vim と同じ）
    pub(super) fn store_register_to(
        &mut self,
        name: Option<RegisterName>,
        register: Register,
        taken: Taken,
        from: Vec<Range<usize>>,
    ) {
        if let Some(RegisterName::Unsupported(key)) = name {
            self.notify(Notice::InvalidRegister(key));
        }
        let sync = match self.vim.settings.clipboard {
            ClipboardSync::Always => true,
            ClipboardSync::Yank => taken == Taken::Yank,
            ClipboardSync::Never => false,
        };
        let copied = self
            .vim
            .memory
            .registers
            .write(name, register, taken == Taken::Yank, sync);
        if let Some(copied) = copied {
            self.out.push(Command::CopyToClipboard {
                text: copied.text,
                from,
            });
        }
    }

    /// 貼るレジスタの中身（`"a` などの前置きで選んだもの）。空なら Vim と同じく E353 を知らせて `None`
    /// （`"_` は何も貼らず、知らせもしない。zz が持たないレジスタは E354）
    pub(super) fn register_to_put(&mut self) -> Option<Register> {
        let name = self.register;
        match self.vim.memory.registers.get(name) {
            Some(register) if !register.text.is_empty() => Some(register.clone()),
            _ if name == Some(RegisterName::BlackHole) => None,
            _ if let Some(RegisterName::Unsupported(key)) = name => {
                self.notify(Notice::InvalidRegister(key));
                None
            }
            _ => {
                let key = name.map_or('"', RegisterName::key);
                self.notify(Notice::NothingInRegister(key.to_ascii_lowercase()));
                None
            }
        }
    }

    /// 文字単位でヤンク・削除した `range` の文字列をレジスタに入れる
    pub(super) fn store_charwise(&mut self, range: Range<usize>, taken: Taken) {
        let register = Register {
            text: self.text.substring(range.clone()),
            kind: RegisterKind::Charwise,
        };
        self.store_register(register, taken, vec![range]);
    }

    /// `first` 行の先頭から `last` 行の改行（最後の行なら行末）まで
    pub(super) fn lines_span(&self, first: usize, last: usize) -> Range<usize> {
        self.text.line_range_with_newline(first).start..self.text.line_range_with_newline(last).end
    }

    /// `first` 行から `last` 行までを行単位のレジスタにする（最終行に改行がなくても末尾を改行にする）
    pub(super) fn linewise_register(&self, first: usize, last: usize) -> Register {
        let mut text = self.text.substring(self.lines_span(first, last));
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Register {
            text,
            kind: RegisterKind::Linewise,
        }
    }

    /// Shell が読んだクリップボードの中身。最後に知っている中身と違えば、ほかでコピーされたものなので、
    /// `p` で貼れるようレジスタに入れる
    pub(super) fn clipboard_read(&mut self, text: &str) {
        let sync = self.vim.settings.clipboard != ClipboardSync::Never;
        self.vim.memory.registers.clipboard_read(text, sync);
    }

    /// `p`（`after`）`P`: レジスタの内容を回数分貼る。行単位なら行の下 / 上に貼る
    pub(super) fn put(&mut self, after: bool, count: usize) {
        let Some(register) = self.register_to_put() else {
            return;
        };
        if register.kind == RegisterKind::Blockwise {
            self.put_block(&register.text, after, count);
            return;
        }
        let content = register.text.repeat(count);
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        if register.kind == RegisterKind::Linewise {
            // 貼った最初の行の先頭（空白以外）へ
            let (position, content, first_line) = self.lines_insertion(content, line, after);
            self.replace_and_move(position..position, content, |after| {
                after.first_non_blank(first_line)
            });
            return;
        }
        let line_range = self.text.line_range(line);
        let position = if after && !line_range.is_empty() {
            self.text.next(cursor)
        } else {
            cursor
        };
        let end = position + content.len();
        // 複数行なら貼った先頭の文字へ、1 行なら貼った最後の文字へ（Vim と同じ）
        let multiline = content.contains('\n');
        self.replace_and_move(position..position, content, |after| {
            if multiline {
                after.clamp_normal(position)
            } else {
                after.previous(end)
            }
        });
    }

    /// 行単位の内容を `line` 行の下（`below`）か上に貼るときの、入れる位置・入れる文字列・貼った最初の行。
    /// 最終行（改行なし）の下なら、末尾の改行を前に回す
    pub(super) fn lines_insertion(
        &self,
        content: String,
        line: usize,
        below: bool,
    ) -> (usize, String, usize) {
        let range = self.text.line_range_with_newline(line);
        if !below {
            (range.start, content, line)
        } else if range.end > self.text.line_range(line).end {
            (range.end, content, line + 1)
        } else {
            let mut content = content;
            content.pop();
            (range.end, format!("\n{content}"), line + 1)
        }
    }

    /// Visual モードの `p` `P`: 選択範囲をレジスタの内容で置き換える。`p` なら消した文字列をレジスタに入れる
    pub(super) fn put_over_visual(&mut self, visual: Visual, put: PutOver) {
        let Some(register) = self.register_to_put() else {
            return;
        };
        let range = self.visual_selection(visual);
        let selected = self.text.substring(range.clone());
        let linewise_selection = visual.kind == VisualKind::Line;
        let linewise_register = register.kind == RegisterKind::Linewise;
        let multiline = register.text.contains('\n');
        let replacement = put_replacement(register, &selected, linewise_selection);
        self.vim.mode = Mode::Normal;
        if put == PutOver::Swap {
            self.store_register_to(
                None,
                replaced_register(selected, linewise_selection),
                Taken::Delete,
                vec![range.clone()],
            );
        }
        let start = range.start;
        let end = start + replacement.len();
        self.replace_and_move(range, replacement, |after| {
            if linewise_register || linewise_selection {
                // 行として貼ったら、貼った最初の行の先頭（空白以外）へ
                let offset = start + usize::from(!linewise_selection);
                after.first_non_blank(after.line(offset.min(after.len())))
            } else if multiline {
                after.clamp_normal(start)
            } else {
                after.clamp_normal(after.previous(end))
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn register(text: &str, kind: RegisterKind) -> Register {
        Register {
            text: text.to_string(),
            kind,
        }
    }

    #[test]
    fn text_copied_elsewhere_is_linewise_when_it_ends_with_a_newline() {
        assert_eq!(
            Register::from_clipboard("a\nb\n"),
            register("a\nb\n", RegisterKind::Linewise)
        );
        assert_eq!(
            Register::from_clipboard("a\nb"),
            register("a\nb", RegisterKind::Charwise)
        );
    }

    #[test]
    fn putting_lines_over_characters_puts_them_on_their_own_lines() {
        let lines = register("x\n", RegisterKind::Linewise);
        assert_eq!(put_replacement(lines.clone(), "bc", false), "\nx\n");
        // 選んだ文字が改行で終わっていても同じ
        assert_eq!(put_replacement(lines, "c\n", false), "\nx\n");
    }

    #[test]
    fn putting_characters_over_lines_ends_them_with_a_newline_unless_on_the_last_line() {
        let chars = register("x", RegisterKind::Charwise);
        assert_eq!(put_replacement(chars.clone(), "a\n", true), "x\n");
        assert_eq!(put_replacement(chars, "a", true), "x");
        let lines = register("x\n", RegisterKind::Linewise);
        assert_eq!(put_replacement(lines, "a", true), "x");
    }

    #[test]
    fn replaced_lines_go_to_the_register_ending_with_a_newline() {
        assert_eq!(
            replaced_register("a".to_string(), true),
            register("a\n", RegisterKind::Linewise)
        );
        assert_eq!(
            replaced_register("a\n".to_string(), true),
            register("a\n", RegisterKind::Linewise)
        );
        assert_eq!(
            replaced_register("a".to_string(), false),
            register("a", RegisterKind::Charwise)
        );
    }
}
