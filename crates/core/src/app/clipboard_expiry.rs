//! クリップボードをあとで消す（sans-IO）。
//!
//! 機微なタブから写したら、[`EXPIRY`] のあとに、まだ zz が写した中身なら空にする。別のもの（テキストでないものも）が
//! 入っていたら触らない（ほかのアプリで写したものを消さない）。
//!
//! 何を写したかは覚えない。Shell が、読んだクリップボードのテキストから作る印（[`ClipboardMark`]。その起動だけの鍵で
//! 求めたハッシュ）だけを持つ。時刻も持たない: 通し番号つきのタイマーを頼み（[`ClipboardExpiryEffect::StartTimer`]）、
//! 鳴ったら Shell がクリップボードを読んで、その番号と一緒に渡す（[`ClipboardExpiryEvent::TimerFired`]）。頼み直すと
//! 番号が進むので、前に頼んだタイマーが鳴っても何もしない。
//!
//! 印は、書いた時でなく少しあと（[`SETTLE`]）に読んで取る。エディタコンポーネントや入力欄が書く口では、何を書いたかが
//! 分からない（「これから書く」しか分からない）。zz が書く口でも、Wayland では書いた直後に読むと書く前の中身が返る。
//! どの口も「書いた → 少しあとに読む」の 1 本にそろえる。
//!
//! 期限が来ても書けないとき（Wayland で、zz のウインドウが前にない）は、期限を過ぎたまま待ち、ウインドウが前に来たら
//! 少し待って読み直し、まだ同じ中身なら消す。終了するときは、zz が写した中身なら（印を取る前でも）消す。
//!
//! ログに書くこと（期限を付けた・消した・落とした・待っている）とそのわけも、ここが返す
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

/// 今、クリップボードへ書けるか（Wayland では、zz のウインドウが前にないと書けない）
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

/// クリップボードの期限に起きたこと
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardExpiryEvent {
    /// 機微なタブから書いた（か、エディタコンポーネントや入力欄がこれから書く）
    Written,
    /// 頼んだタイマー（番号 `serial`）が鳴った。`seen` は、Shell が渡す直前に読んだもの
    TimerFired { serial: u64, seen: ClipboardSeen },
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
    /// 期限が来たが、書けない（ウインドウが前にない）。前に来るのを待つ
    Waiting,
}

/// 消したわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearCause {
    /// 期限が来た
    Expired,
    /// 終了する
    Quitting,
}

/// 触らないわけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropCause {
    /// 期限までに（終了するまでに）別のもの（テキストでないものも）が入った
    Replaced,
    /// 印を取る時に、テキストでないものが入っていた（書けなかったか、もう別のもの）
    NoText,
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
    /// 書いた。[`SETTLE`] のあとに読んで印を取る
    Settling,
    /// 印を取った。期限を待つ
    Armed(ClipboardMark),
    /// 期限は過ぎたが、書けなかった（ウインドウが前にない）。前に来るのを待つ
    Overdue(ClipboardMark),
}

impl ClipboardExpiry {
    /// 起きたことを受けて状態を変え、してほしいことを返す
    pub fn handle(&mut self, event: ClipboardExpiryEvent) -> Vec<ClipboardExpiryEffect> {
        match event {
            ClipboardExpiryEvent::Written => {
                self.state = State::Settling;
                vec![self.start_timer(SETTLE)]
            }
            ClipboardExpiryEvent::TimerFired { serial, seen } if serial == self.serial => {
                self.fired(seen)
            }
            // 前に頼んだタイマー（頼み直して捨てたもの）
            ClipboardExpiryEvent::TimerFired { .. } => Vec::new(),
            ClipboardExpiryEvent::Activated => match self.state {
                // 前に来た直後は古い中身が読めることがあるので、少し待ってから読み直す
                State::Overdue(mark) => {
                    self.state = State::Armed(mark);
                    vec![self.start_timer(SETTLE)]
                }
                State::Idle | State::Settling | State::Armed(_) => Vec::new(),
            },
            ClipboardExpiryEvent::Quitting { seen } => match std::mem::take(&mut self.state) {
                State::Idle => Vec::new(),
                State::Armed(mark) | State::Overdue(mark) if seen.mark != Some(mark) => {
                    vec![log(ClipboardExpiryLog::Dropped(DropCause::Replaced))]
                }
                // 印を取る前でも、zz が今書いたばかりなので消す
                State::Settling | State::Armed(_) | State::Overdue(_) => vec![
                    ClipboardExpiryEffect::Clear,
                    log(ClipboardExpiryLog::Cleared(ClearCause::Quitting)),
                ],
            },
        }
    }

    /// 期限を付けたものがないか
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.state == State::Idle
    }

    /// 今頼んでいるタイマーが鳴った
    fn fired(&mut self, seen: ClipboardSeen) -> Vec<ClipboardExpiryEffect> {
        match (self.state, seen.mark) {
            (State::Settling, Some(mark)) => {
                self.state = State::Armed(mark);
                vec![self.start_timer(REMAINING), log(ClipboardExpiryLog::Set)]
            }
            (State::Armed(armed), Some(mark)) if mark == armed => match seen.reach {
                ClipboardReach::Writable => {
                    self.state = State::Idle;
                    vec![
                        ClipboardExpiryEffect::Clear,
                        ClipboardExpiryEffect::NotifyCleared,
                        log(ClipboardExpiryLog::Cleared(ClearCause::Expired)),
                    ]
                }
                ClipboardReach::OutOfReach => {
                    self.state = State::Overdue(armed);
                    vec![log(ClipboardExpiryLog::Waiting)]
                }
            },
            // 印を取る時にテキストでないものが入っている（書けなかったか、もう別のもの）。触らない
            (State::Settling, None) => {
                self.state = State::Idle;
                vec![log(ClipboardExpiryLog::Dropped(DropCause::NoText))]
            }
            // 期限までに別のもの（テキストでないものも）が入った。触らない
            (State::Armed(_), _) => {
                self.state = State::Idle;
                vec![log(ClipboardExpiryLog::Dropped(DropCause::Replaced))]
            }
            // 頼んでいるタイマーはない（頼んだあとに終了の道を通った・期限を過ぎて待っている）
            (State::Idle | State::Overdue(_), _) => Vec::new(),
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::ClipboardExpiryEffect::{Clear, Log, NotifyCleared, StartTimer};
    use super::ClipboardExpiryEvent::{Activated, Quitting, TimerFired, Written};
    use super::*;

    /// ログに書くこと
    const SET: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Set);
    const EXPIRED: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Cleared(ClearCause::Expired));
    const CLEARED_ON_QUIT: ClipboardExpiryEffect =
        Log(ClipboardExpiryLog::Cleared(ClearCause::Quitting));
    const REPLACED: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Dropped(DropCause::Replaced));
    const NOT_TEXT: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Dropped(DropCause::NoText));
    const WAITING: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Waiting);

    const fn mark(hash: u64) -> ClipboardMark {
        ClipboardMark::from_hash(hash)
    }

    /// 印 `hash` のテキストが入っていて、書ける
    const fn writable(hash: u64) -> ClipboardSeen {
        ClipboardSeen {
            mark: Some(mark(hash)),
            reach: ClipboardReach::Writable,
        }
    }

    /// 印 `hash` のテキストが入っているが、書けない
    const fn out_of_reach(hash: u64) -> ClipboardSeen {
        ClipboardSeen {
            mark: Some(mark(hash)),
            reach: ClipboardReach::OutOfReach,
        }
    }

    /// テキストが入っていない
    const NO_TEXT: ClipboardSeen = ClipboardSeen {
        mark: None,
        reach: ClipboardReach::Writable,
    };

    /// 書いて、印を取る前（タイマーの番号は 1）
    fn settling() -> ClipboardExpiry {
        let mut expiry = ClipboardExpiry::default();
        assert_eq!(
            expiry.handle(Written),
            [StartTimer {
                serial: 1,
                after: SETTLE
            }]
        );
        expiry
    }

    /// 印 `hash` を取って、期限を待つ（タイマーの番号は 2）
    fn armed(hash: u64) -> ClipboardExpiry {
        let mut expiry = settling();
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 1,
                seen: writable(hash)
            }),
            [
                StartTimer {
                    serial: 2,
                    after: REMAINING
                },
                SET
            ]
        );
        expiry
    }

    /// 印 `hash` の期限を過ぎて、前に来るのを待つ（最後に頼んだタイマーの番号は 2）
    fn overdue(hash: u64) -> ClipboardExpiry {
        let mut expiry = armed(hash);
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 2,
                seen: out_of_reach(hash)
            }),
            [WAITING]
        );
        assert_eq!(expiry.state, State::Overdue(mark(hash)));
        expiry
    }

    /// 写して、少しあとに印を取り、写してから 60 秒で、まだ同じ中身なら消して知らせる
    #[test]
    fn a_copy_is_cleared_when_it_expires() {
        assert_eq!(SETTLE + REMAINING, EXPIRY);
        assert_eq!(EXPIRY, Duration::from_secs(60));
        let mut expiry = armed(7);
        assert!(!expiry.is_idle());
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 2,
                seen: writable(7)
            }),
            [Clear, NotifyCleared, EXPIRED]
        );
        assert!(expiry.is_idle());
    }

    /// どの状態でも、写し直すと印を取り直す（期限は写し直した所から数える）。前のタイマーは鳴っても何もしない
    #[test]
    fn writing_again_starts_over_from_any_state() {
        let cases = [
            (ClipboardExpiry::default(), 1),
            (settling(), 2),
            (armed(7), 3),
            (overdue(7), 3),
        ];
        for (mut expiry, serial) in cases {
            let before = expiry.state;
            assert_eq!(
                expiry.handle(Written),
                [StartTimer {
                    serial,
                    after: SETTLE
                }],
                "{before:?}"
            );
            assert_eq!(expiry.state, State::Settling, "{before:?}");
            for old in 0..serial {
                assert_eq!(
                    expiry.handle(TimerFired {
                        serial: old,
                        seen: writable(7)
                    }),
                    [],
                    "{before:?} {old}"
                );
                assert_eq!(expiry.state, State::Settling, "{before:?} {old}");
            }
        }
    }

    /// 印を取る時にテキストが入っていなければ、期限を付けない
    #[test]
    fn no_text_after_settling_drops_the_expiry() {
        let mut expiry = settling();
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 1,
                seen: NO_TEXT
            }),
            [NOT_TEXT]
        );
        assert!(expiry.is_idle());
    }

    /// 期限までに別のもの（テキストでないものも）が入ったら、触らない
    #[test]
    fn something_else_on_the_clipboard_is_left_alone() {
        for seen in [writable(8), out_of_reach(8), NO_TEXT] {
            let mut expiry = armed(7);
            assert_eq!(
                expiry.handle(TimerFired { serial: 2, seen }),
                [REPLACED],
                "{seen:?}"
            );
            assert!(expiry.is_idle(), "{seen:?}");
        }
    }

    /// 期限に書けなければ待ち、前に来たら少し待って読み直す。同じ中身なら消し、別のものなら触らない
    #[test]
    fn an_unreachable_clipboard_is_cleared_after_the_window_comes_back() {
        let mut expiry = overdue(7);
        assert_eq!(
            expiry.handle(Activated),
            [StartTimer {
                serial: 3,
                after: SETTLE
            }]
        );
        assert_eq!(expiry.state, State::Armed(mark(7)));
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 3,
                seen: writable(7)
            }),
            [Clear, NotifyCleared, EXPIRED]
        );
        assert!(expiry.is_idle());

        // 前に来ても、まだ書けなければ待ち続ける
        let mut expiry = overdue(7);
        expiry.handle(Activated);
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 3,
                seen: out_of_reach(7)
            }),
            [WAITING]
        );
        assert_eq!(expiry.state, State::Overdue(mark(7)));

        // 離れている間に別のものが入っていたら触らない
        let mut expiry = overdue(7);
        expiry.handle(Activated);
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 3,
                seen: writable(8)
            }),
            [REPLACED]
        );
        assert!(expiry.is_idle());
    }

    /// 期限を過ぎて待っているとき（と何もないとき）のほかは、前に来ても何もしない
    #[test]
    fn activation_matters_only_while_overdue() {
        for mut expiry in [ClipboardExpiry::default(), settling(), armed(7)] {
            let (state, serial) = (expiry.state, expiry.serial);
            assert_eq!(expiry.handle(Activated), [], "{state:?}");
            assert_eq!((expiry.state, expiry.serial), (state, serial));
        }
    }

    /// 終了するときは、zz が写した中身なら消す（知らせはしない）。印を取る前は、読んだものによらず消す
    #[test]
    fn quitting_clears_only_what_zz_copied() {
        let quit = |mut expiry: ClipboardExpiry, seen| {
            let effects = expiry.handle(Quitting { seen });
            assert!(expiry.is_idle());
            effects
        };
        for seen in [writable(7), writable(8), NO_TEXT] {
            assert_eq!(quit(settling(), seen), [Clear, CLEARED_ON_QUIT], "{seen:?}");
            assert_eq!(quit(ClipboardExpiry::default(), seen), [], "{seen:?}");
        }
        for seen in [writable(7), out_of_reach(7)] {
            assert_eq!(quit(armed(7), seen), [Clear, CLEARED_ON_QUIT], "{seen:?}");
            assert_eq!(quit(overdue(7), seen), [Clear, CLEARED_ON_QUIT], "{seen:?}");
        }
        for seen in [writable(8), NO_TEXT] {
            assert_eq!(quit(armed(7), seen), [REPLACED], "{seen:?}");
            assert_eq!(quit(overdue(7), seen), [REPLACED], "{seen:?}");
        }
    }

    /// 頼んでいるタイマーがないときに今の番号が鳴っても（終了の道を通ったあと・期限を過ぎて待っている間）、何もしない
    #[test]
    fn a_timer_with_nothing_to_do_does_nothing() {
        let mut expiry = armed(7);
        expiry.handle(Quitting { seen: NO_TEXT });
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 2,
                seen: writable(7)
            }),
            []
        );
        assert!(expiry.is_idle());
        let mut expiry = overdue(7);
        assert_eq!(
            expiry.handle(TimerFired {
                serial: 2,
                seen: writable(7)
            }),
            []
        );
        assert_eq!(expiry.state, State::Overdue(mark(7)));
    }

    /// 印は、ログに出しても中身もハッシュも出さない
    #[test]
    fn a_mark_shows_neither_the_text_nor_the_hash() {
        assert_eq!(format!("{:?}", mark(4242)), "<mark>");
        let event = format!(
            "{:?}",
            TimerFired {
                serial: 1,
                seen: writable(4242)
            }
        );
        assert!(!event.contains("4242"), "{event}");
        assert!(!format!("{:?}", armed(4242)).contains("4242"));
    }

    /// 返したもののうち、ログに書くこと
    fn logs(effects: &[ClipboardExpiryEffect]) -> Vec<ClipboardExpiryLog> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Log(what) => Some(*what),
                _ => None,
            })
            .collect()
    }

    /// ログに書くわけの表: 期限を付けた・消した（なぜ）・落とした（なぜ）・待っている。何も変えないときは書かない
    #[test]
    fn each_outcome_carries_its_log_reason() {
        use ClipboardExpiryLog::{Cleared, Dropped, Set, Waiting};
        let fire = |serial, seen| TimerFired { serial, seen };
        let cases = [
            ("写した", ClipboardExpiry::default(), Written, None),
            ("写し直した", armed(7), Written, None),
            ("印を取った", settling(), fire(1, writable(7)), Some(Set)),
            (
                "印を取る時にテキストでない",
                settling(),
                fire(1, NO_TEXT),
                Some(Dropped(DropCause::NoText)),
            ),
            (
                "期限で消した",
                armed(7),
                fire(2, writable(7)),
                Some(Cleared(ClearCause::Expired)),
            ),
            (
                "期限に書けない",
                armed(7),
                fire(2, out_of_reach(7)),
                Some(Waiting),
            ),
            (
                "期限までに別のもの",
                armed(7),
                fire(2, out_of_reach(8)),
                Some(Dropped(DropCause::Replaced)),
            ),
            (
                "期限までにテキストでないもの",
                armed(7),
                fire(2, NO_TEXT),
                Some(Dropped(DropCause::Replaced)),
            ),
            ("前に来た", overdue(7), Activated, None),
            ("古いタイマー", armed(7), fire(1, writable(7)), None),
            (
                "待っている間のタイマー",
                overdue(7),
                fire(2, writable(7)),
                None,
            ),
            (
                "終了で消した",
                overdue(7),
                Quitting {
                    seen: out_of_reach(7),
                },
                Some(Cleared(ClearCause::Quitting)),
            ),
            (
                "印を取る前に終了",
                settling(),
                Quitting { seen: NO_TEXT },
                Some(Cleared(ClearCause::Quitting)),
            ),
            (
                "終了の時に別のもの",
                armed(7),
                Quitting { seen: writable(8) },
                Some(Dropped(DropCause::Replaced)),
            ),
            (
                "何もない時に終了",
                ClipboardExpiry::default(),
                Quitting { seen: writable(7) },
                None,
            ),
        ];
        for (name, mut expiry, event, expected) in cases {
            let effects = expiry.handle(event);
            assert_eq!(logs(&effects), Vec::from_iter(expected), "{name}");
        }
    }

    /// 入力の並びの 1 つ。タイマーは、今頼んでいる番号か、勝手な番号で鳴らす
    #[derive(Debug, Clone)]
    enum Step {
        Written,
        Fire {
            current: bool,
            serial: u64,
            seen: ClipboardSeen,
        },
        Activated,
        Quitting(ClipboardSeen),
    }

    fn seen() -> impl Strategy<Value = ClipboardSeen> {
        (
            proptest::option::of(0u64..3),
            prop_oneof![
                Just(ClipboardReach::Writable),
                Just(ClipboardReach::OutOfReach)
            ],
        )
            .prop_map(|(hash, reach)| ClipboardSeen {
                mark: hash.map(mark),
                reach,
            })
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            Just(Step::Written),
            (any::<bool>(), 0u64..6, seen()).prop_map(|(current, serial, seen)| Step::Fire {
                current,
                serial,
                seen
            }),
            Just(Step::Activated),
            seen().prop_map(Step::Quitting),
        ]
    }

    proptest! {
        /// どんな順で起きても:
        /// (a) 消すのは、今のタイマーが鳴って、覚えた印と同じテキストが入っていて書けるときか、終了するときだけ
        /// (b) 古い番号のタイマーは何もしない（状態も変えない）
        /// (c) 知らせは、消すのと一緒にだけ（終了のときは知らせない）
        /// (d) タイマーの番号は頼むたびに増え、待つのは [`SETTLE`] か残りの時間
        #[test]
        fn clearing_follows_the_mark_and_the_current_timer(
            steps in proptest::collection::vec(step(), 0..40),
        ) {
            let mut expiry = ClipboardExpiry::default();
            let mut started = 0;
            for step in steps {
                let before = expiry.state;
                let event = match step {
                    Step::Written => Written,
                    Step::Fire { current, serial, seen } => TimerFired {
                        serial: if current { started } else { serial },
                        seen,
                    },
                    Step::Activated => Activated,
                    Step::Quitting(seen) => Quitting { seen },
                };
                let effects = expiry.handle(event);
                let clears = effects.contains(&Clear);
                let logged = logs(&effects);
                prop_assert!(logged.len() <= 1, "{:?}", effects);
                let logged = logged.first().copied();
                match event {
                    TimerFired { serial, seen } if serial == started => {
                        let expected = matches!(before, State::Armed(armed) if seen.mark == Some(armed))
                            && seen.reach == ClipboardReach::Writable;
                        prop_assert_eq!(clears, expected, "{:?} {:?}", before, event);
                    }
                    TimerFired { .. } => {
                        prop_assert!(effects.is_empty(), "{:?} {:?} {:?}", before, event, effects);
                        prop_assert_eq!(expiry.state, before);
                    }
                    Quitting { .. } => {
                        prop_assert!(!effects.contains(&NotifyCleared), "{:?}", effects);
                        prop_assert!(expiry.is_idle());
                    }
                    Written | Activated => prop_assert!(!clears, "{:?} {:?}", event, effects),
                }
                prop_assert_eq!(effects.contains(&NotifyCleared), clears && !matches!(event, Quitting { .. }));
                if clears {
                    prop_assert!(expiry.is_idle());
                }
                // (e) ログのわけは、したことと合う: 消したら消したわけ（終了か期限か）・期限を付けたら残りの時間の
                // タイマーと一緒に・待つのは期限に書けなかった時・落としたら何も消さずに何もない状態へ
                match logged {
                    Some(ClipboardExpiryLog::Cleared(cause)) => {
                        prop_assert!(clears);
                        prop_assert_eq!(cause == ClearCause::Quitting, matches!(event, Quitting { .. }));
                    }
                    Some(ClipboardExpiryLog::Set) => prop_assert!(
                        effects.iter().any(|effect| matches!(effect, StartTimer { after, .. } if *after == REMAINING)),
                        "{:?}", effects
                    ),
                    Some(ClipboardExpiryLog::Waiting) => prop_assert!(
                        matches!((before, expiry.state), (State::Armed(_), State::Overdue(_))),
                        "{:?} {:?}", before, expiry.state
                    ),
                    Some(ClipboardExpiryLog::Dropped(_)) => {
                        prop_assert!(!clears && expiry.is_idle() && before != State::Idle, "{:?}", before);
                    }
                    None => prop_assert!(
                        (!clears && expiry.state == before) || matches!(event, Written | Activated),
                        "{:?} {:?} {:?}", before, event, effects
                    ),
                }
                for effect in &effects {
                    if let StartTimer { serial, after } = *effect {
                        prop_assert_eq!(serial, started + 1);
                        prop_assert!(after == SETTLE || after == REMAINING, "{:?}", after);
                        started = serial;
                    }
                }
            }
        }
    }
}
