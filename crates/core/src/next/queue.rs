//! `press` の中の待ち行列（[`Queue`]）。
//!
//! `Step` が続けて流すもの（[`Feed`]）を枠として積み、前から 1 つずつ渡す。枠は積み重ねで、いちばん上の枠を
//! 流し終えてから下の枠へ戻る（マクロの中で呼んだマクロと `.` は、呼んだ枠の上に積む）。流し終えた枠は、次を
//! 取り出すときに下ろす（流したものが失敗したとき、どの枠の中だったかが残るように）。
//!
//! 行ごとに流す枠（[`Feed::line`]）は、始めるときと流し終えたときを知らせ、中で失敗したら、その枠の残りだけを
//! 捨てて次へ進む。`Ctrl-O` のあとのコマンドが積んだ枠の下には、入り直す印を置く（失敗で枠を捨てても残す）。

use super::state::Resume;
use super::step::{Feed, Origin, Queued};

/// マクロを流す回数の上限（`press` 1 回で。自分を呼んで止まらないマクロを止める）
pub(super) const PLAY_LIMIT: usize = 100_000;

/// 当てるものの出どころ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// `press` に渡されたキー
    Pressed,
    /// マクロと `Ctrl-R a` で流したもの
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
}

/// 流している枠
#[derive(Debug)]
struct Fed {
    feed: Feed,
    /// 次に流すものの位置
    next: usize,
    /// 何回目か（0 から）
    round: usize,
    /// この枠の出どころ（この枠か、この枠を積んだものが `.` などの `Repeat` なら `Repeat`）
    source: Source,
    /// 行ごとの枠を始めたか
    started: bool,
}

/// 待ち行列から次に取り出したもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Next {
    /// 流すもの 1 つ
    Item(Queued, Source),
    /// 行ごとの枠を始める: この行の頭へ動いてから流す
    Line(usize, Source),
    /// 行ごとの枠を流し終えた（中で失敗したときも）: 残った打ちかけ・打つモード・Visual を抜ける
    LineDone(Source),
    /// `Ctrl-O` のあとのコマンドが積んだ枠を流し終えた（中で失敗したときも）: 打つモードに入り直す
    Rejoin(Resume, Source),
    /// マクロを流した回数が上限を越えた（入り直す印のほかは捨てた）
    Limit,
}

impl Fed {
    fn exhausted(&self) -> bool {
        self.feed.items.is_empty() || self.round >= self.feed.times
    }
}

impl Queue {
    /// `feeds` を、前から順に流れるように積む（`parent` は、積んだものの出どころ）。流し終えた枠が上にあれば、
    /// 先に下ろす（自分を呼ぶマクロが、枠を重ねていかないように）。`rejoin` があれば、積む枠の下に入り直す印を置く
    pub(super) fn push(&mut self, feeds: Vec<Feed>, parent: Source, rejoin: Option<Resume>) {
        while let Some(Frame::Feed(fed)) = self.frames.last()
            && fed.exhausted()
            && fed.feed.line.is_none()
        {
            self.frames.pop();
        }
        self.frames
            .extend(rejoin.map(|resume| Frame::Rejoin(resume, parent)));
        self.frames.extend(feeds.into_iter().rev().map(|feed| {
            let source = if feed.origin == Origin::Repeat || parent == Source::Repeat {
                Source::Repeat
            } else {
                Source::Macro
            };
            Frame::Feed(Fed {
                feed,
                next: 0,
                round: 0,
                source,
                started: false,
            })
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
                Frame::Feed(fed) => fed,
            };
            if let (Some(line), false) = (fed.feed.line, fed.started) {
                fed.started = true;
                return Some(Next::Line(line, fed.source));
            }
            let item = fed.feed.items.get(fed.next).copied();
            let Some(item) = item.filter(|_| !fed.exhausted()) else {
                let (line, source) = (fed.feed.line, fed.source);
                self.frames.pop();
                if line.is_some() {
                    return Some(Next::LineDone(source));
                }
                continue;
            };
            if fed.next == 0 && fed.feed.origin == Origin::Macro {
                self.played += 1;
                if self.played > PLAY_LIMIT {
                    self.drop_above(0);
                    return Some(Next::Limit);
                }
            }
            fed.next += 1;
            if fed.next == fed.feed.items.len() {
                fed.next = 0;
                fed.round += 1;
            }
            return Some(Next::Item(item, fed.source));
        }
    }

    /// 流したもの（か、行ごとの枠の始まり）が失敗した: 囲む行ごとの枠より上の枠を捨て、その行ごとの枠は流し終えた
    /// ことにする（次に [`Next::LineDone`] を返す）。行ごとの枠がなければ全部を捨てて true。どちらも、入り直す印は
    /// 残す
    pub(super) fn fail(&mut self) -> bool {
        let fence = self
            .frames
            .iter()
            .rposition(|frame| matches!(frame, Frame::Feed(fed) if fed.feed.line.is_some()));
        let Some(index) = fence else {
            self.drop_above(0);
            return true;
        };
        self.drop_above(index + 1);
        if let Some(Frame::Feed(fed)) = self.frames.get_mut(index) {
            fed.started = true;
            fed.round = fed.feed.times;
        }
        false
    }

    /// 全部を捨てる（タブを替えた・閉じた。入り直す印も捨てる）
    pub(super) fn clear(&mut self) {
        self.frames.clear();
    }

    /// `keep` 個より上の枠を捨てる（入り直す印は残す）
    fn drop_above(&mut self, keep: usize) {
        let mut count = 0;
        self.frames.retain(|frame| {
            count += 1;
            count <= keep || matches!(frame, Frame::Rejoin(..))
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Next, PLAY_LIMIT, Queue, Source};
    use crate::key::{Key, KeyInput, Millis};
    use crate::next::state::{Rejoin, Resume, TypingKind};
    use crate::next::step::{Feed, Origin, Queued};

    fn key(ch: char) -> Queued {
        Queued::Key(KeyInput::plain(Key::Char(ch), Millis(0)))
    }

    fn feed(keys: &str, times: usize, origin: Origin) -> Feed {
        Feed {
            items: keys.chars().map(key).collect::<Arc<[Queued]>>(),
            times,
            origin,
            line: None,
        }
    }

    fn line(keys: &str, line: usize) -> Feed {
        Feed {
            line: Some(line),
            ..feed(keys, 1, Origin::Macro)
        }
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
        assert_eq!(queue.next(), Some(Next::LineDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(5, Source::Macro)));
        assert_eq!(queue.next(), Some(Next::LineDone(Source::Macro)));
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
        assert_eq!(queue.next(), Some(Next::LineDone(Source::Macro)));
        assert_eq!(queue.next(), Some(Next::Line(1, Source::Macro)));
    }

    #[test]
    fn a_failure_at_the_start_of_a_line_ends_the_line() {
        let mut queue = Queue::default();
        queue.push(vec![line("a", 9)], Source::Pressed, None);
        assert_eq!(queue.next(), Some(Next::Line(9, Source::Macro)));
        assert!(!queue.fail());
        assert_eq!(queue.next(), Some(Next::LineDone(Source::Macro)));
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
}
