//! ジャンプリスト（`Ctrl-O` で古い位置へ戻り、`Ctrl-I` で新しい位置へ進む）
//!
//! 飛ぶ移動（`G` `gg` `%` `{` `}` `(` `)` `H` `M` `L`、検索 `/` `n` `*`、印へ `'a` `''`、`:s` `:g` `:d` `:>` など）の
//! 前の位置を、覚えた順に最大 [`MAX_JUMPS`] 件持つ。覚えるのは、飛ぶ前の位置の印 `''` を覚えるのと同じ所
//! （Neovim の `setpcmark`。呼ぶ側は `engine/marks.rs`）。位置は印と同じく行番号と行頭からのバイト数（[`Mark`]）で
//! 持ち、編集で行がずれても追いかけない（印と同じ。Neovim と違えている）。
//!
//! 動きは Neovim の既定（`jumpoptions` は `clean` だけで、`stack` ではない）と同じ:
//! - 覚える（[`JumpList::push`]）: 末尾に足し、今いる所を末尾の後ろ（先端）にする。戻っている途中で覚えても、
//!   先の位置は切らない。[`MAX_JUMPS`] 件を超えたら一番古いものを捨てる。同じ行の位置もそのまま足す
//! - たどる（[`JumpList::go`]）: まず詰める（同じ行の位置が後ろにあれば、前のものを捨てる。先端にいて、最後の
//!   位置がカーソルの行なら、それも捨てる）。回数分たどれなければ何もしない。先端から戻るときは、今の位置を
//!   末尾に覚えてから戻る（`Ctrl-I` で戻ってこられる。`''` もこの位置にする）
//!
//! 詰めるのを覚えるときでなくたどるときにするのも Neovim と同じ（[`MAX_JUMPS`] 件を超えたときに捨てるものが変わる）。

use std::collections::VecDeque;

use super::state::Mark;
use crate::pattern::Direction;
use crate::text::TextSource;

/// 覚える位置の数（Neovim の `JUMPLISTSIZE`）
pub const MAX_JUMPS: usize = 100;

/// 位置 `at` の行と、行頭からのバイト数（印と同じ形）
pub(super) fn place_of<T: TextSource + ?Sized>(text: &T, at: usize) -> Mark {
    let line = text.line_of(at);
    Mark {
        line,
        column: at - text.line_start(line),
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

/// 取っておいた `''` とジャンプリスト（[`crate::vim::Vim::kept_jumps`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptJumps {
    pub(super) context: Option<Mark>,
    /// まだ決めていない 1 つ前の `''`（Neovim の `w_prev_pcmark`。[`Self::settle`] で決める）
    pub(super) previous_context: Option<Mark>,
    pub(super) jumps: JumpList,
}

impl KeptJumps {
    /// 取っておいた `''` を、カーソル（`cursor`）で決める（Neovim の `checkpcmark`）: まだ決めていない 1 つ前の `''` が
    /// あり、カーソルが `''` と同じなら、`''` をそれに戻す。1 つ前のものは忘れる（2 度目からは何もしない）。
    ///
    /// Shell の `:g/pattern/norm` が、最初の行の最初のコマンドを打ち終えたときに呼ぶ（[`crate::vim::Vim::ended_command`]。
    /// 取っておいたものは、`:g` が覚えた始める前の位置を `''` にし、その前の `''` を決めていないものとして持つ）
    pub fn settle<T: TextSource + ?Sized>(&mut self, text: &T, cursor: usize) {
        if let Some(previous) = self.previous_context.take()
            && self.context == Some(place_of(text, cursor))
        {
            self.context = Some(previous);
        }
    }
}

/// [`JumpList::go`] の結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Went {
    /// 行き先。たどれなければ `None`
    pub to: Option<Mark>,
    /// 先端から戻ろうとしたので、今の位置を覚えた（`''` もこの位置にする。たどれなくても覚えることがある）
    pub remembered: bool,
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

    /// 回数分たどる（`Backward` は `Ctrl-O`、`Forward` は `Ctrl-I`）。`cursor` は今の位置（Neovim の `get_jumplist`）
    pub fn go(&mut self, direction: Direction, count: usize, cursor: Mark) -> Went {
        self.clean(cursor.line);
        let nowhere = Went {
            to: None,
            remembered: false,
        };
        let Some(target) = self.step(self.index, direction, count) else {
            return nowhere;
        };
        let mut index = target;
        let mut remembered = false;
        if self.index == self.places.len() {
            // 先端から戻る: 今の位置を覚えてから、覚えた位置を飛ばして数える（足して一番古いものを捨てたなら、
            // 1 つずれてたどれないことがある）
            self.push(cursor);
            remembered = true;
            let Some(after_push) = self.step(self.index - 1, direction, count) else {
                return Went {
                    to: None,
                    remembered,
                };
            };
            index = after_push;
        }
        self.index = index;
        Went {
            to: self.places.get(index).copied(),
            remembered,
        }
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
    /// （戻っても動かない位置へ戻らないように）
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

    /// 覚えている位置（古い順）
    #[cfg(test)]
    pub(super) fn places(&self) -> Vec<Mark> {
        self.places.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(line: usize, column: usize) -> Mark {
        Mark { line, column }
    }

    /// 行 `lines` の行頭を順に覚えたジャンプリスト
    fn pushed(lines: &[usize]) -> JumpList {
        let mut list = JumpList::default();
        for &line in lines {
            list.push(at(line, 0));
        }
        list
    }

    fn lines(list: &JumpList) -> Vec<usize> {
        list.places().iter().map(|place| place.line).collect()
    }

    /// `3G5G7G` のあと（覚えたのは 1・3・5 行目、カーソルは 7 行目）: `Ctrl-O` で 5・3・1 行目と戻り、`Ctrl-I` で
    /// 進む。先端から戻るときに今の 7 行目を覚えるので、`Ctrl-I` で 7 行目まで進める。先端でさらに進めない
    #[test]
    fn going_back_remembers_the_cursor_and_going_forward_returns_to_it() {
        let mut list = pushed(&[0, 2, 4]);
        let back = list.go(Direction::Backward, 1, at(6, 0));
        assert_eq!(
            back,
            Went {
                to: Some(at(4, 0)),
                remembered: true
            }
        );
        assert_eq!(lines(&list), [0, 2, 4, 6]);
        assert_eq!(list.go(Direction::Backward, 1, at(4, 0)).to, Some(at(2, 0)));
        assert_eq!(list.go(Direction::Backward, 1, at(2, 0)).to, Some(at(0, 0)));
        assert_eq!(list.go(Direction::Backward, 1, at(0, 0)).to, None);
        assert_eq!(list.go(Direction::Forward, 3, at(0, 0)).to, Some(at(6, 0)));
        let forward = list.go(Direction::Forward, 1, at(6, 0));
        assert_eq!(forward.to, None);
        assert!(!forward.remembered);
    }

    /// 回数: たどれる分より多ければ動かない（途中まで動かない）。先端で戻れなければ、今の位置も覚えない
    #[test]
    fn a_count_too_large_goes_nowhere() {
        let mut list = pushed(&[0, 2, 4]);
        assert_eq!(
            list.go(Direction::Backward, 4, at(6, 0)),
            Went {
                to: None,
                remembered: false
            }
        );
        assert_eq!(lines(&list), [0, 2, 4]);
        assert_eq!(list.go(Direction::Backward, 3, at(6, 0)).to, Some(at(0, 0)));
        assert_eq!(list.go(Direction::Forward, 4, at(0, 0)).to, None);
        assert_eq!(list.go(Direction::Forward, 2, at(0, 0)).to, Some(at(4, 0)));
    }

    /// 空なら何もしない
    #[test]
    fn an_empty_list_goes_nowhere() {
        let mut list = JumpList::default();
        for direction in [Direction::Backward, Direction::Forward] {
            assert_eq!(list.go(direction, 1, at(3, 0)).to, None);
        }
        assert_eq!(list, JumpList::default());
    }

    /// 戻っている途中で覚えても、先は切らずに末尾に足す（`3G5G7G` `Ctrl-O` `Ctrl-O` `2G` のあと、Neovim は
    /// 1・5・7・3 行目。同じ 3 行目の前のものは、たどるときに詰める）
    #[test]
    fn a_jump_in_the_middle_is_added_at_the_end() {
        let mut list = pushed(&[0, 2, 4]);
        list.go(Direction::Backward, 1, at(6, 0));
        list.go(Direction::Backward, 1, at(4, 0));
        list.push(at(2, 0));
        assert_eq!(lines(&list), [0, 2, 4, 6, 2]);
        assert_eq!(list.go(Direction::Backward, 1, at(1, 0)).to, Some(at(2, 0)));
        assert_eq!(lines(&list), [0, 4, 6, 2, 1]);
        assert_eq!(list.go(Direction::Backward, 1, at(2, 0)).to, Some(at(6, 0)));
        assert_eq!(list.go(Direction::Backward, 1, at(6, 0)).to, Some(at(4, 0)));
    }

    /// 同じ行の位置は、後ろのもの（列も後ろのもの）を残す。先端にいて最後の位置がカーソルの行なら捨てる
    /// （`3G5G3G` の `Ctrl-O` は 5 行目へ。Neovim と同じ）
    #[test]
    fn places_on_the_same_line_are_kept_once() {
        let mut list = JumpList::default();
        list.push(at(0, 1));
        list.push(at(2, 1));
        list.push(at(0, 5));
        list.push(at(4, 1));
        list.push(at(2, 3));
        assert_eq!(list.go(Direction::Backward, 1, at(9, 0)).to, Some(at(2, 3)));
        assert_eq!(list.places(), [at(0, 5), at(4, 1), at(2, 3), at(9, 0)]);

        let mut list = pushed(&[0, 2, 4]);
        // 先端で、最後の位置（5 行目）にカーソルがある
        assert_eq!(list.go(Direction::Backward, 1, at(4, 2)).to, Some(at(2, 0)));
        assert_eq!(lines(&list), [0, 2, 4]);

        let mut list = pushed(&[0, 4, 2]);
        assert_eq!(list.go(Direction::Backward, 1, at(2, 0)).to, Some(at(4, 0)));
        assert_eq!(list.go(Direction::Backward, 1, at(4, 0)).to, Some(at(0, 0)));
        assert_eq!(list.go(Direction::Backward, 1, at(0, 0)).to, None);
    }

    /// 100 件を超えたら一番古いものを捨てる
    #[test]
    fn the_oldest_place_is_dropped_past_the_limit() {
        let lines_up_to: Vec<usize> = (0..=MAX_JUMPS).collect();
        let mut list = pushed(&lines_up_to);
        assert_eq!(list.places().len(), MAX_JUMPS);
        assert_eq!(list.places()[0], at(1, 0));
        // 先端から 100 戻ろうとすると、今の位置を覚えて一番古いものを捨てるので、たどれない（覚えたまま）
        let went = list.go(Direction::Backward, MAX_JUMPS, at(500, 0));
        assert_eq!(
            went,
            Went {
                to: None,
                remembered: true
            }
        );
        assert_eq!(list.places()[0], at(2, 0));
        assert_eq!(list.places().last(), Some(&at(500, 0)));
        assert_eq!(
            list.go(Direction::Backward, MAX_JUMPS - 1, at(500, 0)).to,
            Some(at(2, 0))
        );
    }

    /// Neovim の `get_jumplist` と `cleanup_jumplist` をそのまま写したもの（比べる相手）
    #[derive(Debug, Clone, Default)]
    struct Reference {
        list: Vec<Mark>,
        index: usize,
    }

    impl Reference {
        fn push(&mut self, place: Mark) {
            self.list.push(place);
            if self.list.len() > MAX_JUMPS {
                self.list.remove(0);
            }
            self.index = self.list.len();
        }

        fn cleanup(&mut self, cursor_line: usize) {
            let mut to = 0;
            let len = self.list.len();
            for from in 0..len {
                if self.index == from {
                    self.index = to;
                }
                let duplicate = (from + 1..len).any(|i| self.list[i].line == self.list[from].line);
                if !duplicate {
                    self.list[to] = self.list[from];
                    to += 1;
                }
            }
            if self.index == len {
                self.index = to;
            }
            self.list.truncate(to);
            if !self.list.is_empty()
                && self.index == self.list.len()
                && self.list.last().unwrap().line == cursor_line
            {
                self.list.pop();
                self.index -= 1;
            }
        }

        fn go(&mut self, count: isize, cursor: Mark) -> Option<Mark> {
            let signed = |value: usize| isize::try_from(value).unwrap();
            self.cleanup(cursor.line);
            let len = signed(self.list.len());
            if len == 0 {
                return None;
            }
            let index = signed(self.index);
            if index + count < 0 || index + count >= len {
                return None;
            }
            if self.index == self.list.len() {
                self.push(cursor);
                self.index -= 1;
                if signed(self.index) + count < 0 {
                    return None;
                }
            }
            self.index = usize::try_from(signed(self.index) + count).unwrap();
            Some(self.list[self.index])
        }
    }

    /// 操作: 覚える（行・列）か、たどる（回数。負なら戻る）。どちらもカーソルの行を添える
    #[derive(Debug, Clone)]
    enum Op {
        Push(usize, usize),
        Go(isize, usize),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0usize..8, 0usize..3).prop_map(|(line, column)| Op::Push(line, column)),
            (-4isize..=4, 0usize..8)
                .prop_filter("回数は 0 でない", |(count, _)| *count != 0)
                .prop_map(|(count, line)| Op::Go(count, line)),
        ]
    }

    proptest! {
        /// どんな操作の並びでも、Neovim を写したものと同じ所へ行き、同じものを覚えている。今いる所はいつも
        /// 覚えた位置の中か先端
        #[test]
        fn behaves_like_neovim(ops in proptest::collection::vec(op(), 0..60)) {
            let mut list = JumpList::default();
            let mut reference = Reference::default();
            for op in ops {
                match op {
                    Op::Push(line, column) => {
                        list.push(at(line, column));
                        reference.push(at(line, column));
                    }
                    Op::Go(count, line) => {
                        let direction = if count < 0 { Direction::Backward } else { Direction::Forward };
                        let went = list.go(direction, count.unsigned_abs(), at(line, 0));
                        prop_assert_eq!(went.to, reference.go(count, at(line, 0)));
                    }
                }
                prop_assert_eq!(list.places(), reference.list.clone());
                prop_assert_eq!(list.index, reference.index);
                prop_assert!(list.index <= list.places.len());
                prop_assert!(list.places.len() <= MAX_JUMPS);
            }
        }

        /// 覚えすぎても 100 件を超えない
        #[test]
        fn never_holds_more_than_the_limit(lines in proptest::collection::vec(0usize..1000, 0..300)) {
            let mut list = JumpList::default();
            for line in lines {
                list.push(at(line, 0));
                prop_assert!(list.places.len() <= MAX_JUMPS);
                prop_assert_eq!(list.index, list.places.len());
            }
        }
    }
}
