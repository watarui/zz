//! Vim を切っているときの打鍵: 打った文字がそのまま入る、ふつうのエディタ。
//!
//! 矢印・消すキーなどは、OS の編集のキー（[`EditingKey`]）として当てる。言語が Markdown なら、項目の行の Enter・Tab・
//! Shift-Tab は、Vim の打つモードと同じ決まり（[`Lists::key_edit`]）で項目を続け、字下げを変える。

use super::{Editing, EditingKey, Editor, Keys, Taken, edit_each};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::next::state::Settings;
use crate::next::text::VimText;
use crate::text::{Edit, Selections};
use crate::transform::lists::{Around, Lists};

/// Vim を切っているときの状態
pub struct Plain {
    pub(super) settings: Settings,
    /// 上下に動くときに保つ見た目の列（上下に続けて動く間だけ）
    pub(super) column: Option<usize>,
}

impl Plain {
    pub(super) const fn new(settings: Settings) -> Self {
        Self {
            settings,
            column: None,
        }
    }
}

impl Editor {
    /// Vim を切っているときのキー。文字・Tab（字下げの幅の空白）はどの選択にも入れ、ほかは OS の編集のキーとして当てる
    pub(super) fn press_plain(&mut self, input: KeyInput, editing: Option<EditingKey>) -> Taken {
        if let Some(taken) = self.list_key(input.key, input.modifier) {
            return taken;
        }
        let inserted = match (input.key, input.modifier) {
            (Key::Char(ch), Modifier::None) => ch.to_string(),
            // 選択があるときの Tab は、使わない
            (Key::Tab, Modifier::None) if self.no_selection() => {
                " ".repeat(self.keys.settings().shift_width.get())
            }
            _ => {
                let mut requests = Vec::new();
                return editing.map_or(Taken::Nobody, |editing| {
                    self.apply_editing_key(editing, Millis::default(), &mut requests)
                });
            }
        };
        if self.editing == Editing::Blocked {
            return Taken::Blocked;
        }
        self.edit(|buffer| {
            edit_each(buffer, |_, selection| {
                Edit::new(selection.range(), inserted.as_str())
            })
        });
        Taken::Editor
    }

    /// どの選択も空か
    fn no_selection(&self) -> bool {
        let selections = self.buffer.selections().as_slice();
        selections.iter().all(|selection| selection.is_empty())
    }

    /// 主のカーソルの行がリストの項目なら、Enter・Tab・Shift-Tab の置き換えを 1 段として当て、カーソルを 1 つにする。
    /// ほかのキー・項目でない行・選択がある・言語がリストを続けないなら `None`
    fn list_key(&mut self, key: Key, modifier: Modifier) -> Option<Taken> {
        let Keys::Plain(Plain { settings, .. }) = &self.keys else {
            return None;
        };
        let list_key = matches!(
            (key, modifier),
            (Key::Enter, Modifier::None) | (Key::Tab, Modifier::None | Modifier::Shift)
        );
        let selection = self.buffer.selections().primary();
        if !list_key || settings.lists == Lists::Off || !selection.is_empty() {
            return None;
        }
        let text = VimText::new(self.buffer.text());
        let line = text.line_of(selection.head());
        let start = text.line_range(line).start;
        let content = text.line_text(line);
        let above = || (0..line).rev().map(|above| text.line_text(above));
        let around = Around {
            above: above(),
            below: (line + 1..=text.last_line()).map(|below| text.line_text(below)),
        };
        let edit = settings.lists.at(&content, above()).key_edit(
            key,
            modifier,
            &content,
            selection.head() - start,
            around,
            settings.shift_width,
        )?;
        if self.editing == Editing::Blocked {
            return Some(Taken::Blocked);
        }
        let replaced = start + edit.range.start..start + edit.range.end;
        let after = Selections::cursor(start + edit.cursor);
        self.edit_alone(|buffer| super::edit_one(buffer, Edit::new(replaced, edit.text), &after));
        Some(Taken::Editor)
    }
}
