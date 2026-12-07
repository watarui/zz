//! マウス: セル・行番号・列の見出しを押す・ドラッグする・ダブルクリックする。
//!
//! 書いている途中に別のセルを押したら、書いた値を入れてから動く。その置き換えが当たる前に
//! 動いた先は、当たったあとにも残す（`sync.rs` の `move_to`）。

use super::sync::After;
use super::{Caret, Mode, Pending, Shape, Step};
use crate::sheet::CellPos;

impl Step<'_, '_> {
    /// セルを押した（`extend` なら、今の選択の起点かカーソルからそこまでを選ぶ）
    pub(super) fn pressed(&mut self, pos: CellPos, extend: bool) {
        let pos = self.sheet().clamp(pos);
        // 書いているセルの中（入力欄）を押した
        if self.editing() && pos == self.table.cursor {
            return;
        }
        self.finish_editing();
        self.table.pending = Pending::default();
        self.table.mode = if extend {
            Mode::Visual {
                anchor: self.extend_anchor(Shape::Cells),
                shape: Shape::Cells,
            }
        } else {
            Mode::Normal
        };
        self.move_to(pos);
    }

    pub(super) fn dragged(&mut self, pos: CellPos) {
        let pos = self.sheet().clamp(pos);
        match self.table.mode {
            Mode::Normal if pos != self.table.cursor => {
                self.table.mode = Mode::Visual {
                    anchor: self.table.cursor,
                    shape: Shape::Cells,
                };
                self.table.cursor = pos;
            }
            Mode::Visual {
                shape: Shape::Cells,
                ..
            } => self.table.cursor = pos,
            _ => {}
        }
    }

    /// ダブルクリック: そのセルを書き始める
    pub(super) fn double_clicked(&mut self, pos: CellPos) {
        let pos = self.sheet().clamp(pos);
        if self.editing() && pos == self.table.cursor {
            return;
        }
        self.finish_editing();
        self.table.pending = Pending::default();
        self.table.mode = Mode::Normal;
        self.table.cursor = pos;
        if self.replacing() {
            self.table.after = Some(After::Edit(pos));
        } else {
            self.start_editing(None, Caret::End);
        }
    }

    pub(super) fn row_pressed(&mut self, row: usize, extend: bool) {
        let pos = CellPos::new(row, self.table.cursor.column);
        self.number_pressed(pos, Shape::Rows, extend);
    }

    /// 行番号を押したまま動かした: 行を選んでいれば、その行まで広げる
    pub(super) fn row_dragged(&mut self, row: usize) {
        if let Mode::Visual {
            shape: Shape::Rows, ..
        } = self.table.mode
        {
            self.table.cursor.row = row.min(self.sheet().last().row);
        }
    }

    pub(super) fn column_pressed(&mut self, column: usize, extend: bool) {
        let pos = CellPos::new(self.table.cursor.row, column);
        self.number_pressed(pos, Shape::Columns, extend);
    }

    /// 行番号・列の見出しを押した: その行・列を選ぶ（Shift を押しながらなら、今の位置からそこまで）
    fn number_pressed(&mut self, pos: CellPos, shape: Shape, extend: bool) {
        let pos = self.sheet().clamp(pos);
        self.finish_editing();
        self.table.pending = Pending::default();
        let anchor = if extend {
            self.extend_anchor(shape)
        } else {
            pos
        };
        self.table.mode = Mode::Visual { anchor, shape };
        // 入力欄の中身を書き込むところなら、当たったあとはカーソルだけを置く（選択はそのまま残る）
        self.move_to(pos);
    }
}
