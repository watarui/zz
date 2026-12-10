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

impl Selection {
    /// 行番号 `row` が選択の中か（行ごとに選んでその行を含むか、すべてを選んでいる）。
    /// 中なら行番号を選択の色で塗り、右クリックしても選び直さない（見た目と動きを同じ判定にする）
    #[must_use]
    pub fn includes_row_number(self, row: usize) -> bool {
        match self.shape {
            Shape::All => true,
            Shape::Rows => self.rect.rows().contains(&row),
            Shape::Cells | Shape::Columns => false,
        }
    }

    /// 列の名前 `column` が選択の中か（列ごとに選んでその列を含むか、すべてを選んでいる）。
    /// [`Self::includes_row_number`] の列の側
    #[must_use]
    pub fn includes_column_label(self, column: usize) -> bool {
        match self.shape {
            Shape::All => true,
            Shape::Columns => self.rect.columns().contains(&column),
            Shape::Cells | Shape::Rows => false,
        }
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

    /// ほかのタブを選んで、このタブを離れた（[`super::TableEvent::TabLeft`]）: Vim のキーで選んでいたら、`gt` と
    /// 同じく打ちかけのキーを捨てて選択を外す（カーソルは動かした先のまま）。`gt` で離れたときは、もう外してある。
    /// Normal では何もしない。Vim を使わないときは選択を残す（テキストで Vim を使わないときと同じ）
    pub(super) fn tab_left(&mut self) {
        if self.vim() && matches!(self.table.mode, Mode::Visual { .. }) {
            self.table.pending = Pending::default();
            self.collapse();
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

    /// 行番号と列の名前は、その行・列を行ごと・列ごとに選んだときと、すべてを選んだときだけ選択の中
    #[test]
    fn row_numbers_and_column_labels_inside_the_selection() {
        let rect = Rect::new(CellPos::new(1, 1), CellPos::new(2, 3));
        let of = |shape| Selection { rect, shape };
        let rows = |shape| (0..5).filter(move |&row| of(shape).includes_row_number(row));
        let columns = |shape| (0..5).filter(move |&column| of(shape).includes_column_label(column));
        assert_eq!(rows(Shape::Rows).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(columns(Shape::Rows).count(), 0);
        assert_eq!(columns(Shape::Columns).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(rows(Shape::Columns).count(), 0);
        assert_eq!(
            rows(Shape::Cells).count() + columns(Shape::Cells).count(),
            0
        );
        // すべてを選んでいれば、矩形にかかわらずどの行番号・列の名前も中
        assert_eq!(rows(Shape::All).count(), 5);
        assert_eq!(columns(Shape::All).count(), 5);
    }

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
