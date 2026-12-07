//! 表表示のキーを受けるかの判断と、表の中で起きたこと（マウス・自分の入力欄。[`Ui`]）・クリップボードの操作を、
//! 状態機械の出来事（`TableEvent`）に直す。

use gpui_kit::{App, Context, Focusable as _, Pixels, Point, Window};
use zz_core::app::table::{Shape, TableEvent};
use zz_core::key::{KeyInput, Modifier};
use zz_core::sheet::CellPos;

use super::menus::MenuTarget;
use super::{Outcome, TablePane, TablePaneEffect};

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

/// 表の中で起きたこと（セル・見出しのマウス、絞り込み・並べ替えの入力欄、セルの入力欄）
#[derive(Debug, Clone, Copy)]
pub(super) enum Ui {
    /// セルを押した（`double`: ダブルクリック、`extend`: Shift を押したまま）
    Pressed {
        pos: CellPos,
        double: bool,
        extend: bool,
    },
    /// 行番号（`Shape::Rows`）・列の見出しを押した
    NumberPressed {
        shape: Shape,
        index: usize,
        extend: bool,
    },
    /// 左上の角を押した（すべてを選ぶ）
    CornerPressed,
    /// ボタンを押したまま、セル（か行番号）の上へ動かした
    Dragged(CellPos),
    /// 右クリックした（場所と、メニューを出す位置）
    RightClicked(MenuTarget, Point<Pixels>),
    /// マウスのボタンを離した
    Released,
    /// 絞り込みの入力欄の中身が変わった
    FilterChanged,
    /// 絞り込みの入力欄で Enter
    FilterEntered,
    /// 並べ替えの入力欄の中身が変わった
    SortChanged,
    /// 並べ替えの入力欄で Enter
    SortEntered,
    /// セルの入力欄からフォーカスが外れた
    CellEditorBlurred,
}

/// 共通のキー（`key_input`）のうち、表に渡すもの。アプリのショートカット（Cmd 付き）は渡さない
pub(super) fn table_key(input: KeyInput) -> Option<KeyInput> {
    (input.modifier != Modifier::Primary).then_some(input)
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

impl TablePane {
    /// キーを横取りして表の状態機械に渡すか（`on_holder`: フォーカスがタブの画面の置き場所にあるか）
    pub(super) fn takes_keys(&self, on_holder: bool, window: &Window, cx: &App) -> bool {
        let editor = self.cell_editor.read(cx);
        let focus = if editor.focus_handle(cx).is_focused(window) {
            KeyFocus::CellEditor {
                composing: editor.is_composing(),
            }
        } else if on_holder || self.data_table.read(cx).focus_handle(cx).is_focused(window) {
            KeyFocus::Table
        } else {
            KeyFocus::Elsewhere
        };
        focus.takes_keys()
    }

    /// 表の入力欄（セル・絞り込み・並べ替え）のどれかが、フォーカスを持って変換中か（日本語入力などで確定前の文字がある）
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        let editor = self.cell_editor.read(cx);
        (editor.is_composing() && editor.focus_handle(cx).is_focused(window))
            || self.filter.is_composing(window, cx)
            || self.sort.is_composing(window, cx)
    }

    /// 表の中で始まったこと（マウス・自分の入力欄）を当てて、タブの画面に頼むことを知らせる（[`Self::ui`]）
    pub(super) fn report_ui(&mut self, ui: Ui, window: &mut Window, cx: &mut Context<Self>) {
        let outcome = self.ui(ui, window, cx);
        Self::report(outcome, cx);
    }

    /// 表の中で起きたことを状態機械に渡し、タブの画面に頼むことを返す
    pub(super) fn ui(&mut self, ui: Ui, window: &mut Window, cx: &mut App) -> Outcome {
        match ui {
            Ui::Pressed {
                pos,
                double,
                extend,
            } => {
                let pressed = if double {
                    TableEvent::DoubleClicked(pos)
                } else {
                    TableEvent::Pressed { pos, extend }
                };
                self.pressed(Some(Drag::Cells), pressed, window, cx)
            }
            Ui::NumberPressed {
                shape,
                index,
                extend,
            } => {
                let (pressed, drag) = match shape {
                    Shape::Rows => (
                        TableEvent::RowPressed { row: index, extend },
                        Some(Drag::Rows),
                    ),
                    _ => (
                        TableEvent::ColumnPressed {
                            column: index,
                            extend,
                        },
                        None,
                    ),
                };
                self.pressed(drag, pressed, window, cx)
            }
            Ui::CornerPressed => {
                let mut outcome = self.handled(TableEvent::SelectAll, window, cx);
                outcome.push(TablePaneEffect::Refocus);
                outcome
            }
            Ui::Dragged(pos) => self.dragged(pos, window, cx),
            Ui::RightClicked(target, position) => self.right_clicked(target, position, window, cx),
            Ui::Released => {
                self.drag = None;
                Outcome::default()
            }
            Ui::FilterChanged => self.filter_changed(window, cx),
            Ui::FilterEntered => self.filter_entered(),
            Ui::SortChanged => self.sort_changed(cx),
            Ui::SortEntered => self.sort_entered(window, cx),
            Ui::CellEditorBlurred => self.handled(TableEvent::CellEditorBlurred, window, cx),
        }
    }

    /// セル・行番号・列の見出しを押した: 知らせを消し、選んで、フォーカスを置き直す
    fn pressed(
        &mut self,
        drag: Option<Drag>,
        pressed: TableEvent<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Outcome {
        self.drag = drag;
        let mut outcome = Outcome::from(TablePaneEffect::ClearMessage);
        outcome.extend(self.handled(pressed, window, cx));
        outcome.push(TablePaneEffect::Refocus);
        outcome
    }

    /// ボタンを押したまま、セル（か行番号）の上へ動かした
    fn dragged(&mut self, pos: CellPos, window: &mut Window, cx: &mut App) -> Outcome {
        let cursor = self.table.cursor();
        // マウスが動くたびに来るので、同じセル・同じ行の上では何もしない
        let dragged = match self.drag {
            Some(Drag::Cells) if pos != cursor => TableEvent::Dragged(pos),
            Some(Drag::Rows) if pos.row != cursor.row => TableEvent::RowDragged(pos.row),
            _ => return Outcome::default(),
        };
        self.handled(dragged, window, cx)
    }

    /// コピー・ペーストなど（貼り付けるテキストは、表がクリップボードから読む）
    pub(super) fn clip(&mut self, clip: Clip, window: &mut Window, cx: &mut App) -> Outcome {
        match clip {
            Clip::Copy => self.handled(TableEvent::Copy, window, cx),
            Clip::Cut => self.handled(TableEvent::Cut, window, cx),
            Clip::SelectAll => self.handled(TableEvent::SelectAll, window, cx),
            Clip::Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                self.handled(TableEvent::Paste(&text), window, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;
    use zz_core::key::{Key, Millis};

    use super::*;
    use crate::document_view::key_input::key_input;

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
