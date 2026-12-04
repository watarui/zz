//! 行と列を足す・消す・並べ替える（メニューやコマンドパレットの [`Action`] と、Vim の `o` `O`）。

use super::sync::After;
use super::{Action, Mode, Pending, Place, Selection, Shape, Step};
use crate::sheet::{CellPos, edit};

impl Step<'_, '_> {
    /// メニューの操作を、選んでいる範囲（なければカーソルのセル）に当てる
    pub(super) fn act(&mut self, action: Action) {
        self.finish_editing();
        // 入力欄の中身を書き込むところなら、そちらを先に済ませる（置き換えは 1 回に 1 つ）
        if self.replacing() || !self.editable() {
            return;
        }
        let selection = self.grid.selection(self.sheet());
        let rect = self.target().rect;
        let cursor = self.grid.cursor;
        let (sheet, text) = (self.view.sheet, self.view.text);
        self.grid.mode = Mode::Normal;
        self.grid.pending = Pending::default();
        let row = |at: usize| {
            let lines = [edit::blank_row(sheet)];
            (
                edit::insert_rows(sheet, text, at, &lines),
                CellPos::new(at, cursor.column),
            )
        };
        let column = |at: usize| {
            (
                edit::insert_column(sheet, text, at),
                CellPos::new(cursor.row, at),
            )
        };
        let (replacement, pos) = match action {
            Action::InsertRowAbove => row(rect.top()),
            Action::InsertRowBelow => row(rect.bottom() + 1),
            Action::DeleteRows => {
                let rows = self.visible(rect.rows());
                let after = After::Near(CellPos::new(rect.top(), cursor.column));
                self.replace(edit::delete_rows(sheet, text, &rows), after);
                return;
            }
            Action::InsertColumnLeft => column(rect.left()),
            Action::InsertColumnRight => column(rect.right() + 1),
            Action::DeleteColumns => (
                edit::delete_columns(sheet, text, &rect.columns()),
                CellPos::new(cursor.row, rect.left()),
            ),
            Action::Sort(sort) => {
                let rows = match selection {
                    Some(Selection {
                        rect,
                        shape: Shape::Rows,
                    }) => rect.rows(),
                    _ => self.view.header_rows..sheet.row_count(),
                };
                (
                    edit::sort_rows(sheet, text, rows, cursor.column, sort),
                    cursor,
                )
            }
        };
        self.replace(replacement, After::Cursor(pos));
    }

    /// `o` `O`: 空の行を入れて、その先頭のセルを書き始める
    pub(super) fn open_row(&mut self, place: Place, count: Option<usize>) {
        if !self.editable() {
            return;
        }
        let at = place.row(self.grid.cursor.row);
        let lines = vec![edit::blank_row(self.sheet()); count.unwrap_or(1)];
        let replacement = edit::insert_rows(self.sheet(), self.view.text, at, &lines);
        self.replace(replacement, After::Edit(CellPos::new(at, 0)));
    }
}
