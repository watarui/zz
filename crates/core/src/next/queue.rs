//! `press` の中の待ち行列（[`Queue`]）。
//!
//! `Step` が続けて流すもの（[`Feed`]）を枠として積み、前から 1 つずつ渡す。枠は積み重ねで、いちばん上の枠を
//! 流し終えてから下の枠へ戻る（マクロの中で呼んだマクロと `.` は、呼んだ枠の上に積む）。流し終えた枠は、次を
//! 取り出すときに下ろす（流したものが失敗したとき、どの枠の中だったかが残るように）。
//!
//! 枠は中身を何回か流す（[`Rounds`]）。行ごとの枠（[`Rounds::Lines`]）は、回の頭でその行へ動くことを知らせ、
//! まだ流していない行の番号を、編集を当てるたびに直す（[`Queue::renumber`]）。失敗したときに回の残りだけを捨てる
//! 枠（[`OnFail::SkipRound`]）は、回を終えるたびに知らせ（残った打つモードなどを抜けるため）、中で失敗したら、
//! その回の残りだけを捨てて次の回へ進む。`Ctrl-O` のあとのコマンドが積んだ枠の下には、入り直す印を置く（失敗で枠を
//! 捨てても残す）。`:g` の枠の下にも、終わったときに当てるもの（[`GlobalRun`]）を同じように置く。

use std::collections::VecDeque;
use std::sync::Arc;

use super::renumber::{LineShift, OnRemoved, Renumbering};
use super::state::Resume;
use super::step::{Feed, GlobalInner, GlobalRun, OnFail, Origin, Queued, Rounds};

/// マクロを流す回数の上限（`press` 1 回で。自分を呼んで止まらないマクロを止める）。行ごとの枠の回は数えない
pub(super) const PLAY_LIMIT: usize = 100_000;

/// 当てるものの出どころ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// `press` に渡されたキー
    Pressed,
    /// マクロで流したもの（`:g`・`:norm`・`@:` も）
    Macro,
    /// `.` と回数付きの入力の残りの中で流したもの（直前の変更と `".` を書き換えない）
    Repeat,
}

/// 待ち行列（`press` の中だけの値）
#[derive(Debug, Default)]
pub(super) struct Queue {
    frames: Vec<Frame>,
    /// マクロを流し始めた回数
    played: usize,
}

/// 枠
#[derive(Debug)]
enum Frame {
    Feed(Fed),
    /// `Ctrl-O` のあとのコマンドが積んだ枠の下に置く、入り直す印（出どころは、そのコマンドのもの）
    Rejoin(Resume, Source),
    /// `:g` の枠の下に置く、流している様子
    Global(GlobalRun),
}

/// 流している枠
#[derive(Debug)]
struct Fed {
    items: Arc<[Queued]>,
    origin: Origin,
    on_fail: OnFail,
    /// まだ始めていない回
    left: Left,
    /// 今の回の様子
    round: Round,
    /// この枠の出どころ（この枠か、この枠を積んだものが `.` などの `Repeat` なら `Repeat`）
    source: Source,
}

/// まだ始めていない回
#[derive(Debug)]
enum Left {
    Times(usize),
    Lines(PendingLines),
}

/// 今の回の様子
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Round {
    /// 回を始めていない
    Idle,
    /// 流している（次に流すものの位置）
    Running(usize),
    /// 流し終えた（[`OnFail::SkipRound`] の枠が、終えたことを知らせる前）
    Ending,
}

/// まだ流していない行（前から順）。行は、覚えた値に `offset` を足したもの（下の行を一度にずらすため）
#[derive(Debug, Default)]
struct PendingLines {
    lines: VecDeque<isize>,
    offset: isize,
}

/// 待ち行列から次に取り出したもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Next {
    /// 流すもの 1 つ
    Item(Queued, Source),
    /// 行ごとの枠の回を始める: この行の頭へ動いてから流す
    Line(usize, Source),
    /// [`OnFail::SkipRound`] の枠の回を流し終えた（中で失敗したときも）: 残った打ちかけ・打つモード・Visual を抜ける
    RoundDone(Source),
    /// `Ctrl-O` のあとのコマンドが積んだ枠を流し終えた（中で失敗したときも）: 打つモードに入り直す
    Rejoin(Resume, Source),
    /// `:g` の枠を流し終えた（中で失敗したときも）
    GlobalDone(GlobalRun),
    /// マクロを流した回数が上限を越えた（入り直す印のほかは捨てた）
    Limit,
}

impl PendingLines {
    fn new(lines: Vec<usize>) -> Self {
        Self {
            lines: lines
                .into_iter()
                .filter_map(|line| isize::try_from(line).ok())
                .collect(),
            offset: 0,
        }
    }

    fn pop_front(&mut self) -> Option<usize> {
        let line = self.lines.pop_front()?;
        usize::try_from(line + self.offset).ok()
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// 編集に合わせて行の番号を直す（消えた行は捨てる）。編集 1 つずつ、下の編集から当てる
    fn renumber(&mut self, renumbering: &Renumbering) {
        for shift in renumbering.bottom_up() {
            self.shift(shift);
        }
    }

    /// 編集 1 つに合わせて行の番号を直す。1 行ずつ追うのは、その編集の [`LineShift::window`] の中の行だけで、その下の
    /// 行は、上と下の少ない方の側を書き換えてずらす（下を一度にずらすときは `offset` を変える）
    fn shift(&mut self, shift: &LineShift) {
        let window = shift.window();
        let offset = self.offset;
        let first_at_or_after = |line: usize| {
            let line = isize::try_from(line).unwrap_or(isize::MAX);
            self.lines.partition_point(|&value| value + offset < line)
        };
        let (low, high) = (
            first_at_or_after(window.start),
            first_at_or_after(window.end),
        );
        let middle: Vec<Option<isize>> = (low..high)
            .map(|index| {
                let line = usize::try_from(self.lines[index] + offset).ok()?;
                isize::try_from(shift.line(line)?).ok()
            })
            .collect();
        let moved = shift.moved();
        if moved != 0 {
            let len = self.lines.len();
            if len - high <= high {
                for value in self.lines.range_mut(high..) {
                    *value += moved;
                }
            } else {
                self.offset += moved;
                for value in self.lines.range_mut(..high) {
                    *value -= moved;
                }
            }
        }
        for (index, line) in (low..high).zip(&middle) {
            if let Some(line) = line {
                self.lines[index] = line - self.offset;
            }
        }
        for (index, line) in (low..high).zip(&middle).rev() {
            if line.is_none() {
                self.lines.remove(index);
            }
        }
    }
}

impl Fed {
    fn new(feed: Feed, source: Source) -> Self {
        let left = match feed.rounds {
            Rounds::Times(times) => Left::Times(times),
            Rounds::Lines(lines) | Rounds::Global(lines, _) => {
                Left::Lines(PendingLines::new(lines))
            }
        };
        Self {
            items: feed.items,
            origin: feed.origin,
            on_fail: feed.on_fail,
            left,
            round: Round::Idle,
            source,
        }
    }

    /// まだ始めていない回がない
    fn no_rounds_left(&self) -> bool {
        match &self.left {
            Left::Times(times) => *times == 0,
            Left::Lines(lines) => lines.is_empty(),
        }
    }

    /// もう何も取り出さない（下ろしても、取り出すものが変わらない）
    fn spent(&self) -> bool {
        let round_over = match self.round {
            Round::Idle => true,
            Round::Running(next) => next >= self.items.len() && self.on_fail == OnFail::StopAll,
            Round::Ending => false,
        };
        round_over && self.no_rounds_left()
    }
}

impl Queue {
    /// `feeds` を、前から順に流れるように積む（`parent` は、積んだものの出どころ）。流し終えた枠が上にあれば、
    /// 先に下ろす（自分を呼ぶマクロが、枠を重ねていかないように）。`rejoin` があれば、積む枠の下に入り直す印を置く
    pub(super) fn push(&mut self, feeds: Vec<Feed>, parent: Source, rejoin: Option<Resume>) {
        while let Some(Frame::Feed(fed)) = self.frames.last()
            && fed.spent()
        {
            self.frames.pop();
        }
        self.frames
            .extend(rejoin.map(|resume| Frame::Rejoin(resume, parent)));
        self.frames.extend(feeds.into_iter().rev().flat_map(|feed| {
            let source = if feed.origin == Origin::Repeat || parent == Source::Repeat {
                Source::Repeat
            } else {
                Source::Macro
            };
            let global = match &feed.rounds {
                Rounds::Global(_, run) => Some(Frame::Global(*run)),
                Rounds::Times(_) | Rounds::Lines(_) => None,
            };
            global
                .into_iter()
                .chain([Frame::Feed(Fed::new(feed, source))])
        }));
    }

    /// 次に取り出すもの。空なら `None`
    pub(super) fn next(&mut self) -> Option<Next> {
        loop {
            let fed = match self.frames.last_mut()? {
                Frame::Rejoin(resume, source) => {
                    let next = Next::Rejoin(resume.clone(), *source);
                    self.frames.pop();
                    return Some(next);
                }
                Frame::Global(run) => {
                    let next = Next::GlobalDone(*run);
                    self.frames.pop();
                    return Some(next);
                }
                Frame::Feed(fed) => fed,
            };
            match fed.round {
                Round::Idle => {
                    let line = match &mut fed.left {
                        // 中身のない枠は、回数が残っていても流し終える（`3@a` の `a` が空のとき）
                        Left::Times(0) => None,
                        Left::Times(_) if fed.items.is_empty() => None,
                        Left::Times(times) => {
                            *times -= 1;
                            Some(None)
                        }
                        Left::Lines(lines) => lines.pop_front().map(Some),
                    };
                    let Some(line) = line else {
                        self.frames.pop();
                        continue;
                    };
                    fed.round = Round::Running(0);
                    if let Some(line) = line {
                        return Some(Next::Line(line, fed.source));
                    }
                    if fed.origin == Origin::Macro && !fed.items.is_empty() {
                        self.played += 1;
                        if self.played > PLAY_LIMIT {
                            self.drop_above(0);
                            return Some(Next::Limit);
                        }
                    }
                }
                Round::Running(next) => {
                    if let Some(item) = fed.items.get(next) {
                        fed.round = Round::Running(next + 1);
                        return Some(Next::Item(item.clone(), fed.source));
                    }
                    fed.round = match fed.on_fail {
                        OnFail::SkipRound => Round::Ending,
                        OnFail::StopAll => Round::Idle,
                    };
                }
                Round::Ending => {
                    fed.round = Round::Idle;
                    return Some(Next::RoundDone(fed.source));
                }
            }
        }
    }

    /// 流したもの（か、行ごとの枠の回の始まり）が失敗した: 囲む [`OnFail::SkipRound`] の枠より上の枠を捨て、その枠の
    /// 今の回は流し終えたことにする（次に [`Next::RoundDone`] を返す）。そういう枠がなければ全部を捨てて true。
    /// どちらも、入り直す印と `:g` の様子は残す
    pub(super) fn fail(&mut self) -> bool {
        let fence = self.frames.iter().rposition(
            |frame| matches!(frame, Frame::Feed(fed) if fed.on_fail == OnFail::SkipRound),
        );
        let Some(index) = fence else {
            self.drop_above(0);
            return true;
        };
        self.drop_above(index + 1);
        if let Some(Frame::Feed(fed)) = self.frames.get_mut(index) {
            fed.round = Round::Ending;
        }
        false
    }

    /// 編集に合わせて、行ごとの枠のまだ流していない行の番号を直す
    pub(super) fn renumber(&mut self, renumbering: &Renumbering) {
        for frame in &mut self.frames {
            match frame {
                Frame::Feed(Fed {
                    left: Left::Lines(lines),
                    ..
                }) => lines.renumber(renumbering),
                Frame::Global(run) => {
                    run.previous = run
                        .previous
                        .and_then(|mark| renumbering.mark(mark, OnRemoved::Dropped));
                }
                Frame::Feed(_) | Frame::Rejoin(..) => {}
            }
        }
    }

    /// いちばん内側の、流している `:g` の様子
    pub(super) fn global(&mut self) -> Option<&mut GlobalRun> {
        self.frames.iter_mut().rev().find_map(|frame| match frame {
            Frame::Global(run) => Some(run),
            Frame::Feed(_) | Frame::Rejoin(..) => None,
        })
    }

    /// 中の `:s` が置き換えたことを、流している `:g` に覚える
    pub(super) fn note_substituted(&mut self) {
        if let Some(run) = self.global() {
            run.substituted = true;
        }
    }

    /// 回を終えた枠（いちばん上の枠）が、中が `:norm` の `:g` のものか
    pub(super) fn ends_global_normal(&self) -> bool {
        matches!(
            self.frames.as_slice(),
            [.., Frame::Global(run), Frame::Feed(_)] if run.inner == GlobalInner::Normal
        )
    }

    /// 全部を捨てる（タブを替えた・閉じた。入り直す印も捨てる）
    pub(super) fn clear(&mut self) {
        self.frames.clear();
    }

    /// `keep` 個より上の枠を捨てる（入り直す印と `:g` の様子は残す）
    fn drop_above(&mut self, keep: usize) {
        let mut count = 0;
        self.frames.retain(|frame| {
            count += 1;
            count <= keep || matches!(frame, Frame::Rejoin(..) | Frame::Global(_))
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use proptest::prelude::*;

    use super::{Next, PLAY_LIMIT, Queue, Source};
    use crate::key::{Key, KeyInput, Millis};
    use crate::next::renumber::Renumbering;
    use crate::next::state::{Rejoin, Resume, TypingKind};
    use crate::next::step::{Feed, OnFail, Origin, Queued, Rounds};
    use crate::text::{Edit, RopeText};

    fn key(ch: char) -> Queued {
        Queued::Key(KeyInput::plain(Key::Char(ch), Millis(0)))
    }

    fn feed(keys: &str, times: usize, origin: Origin) -> Feed {
        Feed {
            items: keys.chars().map(key).collect::<Arc<[Queued]>>(),
            rounds: Rounds::Times(times),
            origin,
            on_fail: OnFail::StopAll,
        }
    }

    fn lines(keys: &str, lines: &[usize]) -> Feed {
        Feed {
            rounds: Rounds::Lines(lines.to_vec()),
            on_fail: OnFail::SkipRound,
            ..feed(keys, 1, Origin::Macro)
        }
    }

    fn line(keys: &str, line: usize) -> Feed {
        lines(keys, &[line])
    }

    fn item(ch: char, source: Source) -> Next {
        Next::Item(key(ch), source)
    }

    fn resume() -> Resume {
        Resume::After {
            kind: TypingKind::Insert,
            at: Rejoin::Cursor,
        }
    }

    #[test]
    fn feeds_come_out_in_order_and_times() {
        let mut queue = Queue::default();
        let feeds = vec![feed("ab", 2, Origin::Macro), feed("c", 1, Origin::Repeat)];
        queue.push(feeds, Source::Pressed, None);
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(item('b', Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(item('b', Source::Macro)));
        assert_eq!(queue.next(), Some(item('c', Source::Repeat)));
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn a_feed_pushed_inside_comes_before_the_rest() {
        let mut queue = Queue::default();
        queue.push(vec![feed("ab", 1, Origin::Macro)], Source::Pressed, None);
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        queue.push(vec![feed("x", 1, Origin::Macro)], Source::Macro, None);
        assert_eq!(queue.next(), Some(item('x', Source::Macro)));
        assert_eq!(queue.next(), Some(item('b', Source::Macro)));
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn a_feed_pushed_inside_a_repeat_is_a_repeat() {
        let mut queue = Queue::default();
        queue.push(vec![feed("x", 1, Origin::Macro)], Source::Repeat, None);
        assert_eq!(queue.next(), Some(item('x', Source::Repeat)));
    }

    #[test]
    fn a_failure_outside_a_line_drops_everything() {
        let mut queue = Queue::default();
        queue.push(vec![feed("ab", 3, Origin::Macro)], Source::Pressed, None);
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert!(queue.fail());
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn a_line_starts_and_ends() {
        let mut queue = Queue::default();
        queue.push(vec![line("a", 4), line("", 5)], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(4, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(5, Source::Macro)));
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), None);
    }

    /// 行のマクロが最後に呼んだマクロの中で失敗しても、その行を終えて次の行へ進む
    #[test]
    fn a_failure_inside_a_macro_called_last_on_a_line_goes_on_to_the_next_line() {
        let mut queue = Queue::default();
        queue.push(vec![line("a", 0), line("a", 1)], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(0, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        queue.push(vec![feed("xy", 1, Origin::Macro)], Source::Macro, None);
        assert_eq!(queue.next(), Some(item('x', Source::Macro)));
        assert!(!queue.fail());
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(1, Source::Macro)));
    }

    #[test]
    fn a_failure_at_the_start_of_a_line_ends_the_line() {
        let mut queue = Queue::default();
        queue.push(vec![line("a", 9)], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(9, Source::Macro)));
        assert!(!queue.fail());
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn the_rejoin_mark_comes_after_the_feeds_and_survives_a_failure() {
        let mut queue = Queue::default();
        queue.push(
            vec![feed("ab", 1, Origin::Macro)],
            Source::Pressed,
            Some(resume()),
        );
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(item('b', Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Rejoin(resume(), Source::Pressed)));
        assert_eq!(queue.next(), None);
        queue.push(
            vec![feed("ab", 1, Origin::Macro)],
            Source::Macro,
            Some(resume()),
        );
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert!(queue.fail());
        assert_eq!(queue.next(), Some(Next::Rejoin(resume(), Source::Macro)));
        assert_eq!(queue.next(), None);
    }

    /// 自分を最後に呼ぶマクロは枠を重ねず、流した回数の上限で止まる
    #[test]
    fn a_macro_calling_itself_last_stops_at_the_limit() {
        let mut queue = Queue::default();
        queue.push(vec![feed("x@", 1, Origin::Macro)], Source::Pressed, None);
        let mut taken = 0;
        loop {
            match queue.next() {
                Some(Next::Item(item, _)) if item == key('@') => {
                    queue.push(vec![feed("x@", 1, Origin::Macro)], Source::Macro, None);
                    assert!(queue.frames.len() <= 2);
                }
                Some(Next::Item(..)) => taken += 1,
                other => {
                    assert_eq!(other, Some(Next::Limit));
                    break;
                }
            }
        }
        assert_eq!(taken, PLAY_LIMIT);
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn an_empty_feed_ends_at_once() {
        let mut queue = Queue::default();
        queue.push(
            vec![feed("", usize::MAX, Origin::Macro)],
            Source::Pressed,
            None,
        );
        assert_eq!(queue.next(), None);
    }

    #[test]
    fn a_feed_of_lines_starts_each_line_in_turn() {
        let mut queue = Queue::default();
        queue.push(vec![lines("a", &[1, 3])], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(1, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(3, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), None);
    }

    /// 行ごとの枠の中で失敗したら、その行の残りを捨てて次の行へ
    #[test]
    fn a_failure_on_a_line_goes_on_to_the_next_line_of_the_same_feed() {
        let mut queue = Queue::default();
        queue.push(vec![lines("ab", &[0, 1])], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(0, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert!(!queue.fail());
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(1, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(item('b', Source::Macro)));
    }

    /// 失敗したら全部を止める行ごとの枠（`:g` の中の Ex）は、回の終わりを知らせず、失敗で全部を捨てる
    #[test]
    fn a_failure_in_a_feed_of_lines_that_stops_all_drops_everything() {
        let mut queue = Queue::default();
        let feed = Feed {
            on_fail: OnFail::StopAll,
            ..lines("a", &[0, 1])
        };
        queue.push(vec![feed], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(0, Source::Macro)));
        assert_eq!(queue.next(), Some(item('a', Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(1, Source::Macro)));
        assert!(queue.fail());
        assert_eq!(queue.next(), None);
    }

    /// 行ごとの枠の回は、マクロを流した回数に数えない
    #[test]
    fn rounds_on_lines_do_not_count_toward_the_limit() {
        let mut queue = Queue::default();
        let many: Vec<usize> = (0..=PLAY_LIMIT).collect();
        queue.push(vec![lines("", &many)], Source::Pressed, None);
        let mut started = 0;
        while let Some(next) = queue.next() {
            assert_ne!(next, Next::Limit);
            if matches!(next, Next::Line(..)) {
                started += 1;
            }
        }
        assert_eq!(started, PLAY_LIMIT + 1);
    }

    /// 編集で、まだ流していない行の番号が直る（消えた行は飛ばす）
    #[test]
    fn pending_lines_follow_the_edits() {
        let text = RopeText::new("0\n1\n2\n3\n4\n5\n");
        let mut queue = Queue::default();
        queue.push(vec![lines("", &[0, 2, 3, 5])], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(0, Source::Macro)));
        // 1 行目の上に 2 行足し、3 行目（"2"）を消す
        let edits = [Edit::new(2..2, "a\nb\n"), Edit::new(4..6, "")];
        queue.renumber(&Renumbering::new(&edits, &text));
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(4, Source::Macro)));
        assert_eq!(queue.next(), Some(Next::RoundDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(6, Source::Macro)));
    }

    /// 上の行を消して最後に足す編集（`:m$`）では、間の行が 1 つ上へずれる
    #[test]
    fn pending_lines_between_two_edits_follow_both() {
        let text = RopeText::new("0\n1\n2\n3\n4\n5\n");
        let mut queue = Queue::default();
        queue.push(vec![lines("", &[2, 3, 4, 5])], Source::Pressed, None);
        let edits = [Edit::new(12..12, "1\n"), Edit::new(2..4, "")];
        queue.renumber(&Renumbering::new(&edits, &text));
        let mut started = Vec::new();
        while let Some(next) = queue.next() {
            if let Next::Line(line, _) = next {
                started.push(line);
            }
        }
        assert_eq!(started, [1, 2, 3, 4]);
    }

    /// 12 行の行ごとの枠で、`edited` 行目を消したあとに流した行
    fn started_after_deleting(edited: usize) -> Vec<usize> {
        let text = RopeText::new(&"x\n".repeat(12));
        let mut queue = Queue::default();
        queue.push(
            vec![lines("", &(0..12).collect::<Vec<_>>())],
            Source::Pressed,
            None,
        );
        let start = edited * 2;
        queue.renumber(&Renumbering::new(&[Edit::new(start..start + 2, "")], &text));
        let mut started = Vec::new();
        while let Some(next) = queue.next() {
            if let Next::Line(line, _) = next {
                started.push(line);
            }
        }
        started
    }

    /// 編集より下の行が多ければ、上の行を書き換えてずらす
    #[test]
    fn pending_lines_below_an_edit_near_the_top_shift_up() {
        assert_eq!(started_after_deleting(0), (0..11).collect::<Vec<_>>());
    }

    /// 編集より下の行が少なければ、下の行を書き換えてずらす
    #[test]
    fn pending_lines_below_an_edit_near_the_bottom_shift_up() {
        assert_eq!(started_after_deleting(8), (0..11).collect::<Vec<_>>());
    }

    /// 中身がどれも違う行のテキスト（`l0` `l1` …）
    fn distinct_lines(count: usize) -> String {
        let mut text = (0..count)
            .map(|line| format!("l{line}"))
            .collect::<Vec<_>>()
            .join("\n");
        text.push('\n');
        text
    }

    /// 重ならず、くっつかない（間に 1 バイト以上ある）編集
    fn edits(len: usize) -> impl Strategy<Value = Vec<Edit>> {
        let texts = prop::sample::select(&["", "\n", "x", "x\n", "\ny", "a\nb\n"][..]);
        prop::collection::vec((0..=len, 0..4usize, texts), 0..4).prop_map(move |picked| {
            let mut edits: Vec<Edit> = Vec::new();
            let mut sorted = picked;
            sorted.sort_by_key(|(start, ..)| *start);
            let mut free = 0;
            for (start, length, text) in sorted {
                let start = start.max(free);
                let end = (start + length).min(len);
                if start > len || start > end {
                    break;
                }
                edits.push(Edit::new(start..end, text));
                free = end + 1;
            }
            edits
        })
    }

    proptest! {
        /// 編集ごとに直した、まだ流していない行は、1 行ずつ [`Renumbering::line`] で追った行と同じ（消えた行は
        /// 飛ばす）
        #[test]
        fn pending_lines_equal_following_each_line(
            count in 1usize..12,
            pending in prop::collection::btree_set(0usize..12, 0..12),
            edits in edits(30),
        ) {
            let text = distinct_lines(count);
            let len = text.len();
            let edits: Vec<Edit> = edits.into_iter().filter(|edit| edit.range.end <= len).collect();
            let rope = RopeText::new(&text);
            let pending: Vec<usize> = pending.into_iter().filter(|&line| line < count).collect();
            let renumbering = Renumbering::new(&edits, &rope);
            let expected: Vec<usize> = pending
                .iter()
                .filter_map(|&line| renumbering.line(line))
                .collect();
            let mut queue = Queue::default();
            queue.push(vec![lines("", &pending)], Source::Pressed, None);
            queue.renumber(&renumbering);
            let mut started = Vec::new();
            while let Some(next) = queue.next() {
                if let Next::Line(line, _) = next {
                    started.push(line);
                }
            }
            prop_assert_eq!(started, expected, "{:?}", edits);
        }
    }
}
