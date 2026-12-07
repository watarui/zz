//! 絞り込みとの連携。操作は見えている行（[`View::shown`](super::View::shown)）にだけ当て、
//! カーソルと選択の起点の行は、条件に合わなくても見せる。

use std::iter;
use std::ops::Range;

use super::{Mode, Pending, Step, Table};
use crate::sheet::CellPos;
use crate::sheet::shown::Shown;

impl Table {
    /// 画面に並べる行: 見せる行（[`View::shown`](super::View::shown)）に、カーソルと選択の起点の行を足したもの。
    ///
    /// カーソルのある行は、絞り込みの条件に合わなくても見せる。書き換えて条件から外れた行や、
    /// 足したばかりの行・検索や元に戻すで動いた先の行が、手元から消えないようにするため
    /// （カーソルが離れると隠れる）
    #[must_use]
    pub fn displayed(&self, shown: &Shown) -> Shown {
        shown.with(self.always_displayed_rows())
    }

    /// 条件に合わなくても見せる行（カーソルと選択の起点）
    fn always_displayed_rows(&self) -> impl Iterator<Item = usize> + use<> {
        let anchor = match self.mode {
            Mode::Visual { anchor, .. } => Some(anchor.row),
            Mode::Normal | Mode::Editing { .. } => None,
        };
        iter::once(self.cursor.row).chain(anchor)
    }
}

impl Step<'_, '_> {
    /// `rows` の中の、見えている行（昇順）。操作は見えている行にだけ当てる
    pub(super) fn displayed_within(&self, rows: Range<usize>) -> Vec<usize> {
        let mut visible = self.shown().within(rows.clone());
        for row in self
            .table
            .always_displayed_rows()
            .filter(|row| rows.contains(row))
        {
            if let Err(at) = visible.binary_search(&row) {
                visible.insert(at, row);
            }
        }
        visible
    }

    /// 絞り込みの条件が変わった: カーソルが隠れたら、近くの見える行へ動く
    pub(super) fn filtered(&mut self) {
        if self.editing() {
            return;
        }
        self.table.pending = Pending::default();
        self.collapse();
        let cursor = self.table.cursor;
        if let Some(row) = self.shown().nearest(cursor.row) {
            self.table.cursor = CellPos::new(row, cursor.column);
        }
    }
}
