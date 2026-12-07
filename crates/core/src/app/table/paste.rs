//! 値を書き込む貼り付け: `p` `P`（レジスタから）・Visual の `p`（選んだ範囲へ）・クリップボードから
//! （`clipboard.rs` が [`put`](Step::put) を呼ぶ）。

use std::iter;

use super::operator::{REPORT, Register};
use super::sync::After;
use super::{Mode, Notice, Selection, Step, insert_at};
use crate::sheet::{CellPos, Rect, edit};
use crate::transform::edit::Replacement;
use crate::vim::keymap::PutSide;

/// 値がちょうど 1 つならその値（範囲をその値で埋める）
fn single_value(values: &[Vec<String>]) -> Option<&str> {
    match values {
        [row] => match row.as_slice() {
            [value] => Some(value),
            _ => None,
        },
        _ => None,
    }
}

impl Step<'_, '_> {
    /// `p` `P`: 行なら上か下に入れ、セルならカーソルを左上にして上書きする
    pub(super) fn paste(&mut self, side: PutSide, count: Option<usize>) {
        if !self.editable() {
            return;
        }
        let cursor = self.table.cursor;
        let (sheet, text) = (self.view.sheet, self.view.text);
        match self.table.register.clone() {
            Register::Empty => {}
            Register::Rows(lines) => {
                let at = insert_at(side, cursor.row);
                let lines: Vec<String> = iter::repeat_n(lines, count.unwrap_or(1))
                    .flatten()
                    .collect();
                if lines.len() > REPORT {
                    self.notify(Notice::MoreRows(lines.len()));
                }
                let after = After::Cursor(CellPos::new(at, cursor.column));
                self.replace(edit::insert_rows(sheet, text, at, &lines), after);
            }
            Register::Cells(values) => {
                self.replace(self.written(cursor, &values), After::Cursor(cursor));
            }
        }
    }

    /// Visual の `p`: 選んでいる範囲の左上から上書きする
    pub(super) fn paste_over(&mut self, span: Selection) {
        if !self.editable() {
            return;
        }
        let values = match &self.table.register {
            Register::Empty => return,
            Register::Cells(values) => values.clone(),
            Register::Rows(lines) => edit::line_values(lines, self.sheet().delimiter()),
        };
        self.put(&values, span.rect);
    }

    /// 値を範囲の左上から書く。値が 1 つで範囲が広ければ、範囲をその値で埋める
    pub(super) fn put(&mut self, values: &[Vec<String>], rect: Rect) {
        let (sheet, text) = (self.view.sheet, self.view.text);
        let replacement = match single_value(values) {
            Some(value) if rect.area() > 1 => {
                let rows = self.displayed_within(rect.rows());
                edit::fill(sheet, text, &rows, &rect.columns(), value)
            }
            _ => self.written(rect.top_left(), values),
        };
        self.table.mode = Mode::Normal;
        self.replace(replacement, After::Cursor(rect.top_left()));
    }

    /// `at` を左上にして値を並べて書く。見えている行にだけ書き、足りない分は末尾に行を足す
    fn written(&self, at: CellPos, values: &[Vec<String>]) -> Option<Replacement> {
        let (sheet, text) = (self.view.sheet, self.view.text);
        let mut rows = self.displayed_within(at.row..sheet.row_count());
        rows.truncate(values.len());
        edit::write_rows(sheet, text, &rows, at.column, values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_value_is_only_one_row_of_one_cell() {
        let values = |rows: &[&[&str]]| -> Vec<Vec<String>> {
            rows.iter()
                .map(|row| row.iter().map(ToString::to_string).collect())
                .collect()
        };
        assert_eq!(single_value(&values(&[&["a"]])), Some("a"));
        assert_eq!(single_value(&values(&[&["a", "b"]])), None);
        assert_eq!(single_value(&values(&[&["a"], &["b"]])), None);
        assert_eq!(single_value(&values(&[])), None);
    }
}
