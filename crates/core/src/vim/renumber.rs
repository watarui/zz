//! 行を追う: 編集の前の行が、編集のあとにどの行になるか（[`Renumbering`]）。`machine` が編集を当てるたびに、
//! 行ごとの枠（`:g`・範囲付きの `:norm`・行単位の Visual の `@`）のまだ当てていない行と、印（`'a`・`''`・`'<`
//! `'>`・ジャンプリスト・`gi` の位置）の行を直すのに使う。
//!
//! 編集 1 つについて、頭の行を s、終わりの行を e、足す文字列の改行の数を n として、行 X を次のように扱い、全部の
//! 編集のずれを足し合わせる。行数が変わらない編集（n = e − s）は飛ばす。
//!
//! | 編集 | 行 X の扱い |
//! | --- | --- |
//! | X < s | そのまま |
//! | X > e | n −（e − s）だけずらす |
//! | s < X < e | 消える |
//! | s = e で、範囲が空・行頭にある・足す文字列が改行で終わる（`O` `P`） | X = s は n だけ下へ |
//! | s = e のほか（行の中の編集） | X = s はそのまま |
//! | s < e で、範囲が行頭から行頭まで、足す文字列が空か改行で終わる（`dd`） | s は消え、e は s + n へ |
//! | s < e で、範囲が s の行末（改行）からテキストの終わりまでで、足す文字列が空（改行で終わらない最後の行を、前の行の改行ごと消す） | s は残り、s の下から e までが消える |
//! | s < e で、範囲が行頭からテキストの終わりまでで、足す文字列が空（全部の行を消す） | s も e も消える |
//! | s < e のほか（`J`。行末の改行を消す） | s は残り、e は s につながる（足す文字列に改行があれば消える） |
//!
//! 印は Neovim と同じく、消えた行の `'a`〜`'z`・`''`・`gi` の位置は消し、`'<` `'>` とジャンプリストは消えた所の行へ
//! 寄せる。つながった行の印は、つないだ行の、残った文字の列へ動く（`J` が消した字下げの中の印は、残った文字の頭へ）。
//! 行の中の編集では、列は動かさない
//!
//! `:m` は、足すと消すの 2 つの編集だが、印は Neovim と同じく、移した行と一緒に行き先へ動く（[`MovedLines`]）。
//! 行ごとの枠の行は、移した行を消えたとみて流さない（どちらも Neovim と同じ）

use std::ops::Range;

use super::mark::Mark;
#[cfg(test)]
use crate::text::RopeText;
use crate::text::{Edit, TextSource};

/// 1 つのコマンドの編集が、行の番号をどう変えるか（行の数を変える編集だけを、頭の行の順に持つ）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Renumbering {
    shifts: Vec<LineShift>,
    /// `:m` の編集なら、移した行（印だけが使う）
    moved: Option<MovedLines>,
}

/// `:m` で移した行（どれも当てる前の行の番号）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MovedLines {
    pub lines: Range<usize>,
    /// この行の前へ移す（移す範囲の外）
    pub before: usize,
}

/// 行の数を変える編集 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LineShift {
    /// 頭の行（s）
    first: usize,
    /// 終わりの行（e）
    last: usize,
    shape: Shape,
    /// 終わりの行より下の行をずらす数（n −（e − s））
    moved: isize,
}

/// 編集の形（s と e の行の扱いを決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// 範囲が空で行頭にあり、足す文字列が改行で終わる（`O` `P`）: s は n だけ下へ
    OpensAbove,
    /// s = e のほか（行の中で改行を足す）: s はそのまま
    InLine,
    /// 行頭から行頭までを、空か改行で終わる文字列で置き換える（`dd`）: s から e の前までが消え、e は s + n へ
    WholeLines,
    /// s の行末（改行）からテキストの終わりまでを空にする（改行で終わらない最後の行を、前の行の改行ごと消す）:
    /// s は残り、s の下から e までが消える
    BelowToTheEnd,
    /// 行頭からテキストの終わりまでを空にする（全部の行を消す）: s から e までが消える
    ToTheEnd,
    /// 改行を足さずに、s と e をつなぐ（`J`）: s は残り、s と e の間が消え、e は s につながる
    Joins {
        /// e の残った文字の頭の、編集のあとの s の行頭からのバイト数
        kept: usize,
        /// e の残った文字の頭の、e の行頭からのバイト数（e の行頭からここまでが消えた）
        removed: usize,
    },
    /// 行の途中から次の行へ、改行を含む文字列で置き換える: s は残り、s の後ろから e までが消える
    Splices,
}

/// 1 つの編集が、行 X をどうするか
enum Effect {
    Shift(isize),
    Removed,
    Joined { kept: usize, removed: usize },
}

/// 編集の前の行（と列）が、編集のあとにどうなるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// この行へ（列はそのまま）
    Line(usize),
    /// 消えた（`at` は、消えた所の、編集のあとの行）
    Removed { at: usize },
    /// 前の行につながった（編集のあとの行と列）
    Joined { line: usize, column: usize },
}

/// 消えた行の印をどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OnRemoved {
    /// 消す（`'a`〜`'z`・`''`・`gi` の位置。Neovim の `one_adjust`）
    Dropped,
    /// 消えた所の行へ寄せる（`'<` `'>`・ジャンプリスト。Neovim の `one_adjust_nodel`）
    Kept,
}

impl MovedLines {
    /// 移す前の行 `line` が、移したあとにどの行になるか（移した行は行き先へ、間の行は移した行の数だけずれる）
    const fn line(&self, line: usize) -> usize {
        let Range { start, end } = self.lines;
        let count = end - start;
        if start <= line && line < end {
            if self.before <= start {
                line - start + self.before
            } else {
                line + self.before - end
            }
        } else if self.before <= line && line < start {
            line + count
        } else if end <= line && line < self.before {
            line - count
        } else {
            line
        }
    }
}

impl LineShift {
    /// 行の数を変えない編集なら `None`
    fn new<T: TextSource + ?Sized>(edit: &Edit, before: &T) -> Option<Self> {
        let (start, end) = (edit.range.start, edit.range.end);
        let (first, last) = (before.line_of(start), before.line_of(end));
        let added = edit.text.matches('\n').count();
        if added == last - first {
            return None;
        }
        let moved = isize::try_from(added).ok()? - isize::try_from(last - first).ok()?;
        let (first_start, last_start) = (before.line_start(first), before.line_start(last));
        let shape = if first == last {
            if start == end && start == first_start && edit.text.ends_with('\n') {
                Shape::OpensAbove
            } else {
                Shape::InLine
            }
        } else if start == first_start
            && end == last_start
            && (edit.text.is_empty() || edit.text.ends_with('\n'))
        {
            // 足す文字列が改行で終わらなければ、行を丸ごと置き換えたのでなく、空の行 e とつないだ（下の `Joins`）
            Shape::WholeLines
        } else if end == before.len()
            && edit.text.is_empty()
            && start == first_start + before.line(first).len()
        {
            // s が空の行なら、s の行頭からでもあり、全部の行を消す編集と見分けられない。s を残す方に読む
            Shape::BelowToTheEnd
        } else if start == first_start && end == before.len() && edit.text.is_empty() {
            Shape::ToTheEnd
        } else if added > 0 {
            Shape::Splices
        } else if start == first_start && end == last_start + before.line(last).len() {
            // 行を丸ごとつないだ文字列で置き換える（`J` `:j`）: e の終わりと、足す文字列の終わりで同じ所が残った
            let tail = before.slice(last_start..end);
            let same = common_suffix(&tail, &edit.text);
            Shape::Joins {
                kept: edit.text.len() - same,
                removed: tail.len() - same,
            }
        } else {
            Shape::Joins {
                kept: start - first_start + edit.text.len(),
                removed: end - last_start,
            }
        };
        Some(Self {
            first,
            last,
            shape,
            moved,
        })
    }

    /// 1 行ずつ確かめる行（頭の行から、どれも `moved` だけずれる行の前まで）
    pub(super) fn window(&self) -> Range<usize> {
        self.first..self.threshold().max(self.first)
    }

    /// [`Self::window`] より下の行がずれる数
    pub(super) const fn moved(&self) -> isize {
        self.moved
    }

    /// この編集 1 つだけで、編集の前の行 `line` が、編集のあとにどの行になるか（消えたか、前の行につながったら
    /// `None`）
    pub(super) fn line(&self, line: usize) -> Option<usize> {
        match self.effect(line) {
            Effect::Shift(moved) => line.checked_add_signed(moved),
            Effect::Removed | Effect::Joined { .. } => None,
        }
    }

    /// これより下の行（この行も）は、どれも `moved` だけずれる
    const fn threshold(&self) -> usize {
        match self.shape {
            Shape::OpensAbove => self.first,
            Shape::InLine => self.first + 1,
            Shape::WholeLines => self.last,
            Shape::BelowToTheEnd | Shape::ToTheEnd | Shape::Joins { .. } | Shape::Splices => {
                self.last + 1
            }
        }
    }

    fn effect(&self, line: usize) -> Effect {
        if line < self.first {
            return Effect::Shift(0);
        }
        if line >= self.threshold() {
            return Effect::Shift(self.moved);
        }
        match self.shape {
            Shape::InLine => Effect::Shift(0),
            Shape::BelowToTheEnd | Shape::Joins { .. } | Shape::Splices if line == self.first => {
                Effect::Shift(0)
            }
            Shape::Joins { kept, removed } if line == self.last => Effect::Joined { kept, removed },
            _ => Effect::Removed,
        }
    }
}

impl Renumbering {
    /// 編集 `edits`（重ならず、どれも当てる前のテキスト `before` の座標。並びは問わない）が行の番号をどう変えるか
    pub(super) fn new<T: TextSource + ?Sized>(edits: &[Edit], before: &T) -> Self {
        let mut shifts: Vec<LineShift> = edits
            .iter()
            .filter_map(|edit| LineShift::new(edit, before))
            .collect();
        shifts.sort_by_key(|shift| shift.first);
        Self {
            shifts,
            moved: None,
        }
    }

    /// `:m` の編集として、印を `moved` に合わせて動かす
    pub(super) fn with_moved(self, moved: Option<MovedLines>) -> Self {
        Self { moved, ..self }
    }

    /// どの行の番号も変えない
    pub(super) fn is_empty(&self) -> bool {
        self.shifts.is_empty() && self.moved.is_none()
    }

    /// 編集 1 つずつの行の変え方を、下の編集から順に。この順に 1 つずつ当てると、どの編集も、それより上の行を
    /// 変えないので、まだ当てていない編集の行の番号は、当てる前のテキストのまま読める（行ごとの枠の行の列を、
    /// 編集ごとに直すため。間の行を 1 行ずつ追わずに済む）
    pub(super) fn bottom_up(&self) -> impl Iterator<Item = &LineShift> {
        self.shifts.iter().rev()
    }

    /// 編集の前の行 `line` が、編集のあとにどの行になるか（消えたか、前の行につながったら `None`）
    #[cfg(test)]
    pub(super) fn line(&self, line: usize) -> Option<usize> {
        match self.fate(line, 0) {
            Fate::Line(line) => Some(line),
            Fate::Removed { .. } | Fate::Joined { .. } => None,
        }
    }

    /// 印 `mark` の、編集のあとの位置（消えた行の印は `removed` で決める）
    pub(super) fn mark(&self, mark: Mark, removed: OnRemoved) -> Option<Mark> {
        if let Some(moved) = &self.moved {
            let line = moved.line(mark.line);
            return Some(Mark { line, ..mark });
        }
        match self.fate(mark.line, mark.column) {
            Fate::Line(line) => Some(Mark { line, ..mark }),
            Fate::Removed { at } => {
                (removed == OnRemoved::Kept).then_some(Mark { line: at, ..mark })
            }
            Fate::Joined { line, column } => Some(Mark { line, column }),
        }
    }

    fn fate(&self, line: usize, column: usize) -> Fate {
        let mut delta = 0isize;
        for (index, shift) in self.shifts.iter().enumerate() {
            match shift.effect(line) {
                Effect::Shift(moved) => delta += moved,
                Effect::Removed => {
                    let above: isize = self.shifts[..index].iter().map(|shift| shift.moved).sum();
                    let at = shift.first.saturating_add_signed(above);
                    return Fate::Removed { at };
                }
                Effect::Joined { kept, removed } => {
                    // 消した字下げの中の列は、残った文字の頭へ（Neovim の `mark_col_adjust`）
                    let column = kept + column.saturating_sub(removed);
                    return match self.fate(shift.first, column) {
                        Fate::Line(line) => Fate::Joined { line, column },
                        moved @ (Fate::Joined { .. } | Fate::Removed { .. }) => moved,
                    };
                }
            }
        }
        Fate::Line(line.saturating_add_signed(delta))
    }
}

/// `a` と `b` の終わりから同じ文字の、バイト数
fn common_suffix(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

/// 編集の前のテキスト `before` の行 `line` が、編集 `edits` を当てたあとにどの行になるか（その行が消えたか、前の
/// 行につながったら `None`）
#[cfg(test)]
pub(super) fn shifted(line: usize, edits: &[Edit], before: &RopeText) -> Option<usize> {
    Renumbering::new(edits, before).line(line)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// 行 `line` を、`text` に `edits` を当てたあとで追った行
    fn follow(text: &str, edits: &[Edit], line: usize) -> Option<usize> {
        shifted(line, edits, &RopeText::new(text))
    }

    #[test]
    fn deleting_a_line_removes_it_and_pulls_the_lines_below_up() {
        // `dd` の 2 行目（"b\n"）
        let edits = [Edit::new(2..4, "")];
        assert_eq!(follow("a\nb\nc\n", &edits, 0), Some(0));
        assert_eq!(follow("a\nb\nc\n", &edits, 1), None);
        assert_eq!(follow("a\nb\nc\n", &edits, 2), Some(1));
    }

    #[test]
    fn opening_a_line_above_pushes_that_line_down() {
        // `O` の 2 行目（行頭に "new\n"）
        let edits = [Edit::new(2..2, "new\n")];
        assert_eq!(follow("a\nb\nc", &edits, 0), Some(0));
        assert_eq!(follow("a\nb\nc", &edits, 1), Some(2));
        assert_eq!(follow("a\nb\nc", &edits, 2), Some(3));
    }

    #[test]
    fn a_newline_typed_inside_a_line_keeps_that_line() {
        // 2 行目の "bc" の間で改行
        let edits = [Edit::new(3..3, "\n")];
        assert_eq!(follow("a\nbc\nd", &edits, 1), Some(1));
        assert_eq!(follow("a\nbc\nd", &edits, 2), Some(3));
    }

    #[test]
    fn joining_keeps_the_first_line_and_removes_the_joined_one() {
        // `J` の 1 行目（"a\n  b" の改行と字下げを空白に）
        let edits = [Edit::new(1..4, " ")];
        assert_eq!(follow("a\n  b\nc", &edits, 0), Some(0));
        assert_eq!(follow("a\n  b\nc", &edits, 1), None);
        assert_eq!(follow("a\n  b\nc", &edits, 2), Some(1));
    }

    #[test]
    fn joining_an_empty_line_keeps_the_first_line() {
        // `J` `:j` の 1 行目（"a\n" と空の行を "a" に。範囲は行頭から次の行頭までで `dd` と同じだが、足す文字列が
        // 改行で終わらない）
        let edits = [Edit::new(0..2, "a")];
        assert_eq!(follow("a\n\nc", &edits, 0), Some(0));
        assert_eq!(follow("a\n\nc", &edits, 1), None);
        assert_eq!(follow("a\n\nc", &edits, 2), Some(1));
    }

    #[test]
    fn deleting_the_last_line_without_a_newline_keeps_the_line_above() {
        // 改行で終わらない最後の行を消す（前の行の改行ごと）
        let edits = [Edit::new(3..5, "")];
        assert_eq!(follow("a\nb\nc", &edits, 1), Some(1));
        assert_eq!(follow("a\nb\nc", &edits, 2), None);
    }

    #[test]
    fn a_mark_on_a_deleted_last_line_without_a_newline_is_dropped() {
        let renumbering = Renumbering::new(&[Edit::new(3..5, "")], &RopeText::new("a\nb\nc"));
        let mark = Mark { line: 2, column: 0 };
        assert_eq!(renumbering.mark(mark, OnRemoved::Dropped), None);
        assert_eq!(
            renumbering.mark(mark, OnRemoved::Kept),
            Some(Mark { line: 1, column: 0 })
        );
    }

    #[test]
    fn deleting_the_last_line_below_an_empty_line_keeps_the_empty_line() {
        // 前の行が空なので、前の行の改行から消す範囲は、前の行の行頭からでもある
        let edits = [Edit::new(2..4, "")];
        assert_eq!(follow("a\n\nc", &edits, 1), Some(1));
        assert_eq!(follow("a\n\nc", &edits, 2), None);
    }

    #[test]
    fn deleting_every_line_without_a_newline_removes_the_first_line_too() {
        let edits = [Edit::new(0..3, "")];
        assert_eq!(follow("a\nb", &edits, 0), None);
        assert_eq!(follow("a\nb", &edits, 1), None);
    }

    #[test]
    fn clearing_the_only_line_keeps_it_as_an_empty_line() {
        // 行の中を消す編集（`S`）と同じ形なので、行は残る
        let edits = [Edit::new(0..1, "")];
        assert_eq!(follow("a", &edits, 0), Some(0));
    }

    #[test]
    fn edits_that_keep_the_line_count_change_no_line() {
        // 2〜3 行目の字下げ（行の数は変わらない）
        let edits = [Edit::new(2..5, "    b\n    c")];
        assert_eq!(follow("a\nb\nc\nd", &edits, 2), Some(2));
        assert_eq!(follow("a\nb\nc\nd", &edits, 3), Some(3));
    }

    #[test]
    fn moving_a_line_to_the_top_drops_it_and_shifts_the_lines_in_between() {
        // `:3m0`: 先頭に "c\n" を足し、元の 3 行目を消す
        let edits = [Edit::new(0..0, "c\n"), Edit::new(4..6, "")];
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 0), Some(1));
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 1), Some(2));
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 2), None);
        assert_eq!(follow("a\nb\nc\nd\n", &edits, 3), Some(3));
    }

    /// 中身がどれも違う行のテキストと、行を消す・新しい行を足すだけの編集（重ならない。どの組み合わせも当てる
    /// 前の座標で数える）。行ごとに消すか、行の前（と最後の行の後ろ）ごとに足す行の数を決める
    #[derive(Debug, Clone)]
    struct Case {
        count: usize,
        newline_at_end: bool,
        deleted: Vec<bool>,
        added: Vec<usize>,
    }

    fn case() -> impl Strategy<Value = Case> {
        (1usize..8, any::<bool>()).prop_flat_map(|(count, newline_at_end)| {
            (
                proptest::collection::vec(proptest::bool::weighted(0.3), count),
                proptest::collection::vec(
                    prop_oneof![3 => Just(0usize), 1 => 1usize..3],
                    count + 1,
                ),
            )
                .prop_map(move |(deleted, added)| Case {
                    count,
                    newline_at_end,
                    deleted,
                    added,
                })
        })
    }

    impl Case {
        fn lines(&self) -> Vec<String> {
            (0..self.count).map(|line| format!("line{line}")).collect()
        }

        fn text(&self) -> String {
            let mut text = self.lines().join("\n");
            if self.newline_at_end {
                text.push('\n');
            }
            text
        }

        /// 足す行と消す行の編集。消す行の前には足さない（同じ所から始まる 2 つの編集にしない）
        fn edits(&self) -> Vec<Edit> {
            let text = RopeText::new(&self.text());
            let start = |line: usize| text.line_start(line);
            let mut edits = Vec::new();
            let mut line = 0;
            while line < self.count {
                if !self.deleted[line] {
                    line += 1;
                    continue;
                }
                let first = line;
                while line < self.count && self.deleted[line] {
                    line += 1;
                }
                let range = if line < self.count || self.newline_at_end {
                    start(first)..start(line)
                } else if first > 0 {
                    // 改行で終わらない最後の行まで消すなら、前の行の改行ごと
                    start(first) - 1..text.len()
                } else {
                    0..text.len()
                };
                edits.push(Edit::new(range, ""));
            }
            for (gap, &count) in self.added.iter().enumerate() {
                if count == 0 || self.deleted.get(gap) == Some(&true) {
                    continue;
                }
                let added: Vec<String> = (0..count)
                    .map(|index| format!("new{gap}.{index}"))
                    .collect();
                let edit = if gap < self.count {
                    Edit::new(start(gap)..start(gap), format!("{}\n", added.join("\n")))
                } else if self.newline_at_end {
                    Edit::new(text.len()..text.len(), format!("{}\n", added.join("\n")))
                } else {
                    Edit::new(text.len()..text.len(), format!("\n{}", added.join("\n")))
                };
                edits.push(edit);
            }
            edits
        }
    }

    /// 重ならない編集を、後ろから当てる
    fn applied(text: &str, edits: &[Edit]) -> String {
        let mut sorted: Vec<&Edit> = edits.iter().collect();
        sorted.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
        let mut text = text.to_string();
        for edit in sorted {
            text.replace_range(edit.range.clone(), &edit.text);
        }
        text
    }

    proptest! {
        /// 追った行には、その行の中身がある。消した行だけが `None`
        #[test]
        fn a_followed_line_holds_the_same_content(case in case()) {
            let before = case.text();
            let edits = case.edits();
            let after = applied(&before, &edits);
            let after_lines: Vec<&str> = after.split('\n').collect();
            let renumbering = Renumbering::new(&edits, &RopeText::new(&before));
            for (line, content) in case.lines().iter().enumerate() {
                // 印は、追った行へ同じ列のまま動き、消えた行の印は消える。消えた所へ寄せる印は、テキストの中に残る
                let mark = Mark { line, column: 2 };
                prop_assert_eq!(
                    renumbering.mark(mark, OnRemoved::Dropped),
                    follow(&before, &edits, line).map(|line| Mark { line, ..mark }),
                    "{:?} の {} 行目の印 → {:?}", before, line, after
                );
                let kept = renumbering.mark(mark, OnRemoved::Kept).map(|mark| mark.line);
                prop_assert!(
                    kept.is_some_and(|kept| kept < after_lines.len()),
                    "{:?} の {} 行目の印 → {:?} の {:?} 行目", before, line, after, kept
                );
                match follow(&before, &edits, line) {
                    // 改行で終わらない 1 行だけのテキストを全部消すと、行の中を消したのと見分けられないので、行は
                    // 空の行として残る
                    Some(followed) if case.deleted[line] => prop_assert!(
                        case.count == 1
                            && !case.newline_at_end
                            && after_lines.get(followed) == Some(&""),
                        "{:?} の {} 行目 → {:?}", before, line, after
                    ),
                    Some(followed) => prop_assert_eq!(
                        after_lines.get(followed).copied(),
                        Some(content.as_str()),
                        "{:?} の {} 行目 → {:?}", before, line, after
                    ),
                    None => prop_assert!(case.deleted[line], "{:?} の {} 行目", before, line),
                }
            }
        }
    }
}
