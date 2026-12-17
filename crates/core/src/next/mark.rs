//! 印（`ma` `'a` `` `a ``）・飛ぶ前の位置（`''`）・ジャンプリスト（`Ctrl-O` `Ctrl-I`）。
//!
//! 位置は行と、行頭からのバイト数（[`Mark`]）で持つ。編集で行がずれたら、`machine` が行を追う
//! （[`super::renumber`]。Neovim と同じく、消えた行の `'a`〜`'z` と `''` は消し、ジャンプリストは消えた所の行へ
//! 寄せる。行の中の編集では列を動かさない）。元に戻す・やり直すでは追わないので、使うときに、今のテキストの中へ
//! 丸める（[`Mark::offset`]）。
//!
//! ジャンプリストの動きは Neovim の既定（`jumpoptions` は `clean` だけ）と同じ:
//! - 覚える（[`JumpList::push`]）: 末尾に足し、今いる所を末尾の後ろ（先端）にする。戻っている途中で覚えても、
//!   先の位置は切らない。`MAX_JUMPS` 件を超えたら一番古いものを捨てる
//! - たどる（[`JumpList::go`]）: まず詰める（同じ行の位置が後ろにあれば、前のものを捨てる。先端にいて、最後の
//!   位置がカーソルの行なら、それも捨てる）。回数分たどれなければ何もしない。先端から戻るときは、今の位置を
//!   末尾に覚えてから戻る（`Ctrl-I` で戻ってこられる）

use std::collections::{BTreeMap, VecDeque};

use super::renumber::{OnRemoved, Renumbering};
use super::text::VimText;
use crate::pattern::Direction;
use crate::text::TextSource;

/// 覚える位置の数（Neovim の `JUMPLISTSIZE`）
const MAX_JUMPS: usize = 100;

/// 印の位置: 行と、行頭からのバイト数
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub line: usize,
    pub column: usize,
}

impl Mark {
    /// 位置 `at` の印
    pub fn at<T: TextSource + ?Sized>(text: &VimText<'_, T>, at: usize) -> Self {
        let line = text.line(at);
        Self {
            line,
            column: at.saturating_sub(text.line_range(line).start),
        }
    }

    /// 今のテキストでの位置。行は最後の行まで、列は行の長さまでに丸め、文字の途中なら頭へ寄せる
    pub fn offset<T: TextSource + ?Sized>(self, text: &VimText<'_, T>) -> usize {
        let range = text.line_range(self.line.min(text.last_line()));
        text.char_start(range.start.saturating_add(self.column).min(range.end))
    }
}

/// 利用者が付けた印と、飛ぶ前の位置
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marks {
    /// `a`〜`z`
    letters: BTreeMap<char, Mark>,
    /// `''`
    context: Option<Mark>,
}

impl Marks {
    pub fn set_letter(&mut self, letter: char, mark: Mark) {
        self.letters.insert(letter, mark);
    }

    #[must_use]
    pub fn letter(&self, letter: char) -> Option<Mark> {
        self.letters.get(&letter).copied()
    }

    pub fn set_context(&mut self, mark: Mark) {
        self.context = Some(mark);
    }

    #[must_use]
    pub const fn context(&self) -> Option<Mark> {
        self.context
    }

    /// 編集に合わせて動かす（消えた行の印は消す）
    pub(super) fn renumber(&mut self, renumbering: &Renumbering) {
        self.letters = std::mem::take(&mut self.letters)
            .into_iter()
            .filter_map(|(letter, mark)| {
                Some((letter, renumbering.mark(mark, OnRemoved::Dropped)?))
            })
            .collect();
        self.context = self
            .context
            .and_then(|mark| renumbering.mark(mark, OnRemoved::Dropped));
    }
}

/// 覚えた位置と、今いる所
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JumpList {
    /// 古い順
    places: VecDeque<Mark>,
    /// 今いる所（`places` の添字）。`places.len()` なら先端（戻っていない）
    index: usize,
}

impl JumpList {
    /// 飛ぶ前の位置を覚える（Neovim の `setpcmark` のジャンプリストの所）
    pub fn push(&mut self, place: Mark) {
        if self.places.len() == MAX_JUMPS {
            self.places.pop_front();
        }
        self.places.push_back(place);
        self.index = self.places.len();
    }

    /// 編集に合わせて動かす（消えた行の位置は、消えた所の行へ寄せる）
    pub(super) fn renumber(&mut self, renumbering: &Renumbering) {
        for place in &mut self.places {
            if let Some(mark) = renumbering.mark(*place, OnRemoved::Kept) {
                *place = mark;
            }
        }
    }

    /// 先端にいる（まだ `Ctrl-O` で戻っていない）
    #[must_use]
    pub fn at_tip(&self) -> bool {
        self.index == self.places.len()
    }

    /// 回数分たどった行き先（`Backward` は `Ctrl-O`、`Forward` は `Ctrl-I`）。`cursor` は今の位置。たどれなければ
    /// `None`（Neovim の `get_jumplist`）
    pub fn go(&mut self, direction: Direction, count: usize, cursor: Mark) -> Option<Mark> {
        self.clean(cursor.line);
        let target = self.step(self.index, direction, count)?;
        let mut index = target;
        if self.index == self.places.len() {
            // 先端から戻る: 今の位置を覚えてから、覚えた位置を飛ばして数える（足して一番古いものを捨てたなら、
            // 1 つずれてたどれないことがある）
            self.push(cursor);
            index = self.step(self.index - 1, direction, count)?;
        }
        self.index = index;
        self.places.get(index).copied()
    }

    /// `from` から回数分たどった添字。覚えた位置の外に出るなら `None`
    fn step(&self, from: usize, direction: Direction, count: usize) -> Option<usize> {
        let to = match direction {
            Direction::Backward => from.checked_sub(count)?,
            Direction::Forward => from.checked_add(count)?,
        };
        (to < self.places.len()).then_some(to)
    }

    /// 詰める（Neovim の `cleanup_jumplist`）: 後ろに同じ行の位置があるものを捨てる（今いる所は、捨てたものを
    /// 指していたら次に残るものへ）。先端にいて、最後の位置がカーソルの行（`cursor_line`）なら、それも捨てる
    fn clean(&mut self, cursor_line: usize) {
        let at_tip = self.index == self.places.len();
        let mut kept = VecDeque::with_capacity(self.places.len());
        let mut index = self.index;
        for (from, place) in self.places.iter().enumerate() {
            if from == self.index {
                index = kept.len();
            }
            let repeated = self
                .places
                .iter()
                .skip(from + 1)
                .any(|later| later.line == place.line);
            if !repeated {
                kept.push_back(*place);
            }
        }
        self.places = kept;
        self.index = if at_tip { self.places.len() } else { index };
        if at_tip
            && self
                .places
                .back()
                .is_some_and(|last| last.line == cursor_line)
        {
            self.places.pop_back();
            self.index = self.places.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize) -> Mark {
        Mark { line, column: 0 }
    }

    #[test]
    fn going_back_from_the_tip_remembers_where_it_was() {
        let mut jumps = JumpList::default();
        jumps.push(at(1));
        jumps.push(at(5));
        assert_eq!(jumps.go(Direction::Backward, 1, at(9)), Some(at(5)));
        assert_eq!(jumps.go(Direction::Backward, 1, at(5)), Some(at(1)));
        assert_eq!(jumps.go(Direction::Forward, 2, at(1)), Some(at(9)));
    }

    #[test]
    fn places_on_the_same_line_are_kept_once() {
        let mut jumps = JumpList::default();
        jumps.push(at(1));
        jumps.push(at(3));
        jumps.push(at(1));
        assert_eq!(jumps.go(Direction::Backward, 1, at(7)), Some(at(1)));
        assert_eq!(jumps.go(Direction::Backward, 1, at(1)), Some(at(3)));
        assert_eq!(jumps.go(Direction::Backward, 1, at(3)), None);
    }

    #[test]
    fn going_too_far_does_nothing() {
        let mut jumps = JumpList::default();
        jumps.push(at(2));
        assert_eq!(jumps.go(Direction::Forward, 1, at(4)), None);
        assert_eq!(jumps.go(Direction::Backward, 3, at(4)), None);
    }
}
