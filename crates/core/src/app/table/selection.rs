//! 選んでいる範囲（`v` `V`・Shift・すべて選ぶ）と、操作を当てる範囲（[`Selection`]）の作り方。
//!
//! 選択は [`Mode::Visual`] の起点とカーソルだけで持ち、矩形は読むたびに表の大きさから決める
//! （[`span`]。表が縮んでも外にはみ出さない）。

use super::{Mode, Pending, Selection, Shape, Step, Table};
use crate::sheet::{CellPos, Rect, Sheet};

/// 起点とカーソルから、その形で選ぶ矩形。`last` は表の右下の角
fn span(shape: Shape, anchor: CellPos, cursor: CellPos, last: CellPos) -> Rect {
    match shape {
        Shape::Cells => Rect::new(anchor, cursor),
        Shape::Rows => Rect::new(
            CellPos::new(anchor.row, 0),
            CellPos::new(cursor.row, last.column),
        ),
        Shape::Columns => Rect::new(
            CellPos::new(0, anchor.column),
            CellPos::new(last.row, cursor.column),
        ),
        Shape::All => Rect::new(CellPos::default(), last),
    }
}

impl Table {
    /// 選んでいる範囲（選んでいなければ `None`）
    #[must_use]
    pub fn selection(&self, sheet: &Sheet) -> Option<Selection> {
        let Mode::Visual { anchor, shape } = self.mode else {
            return None;
        };
        let rect = span(
            shape,
            sheet.clamp(anchor),
            sheet.clamp(self.cursor),
            sheet.last(),
        );
        Some(Selection { rect, shape })
    }
}

impl Step<'_, '_> {
    /// 選んでいる範囲。なければカーソルのセル
    pub(super) fn target(&self) -> Selection {
        self.table.selection(self.sheet()).unwrap_or(Selection {
            rect: Rect::cell(self.table.cursor),
            shape: Shape::Cells,
        })
    }

    /// 行ごとの範囲（表の中に収める）
    pub(super) fn rows(&self, from: usize, to: usize) -> Selection {
        let last = self.sheet().last();
        Selection {
            rect: Rect::new(
                CellPos::new(from.min(last.row), 0),
                CellPos::new(to.min(last.row), last.column),
            ),
            shape: Shape::Rows,
        }
    }

    /// カーソルの行から下へ、見えている行を `count` 行（`dd` `yy` `Y`）
    pub(super) fn lines(&self, count: usize) -> Selection {
        let row = self.table.cursor.row;
        self.rows(row, self.shown().below(row, count.saturating_sub(1)))
    }

    /// カーソルから右へ `count` 個のセル
    pub(super) fn cells(&self, count: usize) -> Selection {
        let cursor = self.table.cursor;
        let right = (cursor.column + count.max(1) - 1).min(self.sheet().last().column);
        Selection {
            rect: Rect::new(cursor, CellPos::new(cursor.row, right)),
            shape: Shape::Cells,
        }
    }

    /// `v` `V`: その形で選び始める。もうその形なら選択をやめる
    pub(super) fn toggle_visual(&mut self, shape: Shape) {
        self.table.mode = match self.table.mode {
            Mode::Visual { shape: current, .. } if current == shape => Mode::Normal,
            Mode::Visual { anchor, .. } => Mode::Visual { anchor, shape },
            Mode::Normal | Mode::Editing { .. } => Mode::Visual {
                anchor: self.table.cursor,
                shape,
            },
        };
    }

    /// Shift を押しながら広げるときの起点: 同じ形で選んでいればその起点、そうでなければカーソル
    pub(super) fn extend_anchor(&self, shape: Shape) -> CellPos {
        match self.table.mode {
            Mode::Visual {
                anchor,
                shape: current,
            } if current == shape => anchor,
            Mode::Normal | Mode::Visual { .. } | Mode::Editing { .. } => self.table.cursor,
        }
    }

    /// 選択を外す（カーソルはそのまま）
    pub(super) fn collapse(&mut self) {
        if matches!(self.table.mode, Mode::Visual { .. }) {
            self.table.mode = Mode::Normal;
        }
    }

    /// すべて選ぶ（書いている途中なら入力欄に任せる）
    pub(super) fn select_all(&mut self) {
        if self.editing() {
            return;
        }
        self.table.pending = Pending::default();
        self.table.mode = Mode::Visual {
            anchor: self.table.cursor,
            shape: Shape::All,
        };
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn pos(last: CellPos) -> impl Strategy<Value = CellPos> {
        (0..=last.row, 0..=last.column).prop_map(|(row, column)| CellPos::new(row, column))
    }

    proptest! {
        #[test]
        fn span_holds_both_ends_and_stays_in_the_table(
            (last, anchor, cursor) in (0usize..20, 0usize..20)
                .prop_map(|(row, column)| CellPos::new(row, column))
                .prop_flat_map(|last| (Just(last), pos(last), pos(last))),
            shape in proptest::sample::select(vec![Shape::Cells, Shape::Rows, Shape::Columns, Shape::All]),
        ) {
            let rect = span(shape, anchor, cursor, last);
            prop_assert!(rect.contains(anchor));
            prop_assert!(rect.contains(cursor));
            prop_assert!(rect.bottom() <= last.row && rect.right() <= last.column);
        }
    }
}
