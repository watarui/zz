//! クリップボードをあとで消す（sans-IO）。
//!
//! 機微なタブから写したら、[`EXPIRY`] のあとに、まだ zz が写した中身なら空にする。別のもの（テキストでないものも）が
//! 入っていたら触らない（ほかのアプリで写したものを消さない）。
//!
//! 何を写したかは覚えない。Shell が、読んだクリップボードのテキストから作る印（[`ClipboardMark`]。その起動だけの鍵で
//! 求めたハッシュ）だけを持つ。時計も読まない: 通し番号つきのタイマーを頼み（[`ClipboardExpiryEffect::StartTimer`]）、
//! 鳴ったら Shell がクリップボードを読んで、その番号と今の時刻と一緒に渡す（[`ClipboardExpiryEvent::TimerFired`]）。
//! 頼み直すと番号が進むので、前に頼んだタイマーが鳴っても何もしない。
//!
//! 印は、書いた時でなく少しあと（[`SETTLE`]）に読んで取る。zz が書く口でも、Wayland では書いた直後に読むと書く前の
//! 中身が返る。エディタコンポーネントや入力欄が書く口では、書くかどうかも分からない（Copy・Cut のアクションを見る
//! だけで、選んでいなければ書かない）。そこで、その口では書く前の印を読んでおき（[`Writing::Maybe`]）、少しあとに
//! 読んだ印が同じなら書かなかったとみなして、前の所へ戻る（期限は延ばさない）。裏目: クリップボードにすでにあるのと
//! 同じ文字を写しても、期限は付かない（その中身は、もともと外にあった）。
//!
//! Wayland で zz のウインドウが前にない間に読んだ中身は、最後に受けた知らせの控えで当てにならない。そのときは何も
//! 決めずに待ち（印を取るのも、期限に消すのも）、ウインドウが前に来たら少し待って読み直す。終了するときは、zz が
//! 写した中身なら（印を取る前でも）消す。前にないときは、控えの読みで比べて消そうとし、書けたかは分からないと
//! 別のわけでログに書く（控えが違えば、前から離れる前にもう別のものが入っていた）。期限で消したあとは少し待って
//! 読み直し、まだ同じ中身なら消せなかったとログに書く（知らせは変えない）。
//!
//! ログに書くこと（期限を付けた・消した・落とした・待っている・消せなかった）とそのわけも、ここが返す
//! （[`ClipboardExpiryEffect::Log`]）。Shell は、返ったものをそのまま書き、ほかの依頼から推し量らない。

use std::fmt;
use std::time::Duration;

/// 書いてから、読んで印を取るまでの待ち（Wayland では、書いた直後に読むと書く前の中身が返る）
pub const SETTLE: Duration = Duration::from_millis(250);

/// 写してから消すまで
pub const EXPIRY: Duration = Duration::from_secs(60);

/// 印を取ってから、消すまで（写してから [`EXPIRY`] で消えるように）
const REMAINING: Duration = EXPIRY.saturating_sub(SETTLE);

/// 写した中身の印。中身ではなく、Shell がその起動だけの鍵で求めたハッシュ。`Debug` は `<mark>` だけを出す
/// （ハッシュもログに書かない）
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ClipboardMark(u64);

impl ClipboardMark {
    /// Shell が求めたハッシュから
    #[must_use]
    pub const fn from_hash(hash: u64) -> Self {
        Self(hash)
    }
}

impl fmt::Debug for ClipboardMark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<mark>")
    }
}

/// 今、クリップボードへ書けるか（Wayland では、zz のウインドウが前にないと書けない。読んだ中身も当てにならない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardReach {
    Writable,
    OutOfReach,
}

/// 読んだクリップボード
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipboardSeen {
    /// 入っているテキストの印（テキストがなければ `None`）
    pub mark: Option<ClipboardMark>,
    pub reach: ClipboardReach,
}

/// 機微なタブからの書き込み
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writing {
    /// zz が書いた（必ず書いた）
    Sure,
    /// エディタコンポーネントや入力欄が、これから書くかもしれない（選んでいなければ書かない）。`before` は、その前に
    /// Shell が読んだ印（テキストがなければ `None`）
    Maybe { before: Option<ClipboardMark> },
}

/// クリップボードの期限に起きたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardExpiryEvent {
    /// 機微なタブから書いた・書くかもしれない
    Written(Writing),
    /// 頼んだタイマー（番号 `serial`）が鳴った。`seen` は、Shell が渡す直前に読んだもの。`now` は今の時刻（Shell が
    /// 決めた起点から。単調に増える）
    TimerFired {
        serial: u64,
        seen: ClipboardSeen,
        now: Duration,
    },
    /// ウインドウが前に来た
    Activated,
    /// 終了する。`seen` は、Shell が渡す直前に読んだもの
    Quitting { seen: ClipboardSeen },
}

/// Shell にしてほしいこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardExpiryEffect {
    /// 番号 `serial` のタイマーを、`after` だけ待って鳴らす（前に頼んだタイマーは捨ててよい）
    StartTimer { serial: u64, after: Duration },
    /// クリップボードを空にする
    Clear,
    /// 消したと知らせる
    NotifyCleared,
    /// ログに書く（起きたことと、そのわけだけ）
    Log(ClipboardExpiryLog),
}

/// ログに書く、期限に起きたこと。中身・長さ・印は持たない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardExpiryLog {
    /// 印を取って、期限を付けた（写してから [`EXPIRY`] で消す）
    Set,
    /// 消した
    Cleared(ClearCause),
    /// 期限を付けない・付けた期限を外す（クリップボードには触らない）
    Dropped(DropCause),
    /// 印を取る時・期限が来た時に、書けない（ウインドウが前にない）。前に来るのを待つ
    Waiting,
    /// 期限で消したのに、少しあとに読み直しても同じ中身がある
    ClearFailed,
}

/// 消したわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearCause {
    /// 期限が来た
    Expired,
    /// 終了する
    Quitting,
    /// 終了する時に、ウインドウが前にない（消そうとはしたが、書けたかは分からない）
    QuittingOutOfReach,
}

/// 触らないわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropCause {
    /// 期限までに（終了するまでに）別のもの（テキストでないものも）が入った
    Replaced,
    /// 印を取る時に、テキストでないものが入っていた（書けなかったか、もう別のもの）
    NoText,
    /// Copy・Cut を見たが、書かなかった（読んだ印が、書く前と同じ）
    NotWritten,
}

/// クリップボードの期限（ウインドウに 1 つ。タブを閉じても続く）
#[derive(Debug, Default)]
pub struct ClipboardExpiry {
    state: State,
    /// 最後に頼んだタイマーの番号（頼むたびに 1 増やす）
    serial: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    /// 期限を付けたものはない
    #[default]
    Idle,
    /// 書いた・書いたかもしれない。[`SETTLE`] のあとに読んで印を取る
    Settling(Pending),
    /// 印を取る時に書けなかった（ウインドウが前にない）。前に来るのを待つ
    Unsettled(Pending),
    /// 印を取った。期限を待つ
    Armed(Expiry),
    /// 期限が来たが、書けなかった（ウインドウが前にない）。前に来るのを待つ
    Overdue(Expiry),
    /// 消した。[`SETTLE`] のあとに読んで、消えたかを確かめる
    Verifying(ClipboardMark),
}

/// 期限を付けた印と、その期限（[`ClipboardExpiryEvent::TimerFired`] の `now` と同じ起点）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Expiry {
    mark: ClipboardMark,
    deadline: Duration,
}

/// 印を取るのを待っている書き込み
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    /// 書いた
    Sure,
    /// 書いたかもしれない。`before` は書く前に読んだ印、`resume` は書いていなかったときに戻る所
    Maybe {
        before: Option<ClipboardMark>,
        resume: Resume,
    },
}

/// 書いていなかったときに戻る所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resume {
    Idle,
    /// 期限を付けた印（期限を過ぎて待っていたものも。期限はそのまま）
    Armed(Expiry),
    /// 消えたかを確かめる
    Verifying(ClipboardMark),
}

/// 終了する時、zz が写したものが入っているか
enum Ours {
    /// 入っている（印を取る前に、zz が書いた）
    Surely,
    /// この印なら入っている
    IfMark(ClipboardMark),
    /// 書いていない
    No,
}

impl ClipboardExpiry {
    /// 起きたことを受けて状態を変え、してほしいことを返す
    pub fn handle(&mut self, event: ClipboardExpiryEvent) -> Vec<ClipboardExpiryEffect> {
        match event {
            ClipboardExpiryEvent::Written(writing) => {
                self.state = State::Settling(self.pending(writing));
                vec![self.start_timer(SETTLE)]
            }
            ClipboardExpiryEvent::TimerFired { serial, seen, now } if serial == self.serial => {
                self.fired(seen, now)
            }
            // 前に頼んだタイマー（頼み直して捨てたもの）
            ClipboardExpiryEvent::TimerFired { .. } => Vec::new(),
            // 前に来た直後は古い中身が読めることがあるので、少し待ってから読み直す
            ClipboardExpiryEvent::Activated => match self.state {
                State::Unsettled(pending) => {
                    self.state = State::Settling(pending);
                    vec![self.start_timer(SETTLE)]
                }
                State::Overdue(expiry) => {
                    self.state = State::Armed(expiry);
                    vec![self.start_timer(SETTLE)]
                }
                State::Idle | State::Settling(_) | State::Armed(_) | State::Verifying(_) => {
                    Vec::new()
                }
            },
            ClipboardExpiryEvent::Quitting { seen } => self.quit(seen),
        }
    }

    /// 期限を付けたものがないか
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.state == State::Idle
    }

    /// 書き込みを受けて、印を取るのを待つもの。書いたなら、前の期限は捨てて取り直す。書いたかもしれないなら、
    /// 書いていなかったときに今の所へ戻れるようにする（印を取る前なら、前の書き込みをそのまま続ける）
    fn pending(&self, writing: Writing) -> Pending {
        let Writing::Maybe { before } = writing else {
            return Pending::Sure;
        };
        let resume = match self.state {
            State::Settling(pending) | State::Unsettled(pending) => return pending,
            State::Idle => Resume::Idle,
            State::Armed(expiry) | State::Overdue(expiry) => Resume::Armed(expiry),
            State::Verifying(mark) => Resume::Verifying(mark),
        };
        Pending::Maybe { before, resume }
    }

    /// 今頼んでいるタイマーが鳴った
    fn fired(&mut self, seen: ClipboardSeen, now: Duration) -> Vec<ClipboardExpiryEffect> {
        let reachable = seen.reach == ClipboardReach::Writable;
        match self.state {
            // 前にない間の読みは当てにならないので、印を取らずに前に来るのを待つ
            State::Settling(pending) if !reachable => {
                self.state = State::Unsettled(pending);
                vec![log(ClipboardExpiryLog::Waiting)]
            }
            // 読んだ印が書く前と同じ: 書かなかった
            State::Settling(Pending::Maybe { before, resume }) if seen.mark == before => {
                self.resume(resume, seen, now)
            }
            State::Settling(_) => {
                // テキストでないものが入っている（書けなかったか、もう別のもの）。触らない
                let Some(mark) = seen.mark else {
                    self.state = State::Idle;
                    return vec![log(ClipboardExpiryLog::Dropped(DropCause::NoText))];
                };
                self.state = State::Armed(Expiry {
                    mark,
                    deadline: now.saturating_add(REMAINING),
                });
                vec![self.start_timer(REMAINING), log(ClipboardExpiryLog::Set)]
            }
            // 前にない間の読みは当てにならないので、印が合うかは前に来てから決める
            State::Armed(expiry) if !reachable => {
                self.state = State::Overdue(expiry);
                vec![log(ClipboardExpiryLog::Waiting)]
            }
            State::Armed(expiry) if seen.mark == Some(expiry.mark) => {
                self.state = State::Verifying(expiry.mark);
                vec![
                    ClipboardExpiryEffect::Clear,
                    ClipboardExpiryEffect::NotifyCleared,
                    log(ClipboardExpiryLog::Cleared(ClearCause::Expired)),
                    self.start_timer(SETTLE),
                ]
            }
            // 期限までに別のもの（テキストでないものも）が入った。触らない
            State::Armed(_) => {
                self.state = State::Idle;
                vec![log(ClipboardExpiryLog::Dropped(DropCause::Replaced))]
            }
            State::Verifying(mark) => {
                self.state = State::Idle;
                still_there(mark, seen)
            }
            // 頼んでいるタイマーはない（終了の道を通った・前に来るのを待っている）
            State::Idle | State::Unsettled(_) | State::Overdue(_) => Vec::new(),
        }
    }

    /// 書いていなかった: 前の所へ戻る（期限は延ばさない。過ぎていれば、すぐ読み直す）
    fn resume(
        &mut self,
        resume: Resume,
        seen: ClipboardSeen,
        now: Duration,
    ) -> Vec<ClipboardExpiryEffect> {
        match resume {
            Resume::Idle => {
                self.state = State::Idle;
                vec![log(ClipboardExpiryLog::Dropped(DropCause::NotWritten))]
            }
            Resume::Armed(expiry) => {
                self.state = State::Armed(expiry);
                vec![self.start_timer(expiry.deadline.saturating_sub(now))]
            }
            Resume::Verifying(mark) => {
                self.state = State::Idle;
                still_there(mark, seen)
            }
        }
    }

    /// 終了する。zz が写した中身なら消す。前にないときも、控えの読みで比べる（控えが違えば、前から離れる前に
    /// もう別のものが入っていて、離れている間に zz は書けない）。同じなら消そうとするが、書けたかは分からない
    fn quit(&mut self, seen: ClipboardSeen) -> Vec<ClipboardExpiryEffect> {
        let ours = match std::mem::take(&mut self.state) {
            State::Idle => return Vec::new(),
            // 印を取る前でも、zz が今書いたばかりなので消す
            State::Settling(Pending::Sure) | State::Unsettled(Pending::Sure) => Ours::Surely,
            // 書いたかもしれない: 書く前と違う印が読めたら書いた。同じなら書いていないので、前の所の見方で
            State::Settling(Pending::Maybe { before, resume })
            | State::Unsettled(Pending::Maybe { before, resume }) => {
                if seen.mark == before {
                    match resume {
                        Resume::Idle => Ours::No,
                        Resume::Armed(Expiry { mark, .. }) | Resume::Verifying(mark) => {
                            Ours::IfMark(mark)
                        }
                    }
                } else {
                    Ours::Surely
                }
            }
            State::Armed(Expiry { mark, .. })
            | State::Overdue(Expiry { mark, .. })
            | State::Verifying(mark) => Ours::IfMark(mark),
        };
        let cause = match seen.reach {
            ClipboardReach::Writable => ClearCause::Quitting,
            ClipboardReach::OutOfReach => ClearCause::QuittingOutOfReach,
        };
        match ours {
            Ours::No => vec![log(ClipboardExpiryLog::Dropped(DropCause::NotWritten))],
            Ours::IfMark(mark) if seen.mark != Some(mark) => {
                vec![log(ClipboardExpiryLog::Dropped(DropCause::Replaced))]
            }
            Ours::Surely | Ours::IfMark(_) => vec![
                ClipboardExpiryEffect::Clear,
                log(ClipboardExpiryLog::Cleared(cause)),
            ],
        }
    }

    /// 次の番号でタイマーを頼む
    fn start_timer(&mut self, after: Duration) -> ClipboardExpiryEffect {
        self.serial += 1;
        ClipboardExpiryEffect::StartTimer {
            serial: self.serial,
            after,
        }
    }
}

const fn log(what: ClipboardExpiryLog) -> ClipboardExpiryEffect {
    ClipboardExpiryEffect::Log(what)
}

/// 消したあとに読み直して、まだ同じ中身なら消せなかったと書く（前にない間の読みは当てにしない）
fn still_there(mark: ClipboardMark, seen: ClipboardSeen) -> Vec<ClipboardExpiryEffect> {
    if seen.reach == ClipboardReach::Writable && seen.mark == Some(mark) {
        vec![log(ClipboardExpiryLog::ClearFailed)]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
