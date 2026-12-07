//! システムのクリップボード（アプリのショートカットやメニューのコピー・カット・貼り付け）。
//! 書いている途中は入力欄に任せる。

use super::{Command, Shape, Step};
use crate::sheet::{Rect, edit, markdown};

impl Step<'_, '_> {
    /// 選んでいる範囲（なければカーソルのセル）の見えている行を、タブ区切りで置く
    pub(super) fn copy(&mut self) {
        if self.editing() {
            return;
        }
        let rect = self.target().rect;
        let rows = self.visible(rect.rows());
        let values = edit::values(self.sheet(), self.view.text, &rows, &rect.columns());
        self.out.push(Command::Copy(edit::to_clipboard(&values)));
    }

    /// Markdown の表として置く。範囲は、2 つ以上のセルを選んでいればその矩形、そうでなければ表のすべて
    /// （見出しの行より上の行は入れない）。絞り込みで隠れている行は入れない。
    /// 行ごと・列ごと・すべての選択は、形で選んでいるので、矩形が 1 セルでも（1 列だけの表の 1 行など）その矩形。
    ///
    /// 見出しは、表の見出しの行の、範囲の列（範囲に見出しの行が入っていても重ねない）。表に見出しの行が
    /// なければ、範囲の最初の行を見出しにする。テキストを変えないので、読み取り専用かどうかは見ない
    pub(super) fn copy_markdown(&mut self) {
        if self.editing() {
            return;
        }
        let (sheet, text) = (self.view.sheet, self.view.text);
        let header_row = self
            .view
            .header_rows
            .checked_sub(1)
            .filter(|&row| row < sheet.row_count());
        let selected = self
            .table
            .selection(sheet)
            .filter(|selection| {
                selection.shape != Shape::Cells
                    || selection.rect != Rect::cell(selection.rect.top_left())
            })
            .map(|selection| selection.rect);
        let (range, columns) = selected.map_or_else(
            || {
                // 見出しの行は、すぐ下で除く
                let first = header_row.unwrap_or(0);
                (first..sheet.row_count(), 0..sheet.column_count())
            },
            |rect| (rect.rows(), rect.columns()),
        );
        let mut rows = self.visible(range);
        rows.retain(|&row| Some(row) != header_row);
        let (header, body) = match (header_row, rows.split_first()) {
            (Some(row), _) => (Some(row), rows.as_slice()),
            (None, Some((&first, rest))) => (Some(first), rest),
            (None, None) => (None, rows.as_slice()),
        };
        let header = header
            .and_then(|row| edit::values(sheet, text, &[row], &columns).pop())
            .unwrap_or_default();
        let body = edit::values(sheet, text, body, &columns);
        self.out
            .push(Command::Copy(markdown::to_markdown(&header, &body)));
    }

    pub(super) fn cut(&mut self) {
        if self.editing() || !self.editable() {
            return;
        }
        self.copy();
        self.clear_target();
    }

    pub(super) fn paste_clipboard(&mut self, text: &str) {
        if self.editing() || !self.editable() {
            return;
        }
        let values = edit::from_clipboard(text);
        self.put(&values, self.target().rect);
    }
}
