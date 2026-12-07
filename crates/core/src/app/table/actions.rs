//! 行と列を足す・消す・並べ替える（メニューやコマンドパレットの [`TableAction`] と、Vim の `o` `O`）。

use std::ops::Range;

use super::sync::After;
use super::{Mode, Pending, Selection, Shape, Step, TableAction, TableEffect, insert_at};
use crate::sheet::edit::SortKeys;
use crate::sheet::{CellPos, Rect, edit, sort_query};
use crate::vim::keymap::PutSide;

/// メニューの操作を当てる先（選択をやめる前に読んでおく）
struct Target {
    /// 選んでいる範囲（なければカーソルのセル）
    rect: Rect,
    cursor: CellPos,
    /// 並べ替える行: 行を選んでいればその行、そうでなければ見出しを除くすべての行
    rows: Range<usize>,
}

impl Step<'_, '_> {
    /// メニューの操作を、選んでいる範囲（なければカーソルのセル）に当てる
    pub(super) fn act(&mut self, action: TableAction) {
        let Some(target) = self.begin_action() else {
            return;
        };
        let Target { rect, cursor, rows } = target;
        let (sheet, text) = (self.view.sheet, self.view.text);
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
            TableAction::InsertRowAbove => row(rect.top()),
            TableAction::InsertRowBelow => row(rect.bottom() + 1),
            TableAction::DeleteRows => {
                let rows = self.displayed_within(rect.rows());
                let after = After::Near(CellPos::new(rect.top(), cursor.column));
                self.replace(edit::delete_rows(sheet, text, &rows), after);
                return;
            }
            TableAction::InsertColumnLeft => column(rect.left()),
            TableAction::InsertColumnRight => column(rect.right() + 1),
            TableAction::DeleteColumns => (
                edit::delete_columns(sheet, text, &rect.columns()),
                CellPos::new(cursor.row, rect.left()),
            ),
            TableAction::Sort(sort) => {
                let keys = SortKeys::one(cursor.column, sort);
                (edit::sort_rows(sheet, text, rows, &keys), cursor)
            }
        };
        self.replace(replacement, After::Cursor(pos));
    }

    /// 並べ替えバーから: 鍵の並びで 1 回で並べ替え（元に戻すも 1 回）、鍵の並びを知らせる。
    /// 並べる行は [`TableAction::Sort`] と同じ
    pub(super) fn sort_by(&mut self, keys: &SortKeys) {
        let Some(target) = self.begin_action() else {
            return;
        };
        let (sheet, text) = (self.view.sheet, self.view.text);
        let replacement = edit::sort_rows(sheet, text, target.rows, keys);
        let header = self.view.header_row;
        let sorted = sort_query::describe(sheet, text, header, keys);
        self.out.push(TableEffect::NotifySorted(sorted));
        self.replace(replacement, After::Cursor(target.cursor));
    }

    /// メニューの操作を始める: 書きかけのセルを確定し、選択をやめる。当てる先を返す
    /// （書き換えられない・入力欄の中身を書き込むところなら `None`）
    fn begin_action(&mut self) -> Option<Target> {
        self.finish_editing();
        // 入力欄の中身を書き込むところなら、そちらを先に済ませる（置き換えは 1 回に 1 つ）
        if self.replacing() || !self.editable() {
            return None;
        }
        let rows = match self.table.selection(self.sheet()) {
            Some(Selection {
                rect,
                shape: Shape::Rows,
            }) => rect.rows(),
            _ => self.view.header_row.map_or(0, |row| row + 1)..self.sheet().row_count(),
        };
        let target = Target {
            rect: self.target().rect,
            cursor: self.table.cursor,
            rows,
        };
        self.table.mode = Mode::Normal;
        self.table.pending = Pending::default();
        Some(target)
    }

    /// `o` `O`: 空の行を入れて、その先頭のセルを書き始める
    pub(super) fn open_row(&mut self, side: PutSide, count: Option<usize>) {
        if !self.editable() {
            return;
        }
        let at = insert_at(side, self.table.cursor.row);
        let lines = vec![edit::blank_row(self.sheet()); count.unwrap_or(1)];
        let replacement = edit::insert_rows(self.sheet(), self.view.text, at, &lines);
        self.replace(replacement, After::Edit(CellPos::new(at, 0)));
    }
}
