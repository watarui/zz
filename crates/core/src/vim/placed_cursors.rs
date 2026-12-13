//! 置いたカーソル: Normal モードの `Q`・Visual の `Q` で置いた、主のカーソル（エディタのカーソル。動くのはこれだけ）
//! のほかの編集の場所。
//!
//! 位置はバイトオフセットの昇順・重複なし・[`PlacedCursors::MAX`] 個までの並びで、smart constructor が保つ。
//! テキストの編集に追従する（[`shifted`]。Vim が頼んだ置き換えは Vim が自分で数え、ほかの編集はエディタが
//! [`crate::vim::Vim::text_edited`] で知らせる）。主のカーソルで変更を終えると、置いたカーソルのそれぞれでも同じ
//! 変更を繰り返す（cascade。`engine/placed_cursors.rs`）。
//!
//! エディタコンポーネント（上流）の「複数の選択」とは別のもの（上流には主のカーソル 1 つだけを渡し、置いたカーソルは
//! Shell が本文に重ねて描く）。

use std::ops::Range;

use crate::pattern::Direction;
use crate::text::TextSource;

/// `replaced` を長さ `inserted` の文字列に置き換えたあとの、覚えていた位置（入力の始まり・置いたカーソルなど）。
/// 置き換えより後ろなら伸び縮みの分だけずらし、置き換えた中なら置き換えの頭へ寄せる。置き換えの頭とそれより前は
/// 動かさない（ちょうどその位置に入れた文字列は、位置の後ろに来る。元に戻すで消した字を入れ直したとき、置いたカーソルは
/// 消す前と同じ字の上に戻る）
#[must_use]
pub fn shifted(position: usize, replaced: &Range<usize>, inserted: usize) -> usize {
    if position <= replaced.start {
        position
    } else if position >= replaced.end {
        position - replaced.len() + inserted
    } else {
        replaced.start
    }
}

/// 字の上にある、これから変更を繰り返す置いたカーソルの、`replaced` を長さ `inserted` の文字列に置き換えたあとの
/// 位置。ちょうどその位置に入れた文字列はカーソルの字の前に入るので、カーソルは字と一緒に後ろへずれる（隣の字に
/// 置いたカーソルで `a` を繰り返すと、次のカーソルの位置ちょうどに入る）。ほかは [`shifted`] と同じ。
///
/// 元に戻すで入れ直した字には使わない（消した字の上にあったカーソルが、入れ直した字から外れる。元に戻すは、段が
/// 覚えていた組に戻す: [`crate::vim::Vim::restore_placed_cursors`]）
#[must_use]
pub fn pushed(position: usize, replaced: &Range<usize>, inserted: usize) -> usize {
    if replaced.is_empty() && position == replaced.start {
        position + inserted
    } else {
        shifted(position, replaced, inserted)
    }
}

/// `replaced` にあった `old` を `new` に置き換えた編集を、前後の同じ所を除いた、本当に変わった所（範囲と、入れる
/// 文字列の長さ）に狭める。行ごと置き換える編集（`J`・`:s`・字下げ）でも、変わらない字の上の置いたカーソルは動かない
#[must_use]
pub fn narrowed(replaced: &Range<usize>, old: &str, new: &str) -> (Range<usize>, usize) {
    let (span, inserted) = super::engine::changed_span(old, new);
    (
        replaced.start + span.start..replaced.start + span.end,
        inserted.len(),
    )
}

/// Vim が頼んだ置き換え 1 つを、位置を追従させる形にしたもの（[`followed`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowedEdit {
    /// 変わった範囲（置き換える前のテキストの位置。前後の同じ所を除いたもの。[`narrowed`]）
    pub replaced: Range<usize>,
    /// 入れた文字列の長さ
    pub inserted: usize,
    /// 範囲の中にあった位置の寄せ方
    pub landing: Landing,
}

/// 置き換えた範囲の中にあった位置の寄せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// 範囲の頭（[`shifted`]）
    RangeStart,
    /// 最後の行までを行ごと消した（範囲が前の行の改行からテキストの終わりまで）: 消えた行の上にあった位置を、残った
    /// 最後の行の頭（置き換えたあとのテキストの位置）へ寄せる。範囲の頭は前の行の行末なので、[`shifted`] では
    /// 前の行の最後の文字へ寄る。Neovim 0.13 は行の頭へ寄せ、真ん中の行を消したとき（次の行の頭）とも揃う
    LastLineStart(usize),
}

/// `text`（置き換える前のテキスト）の `replaced` を `new` に置き換えた編集を、位置を追従させる形にする
#[must_use]
pub fn followed(
    text: &(impl TextSource + ?Sized),
    replaced: &Range<usize>,
    new: &str,
) -> FollowedEdit {
    let (span, inserted) = narrowed(replaced, &text.slice(replaced.clone()), new);
    let deletes_last_lines = new.is_empty()
        && !replaced.is_empty()
        && replaced.end == text.len()
        && text.slice(replaced.start..replaced.start + 1) == "\n";
    let landing = if deletes_last_lines {
        Landing::LastLineStart(text.line_start(text.line_of(replaced.start)))
    } else {
        Landing::RangeStart
    };
    FollowedEdit {
        replaced: span,
        inserted,
        landing,
    }
}

impl FollowedEdit {
    /// 消えた最後の行の上にあった位置なら、残った最後の行の頭
    fn landing_of(&self, position: usize) -> Option<usize> {
        match self.landing {
            Landing::LastLineStart(line_start) if position > self.replaced.start => {
                Some(line_start)
            }
            _ => None,
        }
    }

    /// [`shifted`] で追った位置（消えた最後の行の上の位置は、残った最後の行の頭へ）
    #[must_use]
    pub fn shift(&self, position: usize) -> usize {
        self.landing_of(position)
            .unwrap_or_else(|| shifted(position, &self.replaced, self.inserted))
    }

    /// [`pushed`] で追った位置（消えた最後の行の上の位置は、残った最後の行の頭へ）
    #[must_use]
    pub fn push(&self, position: usize) -> usize {
        self.landing_of(position)
            .unwrap_or_else(|| pushed(position, &self.replaced, self.inserted))
    }
}

/// 置いたカーソルの位置の並び（昇順・重複なし・[`Self::MAX`] 個まで。空も表せる）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlacedCursors(Vec<usize>);

/// `Q` で何をしたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggled {
    /// 置いた（もう置いてあった `1Q` も）
    Placed,
    /// 外した（置いていなかった `2Q` も）
    Removed,
    /// 上限まで置いてあるので、置かなかった
    Full,
}

/// 回数で決める `Q` の向き（`1Q` は置くだけ、`2Q` は外すだけ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Force {
    Place,
    Remove,
}

/// 置くと [`PlacedCursors::MAX`] を超える（1 つも置かない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMany;

impl PlacedCursors {
    /// 置けるカーソルの数の上限
    pub const MAX: usize = 10_000;

    /// `positions` を並べ直し、重なりを 1 つにした並び。[`Self::MAX`] を超えるなら `TooMany`
    ///
    /// # Errors
    ///
    /// 重なりを除いて [`Self::MAX`] 個を超えるとき
    pub fn new(positions: impl IntoIterator<Item = usize>) -> Result<Self, TooMany> {
        let mut positions: Vec<usize> = positions.into_iter().collect();
        positions.sort_unstable();
        positions.dedup();
        if positions.len() > Self::MAX {
            return Err(TooMany);
        }
        Ok(Self(positions))
    }

    #[must_use]
    pub fn as_slice(&self) -> &[usize] {
        &self.0
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn contains(&self, at: usize) -> bool {
        self.0.binary_search(&at).is_ok()
    }

    /// `Q`: `at` に置く。もう置いてあれば外す（`force` があれば、置くだけ・外すだけ）
    pub fn toggle(&mut self, at: usize, force: Option<Force>) -> Toggled {
        match (self.0.binary_search(&at), force) {
            (Ok(_), Some(Force::Place)) => Toggled::Placed,
            (Ok(index), None | Some(Force::Remove)) => {
                self.0.remove(index);
                Toggled::Removed
            }
            (Err(_), Some(Force::Remove)) => Toggled::Removed,
            (Err(_), _) if self.0.len() >= Self::MAX => Toggled::Full,
            (Err(index), None | Some(Force::Place)) => {
                self.0.insert(index, at);
                Toggled::Placed
            }
        }
    }

    /// `at` の全部に置き足す（もう置いてある所はそのまま）。足すと [`Self::MAX`] を超えるなら、1 つも置かない
    ///
    /// # Errors
    ///
    /// 足したあとの数が [`Self::MAX`] を超えるとき（並びは変えない）
    pub fn place_all(&mut self, at: impl IntoIterator<Item = usize>) -> Result<(), TooMany> {
        *self = Self::new(self.0.iter().copied().chain(at))?;
        Ok(())
    }

    /// `at` に置いてあれば外す（外したなら true）
    pub fn remove(&mut self, at: usize) -> bool {
        match self.0.binary_search(&at) {
            Ok(index) => {
                self.0.remove(index);
                true
            }
            Err(_) => false,
        }
    }

    /// テキストの `replaced` を長さ `inserted` の文字列に置き換えた: どの位置も `shifted` で追い、同じ所に
    /// 寄ったものは 1 つにする（`shifted` は位置の順を変えない）
    pub fn shift(&mut self, replaced: &Range<usize>, inserted: usize) {
        for position in &mut self.0 {
            *position = shifted(*position, replaced, inserted);
        }
        self.0.dedup();
    }

    /// [`Self::shift`] と同じだが、ちょうどその位置に入った文字列の後ろへずらす（`pushed`）。`keep` の位置の
    /// カーソル（主のカーソルと一緒に動くもの）だけは `shifted` で前に残す
    pub fn push(&mut self, replaced: &Range<usize>, inserted: usize, keep: Option<usize>) {
        for position in &mut self.0 {
            *position = if Some(*position) == keep {
                shifted(*position, replaced, inserted)
            } else {
                pushed(*position, replaced, inserted)
            };
        }
        self.0.dedup();
    }

    /// `]C` `[C`: `from` から `direction` の向きに `count` 個目の置いたカーソル（端では反対の端へ回る。Neovim と
    /// 同じ）。置いたカーソルがなければ `None`
    #[must_use]
    pub fn step(&self, from: usize, direction: Direction, count: usize) -> Option<usize> {
        let (&first, &last) = (self.0.first()?, self.0.last()?);
        let mut at = from;
        for _ in 0..count.max(1) {
            at = match direction {
                Direction::Forward => self
                    .0
                    .get(self.0.partition_point(|&placed| placed <= at))
                    .copied()
                    .unwrap_or(first),
                Direction::Backward => self.0[..self.0.partition_point(|&placed| placed < at)]
                    .last()
                    .copied()
                    .unwrap_or(last),
            };
        }
        Some(at)
    }
}

/// 前の組: `Ctrl-L` で消したときの置いたカーソルと、主のカーソルの位置（`gQ` で戻す）。消したあとの編集にも追従する
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastPlaced {
    pub cursors: PlacedCursors,
    pub main: usize,
}

impl LastPlaced {
    /// テキストの `replaced` を長さ `inserted` の文字列に置き換えた（[`PlacedCursors::shift`]）
    pub fn shift(&mut self, replaced: &Range<usize>, inserted: usize) {
        self.cursors.shift(replaced, inserted);
        self.main = shifted(self.main, replaced, inserted);
    }

    /// Vim が頼んだ置き換え `edit` に追従する（[`FollowedEdit::shift`]。消えた最後の行の上の位置は、残った最後の
    /// 行の頭へ寄るので、並べ直す）
    pub fn follow(&mut self, edit: &FollowedEdit) {
        let cursors = &mut self.cursors.0;
        for position in cursors.iter_mut() {
            *position = edit.shift(*position);
        }
        cursors.sort_unstable();
        cursors.dedup();
        self.main = edit.shift(self.main);
    }
}

/// 直前の [`crate::vim::Vim::handle`] で、置いたカーソルに起きたこと（Shell がログに書く。数と決まった語だけ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorsEvent {
    /// 置いた（`count` は置いたあとの数）
    Placed { count: usize, by: PlacedBy },
    /// 1 つ外した（`count` は外したあとの数）
    Removed { count: usize },
    /// 全部消した（`count` は消した数）
    Cleared { count: usize },
    /// 前の組を戻した（`count` は戻した数）
    Restored { count: usize },
    /// 主のカーソルの変更を、置いたカーソルのそれぞれで繰り返した（`count` は繰り返した数、`dropped` は失敗して
    /// 外した数）
    Cascaded { count: usize, dropped: usize },
    /// 置かなかった・戻さなかった
    Refused(Refusal),
}

/// カーソルを置いたキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacedBy {
    /// Normal の `Q`
    Key,
    /// Visual の `Q`（選んだ行ごと）
    Lines,
    /// `zq` と検索のキー（一致ごと）
    Matches,
    /// Normal モードの Alt-クリック（macOS は Option-クリック）
    Click,
}

/// 置かなかった・戻さなかったわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// マクロの記録中・再生中・`:normal` の中（Neovim と同じく断る）
    Macro,
    /// 上限（[`PlacedCursors::MAX`]）を超える
    Limit,
    /// 置いたカーソルがある間の `gQ`（Neovim と同じく何もしない）
    Active,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn placed(positions: &[usize]) -> PlacedCursors {
        PlacedCursors::new(positions.iter().copied()).unwrap()
    }

    #[test]
    fn toggle_places_and_removes_and_a_count_forces_one_way() {
        let mut cursors = PlacedCursors::default();
        assert_eq!(cursors.toggle(4, None), Toggled::Placed);
        assert_eq!(cursors.toggle(1, None), Toggled::Placed);
        assert_eq!(cursors.as_slice(), &[1, 4]);
        assert_eq!(cursors.toggle(4, None), Toggled::Removed);
        assert_eq!(cursors.as_slice(), &[1]);
        assert_eq!(cursors.toggle(1, Some(Force::Place)), Toggled::Placed);
        assert_eq!(cursors.as_slice(), &[1]);
        assert_eq!(cursors.toggle(3, Some(Force::Remove)), Toggled::Removed);
        assert_eq!(cursors.as_slice(), &[1]);
        assert_eq!(cursors.toggle(1, Some(Force::Remove)), Toggled::Removed);
        assert!(cursors.is_empty());
    }

    #[test]
    fn nothing_is_placed_past_the_limit() {
        let mut cursors = PlacedCursors::new(0..PlacedCursors::MAX).unwrap();
        assert_eq!(cursors.toggle(PlacedCursors::MAX, None), Toggled::Full);
        assert_eq!(
            cursors.place_all([PlacedCursors::MAX, PlacedCursors::MAX + 1]),
            Err(TooMany)
        );
        assert_eq!(cursors.len(), PlacedCursors::MAX);
        // もう置いてある所なら数は増えない
        assert_eq!(cursors.place_all([0, 1]), Ok(()));
        assert_eq!(PlacedCursors::new(0..=PlacedCursors::MAX), Err(TooMany));
    }

    /// Neovim 0.13 の `]C` `[C` と同じく、端では反対の端へ回る
    #[test]
    fn step_goes_round_at_the_ends() {
        let cursors = placed(&[1, 5, 9]);
        assert_eq!(cursors.step(5, Direction::Forward, 1), Some(9));
        assert_eq!(cursors.step(9, Direction::Forward, 1), Some(1));
        assert_eq!(cursors.step(3, Direction::Forward, 1), Some(5));
        assert_eq!(cursors.step(5, Direction::Backward, 1), Some(1));
        assert_eq!(cursors.step(1, Direction::Backward, 1), Some(9));
        assert_eq!(cursors.step(9, Direction::Backward, 2), Some(1));
        assert_eq!(cursors.step(9, Direction::Forward, 3), Some(9));
        assert_eq!(
            PlacedCursors::default().step(0, Direction::Forward, 1),
            None
        );
    }

    #[test]
    fn shift_follows_edits_and_merges_cursors_that_meet() {
        let mut cursors = placed(&[0, 2, 5, 8]);
        // 2..6 を 1 文字に: 中の 5 は頭へ寄り、2 と 1 つになる。後ろの 8 は 3 つ前へ
        cursors.shift(&(2..6), 1);
        assert_eq!(cursors.as_slice(), &[0, 2, 5]);
        // ちょうどその位置への挿入は、位置の後ろに入る
        cursors.shift(&(2..2), 3);
        assert_eq!(cursors.as_slice(), &[0, 2, 8]);
    }

    /// 編集（範囲と入れる文字列）を当てたテキスト
    fn edit(text: &str, range: &Range<usize>, inserted: &str) -> String {
        let mut text = text.to_string();
        text.replace_range(range.clone(), inserted);
        text
    }

    /// テキストと、その中の文字の境目の位置（いくつか）と、文字の境目の範囲と入れる文字列
    fn text_and_edit() -> impl Strategy<Value = (String, Vec<usize>, Range<usize>, String)> {
        ("[ab\nあ]{0,12}", "[xy\nい]{0,4}").prop_flat_map(|(text, inserted)| {
            let boundaries: Vec<usize> = (0..=text.len())
                .filter(|&at| text.is_char_boundary(at))
                .collect();
            let pick = proptest::sample::select(boundaries.clone());
            (
                Just(text),
                proptest::collection::vec(pick.clone(), 0..6),
                (pick.clone(), pick),
                Just(inserted),
            )
                .prop_map(|(text, positions, (a, b), inserted)| {
                    (text, positions, a.min(b)..a.max(b), inserted)
                })
        })
    }

    proptest! {
        /// 追従したあとも、昇順・重複なし・テキストの中・文字の境目
        #[test]
        fn shift_keeps_the_cursors_sorted_inside_the_text_on_boundaries(
            (text, positions, range, inserted) in text_and_edit()
        ) {
            let mut cursors = placed(&positions);
            cursors.shift(&range, inserted.len());
            let after = edit(&text, &range, &inserted);
            let slice = cursors.as_slice();
            prop_assert!(slice.windows(2).all(|pair| pair[0] < pair[1]));
            prop_assert!(slice.iter().all(|&at| at <= after.len() && after.is_char_boundary(at)));
        }

        /// 入れてから同じものを消すと、どの位置も元に戻る。消してから入れ直すと、消した範囲の外（頭も）の位置は
        /// 元に戻る
        #[test]
        fn undoing_an_edit_brings_the_cursors_outside_it_back(
            (_text, positions, range, inserted) in text_and_edit()
        ) {
            let start = range.start;
            let mut cursors = placed(&positions);
            cursors.shift(&(start..start), inserted.len());
            cursors.shift(&(start..start + inserted.len()), 0);
            prop_assert_eq!(&cursors, &placed(&positions));

            let mut cursors = placed(&positions);
            cursors.shift(&range, 0);
            cursors.shift(&(start..start), range.len());
            let kept: Vec<usize> = positions
                .iter()
                .copied()
                .filter(|&at| at <= range.start || at > range.end)
                .collect();
            prop_assert!(kept.iter().all(|at| cursors.contains(*at)));
        }
    }
}
