//! レジスタ・OS のクリップボード・貼り付け（`p` `P`、Visual モードの `p` `P`）
//!
//! どのレジスタに書くか・どこから読むかは、`"a` などの前置き（[`Step::register`]）で決まる。書き分けの規則は
//! [`crate::vim::state::Registers::write`]。矩形でヤンクしたものの貼り付けと、矩形選択の上への貼り付けは `block.rs`。

use std::ops::Range;

use crate::text::TextSource;
use crate::text::history::SavedLines;
use crate::vim::effect::{Notice, VimEffect};
use crate::vim::keymap::PutSide;
use crate::vim::state::{
    Mode, Operator, Register, RegisterKind, RegisterName, Removal, Taken, Visual, VisualKind,
};
use crate::vim::text::VimText;

use super::Step;

/// Visual モードの `p` で入れ替える選択の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectedLines {
    /// 文字単位か矩形
    Characters,
    /// 行単位
    Lines,
    /// 行単位で、終わりの空の行（行として数えているもの）まで選んだ（その行には改行がないので、改行のない
    /// 最後の行と同じ）
    ThroughTrailingLine,
}

impl SelectedLines {
    fn linewise(self) -> bool {
        self != Self::Characters
    }
}

/// Visual モードの `p` で選択と入れ替える文字列。
/// レジスタと選択の一方だけが行単位なら、改行を足して行の区切りを合わせる
fn put_replacement(register: Register, selected: &str, lines: SelectedLines) -> String {
    let linewise_selection = lines.linewise();
    let through_trailing_line = lines == SelectedLines::ThroughTrailingLine;
    let linewise_register = register.kind == RegisterKind::Linewise;
    let mut replacement = register.text;
    if linewise_register && !linewise_selection {
        replacement.insert(0, '\n');
    } else if !linewise_register && linewise_selection {
        replacement.push('\n');
    }
    // 最終行（改行なし）を選んでいたら、末尾の改行は足さない
    if (!selected.ends_with('\n') || through_trailing_line)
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
    /// `p` `gp` `gP`: 置き換えた文字列をレジスタに入れる
    Swap,
    /// `P`: レジスタを変えない（同じものを続けて別の所に貼れる）
    Keep,
}

impl PutOver {
    /// Visual の `P` だけはレジスタを変えず、ほかは入れ替える（`gP` も入れ替える。Neovim と同じ）
    pub(super) fn of(side: PutSide, put_cursor: PutCursor) -> Self {
        if side == PutSide::Before && put_cursor == PutCursor::On {
            Self::Keep
        } else {
            Self::Swap
        }
    }
}

/// 貼ったあとのカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PutCursor {
    /// `p` `P`: 貼ったものの上（1 行の文字列なら最後の文字、複数行なら先頭の文字、行なら最初の行の最初の
    /// 空白でない文字、矩形なら左上）
    On,
    /// `gp` `gP`: 貼ったものの後ろ（行なら次の行の頭。次の行がなければ最後の行の頭。矩形なら最後の行の、
    /// 貼ったものの後ろ。どれも、後ろが行末なら最後の文字。Neovim の `PUT_CURSEND`）
    Past,
}

/// 行を貼ったあと、`gp` `gP` でカーソルを置く行: 貼った最後の行の次の行（`next`）。なければ最後の行
/// （`ended_with_newline` は貼る前のテキストが改行で終わっていたか。[`VimText::last_line_for_cursor`]）
pub(super) fn line_after_put<T: TextSource + ?Sized>(
    after: &VimText<'_, T>,
    next: usize,
    ended_with_newline: bool,
) -> usize {
    let line = next.min(after.last_line_for_cursor(ended_with_newline));
    after.line_range(line).start
}

/// Visual モードの `p` で選択から消した文字列を入れるレジスタ（行単位なら末尾を改行にそろえる。行として数えている
/// 終わりの空の行まで選んでいたら（[`SelectedLines::ThroughTrailingLine`]）、その行の改行も足す。Neovim と同じく、
/// どの行も改行で終わる）
fn replaced_register(selected: String, lines: SelectedLines) -> Register {
    if lines.linewise() {
        let text = if selected.ends_with('\n') && lines != SelectedLines::ThroughTrailingLine {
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
    /// `from` は写したテキストの範囲（[`VimEffect::CopyToClipboard`] に付ける）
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
        // 読むだけのレジスタには書かない（オペレータは書く前に断る。`read_only.rs`）
        if let Some(RegisterName::ReadOnly(_)) = name {
            self.vim.failed = true;
            return;
        }
        let sync = self.vim.settings.clipboard;
        let copied = self.vim.memory.registers.write(name, register, taken, sync);
        if let Some(copied) = copied {
            self.out.push(VimEffect::CopyToClipboard {
                text: copied.text.into(),
                from,
            });
        }
    }

    /// 貼るレジスタの中身（`"a` などの前置きで選んだもの）。空なら Vim と同じく E353 を知らせて `None`
    /// （`"_` は何も貼らず、知らせもしない。zz が持たないレジスタは E354。読むだけのレジスタは
    /// [`Self::read_only_register`]）
    pub(super) fn register_to_put(&mut self) -> Option<Register> {
        let name = self.register;
        if let Some(RegisterName::ReadOnly(key)) = name {
            return self.read_only_register(key);
        }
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

    /// `operator` でヤンク・削除した文字列の出どころ（`lines` は行単位か行をまたいだか。[`Removal`]）
    pub(super) fn taken(&self, operator: Operator, lines: bool) -> Taken {
        if operator == Operator::Yank {
            Taken::Yank
        } else if lines {
            Taken::Delete(Removal::LINES)
        } else {
            Taken::Delete(Removal::in_line(self.register_one))
        }
    }

    /// 文字単位で `operator` を当てた（ヤンク・削除した）`range` の文字列をレジスタに入れる
    pub(super) fn store_charwise(&mut self, range: Range<usize>, operator: Operator) {
        let text = self.text.substring(range.clone());
        let taken = self.taken(operator, text.contains('\n'));
        let register = Register {
            text,
            kind: RegisterKind::Charwise,
        };
        self.store_register(register, taken, vec![range]);
    }

    /// `first` 行の先頭から `last` 行の改行（最後の行なら行末）まで
    pub(super) fn lines_span(&self, first: usize, last: usize) -> Range<usize> {
        self.text.line_range_with_newline(first).start..self.text.line_range_with_newline(last).end
    }

    /// `first` 行から `last` 行までを行単位のレジスタにする（最終行に改行がなくても末尾を改行にする。行として
    /// 数えている終わりの空の行まで取ったら、その行の改行も足す。Neovim と同じく、どの行も改行で終わる）
    pub(super) fn linewise_register(&self, first: usize, last: usize) -> Register {
        let mut text = self.text.substring(self.lines_span(first, last));
        let through_trailing_line =
            last == self.text.raw_last_line() && self.text.counts_trailing_line();
        if !text.ends_with('\n') || through_trailing_line {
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
        let sync = self.vim.settings.clipboard;
        self.vim.memory.registers.clipboard_read(text, sync);
    }

    /// Vim の外で Visual モードの選択を写す（[`Event::SelectionCopied`](crate::vim::Event::SelectionCopied)）:
    /// その選択を Vim のキーで写したときの文字列と種類を覚える（矩形は行ごとの文字列を改行でつなぐ。エディタ
    /// コンポーネントも選択ごとの文字列を改行でつないで書くので、届かない短い行がなければ同じ文字列になる）
    pub(super) fn selection_copied(&mut self) {
        let Some(visual) = self.vim.mode.visual() else {
            return;
        };
        let register = match visual.kind {
            VisualKind::Block => {
                let ranges = self.block_ranges(visual);
                let columns = self.block_columns(visual);
                Register {
                    text: self.block_register_text(visual, columns, &ranges),
                    kind: RegisterKind::Blockwise,
                }
            }
            VisualKind::Line => Register {
                text: self.text.substring(self.visual_selection(visual)),
                kind: RegisterKind::Linewise,
            },
            VisualKind::Char => Register {
                text: self.text.substring(self.visual_selection(visual)),
                kind: RegisterKind::Charwise,
            },
        };
        self.vim.memory.registers.selection_copied(register);
    }

    /// `p`（`after`）`P`: レジスタの内容を回数分貼る。行単位なら行の下 / 上に貼る。`gp` `gP` はカーソルを
    /// 貼ったものの後ろへ（[`PutCursor`]）
    pub(super) fn put(&mut self, after: bool, count: usize, put_cursor: PutCursor) {
        let Some(register) = self.register_to_put() else {
            return;
        };
        let cursor = self.cursor();
        let line = self.text.line(cursor);
        self.save_line_for_put(register.kind, cursor);
        if register.kind == RegisterKind::Blockwise {
            self.put_block(&register.text, after, count, put_cursor);
            return;
        }
        let content = register.text.repeat(count);
        if register.kind == RegisterKind::Linewise {
            let lines = content.matches('\n').count();
            let ended_with_newline = self.text.ends_with_newline();
            let (position, content, first_line) = self.lines_insertion(content, line, after);
            self.replace_and_move(position..position, content, |after| match put_cursor {
                // 貼った最初の行の先頭（空白以外）へ
                PutCursor::On => after.first_non_blank(first_line),
                PutCursor::Past => line_after_put(after, first_line + lines, ended_with_newline),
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
        self.replace_and_move(position..position, content, |after| match put_cursor {
            PutCursor::On if multiline => after.clamp_normal(position),
            PutCursor::On => after.previous(end),
            PutCursor::Past => after.clamp_normal(end),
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

    /// Visual モードの `p` `P`: 選択範囲をレジスタの内容で置き換える。`p` なら消した文字列をレジスタに入れる。
    /// 文字の選択に矩形のレジスタを貼るなら、選択を消してから矩形として貼る（行の選択なら行として貼る。Vim と同じ）
    pub(super) fn put_over_visual(&mut self, visual: Visual, put: PutOver, put_cursor: PutCursor) {
        let Some(register) = self.register_to_put() else {
            return;
        };
        self.put_register_over_visual(register, visual, put, put_cursor);
    }

    /// 選択範囲を `register` で置き換える（[`Self::put_over_visual`]）
    pub(super) fn put_register_over_visual(
        &mut self,
        register: Register,
        visual: Visual,
        put: PutOver,
        put_cursor: PutCursor,
    ) {
        let range = self.visual_operand(visual);
        let selected = self.text.substring(range.clone());
        let linewise_selection = visual.kind == VisualKind::Line;
        let linewise_register = register.kind == RegisterKind::Linewise;
        let block_over_characters =
            register.kind == RegisterKind::Blockwise && visual.kind == VisualKind::Char;
        let multiline = register.text.contains('\n');
        let ended_with_newline = self.text.ends_with_newline();
        let all_lines = linewise_selection
            && self.text.line(visual.lower()) == 0
            && self.text.line(visual.upper()) == self.text.last_line();
        let lines = if !linewise_selection {
            SelectedLines::Characters
        } else if self.text.line(visual.upper()) == self.text.raw_last_line() {
            SelectedLines::ThroughTrailingLine
        } else {
            SelectedLines::Lines
        };
        self.vim.mode = Mode::Normal;
        self.save_line_for_put_over(visual, &range);
        // 文字単位で何も選んでいない（空の最後の行の上）なら、消すものがないのでレジスタは変えない（`vd` と同じ。
        // Neovim は空の行の文字単位の `d` を何もせずに終える）
        if put == PutOver::Swap && !(visual.kind == VisualKind::Char && range.is_empty()) {
            // 選択を消したものとして番号のレジスタか `"-` へ（`"a` で貼っても名前を付けずに消す。Neovim と同じ）
            let removal = Removal::of(linewise_selection, &selected, false);
            self.store_register_to(
                None,
                replaced_register(selected.clone(), lines),
                Taken::Delete(removal),
                vec![range.clone()],
            );
        }
        if block_over_characters {
            self.put_block_over_characters(range, &register.text, put_cursor);
            return;
        }
        let replacement = put_replacement(register, &selected, lines);
        let start = range.start;
        let end = start + replacement.len();
        let ends_line = replacement.ends_with('\n');
        // Neovim は選択を消すときに選択の行の全部を保存する（貼り直して変わらない行も）
        self.replace_saving_and_move(range, replacement, SavedLines::Range, |after| {
            let lines = linewise_register || linewise_selection;
            match put_cursor {
                // 行として貼ったら、貼った最初の行の先頭（空白以外）へ
                PutCursor::On if lines => {
                    let offset = start + usize::from(!linewise_selection);
                    after.first_non_blank(after.line(offset.min(after.len())))
                }
                PutCursor::On if multiline => after.clamp_normal(start),
                PutCursor::On => after.clamp_normal(after.previous(end)),
                // すべての行を選んでいたら、最後の行の行末へ（Neovim は行を消して空になったバッファに貼り、
                // 残った空の行を消して、その行にあったカーソルを最後の行の行末へ送る）
                PutCursor::Past if all_lines => {
                    let last = after.last_line_for_cursor(ended_with_newline);
                    after.clamp_normal(after.line_range(last).end)
                }
                // 行として貼ったら、貼った最後の行の次の行の頭へ（貼ったものが改行で終わらなければ、テキストの
                // 終わりまで貼っている）
                PutCursor::Past if lines => {
                    let last = after.line(end.min(after.len()));
                    let next = if ends_line { last } else { last + 1 };
                    line_after_put(after, next, ended_with_newline)
                }
                PutCursor::Past => after.clamp_normal(end),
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
        assert_eq!(
            put_replacement(lines.clone(), "bc", SelectedLines::Characters),
            "\nx\n"
        );
        // 選んだ文字が改行で終わっていても同じ
        assert_eq!(
            put_replacement(lines, "c\n", SelectedLines::Characters),
            "\nx\n"
        );
    }

    #[test]
    fn putting_characters_over_lines_ends_them_with_a_newline_unless_on_the_last_line() {
        let chars = register("x", RegisterKind::Charwise);
        assert_eq!(
            put_replacement(chars.clone(), "a\n", SelectedLines::Lines),
            "x\n"
        );
        // 終わりの空の行まで選んだら、その行には改行がない
        assert_eq!(
            put_replacement(chars.clone(), "a\n", SelectedLines::ThroughTrailingLine),
            "x"
        );
        assert_eq!(put_replacement(chars, "a", SelectedLines::Lines), "x");
        let lines = register("x\n", RegisterKind::Linewise);
        assert_eq!(put_replacement(lines, "a", SelectedLines::Lines), "x");
    }

    #[test]
    fn replaced_lines_go_to_the_register_ending_with_a_newline() {
        assert_eq!(
            replaced_register("a".to_string(), SelectedLines::ThroughTrailingLine),
            register("a\n", RegisterKind::Linewise)
        );
        assert_eq!(
            replaced_register("a\n".to_string(), SelectedLines::Lines),
            register("a\n", RegisterKind::Linewise)
        );
        // 行として数えている終わりの空の行まで
        assert_eq!(
            replaced_register("a\n".to_string(), SelectedLines::ThroughTrailingLine),
            register("a\n\n", RegisterKind::Linewise)
        );
        assert_eq!(
            replaced_register(String::new(), SelectedLines::ThroughTrailingLine),
            register("\n", RegisterKind::Linewise)
        );
        assert_eq!(
            replaced_register("a".to_string(), SelectedLines::Characters),
            register("a", RegisterKind::Charwise)
        );
    }
}
