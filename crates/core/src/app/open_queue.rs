//! 開く前に尋ねるファイルの列（いちばん長い行がとても長いもの。[`crate::app::document::HugeLine`]）。
//!
//! Shell は読んだファイルを列に並べ、ダイアログを 1 つずつ出して、答えを渡す。決まり:
//!
//! - 尋ねるのは 1 つずつ（ダイアログを重ねない）。答えが出たら次を尋ねる
//! - 同じファイル（同じパス。Shell が実体のパスにそろえて渡す）は 1 回だけ尋ねる。尋ねている間にまた開こうと
//!   したら、位置（コマンドラインの引数の `パス:行`）だけ新しいほうで上書きする
//! - 起動の引数で尋ねているものしかなければ、起動のときの無題のタブを片付けずに預かる。「開く」と答えたら、開いた
//!   あとで片付ける（開けたものがある）。全部「やめる」なら、答え終えたときに片付ける（開けたものがない。タブが
//!   なくならないよう、空の無題のタブは残る）。預かっている間に、端末の `zz` から尋ねるものだけが渡されても、
//!   預かったものは置き換えない

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::app::tabs::TabId;
use crate::cli::Position;

/// 尋ねて、答えを待っているもの（`item` は Shell が開くのに使うもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting<T> {
    /// 同じファイルかを比べるパス（Shell が実体のパスにそろえる）
    pub path: PathBuf,
    pub item: T,
    /// 開いたらカーソルを置く所
    pub position: Option<Position>,
}

/// 預かった、起動のときの無題のタブ（[`OpenQueue::hold_startup`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    pub untitled: Vec<TabId>,
    /// 知らせること（開けなかったもの・起動のときの問題）があったか
    pub notices: bool,
}

/// 答えのあとで Shell がすること（この順に）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered<T> {
    /// 開くもの（「開く」と答えたとき）
    pub open: Option<Waiting<T>>,
    /// 片付ける、起動のときの無題のタブと、開けたものがあるか
    pub settle: Option<(Startup, bool)>,
}

/// 開く前に尋ねるファイルの列
#[derive(Debug)]
pub struct OpenQueue<T> {
    waiting: VecDeque<Waiting<T>>,
    /// ダイアログを出して、先頭の答えを待っているか
    asking: bool,
    startup: Option<Startup>,
}

impl<T> Default for OpenQueue<T> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            asking: false,
            startup: None,
        }
    }
}

impl<T> OpenQueue<T> {
    /// `path` を尋ねている（並べている）なら、位置を `position` にして `true`（読み直さずに済む）
    pub fn wait_again(&mut self, path: &Path, position: Option<Position>) -> bool {
        let Some(waiting) = self.waiting.iter_mut().find(|waiting| waiting.path == path) else {
            return false;
        };
        waiting.position = position;
        true
    }

    /// 並べる。同じパスを並べていれば、位置だけ上書きする（[`Self::wait_again`]）
    pub fn push(&mut self, waiting: Waiting<T>) {
        if !self.wait_again(&waiting.path, waiting.position) {
            self.waiting.push_back(waiting);
        }
    }

    /// 次に尋ねるもの。尋ねている間・列が空なら `None`。返したら、答え（[`Self::answer`]）まで尋ねている
    pub fn ask(&mut self) -> Option<&Waiting<T>> {
        if self.asking {
            return None;
        }
        let next = self.waiting.front()?;
        self.asking = true;
        Some(next)
    }

    /// 尋ねたものの答え（`open` なら「開く」）。尋ねていなければ何もしない
    pub fn answer(&mut self, open: bool) -> Answered<T> {
        if !std::mem::replace(&mut self.asking, false) {
            return Answered {
                open: None,
                settle: None,
            };
        }
        let answered = self.waiting.pop_front();
        let open = answered.filter(|_| open);
        let settle = if open.is_some() {
            self.startup.take().map(|startup| (startup, true))
        } else if self.waiting.is_empty() {
            self.startup.take().map(|startup| (startup, false))
        } else {
            None
        };
        Answered { open, settle }
    }

    /// 起動の引数で尋ねているものしかないときに、起動のときの無題のタブを預かる（[`Self::answer`] が返す）。
    /// 尋ねているものがなければ預からずに返す（Shell がすぐ片付ける）。もう預かっていれば、先に預かったものを残す
    /// （あとから届くのは、起動のあとに端末の `zz` から渡されたもので、片付けを決めるのは起動のときだけ）
    pub fn hold_startup(&mut self, startup: Startup) -> Option<Startup> {
        if self.waiting.is_empty() {
            return Some(startup);
        }
        self.startup.get_or_insert(startup);
        None
    }

    /// 並べているものの数（尋ねているものも数える）
    #[must_use]
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn waiting(path: &str, line: Option<usize>) -> Waiting<&'static str> {
        Waiting {
            path: PathBuf::from(path),
            item: "read",
            position: line.map(|line| Position { line, column: 1 }),
        }
    }

    fn startup() -> Startup {
        Startup {
            untitled: vec![TabId::new(1)],
            notices: false,
        }
    }

    /// 尋ねるのは 1 つずつ。答えたら次を尋ねる
    #[test]
    fn one_question_at_a_time() {
        let mut queue = OpenQueue::default();
        queue.push(waiting("/a", None));
        queue.push(waiting("/b", None));
        assert_eq!(queue.ask().map(|next| next.path.clone()), Some("/a".into()));
        assert_eq!(queue.ask(), None, "答えるまで次を尋ねない");
        let answered = queue.answer(false);
        assert_eq!(answered.open, None);
        assert_eq!(queue.ask().map(|next| next.path.clone()), Some("/b".into()));
        assert_eq!(queue.answer(true).open, Some(waiting("/b", None)));
        assert_eq!(queue.ask(), None);
        assert!(queue.is_empty());
    }

    /// 同じファイルは 1 回だけ尋ね、位置は新しいほう（尋ねている最中でも）
    #[test]
    fn the_same_file_is_asked_about_once() {
        let mut queue = OpenQueue::default();
        queue.push(waiting("/a", Some(3)));
        assert!(queue.ask().is_some());
        assert!(queue.wait_again(Path::new("/a"), Some(Position { line: 7, column: 1 })));
        queue.push(waiting("/a", None));
        assert_eq!(queue.len(), 1);
        assert!(!queue.wait_again(Path::new("/b"), None));
        assert_eq!(queue.answer(true).open, Some(waiting("/a", None)));
        assert_eq!(queue.ask(), None);
    }

    /// 預かった無題のタブは、「開く」と答えたら開けたものがあるとして返し、全部「やめる」なら答え終えたときに
    /// 開けたものがないとして返す。尋ねているものがなければ預からない
    #[test]
    fn the_startup_tabs_are_settled_after_the_answers() {
        let mut queue = OpenQueue::default();
        assert_eq!(queue.hold_startup(startup()), Some(startup()));

        queue.push(waiting("/a", None));
        queue.push(waiting("/b", None));
        assert_eq!(queue.hold_startup(startup()), None);
        queue.ask();
        assert_eq!(queue.answer(false).settle, None, "まだ答えが残っている");
        queue.ask();
        assert_eq!(queue.answer(false).settle, Some((startup(), false)));

        queue.push(waiting("/a", None));
        queue.push(waiting("/b", None));
        queue.hold_startup(startup());
        queue.ask();
        assert_eq!(queue.answer(true).settle, Some((startup(), true)));
        queue.ask();
        assert_eq!(queue.answer(true).settle, None, "片付けるのは 1 回");
    }

    /// 預かっている間にまた預けても（起動のあとの端末の `zz` で、とても長い行のファイルだけを渡した）、先に預かった
    /// 起動のときの無題のタブを残す（片付けを決めるのは起動のときだけ）
    #[test]
    fn the_startup_held_first_is_kept() {
        let mut queue = OpenQueue::default();
        queue.push(waiting("/a", None));
        assert_eq!(queue.hold_startup(startup()), None);
        queue.push(waiting("/b", None));
        let later = Startup {
            untitled: Vec::new(),
            notices: true,
        };
        assert_eq!(queue.hold_startup(later), None);
        queue.ask();
        assert_eq!(queue.answer(true).settle, Some((startup(), true)));
    }

    /// 尋ねていないのに答えが来ても、何も開かない
    #[test]
    fn an_answer_without_a_question_opens_nothing() {
        let mut queue = OpenQueue::default();
        queue.push(waiting("/a", None));
        let answered = queue.answer(true);
        assert_eq!((answered.open, answered.settle), (None, None));
        assert_eq!(queue.len(), 1);
    }

    proptest! {
        /// どう並べて答えても、同じパスは同時に 2 つ並ばず、開くのは「開く」と答えたときの、尋ねたものだけ
        #[test]
        fn only_the_asked_file_opens_and_paths_never_repeat(
            steps in proptest::collection::vec((0..4_usize, any::<bool>(), any::<bool>()), 0..40),
        ) {
            let mut queue = OpenQueue::default();
            let mut asked = None;
            for (path, push, open) in steps {
                if push {
                    queue.push(waiting(&format!("/{path}"), None));
                }
                if let Some(next) = queue.ask() {
                    asked = Some(next.path.clone());
                }
                if !push && let Some(opened) = queue.answer(open).open {
                    prop_assert!(open);
                    prop_assert_eq!(Some(opened.path), asked.take());
                }
                let mut paths: Vec<_> = queue.waiting.iter().map(|waiting| &waiting.path).collect();
                let all = paths.len();
                paths.sort();
                paths.dedup();
                prop_assert_eq!(paths.len(), all);
            }
        }
    }
}
