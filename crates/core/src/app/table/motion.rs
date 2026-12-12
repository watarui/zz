//! カーソルの動き。上下は見えている行を数え、絞り込みで隠れた行を飛ばす。
//!
//! 行き先の計算（[`destination`]）は、表の様子とカーソルだけで決まる純粋関数にしてある。

use super::{Step, View};
use crate::sheet::CellPos;

/// 動き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// 次のセル（行の終わりでは次の行の先頭へ）
    NextCell,
    PreviousCell,
    RowStart,
    /// その行の最後のセル
    RowEnd,
    /// 回数の列（`5|` は E 列。回数がなければ A 列。表の右の端までにする）
    Column,
    /// `gg`（回数があればその行）
    FirstRow,
    /// `G`（回数があればその行）
    LastRow,
    PageDown,
    PageUp,
    HalfPageDown,
    HalfPageUp,
}

/// `gg` の行: 回数があればその行（1 始まり）、なければ見えている最初の行。
/// 行の番号を指したら、隠れた行でもそこへ行く（カーソルのある行は見せる）
pub(super) fn first_row(view: &View<'_>, count: Option<usize>) -> usize {
    let top = view.shown.first().unwrap_or(0);
    count
        .map_or(top, |count| count.saturating_sub(1))
        .min(view.sheet.last().row)
}

/// `G` の行: 回数があればその行（1 始まり）、なければ見えている最後の行
pub(super) fn last_row(view: &View<'_>, count: Option<usize>) -> usize {
    let last = view.sheet.last().row;
    let bottom = view.shown.last().unwrap_or(last);
    count
        .map_or(bottom, |count| count.saturating_sub(1))
        .min(last)
}

/// `|` の列: 回数の列（1 始まり。`5|` は E 列）、なければ A 列。表の右の端までにする
pub(super) fn column_of(view: &View<'_>, count: Option<usize>) -> usize {
    count
        .unwrap_or(1)
        .saturating_sub(1)
        .min(view.sheet.last().column)
}

/// `cursor` から `motion` で `count` 回動いた先
pub(super) fn destination(
    view: &View<'_>,
    cursor: CellPos,
    motion: Motion,
    count: Option<usize>,
) -> CellPos {
    let shown = view.shown;
    let CellPos { row, column } = cursor;
    let last = view.sheet.last();
    let times = count.unwrap_or(1);
    let page = view.page_rows.saturating_sub(1).max(1);
    let half = (view.page_rows / 2).max(1);
    // 上下は、見えている行を数える（隠れた行を飛ばす）
    let down = |rows: usize| CellPos::new(shown.below(row, rows.saturating_mul(times)), column);
    let up = |rows: usize| CellPos::new(shown.above(row, rows.saturating_mul(times)), column);
    match motion {
        Motion::Left => CellPos::new(row, column.saturating_sub(times)),
        Motion::Right => CellPos::new(row, (column + times).min(last.column)),
        Motion::Up => up(1),
        Motion::Down => down(1),
        Motion::NextCell => (0..times).fold(cursor, |pos, _| {
            let next = shown.below(pos.row, 1);
            if pos.column < last.column {
                CellPos::new(pos.row, pos.column + 1)
            } else if next != pos.row {
                CellPos::new(next, 0)
            } else {
                pos
            }
        }),
        Motion::PreviousCell => (0..times).fold(cursor, |pos, _| {
            let previous = shown.above(pos.row, 1);
            if pos.column > 0 {
                CellPos::new(pos.row, pos.column - 1)
            } else if previous != pos.row {
                CellPos::new(previous, last.column)
            } else {
                pos
            }
        }),
        Motion::RowStart => CellPos::new(row, 0),
        Motion::RowEnd => CellPos::new(row, view.sheet.row_cell_count(row).saturating_sub(1)),
        Motion::Column => CellPos::new(row, column_of(view, count)),
        Motion::FirstRow => CellPos::new(first_row(view, count), column),
        Motion::LastRow => CellPos::new(last_row(view, count), column),
        Motion::PageDown => down(page),
        Motion::PageUp => up(page),
        Motion::HalfPageDown => down(half),
        Motion::HalfPageUp => up(half),
    }
}

impl Step<'_, '_> {
    pub(super) fn move_by(&mut self, motion: Motion, count: Option<usize>) {
        self.table.cursor = self.destination(motion, count);
    }

    /// カーソルから動いた先
    pub(super) fn destination(&self, motion: Motion, count: Option<usize>) -> CellPos {
        destination(self.view, self.table.cursor, motion, count)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::app::document::Access;
    use crate::app::table::Draft;
    use crate::sheet::shown::Shown;
    use crate::sheet::{Delimiter, Sheet};

    const MOTIONS: [Motion; 15] = [
        Motion::Left,
        Motion::Right,
        Motion::Up,
        Motion::Down,
        Motion::NextCell,
        Motion::PreviousCell,
        Motion::RowStart,
        Motion::RowEnd,
        Motion::Column,
        Motion::FirstRow,
        Motion::LastRow,
        Motion::PageDown,
        Motion::PageUp,
        Motion::HalfPageDown,
        Motion::HalfPageUp,
    ];

    /// 行ごとのセルの数から、表のテキストを作る（長さのそろわない行も作る）
    fn table(widths: &[usize]) -> String {
        widths
            .iter()
            .map(|&width| vec!["a"; width].join(",") + "\n")
            .collect()
    }

    fn view<'a>(sheet: &'a Sheet, text: &'a str, shown: &'a Shown) -> View<'a> {
        View {
            sheet,
            text,
            shown,
            page_rows: 4,
            header_row: Some(0),
            access: Access::Editable,
            draft: Draft::default(),
        }
    }

    #[test]
    fn last_row_counts_from_one_and_stays_in_the_table() {
        let text = table(&[1, 1, 1]);
        let sheet = Sheet::parse(&text, Delimiter::Comma);
        let shown = Shown::only([0, 1], sheet.row_count());
        let view = view(&sheet, &text, &shown);
        assert_eq!(last_row(&view, None), 1, "見えている最後の行");
        assert_eq!(last_row(&view, Some(3)), 2, "回数なら隠れた行へも行く");
        assert_eq!(last_row(&view, Some(99)), 2);
        assert_eq!(first_row(&view, Some(2)), 1);
    }

    proptest! {
        #[test]
        fn destination_stays_in_the_table(
            widths in proptest::collection::vec(1usize..5, 1..8),
            hidden in proptest::collection::vec(any::<bool>(), 8),
            row in 0usize..10,
            column in 0usize..6,
            motion in proptest::sample::select(MOTIONS.to_vec()),
            count in proptest::option::of(1usize..20),
        ) {
            let text = table(&widths);
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let rows = (0..sheet.row_count()).filter(|&row| !hidden.get(row).copied().unwrap_or(false));
            let shown = Shown::only(rows, sheet.row_count());
            let view = view(&sheet, &text, &shown);
            let cursor = sheet.clamp(CellPos::new(row, column));
            let to = destination(&view, cursor, motion, count);
            prop_assert_eq!(sheet.clamp(to), to);
            // 上下の動きは、見えている行か、動けなければ元の行に止まる
            if matches!(motion, Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown) {
                prop_assert!(to.row == cursor.row || shown.contains(to.row));
            }
        }

        #[test]
        fn previous_cell_undoes_next_cell(
            widths in proptest::collection::vec(1usize..5, 1..8),
            row in 0usize..10,
            column in 0usize..6,
        ) {
            let text = table(&widths);
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let shown = Shown::all(sheet.row_count());
            let view = view(&sheet, &text, &shown);
            let cursor = sheet.clamp(CellPos::new(row, column));
            prop_assume!(cursor != sheet.last());
            let next = destination(&view, cursor, Motion::NextCell, None);
            prop_assert_eq!(destination(&view, next, Motion::PreviousCell, None), cursor);
        }
    }
}
