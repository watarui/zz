//! 表で見せる行の並び（絞り込みで隠した行を除いたもの）。
//!
//! 絞り込みはテキストを変えず、見せる行を選ぶだけ。カーソルの動き・選択・編集は、この並びの上で
//! 行を数える（隠れた行を飛ばし、隠れた行には触らない）。
//!
//! 絞り込んでいないとき（ふつうはこちら）に行の数だけの配列を作らないよう、「すべて」は行の数だけで持つ。

use std::ops::Range;

/// 見せる行（昇順・重複なし・どれも表の中）。[`Shown::all`] と [`Shown::only`] からしか作れない
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown(Rows);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Rows {
    /// すべての行（中身は行の数）
    All(usize),
    Only(Vec<usize>),
}

impl Shown {
    /// すべての行を見せる
    #[must_use]
    pub const fn all(count: usize) -> Self {
        Self(Rows::All(count))
    }

    /// `rows` だけを見せる（順不同・重複があってもよい。`count` 行目以降は捨てる）
    #[must_use]
    pub fn only(rows: impl IntoIterator<Item = usize>, count: usize) -> Self {
        let mut rows: Vec<usize> = rows.into_iter().filter(|&row| row < count).collect();
        rows.sort_unstable();
        rows.dedup();
        Self(Rows::Only(rows))
    }

    /// 行を隠しているか（絞り込んでいるか）
    #[must_use]
    pub const fn is_filtered(&self) -> bool {
        matches!(self.0, Rows::Only(_))
    }

    /// 見せる行の数
    #[must_use]
    pub fn len(&self) -> usize {
        match &self.0 {
            Rows::All(count) => *count,
            Rows::Only(rows) => rows.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn contains(&self, row: usize) -> bool {
        match &self.0 {
            Rows::All(count) => row < *count,
            Rows::Only(rows) => rows.binary_search(&row).is_ok(),
        }
    }

    /// 上から `index` 番目に見せる行
    #[must_use]
    pub fn nth(&self, index: usize) -> Option<usize> {
        match &self.0 {
            Rows::All(count) => (index < *count).then_some(index),
            Rows::Only(rows) => rows.get(index).copied(),
        }
    }

    /// `row` より上にある、見せる行の数
    #[must_use]
    pub fn rank(&self, row: usize) -> usize {
        match &self.0 {
            Rows::All(count) => row.min(*count),
            Rows::Only(rows) => rows.partition_point(|&shown| shown < row),
        }
    }

    /// その行が上から何番目か（見せない行なら `None`）
    #[must_use]
    pub fn index_of(&self, row: usize) -> Option<usize> {
        self.contains(row).then(|| self.rank(row))
    }

    #[must_use]
    pub fn first(&self) -> Option<usize> {
        self.nth(0)
    }

    #[must_use]
    pub fn last(&self) -> Option<usize> {
        self.len().checked_sub(1).and_then(|index| self.nth(index))
    }

    /// `row` から `steps` 行だけ下の見せる行。足りなければ最後の行、下に 1 行もなければ `row` のまま
    /// （`row` が見せない行でもよい total function）
    #[must_use]
    pub fn below(&self, row: usize, steps: usize) -> usize {
        // `row` より下の行は、この番号から並ぶ
        let next = self.rank(row.saturating_add(1));
        if steps == 0 || next >= self.len() {
            return row;
        }
        let index = next.saturating_add(steps - 1).min(self.len() - 1);
        self.nth(index).unwrap_or(row)
    }

    /// `row` から `steps` 行だけ上の見せる行。足りなければ最初の行、上に 1 行もなければ `row` のまま
    #[must_use]
    pub fn above(&self, row: usize, steps: usize) -> usize {
        let before = self.rank(row);
        if steps == 0 || before == 0 {
            return row;
        }
        self.nth(before.saturating_sub(steps)).unwrap_or(row)
    }

    /// その行か、見せない行ならいちばん近い見せる行（下を先に探し、なければ上）。1 行も見せていなければ `None`
    #[must_use]
    pub fn nearest(&self, row: usize) -> Option<usize> {
        let at = self.rank(row);
        self.nth(at).or_else(|| self.last())
    }

    /// `range` の中の見せる行（昇順）
    #[must_use]
    pub fn within(&self, range: Range<usize>) -> Vec<usize> {
        match &self.0 {
            Rows::All(count) => (range.start..range.end.min(*count)).collect(),
            Rows::Only(rows) => {
                let from = rows.partition_point(|&row| row < range.start);
                let to = rows.partition_point(|&row| row < range.end);
                rows.get(from..to).unwrap_or_default().to_vec()
            }
        }
    }

    /// `rows` も見せるようにしたもの（カーソルのある行は、条件に合わなくても見せる）
    #[must_use]
    pub fn with(&self, rows: impl IntoIterator<Item = usize>) -> Self {
        match &self.0 {
            Rows::All(count) => Self::all(*count),
            Rows::Only(shown) => {
                // 表の行の数は分からないので、今ある行の先までを許す（呼ぶ側が表の中の行を渡す）
                let mut all = shown.clone();
                all.extend(rows);
                all.sort_unstable();
                all.dedup();
                Self(Rows::Only(all))
            }
        }
    }

    // MARK: 固定した行を除いた並び
    //
    // 見出しの行は表の上に固定して描くので、スクロールする本体には並べない。
    // 本体の何番目がどの行かを、固定した行 `pinned` を飛ばして数える。

    /// 固定した行を除いた、見せる行の数
    #[must_use]
    pub fn len_without(&self, pinned: Option<usize>) -> usize {
        self.len() - usize::from(self.pinned_index(pinned).is_some())
    }

    /// 固定した行を除いて、上から `index` 番目の行
    #[must_use]
    pub fn nth_without(&self, index: usize, pinned: Option<usize>) -> Option<usize> {
        match self.pinned_index(pinned) {
            Some(skip) if index >= skip => self.nth(index + 1),
            _ => self.nth(index),
        }
    }

    /// 固定した行を除いて、その行が上から何番目か（固定した行・見せない行なら `None`）
    #[must_use]
    pub fn index_without(&self, row: usize, pinned: Option<usize>) -> Option<usize> {
        let index = self.index_of(row)?;
        match self.pinned_index(pinned) {
            Some(skip) if index == skip => None,
            Some(skip) if index > skip => Some(index - 1),
            _ => Some(index),
        }
    }

    fn pinned_index(&self, pinned: Option<usize>) -> Option<usize> {
        pinned.and_then(|row| self.index_of(row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn shows_all_rows() {
        let shown = Shown::all(3);
        assert!(!shown.is_filtered());
        assert_eq!(shown.len(), 3);
        assert!(shown.contains(2));
        assert!(!shown.contains(3));
        assert_eq!(shown.within(1..9), [1, 2]);
        assert_eq!((shown.first(), shown.last()), (Some(0), Some(2)));
    }

    #[test]
    fn shows_only_chosen_rows() {
        let shown = Shown::only([5, 1, 3, 3, 99], 10);
        assert!(shown.is_filtered());
        assert_eq!(shown.within(0..10), [1, 3, 5]);
        assert_eq!(shown.index_of(3), Some(1));
        assert_eq!(shown.index_of(2), None);
        assert_eq!(shown.nth(2), Some(5));
        assert_eq!(shown.within(2..5), [3]);
    }

    #[test]
    fn moves_up_and_down_skipping_hidden_rows() {
        let shown = Shown::only([1, 3, 5, 8], 10);
        assert_eq!(shown.below(1, 1), 3);
        assert_eq!(shown.below(1, 2), 5);
        assert_eq!(shown.below(1, 99), 8, "足りなければ最後の行");
        assert_eq!(shown.below(8, 1), 8, "下になければ動かない");
        assert_eq!(shown.above(5, 1), 3);
        assert_eq!(shown.above(5, 99), 1);
        assert_eq!(shown.above(1, 1), 1);
        // 見せない行からでも動ける
        assert_eq!(shown.below(4, 1), 5);
        assert_eq!(shown.above(4, 1), 3);
        assert_eq!(shown.below(4, 0), 4);
    }

    #[test]
    fn nearest_shown_row() {
        let shown = Shown::only([1, 3, 5], 10);
        assert_eq!(shown.nearest(3), Some(3));
        assert_eq!(shown.nearest(4), Some(5), "下を先に探す");
        assert_eq!(shown.nearest(9), Some(5), "下になければ上");
        assert_eq!(Shown::only([], 10).nearest(4), None);
    }

    #[test]
    fn adds_rows_to_shown() {
        let shown = Shown::only([1, 5], 10).with([3, 5]);
        assert_eq!(shown.within(0..10), [1, 3, 5]);
        assert_eq!(Shown::all(4).with([2]), Shown::all(4));
    }

    #[test]
    fn counts_skipping_pinned_row() {
        let shown = Shown::all(4);
        assert_eq!(shown.len_without(Some(0)), 3);
        assert_eq!(shown.nth_without(0, Some(0)), Some(1));
        assert_eq!(shown.index_without(0, Some(0)), None);
        assert_eq!(shown.index_without(3, Some(0)), Some(2));
        // 途中の行を固定したとき
        assert_eq!(shown.nth_without(0, Some(1)), Some(0));
        assert_eq!(shown.nth_without(1, Some(1)), Some(2));
        assert_eq!(shown.index_without(2, Some(1)), Some(1));
        // 固定する行が表になければ、何も飛ばさない
        assert_eq!(shown.len_without(Some(9)), 4);
        assert_eq!(shown.nth_without(0, Some(9)), Some(0));
        assert_eq!(shown.len_without(None), 4);
    }

    fn any_shown() -> impl Strategy<Value = Shown> {
        (1..30_usize).prop_flat_map(|count| {
            prop_oneof![
                Just(Shown::all(count)),
                prop::collection::vec(0..count, 0..count)
                    .prop_map(move |rows| Shown::only(rows, count)),
            ]
        })
    }

    proptest! {
        #[test]
        fn index_and_row_round_trip(shown in any_shown(), pinned in prop::option::of(0..30_usize)) {
            for index in 0..shown.len() {
                let row = shown.nth(index).unwrap();
                prop_assert_eq!(shown.index_of(row), Some(index));
            }
            for index in 0..shown.len_without(pinned) {
                let row = shown.nth_without(index, pinned).unwrap();
                prop_assert_ne!(Some(row), pinned);
                prop_assert_eq!(shown.index_without(row, pinned), Some(index));
            }
            prop_assert_eq!(shown.nth_without(shown.len_without(pinned), pinned), None);
        }

        #[test]
        fn moved_target_is_shown_row_or_origin(shown in any_shown(), row in 0..30_usize, steps in 0..40_usize) {
            for target in [shown.below(row, steps), shown.above(row, steps)] {
                prop_assert!(target == row || shown.contains(target));
            }
            prop_assert!(shown.below(row, steps) >= row);
            prop_assert!(shown.above(row, steps) <= row);
            // 1 行ずつ動くのと、まとめて動くのは同じ
            let stepped = (0..steps).fold(row, |row, _| shown.below(row, 1));
            prop_assert_eq!(shown.below(row, steps), stepped);
            let stepped = (0..steps).fold(row, |row, _| shown.above(row, 1));
            prop_assert_eq!(shown.above(row, steps), stepped);
        }

        #[test]
        fn rows_within_range_are_ascending_and_shown(shown in any_shown(), start in 0..30_usize, len in 0..30_usize) {
            let rows = shown.within(start..start + len);
            prop_assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
            prop_assert!(rows.iter().all(|&row| shown.contains(row) && (start..start + len).contains(&row)));
        }
    }

    /// 表の外の行（`count` 行目から）は見せない。空かどうか、最初の行
    #[test]
    fn only_drops_rows_outside_the_table() {
        let shown = Shown::only([3, 1, 1], 3);
        assert_eq!(shown.len(), 1);
        assert!(!shown.contains(3));
        assert_eq!(shown.first(), Some(1));
        assert!(Shown::only([], 5).is_empty());
        assert!(Shown::all(0).is_empty());
        assert!(!Shown::all(2).is_empty());
        assert_eq!(Shown::only([], 5).first(), None);
    }
}
