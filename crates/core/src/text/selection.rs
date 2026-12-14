//! 選択（[`Selection`]）と選択の一覧（[`Selections`]）。
//!
//! 選択は、動かない側の端（`anchor`）と、カーソルのある側の端（`head`）。位置はどちらもバイトで、`anchor == head`
//! ならカーソル。2 つの端で持つのは、「範囲」と「どちらの端にカーソルがあるか」を別々に入れ替えられないようにするため。
//!
//! 選択は最初から複数: カーソルが 1 つのときも、長さ 1 の一覧。一覧は空にならず、範囲の始まりの順に並び、重ならない
//! （作るときと、編集のあとに直すときに、重なったものを 1 つにまとめる）。主の選択（`primary`。IME に見せる・
//! 1 つだけ要るときに使う選択）を 1 つ持つ。

use std::ops::Range;

use super::TextSource;
use super::history::TextPatch;

/// 選択（バイトの位置）。`anchor == head` ならカーソル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    anchor: usize,
    head: usize,
}

impl Selection {
    /// `anchor` から `head` までの選択（`head` が前なら後ろ向き）
    #[must_use]
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    /// `at` にあるカーソル
    #[must_use]
    pub fn cursor(at: usize) -> Self {
        Self::new(at, at)
    }

    /// 動かない側の端
    #[must_use]
    pub fn anchor(self) -> usize {
        self.anchor
    }

    /// カーソルのある側の端
    #[must_use]
    pub fn head(self) -> usize {
        self.head
    }

    /// 範囲の始まり（前の端）
    #[must_use]
    pub fn start(self) -> usize {
        self.anchor.min(self.head)
    }

    /// 範囲の終わり（後ろの端）
    #[must_use]
    pub fn end(self) -> usize {
        self.anchor.max(self.head)
    }

    /// 範囲（前の端から後ろの端まで）
    #[must_use]
    pub fn range(self) -> Range<usize> {
        self.start()..self.end()
    }

    /// カーソルか（範囲が空）
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    /// カーソルのある側が前の端か（後ろ向きの選択）
    fn is_backward(self) -> bool {
        self.head < self.anchor
    }

    /// 編集 `patch` を当てたあとの選択（両端を [`TextPatch::map_offset`] で動かす。消された所の中の端は、消された
    /// 所の頭へ寄る）
    #[must_use]
    pub fn mapped(self, patch: &TextPatch) -> Self {
        Self::new(patch.map_offset(self.anchor), patch.map_offset(self.head))
    }

    /// 両端をテキストの中の文字の境界にする（テキストの外は末尾、文字の途中は手前の境界）
    #[must_use]
    pub fn clamped<T: TextSource + ?Sized>(self, text: &T) -> Self {
        let floor = |at: usize| super::floor_char_boundary(text, at);
        Self::new(floor(self.anchor), floor(self.head))
    }

    /// 後ろに並ぶ `next`（始まりがこれより前でない）と重なるか: 始まりが同じ（同じ所のカーソルも）か、`next` が
    /// これの終わりより前で始まる。端が触れているだけの 2 つの範囲は重ならない
    fn overlaps(self, next: Self) -> bool {
        next.start() == self.start() || next.start() < self.end()
    }

    /// 重なる `next` とまとめた選択。向きは、範囲のあるほうの向き（前の選択を先に見る）
    fn merged(self, next: Self) -> Self {
        let (start, end) = (self.start(), self.end().max(next.end()));
        let backward = if self.is_empty() {
            next.is_backward()
        } else {
            self.is_backward()
        };
        if backward {
            Self::new(end, start)
        } else {
            Self::new(start, end)
        }
    }
}

/// 選択の一覧。空にならず、範囲の始まりの順に並び、重ならない。主の選択を 1 つ持つ
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Selections {
    all: Vec<Selection>,
    /// 主の選択の番号（`all` の中）
    primary: usize,
}

impl Selections {
    /// 選択 1 つだけの一覧
    #[must_use]
    pub fn single(selection: Selection) -> Self {
        Self {
            all: vec![selection],
            primary: 0,
        }
    }

    /// `at` にあるカーソル 1 つだけの一覧
    #[must_use]
    pub fn cursor(at: usize) -> Self {
        Self::single(Selection::cursor(at))
    }

    /// `selections` を範囲の始まりの順に並べ、重なったものを 1 つにまとめた一覧。`primary` は `selections` の中の
    /// 主の選択の番号（外なら最後の選択）。主の選択とまとめた選択が、主の選択になる。空なら `None`
    #[must_use]
    pub fn new(selections: Vec<Selection>, primary: usize) -> Option<Self> {
        if selections.is_empty() {
            return None;
        }
        let primary = primary.min(selections.len() - 1);
        Some(Self::normalized(selections, primary))
    }

    /// 空でない `selections` を並べ直して、重なったものをまとめる
    fn normalized(selections: Vec<Selection>, primary: usize) -> Self {
        let mut numbered: Vec<(usize, Selection)> = selections.into_iter().enumerate().collect();
        numbered.sort_by_key(|(_, selection)| (selection.start(), selection.end()));
        let mut all: Vec<Selection> = Vec::with_capacity(numbered.len());
        let mut kept_primary = 0;
        for (index, selection) in numbered {
            match all.last_mut() {
                Some(last) if last.overlaps(selection) => *last = last.merged(selection),
                _ => all.push(selection),
            }
            if index == primary {
                kept_primary = all.len() - 1;
            }
        }
        Self {
            all,
            primary: kept_primary,
        }
    }

    /// 主の選択
    #[must_use]
    pub fn primary(&self) -> Selection {
        self.all[self.primary]
    }

    /// 主の選択の番号（[`Self::as_slice`] の中）
    #[must_use]
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// 全部の選択（範囲の始まりの順）
    #[must_use]
    pub fn as_slice(&self) -> &[Selection] {
        &self.all
    }

    /// どの選択も `f` で置き換え、並べ直して重なったものをまとめた一覧
    #[must_use]
    pub fn map(&self, f: impl FnMut(Selection) -> Selection) -> Self {
        Self::normalized(self.all.iter().copied().map(f).collect(), self.primary)
    }

    /// 編集（パッチの列。当てた順）を当てたあとの一覧: どの選択にも、どの編集も順に当てる（[`Selection::mapped`]）
    #[must_use]
    pub fn mapped(&self, patches: &[TextPatch]) -> Self {
        self.map(|selection| patches.iter().fold(selection, Selection::mapped))
    }

    /// どの選択の両端も、テキストの中の文字の境界にした一覧（[`Selection::clamped`]）
    #[must_use]
    pub fn clamped<T: TextSource + ?Sized>(&self, text: &T) -> Self {
        self.map(|selection| selection.clamped(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;
    use proptest::prelude::*;

    fn ranges(selections: &Selections) -> Vec<Range<usize>> {
        selections.as_slice().iter().map(|s| s.range()).collect()
    }

    /// 一覧の決まり: 空でなく、範囲の始まりの順に並び、隣どうしが重ならず、主の選択が一覧の中にある
    fn well_formed(selections: &Selections) -> Result<(), TestCaseError> {
        let all = selections.as_slice();
        prop_assert!(!all.is_empty());
        prop_assert!(selections.primary_index() < all.len());
        for pair in all.windows(2) {
            prop_assert!(pair[0].start() < pair[1].start(), "{:?}", all);
            prop_assert!(!pair[0].overlaps(pair[1]), "{:?}", all);
        }
        Ok(())
    }

    fn arbitrary_selection() -> impl Strategy<Value = Selection> {
        (0usize..30, 0usize..30).prop_map(|(anchor, head)| Selection::new(anchor, head))
    }

    #[test]
    fn a_selection_knows_its_range_and_direction() {
        let backward = Selection::new(5, 2);
        assert_eq!((backward.start(), backward.end()), (2, 5));
        assert_eq!(backward.range(), 2..5);
        assert!(!backward.is_empty());
        assert!(Selection::cursor(3).is_empty());
    }

    #[test]
    fn overlapping_selections_merge_and_the_primary_follows() {
        let selections = Selections::new(
            vec![
                Selection::new(8, 10),
                Selection::cursor(2),
                Selection::new(3, 6),
                Selection::new(5, 7),
            ],
            3,
        )
        .unwrap();
        assert_eq!(ranges(&selections), [2..2, 3..7, 8..10]);
        assert_eq!(selections.primary().range(), 3..7);
        // 同じ所のカーソルは 1 つにまとめる。端が触れているだけの範囲はまとめない
        let selections = Selections::new(
            vec![
                Selection::cursor(4),
                Selection::cursor(4),
                Selection::new(4, 6),
                Selection::new(6, 8),
            ],
            0,
        )
        .unwrap();
        assert_eq!(ranges(&selections), [4..6, 6..8]);
        assert!(Selections::new(Vec::new(), 0).is_none());
    }

    /// まとめた選択の向きは、範囲のあるほうの向き
    #[test]
    fn a_merged_selection_keeps_the_direction_of_its_range() {
        let merged = Selections::new(vec![Selection::cursor(2), Selection::new(6, 2)], 0).unwrap();
        assert_eq!(merged.primary(), Selection::new(6, 2));
        let merged = Selections::new(vec![Selection::new(2, 4), Selection::new(7, 3)], 1).unwrap();
        assert_eq!(merged.primary(), Selection::new(2, 7));
    }

    /// 編集のあとは、編集より前の端はそのまま、後ろの端はずれ、消された所の中の端は頭へ寄る
    #[test]
    fn selections_follow_an_edit() {
        let text = StringText::new("abcdefgh");
        let patch = TextPatch::new(&text, 2..5, "X").unwrap();
        let selections = Selections::new(
            vec![
                Selection::cursor(1),
                Selection::new(3, 4),
                Selection::new(4, 7),
            ],
            2,
        )
        .unwrap();
        let mapped = selections.mapped(&[patch]);
        // 2..5 の中の 3..4 は頭の 2 に寄り、2..2 のカーソルになる。4..7 は 2..5 になり、2 のカーソルとまとまる
        assert_eq!(ranges(&mapped), [1..1, 2..5]);
        assert_eq!(mapped.primary().range(), 2..5);
    }

    #[test]
    fn clamping_puts_both_ends_on_char_boundaries_inside_the_text() {
        let text = StringText::new("aあb");
        let clamped = Selections::new(vec![Selection::new(2, 9)], 0)
            .unwrap()
            .clamped(&text);
        assert_eq!(clamped.primary(), Selection::new(1, 5));
    }

    proptest! {
        /// どう作っても、どの編集を当てても、どう丸めても、一覧の決まりを守る
        #[test]
        fn selections_stay_well_formed(
            selections in prop::collection::vec(arbitrary_selection(), 1..8),
            primary in 0usize..8,
            text in "[ab\nあ]{0,12}",
            edits in prop::collection::vec((0usize..30, 0usize..30, "[x\nい]{0,3}"), 0..4),
        ) {
            let made = Selections::new(selections.clone(), primary).unwrap();
            well_formed(&made)?;
            // どの選択も、まとめた選択のどれかに入る
            for selection in &selections {
                prop_assert!(made.as_slice().iter().any(|kept| kept.start() <= selection.start() && selection.end() <= kept.end()));
            }
            let mut buffer = StringText::new(text.as_str());
            let clamped = made.clamped(&buffer);
            well_formed(&clamped)?;
            for selection in clamped.as_slice() {
                prop_assert!(buffer.is_char_boundary(selection.anchor()) && buffer.is_char_boundary(selection.head()));
            }
            let mut patches = Vec::new();
            for (a, b, new) in edits {
                let start = crate::text::floor_char_boundary(&buffer, a.min(b));
                let end = crate::text::floor_char_boundary(&buffer, a.max(b));
                let patch = TextPatch::new(&buffer, start..end, new.as_str()).unwrap();
                crate::text::EditableText::replace(&mut buffer, start..end, &new);
                patches.push(patch);
            }
            let mapped = clamped.mapped(&patches);
            well_formed(&mapped)?;
            for selection in mapped.as_slice() {
                prop_assert!(selection.end() <= buffer.len());
            }
        }
    }
}
