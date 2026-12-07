//! オペレータ（`d` `y` `c`）とレジスタ。Delete・Backspace でセルを空にする（レジスタには入れない）のもここ。

use super::sync::After;
use super::{Caret, Mode, Notice, Selection, Shape, Step};
use crate::sheet::{CellPos, edit};
use crate::vim;

/// これより多い行をヤンク・削除・貼り付けしたら知らせる（Vim の `report` と同じ）
pub(super) const REPORT: usize = 2;

/// 表で使うオペレータ（Vim のオペレータのうち `d` `y` `c`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Operator {
    Delete,
    Yank,
    Change,
}

impl Operator {
    /// Vim のオペレータから（表で使わないもの（字下げ・大文字小文字）は `None`）
    pub(super) const fn of(operator: vim::keymap::Operator) -> Option<Self> {
        use vim::keymap::Operator as Vim;
        match operator {
            Vim::Delete => Some(Self::Delete),
            Vim::Yank => Some(Self::Yank),
            Vim::Change => Some(Self::Change),
            Vim::Indent
            | Vim::Outdent
            | Vim::Lowercase
            | Vim::Uppercase
            | Vim::ToggleCase
            | Vim::Rot13
            | Vim::Format
            | Vim::FormatKeepCursor
            | Vim::Comment => None,
        }
    }

    /// 同じ Vim のオペレータ（割り当ての表を引く場所・打ちかけのキーの書き方）
    pub(super) const fn vim(self) -> vim::keymap::Operator {
        use vim::keymap::Operator as Vim;
        match self {
            Self::Delete => Vim::Delete,
            Self::Yank => Vim::Yank,
            Self::Change => Vim::Change,
        }
    }
}

/// ヤンク・削除したもの。行は生の文字列で持ち、入れ直してもクォートの付け方が変わらないようにする
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum Register {
    #[default]
    Empty,
    /// セルの値（行ごと）
    Cells(Vec<Vec<String>>),
    /// 行（生の文字列）
    Rows(Vec<String>),
}

impl Step<'_, '_> {
    /// 範囲をレジスタに入れる。入れた行の数を返す（行ごとでなければ 0）
    fn store(&mut self, span: Selection) -> usize {
        let (sheet, text) = (self.view.sheet, self.view.text);
        let rows = self.displayed_within(span.rect.rows());
        let (register, lines) = match span.shape {
            Shape::Rows => {
                let lines = edit::raw_rows(sheet, text, &rows);
                let count = lines.len();
                (Register::Rows(lines), count)
            }
            Shape::Cells | Shape::Columns | Shape::All => (
                Register::Cells(edit::values(sheet, text, &rows, &span.rect.columns())),
                0,
            ),
        };
        self.table.register = register;
        lines
    }

    pub(super) fn operate(&mut self, operator: Operator, span: Selection) {
        if operator == Operator::Yank {
            self.yank(span);
            return;
        }
        if !self.editable() {
            return;
        }
        let Selection { rect, shape } = span;
        let cursor = self.table.cursor;
        let rows = self.store(span);
        self.table.mode = Mode::Normal;
        let (sheet, text) = (self.view.sheet, self.view.text);
        let targets = self.displayed_within(rect.rows());
        let cleared = || edit::clear(sheet, text, &targets, &rect.columns());
        match (operator, shape) {
            // セル 1 つを書き直すときは、テキストに触らずに空の入力欄を開く（確定が 1 回の変更になる）
            (Operator::Change, _) if rect.area() == 1 => {
                self.table.cursor = rect.top_left();
                self.start_editing(Some(String::new()), Caret::End);
            }
            (Operator::Change, _) => {
                self.replace(cleared(), After::Edit(rect.top_left()));
            }
            (_, Shape::Rows) => {
                if rows > REPORT {
                    self.notify(Notice::FewerRows(rows));
                }
                let after = After::Near(CellPos::new(rect.top(), cursor.column));
                self.replace(edit::delete_rows(sheet, text, &targets), after);
            }
            (_, Shape::Columns) => {
                let after = After::Cursor(CellPos::new(cursor.row, rect.left()));
                self.replace(edit::delete_columns(sheet, text, &rect.columns()), after);
            }
            (_, Shape::Cells | Shape::All) => {
                self.replace(cleared(), After::Cursor(rect.top_left()));
            }
        }
    }

    /// `y`: レジスタに入れて、範囲の始まりへ動く（読み取り専用でもできる）
    fn yank(&mut self, span: Selection) {
        let Selection { rect, shape } = span;
        let cursor = self.table.cursor;
        let rows = self.store(span);
        if rows > REPORT {
            self.notify(Notice::RowsYanked(rows));
        }
        self.table.mode = Mode::Normal;
        self.table.cursor = match shape {
            Shape::Rows => CellPos::new(rect.top(), cursor.column),
            Shape::Columns => CellPos::new(cursor.row, rect.left()),
            Shape::Cells => rect.top_left(),
            Shape::All => cursor,
        };
    }

    /// Delete・Backspace: 選んでいるセルを空にする（レジスタには入れない）
    pub(super) fn clear_target(&mut self) {
        if !self.editable() {
            return;
        }
        let rect = self.target().rect;
        self.table.mode = Mode::Normal;
        let rows = self.displayed_within(rect.rows());
        let replacement = edit::clear(self.sheet(), self.view.text, &rows, &rect.columns());
        // 範囲の左上へ（続けて貼ると、同じ場所に戻る）
        self.replace(replacement, After::Cursor(rect.top_left()));
    }
}
