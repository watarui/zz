//! 表表示のキー・マウス・クリップボードの操作を、状態機械の出来事（`GridEvent`）に直す。

use gpui_kit::{Context, Focusable as _, KeystrokeEvent, MouseDownEvent, Window};
use zz_core::app::grid::{Event as GridEvent, Shape};
use zz_core::key::{KeyInput, Modifier};
use zz_core::sheet::CellPos;

use super::DocumentView;
use crate::document_view::key_input::key_input;

/// マウスのボタンを押したまま動かして選んでいるもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drag {
    Cells,
    Rows,
}

/// コピー・ペーストなどのアクション（表表示のときは表に回す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::document_view) enum Clip {
    Copy,
    Cut,
    Paste,
    SelectAll,
}

/// 共通のキー（`key_input`）のうち、表に渡すもの。アプリのショートカット（Cmd 付き）は渡さない
fn table_key(input: KeyInput) -> Option<KeyInput> {
    (input.modifier != Modifier::Platform).then_some(input)
}

/// キーを押したときにフォーカスのある場所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyFocus {
    /// 表（フォーカスの置き場所か `DataTable`）
    Table,
    /// セルの入力欄（`composing`: 日本語の変換中）
    CellEditor { composing: bool },
    /// 検索バーなど、ほかの入力欄
    Elsewhere,
}

impl KeyFocus {
    /// キーを横取りして表の状態機械に渡すか。ほかの入力欄にフォーカスがあるとき・日本語の変換中は渡さない
    fn takes_keys(self) -> bool {
        match self {
            Self::Table => true,
            Self::CellEditor { composing } => !composing,
            Self::Elsewhere => false,
        }
    }
}

impl DocumentView {
    /// 表表示のときのキー。処理した（コンポーネントに渡さない）なら true
    pub(in crate::document_view) fn grid_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table() else {
            return false;
        };
        let editor = pane.editor.read(cx);
        let focus = if editor.focus_handle(cx).is_focused(window) {
            KeyFocus::CellEditor {
                composing: editor.is_composing(),
            }
        } else if self.focus.holder.is_focused(window)
            || pane.table.read(cx).focus_handle(cx).is_focused(window)
        {
            KeyFocus::Table
        } else {
            KeyFocus::Elsewhere
        };
        if !focus.takes_keys() {
            return false;
        }
        let Some(input) = key_input(&event.keystroke, self.vim.now()).and_then(table_key) else {
            return false;
        };
        self.clear_message();
        self.table_event(GridEvent::Key(input), window, cx)
    }

    /// コピー・ペーストなどを表に回す。表表示でなければ false（エディタに回してもらう）
    pub(in crate::document_view) fn grid_clipboard(
        &mut self,
        clip: Clip,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.body.table().is_none() {
            return false;
        }
        match clip {
            Clip::Copy => self.table_event(GridEvent::Copy, window, cx),
            Clip::Cut => self.table_event(GridEvent::Cut, window, cx),
            Clip::SelectAll => self.table_event(GridEvent::SelectAll, window, cx),
            Clip::Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                self.table_event(GridEvent::Paste(&text), window, cx)
            }
        };
        true
    }

    /// セルを押した
    pub(super) fn grid_pressed(
        &mut self,
        pos: CellPos,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pane) = self.body.table_mut() {
            pane.drag = Some(Drag::Cells);
        }
        self.clear_message();
        let pressed = if event.click_count >= 2 {
            GridEvent::DoubleClicked(pos)
        } else {
            GridEvent::Pressed {
                pos,
                extend: event.modifiers.shift,
            }
        };
        self.table_event(pressed, window, cx);
        self.sync_focus(window, cx);
    }

    /// 行番号・列の見出しを押した
    pub(super) fn grid_header_pressed(
        &mut self,
        shape: Shape,
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let extend = event.modifiers.shift;
        let (pressed, drag) = match shape {
            Shape::Rows => (
                GridEvent::RowPressed { row: index, extend },
                Some(Drag::Rows),
            ),
            _ => (
                GridEvent::ColumnPressed {
                    column: index,
                    extend,
                },
                None,
            ),
        };
        if let Some(pane) = self.body.table_mut() {
            pane.drag = drag;
        }
        self.clear_message();
        self.table_event(pressed, window, cx);
        self.sync_focus(window, cx);
    }

    /// ボタンを押したまま、セル（か行番号）の上へ動かした
    pub(super) fn grid_dragged(
        &mut self,
        pos: CellPos,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table() else {
            return;
        };
        let cursor = pane.grid.cursor();
        // マウスが動くたびに来るので、同じセル・同じ行の上では何もしない
        let dragged = match pane.drag {
            Some(Drag::Cells) if pos != cursor => GridEvent::Dragged(pos),
            Some(Drag::Rows) if pos.row != cursor.row => GridEvent::RowDragged(pos.row),
            _ => return,
        };
        self.table_event(dragged, window, cx);
    }

    /// マウスのボタンを離した
    pub(in crate::document_view) fn grid_released(&mut self) {
        if let Some(pane) = self.body.table_mut() {
            pane.drag = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;
    use zz_core::key::{Key, Millis};

    use super::*;

    /// 表に渡るキー
    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0))
            .and_then(table_key)
            .map(|input| (input.key, input.modifier))
    }

    #[test]
    fn non_character_keys_pass_shift() {
        assert_eq!(input("tab"), Some((Key::Tab, Modifier::None)));
        assert_eq!(input("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(input("ctrl-tab"), None);
        assert_eq!(input("ctrl-shift-tab"), None);
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::Shift)));
        assert_eq!(input("shift-right"), Some((Key::Right, Modifier::Shift)));
        assert_eq!(input("f2"), Some((Key::F2, Modifier::None)));
        assert_eq!(input("pagedown"), Some((Key::PageDown, Modifier::None)));
    }

    #[test]
    fn ctrl_with_char_passes_unmodified_char() {
        assert_eq!(input("ctrl-d"), Some((Key::Char('d'), Modifier::Control)));
        assert_eq!(input("ctrl-["), Some((Key::Char('['), Modifier::Control)));
    }

    #[test]
    fn keys_go_to_table_unless_typing_elsewhere_or_composing() {
        assert!(KeyFocus::Table.takes_keys());
        assert!(KeyFocus::CellEditor { composing: false }.takes_keys());
        assert!(!KeyFocus::CellEditor { composing: true }.takes_keys());
        assert!(!KeyFocus::Elsewhere.takes_keys());
    }

    #[test]
    fn app_shortcuts_are_not_passed() {
        assert_eq!(input("cmd-c"), None);
        assert_eq!(input("alt-x"), None);
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
    }

    /// Ctrl-Shift-文字はアプリのショートカット（Linux の Ctrl-Shift-F の絞り込みなど）。Ctrl-文字は表に渡す
    #[test]
    fn ctrl_shift_letters_are_left_to_app_shortcuts() {
        assert_eq!(input("ctrl-shift-f"), None);
        assert_eq!(input("ctrl-shift-p"), None);
        assert_eq!(input("ctrl-f"), Some((Key::Char('f'), Modifier::Control)));
    }
}
