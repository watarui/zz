//! Vim を切っているときの Markdown のリスト: 主のカーソルの行がリストの項目なら、Enter で次の項目の記号を足し
//! （記号だけの項目では浅くするか終え）、Tab・Shift-Tab で字下げを変える。置き換えは Vim の Insert モードと同じ
//! [`Lists::key_edit`]（言語が Markdown のときだけ。Vim の設定の `lists`）。

use super::{Editing, HeadlessEditor, Taken};
use crate::key::{Key, Modifier};
use crate::text::{Edit, Selections};
use crate::transform::lists::{Around, Lists};
use crate::vim::text::VimText;

impl HeadlessEditor {
    /// Vim を切っているときの Enter・Tab・Shift-Tab: 主のカーソルの行がリストの項目なら、置き換えを元に戻す 1 回分の
    /// 編集として当て、カーソルを 1 つにして置き換えたあとの所へ置く（ほかのカーソルは消える。文書の画面と同じ）。
    /// 止めていれば [`Taken::Blocked`]。ほかのキー・項目でない行・選択がある・言語がリストを続けない・柵で囲んだ
    /// コードブロックの中なら `None`（エディタの打鍵に任せる）
    pub(super) fn list_key(&mut self, key: Key, modifier: Modifier) -> Option<Taken> {
        let lists = self.vim.settings.lists;
        let list_key = matches!(
            (key, modifier),
            (Key::Enter, Modifier::None) | (Key::Tab, Modifier::None | Modifier::Shift)
        );
        if !list_key || matches!(lists, Lists::Off) {
            return None;
        }
        let selection = self.selection();
        if !selection.is_empty() {
            return None;
        }
        let width = self.vim.settings.shift_width;
        let (replaced, inserted, cursor) = {
            let text = VimText::new(self.buffer.text());
            let number = text.line(selection.start);
            let start = text.line_range(number).start;
            let line = text.line_text(number);
            let lists = lists.at(&line, (0..number).rev().map(|above| text.line_text(above)));
            // 上と下の行（近い順）は、字下げの行き先と続ける番号を決める項目を探すのに使う
            let around = Around {
                above: (0..number).rev().map(|above| text.line_text(above)),
                below: (number + 1..=text.raw_last_line()).map(|below| text.line_text(below)),
            };
            let edit =
                lists.key_edit(key, modifier, &line, selection.start - start, around, width)?;
            let replaced = start + edit.range.start..start + edit.range.end;
            (replaced, edit.text, start + edit.cursor)
        };
        if self.editing == Editing::Blocked {
            return Some(Taken::Blocked);
        }
        self.settle_form();
        self.buffer.seal();
        // 範囲はカーソルの行の中なので、外れることはない（外れたら何も変えない）
        let _ = self.buffer.edit(
            vec![Edit::new(replaced, inserted)],
            &Selections::cursor(cursor),
        );
        self.buffer.seal();
        Some(Taken::Editor)
    }
}
