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
const NOT_WRITTEN: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Dropped(DropCause::NotWritten));
const WAITING: ClipboardExpiryEffect = Log(ClipboardExpiryLog::Waiting);
const STILL_THERE: ClipboardExpiryEffect = Log(ClipboardExpiryLog::ClearFailed);
const CLEARED_ON_QUIT_AWAY: ClipboardExpiryEffect =
    Log(ClipboardExpiryLog::Cleared(ClearCause::QuittingOutOfReach));

/// zz が書いた
const SURE: ClipboardExpiryEvent = Written(Writing::Sure);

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

/// 印 `hash` のテキストが入っていると読めたが、書けない（読みも当てにならない）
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

/// 書くかもしれない（書く前に読んだ印は `hash`）
const fn maybe(hash: u64) -> ClipboardExpiryEvent {
    Written(Writing::Maybe {
        before: Some(mark(hash)),
    })
}

/// 番号 `serial` のタイマーが、時刻 `now` に鳴った
const fn fire(serial: u64, seen: ClipboardSeen, now: Duration) -> ClipboardExpiryEvent {
    TimerFired { serial, seen, now }
}

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// 時刻 0 に書いて、印を取る前（タイマーの番号は 1）
fn settling() -> ClipboardExpiry {
    let mut expiry = ClipboardExpiry::default();
    assert_eq!(
        expiry.handle(SURE),
        [StartTimer {
            serial: 1,
            after: SETTLE
        }]
    );
    expiry
}

/// 印 `hash` を取って、期限（時刻 [`EXPIRY`]）を待つ（タイマーの番号は 2）
fn armed(hash: u64) -> ClipboardExpiry {
    let mut expiry = settling();
    assert_eq!(
        expiry.handle(fire(1, writable(hash), SETTLE)),
        [
            StartTimer {
                serial: 2,
                after: REMAINING
            },
            SET
        ]
    );
    assert_eq!(
        expiry.state,
        State::Armed(Expiry {
            mark: mark(hash),
            deadline: EXPIRY
        })
    );
    expiry
}

/// 印 `hash` の期限に書けず、前に来るのを待つ（最後に頼んだタイマーの番号は 2）
fn overdue(hash: u64) -> ClipboardExpiry {
    let mut expiry = armed(hash);
    assert_eq!(
        expiry.handle(fire(2, out_of_reach(hash), EXPIRY)),
        [WAITING]
    );
    assert!(matches!(expiry.state, State::Overdue(_)));
    expiry
}

/// 印 `hash` を期限で消して、消えたかを確かめる前（タイマーの番号は 3）
fn verifying(hash: u64) -> ClipboardExpiry {
    let mut expiry = armed(hash);
    assert_eq!(
        expiry.handle(fire(2, writable(hash), EXPIRY)),
        [
            Clear,
            NotifyCleared,
            EXPIRED,
            StartTimer {
                serial: 3,
                after: SETTLE
            }
        ]
    );
    assert_eq!(expiry.state, State::Verifying(mark(hash)));
    expiry
}

/// 何もないところで、書く前の印が `hash` の Copy を見た（タイマーの番号は 1）
fn copied(hash: u64) -> ClipboardExpiry {
    let mut expiry = ClipboardExpiry::default();
    expiry.handle(maybe(hash));
    expiry
}

/// 印を取る時に書けず、前に来るのを待つ（最後に頼んだタイマーの番号は 1）
fn unsettled() -> ClipboardExpiry {
    let mut expiry = settling();
    assert_eq!(expiry.handle(fire(1, out_of_reach(7), SETTLE)), [WAITING]);
    assert_eq!(expiry.state, State::Unsettled(Pending::Sure));
    expiry
}

/// 写して、少しあとに印を取り、写してから 60 秒で、まだ同じ中身なら消して知らせ、少しあとに消えたかを確かめる
#[test]
fn a_copy_is_cleared_when_it_expires() {
    assert_eq!(SETTLE + REMAINING, EXPIRY);
    assert_eq!(EXPIRY, Duration::from_secs(60));
    let mut expiry = verifying(7);
    assert!(!expiry.is_idle());
    assert_eq!(expiry.handle(fire(3, NO_TEXT, EXPIRY + SETTLE)), []);
    assert!(expiry.is_idle());
}

/// 消したあとに読み直して、まだ同じ中身なら消せなかったと書く。前にない間の読みでは書かない
#[test]
fn a_clear_that_did_not_take_is_logged() {
    let mut expiry = verifying(7);
    assert_eq!(
        expiry.handle(fire(3, writable(7), EXPIRY + SETTLE)),
        [STILL_THERE]
    );
    assert!(expiry.is_idle());
    let mut expiry = verifying(7);
    assert_eq!(expiry.handle(fire(3, out_of_reach(7), EXPIRY + SETTLE)), []);
    assert!(expiry.is_idle());
}

/// どの状態でも、zz が写し直すと印を取り直す（期限は写し直した所から数える）。前のタイマーは鳴っても何もしない
#[test]
fn writing_again_starts_over_from_any_state() {
    let cases = [
        (ClipboardExpiry::default(), 1),
        (settling(), 2),
        (unsettled(), 2),
        (armed(7), 3),
        (overdue(7), 3),
        (verifying(7), 4),
    ];
    for (mut expiry, serial) in cases {
        let before = expiry.state;
        assert_eq!(
            expiry.handle(SURE),
            [StartTimer {
                serial,
                after: SETTLE
            }],
            "{before:?}"
        );
        assert_eq!(expiry.state, State::Settling(Pending::Sure), "{before:?}");
        for old in 0..serial {
            assert_eq!(
                expiry.handle(fire(old, writable(7), secs(1))),
                [],
                "{before:?} {old}"
            );
            assert_eq!(
                expiry.state,
                State::Settling(Pending::Sure),
                "{before:?} {old}"
            );
        }
    }
}

/// 印を取る時にテキストが入っていなければ、期限を付けない
#[test]
fn no_text_after_settling_drops_the_expiry() {
    let mut expiry = settling();
    assert_eq!(expiry.handle(fire(1, NO_TEXT, SETTLE)), [NOT_TEXT]);
    assert!(expiry.is_idle());
}

/// 期限までに別のもの（テキストでないものも）が入ったら、触らない
#[test]
fn something_else_on_the_clipboard_is_left_alone() {
    for seen in [writable(8), NO_TEXT] {
        let mut expiry = armed(7);
        assert_eq!(expiry.handle(fire(2, seen, EXPIRY)), [REPLACED], "{seen:?}");
        assert!(expiry.is_idle(), "{seen:?}");
    }
}

/// 前にない間に読んだ中身では何も決めない（最後に受けた知らせの控えで、当てにならない）。印を取るのも、期限に
/// 消すか捨てるかも、前に来て少したってから読み直して決める
#[test]
fn an_unreachable_read_decides_nothing() {
    // 期限に、別のもの・テキストでないものと読めても、捨てずに待つ
    for seen in [out_of_reach(8), out_of_reach(7), NO_TEXT_AWAY] {
        let mut expiry = armed(7);
        assert_eq!(expiry.handle(fire(2, seen, EXPIRY)), [WAITING], "{seen:?}");
        assert!(matches!(expiry.state, State::Overdue(_)), "{seen:?}");
    }
    // 印を取る時に、テキストでないものと読めても、捨てずに待つ
    let mut expiry = settling();
    assert_eq!(expiry.handle(fire(1, NO_TEXT_AWAY, SETTLE)), [WAITING]);
    assert_eq!(expiry.state, State::Unsettled(Pending::Sure));
    // 前に来たら、少し待って印を取る（期限はそこから）
    assert_eq!(
        expiry.handle(Activated),
        [StartTimer {
            serial: 2,
            after: SETTLE
        }]
    );
    assert_eq!(
        expiry.handle(fire(2, writable(7), secs(30))),
        [
            StartTimer {
                serial: 3,
                after: REMAINING
            },
            SET
        ]
    );
    assert_eq!(
        expiry.state,
        State::Armed(Expiry {
            mark: mark(7),
            deadline: secs(30) + REMAINING
        })
    );
}

/// 前にない間の、テキストでない読み
const NO_TEXT_AWAY: ClipboardSeen = ClipboardSeen {
    mark: None,
    reach: ClipboardReach::OutOfReach,
};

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
    assert!(matches!(expiry.state, State::Armed(_)));
    assert_eq!(
        expiry.handle(fire(3, writable(7), secs(90))),
        [
            Clear,
            NotifyCleared,
            EXPIRED,
            StartTimer {
                serial: 4,
                after: SETTLE
            }
        ]
    );

    // 前に来ても、まだ書けなければ待ち続ける
    let mut expiry = overdue(7);
    expiry.handle(Activated);
    assert_eq!(expiry.handle(fire(3, out_of_reach(7), secs(90))), [WAITING]);
    assert!(matches!(expiry.state, State::Overdue(_)));

    // 離れている間に別のものが入っていたら触らない
    let mut expiry = overdue(7);
    expiry.handle(Activated);
    assert_eq!(expiry.handle(fire(3, writable(8), secs(90))), [REPLACED]);
    assert!(expiry.is_idle());
}

/// 前に来るのを待っているときのほかは、前に来ても何もしない
#[test]
fn activation_matters_only_while_waiting_for_the_window() {
    for mut expiry in [
        ClipboardExpiry::default(),
        settling(),
        armed(7),
        verifying(7),
    ] {
        let (state, serial) = (expiry.state, expiry.serial);
        assert_eq!(expiry.handle(Activated), [], "{state:?}");
        assert_eq!((expiry.state, expiry.serial), (state, serial));
    }
}

/// 終了するときは、zz が写した中身なら消す（知らせはしない）。印を取る前は、読んだものによらず消す
#[test]
fn quitting_clears_only_what_zz_copied() {
    for seen in [writable(7), writable(8), NO_TEXT] {
        assert_eq!(quit(settling(), seen), [Clear, CLEARED_ON_QUIT], "{seen:?}");
        assert_eq!(
            quit(unsettled(), seen),
            [Clear, CLEARED_ON_QUIT],
            "{seen:?}"
        );
        assert_eq!(quit(ClipboardExpiry::default(), seen), [], "{seen:?}");
    }
    for expiry in [armed, overdue, verifying] {
        assert_eq!(quit(expiry(7), writable(7)), [Clear, CLEARED_ON_QUIT]);
        assert_eq!(quit(expiry(7), writable(8)), [REPLACED]);
        assert_eq!(quit(expiry(7), NO_TEXT), [REPLACED]);
    }
}

/// 終了する時に前にないなら、控えの読みで比べて消そうとし、書けたかは分からないので別のわけで書く。控えが違えば
/// （離れる前にもう別のものが入っていた）触らない
#[test]
fn quitting_out_of_reach_says_so() {
    for seen in [out_of_reach(7), out_of_reach(8), NO_TEXT_AWAY] {
        for expiry in [settling, unsettled] {
            assert_eq!(
                quit(expiry(), seen),
                [Clear, CLEARED_ON_QUIT_AWAY],
                "{seen:?}"
            );
        }
        assert_eq!(quit(ClipboardExpiry::default(), seen), [], "{seen:?}");
    }
    for expiry in [armed, overdue, verifying] {
        assert_eq!(
            quit(expiry(7), out_of_reach(7)),
            [Clear, CLEARED_ON_QUIT_AWAY]
        );
        assert_eq!(quit(expiry(7), out_of_reach(8)), [REPLACED]);
        assert_eq!(quit(expiry(7), NO_TEXT_AWAY), [REPLACED]);
    }
}

/// 終了して、何もない状態に戻ったことを確かめ、返したものを返す
fn quit(mut expiry: ClipboardExpiry, seen: ClipboardSeen) -> Vec<ClipboardExpiryEffect> {
    let effects = expiry.handle(Quitting { seen });
    assert!(expiry.is_idle());
    effects
}

/// 頼んでいるタイマーがないときに今の番号が鳴っても（終了の道を通ったあと・前に来るのを待っている間）、何もしない
#[test]
fn a_timer_with_nothing_to_do_does_nothing() {
    let mut expiry = armed(7);
    expiry.handle(Quitting { seen: NO_TEXT });
    assert_eq!(expiry.handle(fire(2, writable(7), EXPIRY)), []);
    assert!(expiry.is_idle());
    for (mut expiry, serial) in [(overdue(7), 2), (unsettled(), 1)] {
        let state = expiry.state;
        assert_eq!(expiry.handle(fire(serial, writable(7), EXPIRY)), []);
        assert_eq!(expiry.state, state);
    }
}

/// 印は、ログに出しても中身もハッシュも出さない
#[test]
fn a_mark_shows_neither_the_text_nor_the_hash() {
    assert_eq!(format!("{:?}", mark(4242)), "<mark>");
    let event = format!("{:?}", fire(1, writable(4242), SETTLE));
    assert!(!event.contains("4242"), "{event}");
    assert!(!format!("{:?}", maybe(4242)).contains("4242"));
    assert!(!format!("{:?}", armed(4242)).contains("4242"));
}

// ---- 書くかもしれない（Copy・Cut を見ただけ） ----

/// 何も選ばずにコピーした（書かなかった）: ほかのアプリの中身に期限を付けず、印を取る前に終了しても消さない
#[test]
fn an_unwritten_copy_leaves_someone_elses_text_alone() {
    let mut expiry = ClipboardExpiry::default();
    assert_eq!(
        expiry.handle(maybe(5)),
        [StartTimer {
            serial: 1,
            after: SETTLE
        }]
    );
    assert_eq!(expiry.handle(fire(1, writable(5), SETTLE)), [NOT_WRITTEN]);
    assert!(expiry.is_idle());
    // 印を取る前に終了しても、書く前と同じ中身なら消さない
    for seen in [writable(5), out_of_reach(5)] {
        let mut expiry = ClipboardExpiry::default();
        expiry.handle(maybe(5));
        assert_eq!(quit(expiry, seen), [NOT_WRITTEN], "{seen:?}");
    }
    // 書く前と違う中身が読めたら、書いた
    let mut expiry = ClipboardExpiry::default();
    expiry.handle(maybe(5));
    assert_eq!(quit(expiry, writable(9)), [Clear, CLEARED_ON_QUIT]);
    // 期限を付けていたものがあれば、その印で比べる
    let mut expiry = armed(7);
    expiry.handle(maybe(7));
    assert_eq!(quit(expiry, writable(7)), [Clear, CLEARED_ON_QUIT]);
}

/// 何も選ばずにコピーしても、前に付けた期限は延びも消えもしない（残りの時間で頼み直す。過ぎていればすぐ）
#[test]
fn an_unwritten_copy_keeps_the_expiry_as_it_was() {
    let mut expiry = armed(7);
    assert_eq!(
        expiry.handle(maybe(7)),
        [StartTimer {
            serial: 3,
            after: SETTLE
        }]
    );
    // 写してから 20 秒と少し: 残りは 40 秒
    assert_eq!(
        expiry.handle(fire(3, writable(7), secs(20) + SETTLE)),
        [StartTimer {
            serial: 4,
            after: secs(40).saturating_sub(SETTLE)
        }]
    );
    assert_eq!(
        expiry.handle(fire(4, writable(7), EXPIRY)),
        [
            Clear,
            NotifyCleared,
            EXPIRED,
            StartTimer {
                serial: 5,
                after: SETTLE
            }
        ]
    );

    // 期限を過ぎて待っていたもの: 書かなかったと分かったら、すぐ読み直す
    let mut expiry = overdue(7);
    expiry.handle(maybe(7));
    assert_eq!(
        expiry.handle(fire(3, writable(7), secs(80))),
        [StartTimer {
            serial: 4,
            after: Duration::ZERO
        }]
    );
    assert_eq!(
        expiry.handle(fire(4, writable(7), secs(80))),
        [
            Clear,
            NotifyCleared,
            EXPIRED,
            StartTimer {
                serial: 5,
                after: SETTLE
            }
        ]
    );
}

/// 選んでコピーした（書く前と違う中身が読めた）: 今までどおり、その中身に期限を付ける。前の期限は捨てる
#[test]
fn a_copy_that_writes_gets_its_own_expiry() {
    for mut expiry in [ClipboardExpiry::default(), armed(7)] {
        let serial = expiry.serial;
        expiry.handle(maybe(5));
        assert_eq!(
            expiry.handle(fire(serial + 1, writable(9), secs(10))),
            [
                StartTimer {
                    serial: serial + 2,
                    after: REMAINING
                },
                SET
            ]
        );
        assert_eq!(
            expiry.state,
            State::Armed(Expiry {
                mark: mark(9),
                deadline: secs(10) + REMAINING
            })
        );
    }
}

/// 裏目（受け入れる）: クリップボードにすでにあるのと同じ文字を機微なタブから写すと、書かなかったのと見分けられず、
/// 期限は付かない（その中身は、もともと外にあった）
#[test]
fn copying_what_is_already_on_the_clipboard_sets_no_expiry() {
    let mut expiry = ClipboardExpiry::default();
    expiry.handle(maybe(9));
    assert_eq!(expiry.handle(fire(1, writable(9), SETTLE)), [NOT_WRITTEN]);
    assert!(expiry.is_idle());
}

/// 印を取る前に重なったら: zz が書いたものは、あとの Copy・Cut で取り消さない。書くかもしれないものが続いたら、
/// いちばん前に読んだ印で比べる
#[test]
fn overlapping_writes_keep_the_earliest_view() {
    let mut expiry = settling();
    expiry.handle(maybe(9));
    assert_eq!(expiry.state, State::Settling(Pending::Sure));
    assert_eq!(
        expiry.handle(fire(2, writable(9), SETTLE)),
        [
            StartTimer {
                serial: 3,
                after: REMAINING
            },
            SET
        ]
    );

    let mut expiry = ClipboardExpiry::default();
    expiry.handle(maybe(5));
    // 1 つめが 9 を書いたので、2 つめの前に読んだ印は 9
    expiry.handle(maybe(9));
    assert_eq!(
        expiry.handle(fire(2, writable(9), SETTLE)),
        [
            StartTimer {
                serial: 3,
                after: REMAINING
            },
            SET
        ]
    );

    // zz が書いたら、前の書くかもしれないものは要らない
    let mut expiry = ClipboardExpiry::default();
    expiry.handle(maybe(9));
    expiry.handle(SURE);
    assert_eq!(expiry.state, State::Settling(Pending::Sure));
}

/// 消えたかを確かめる前に何も選ばずにコピーしても、確かめは続く
#[test]
fn an_unwritten_copy_while_verifying_still_verifies() {
    let mut expiry = verifying(7);
    expiry.handle(maybe(7));
    assert_eq!(
        expiry.handle(fire(4, writable(7), EXPIRY + SETTLE)),
        [STILL_THERE]
    );
    assert!(expiry.is_idle());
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

/// ログに書くわけの表: 期限を付けた・消した（なぜ）・落とした（なぜ）・待っている・消せなかった（なぜ）。
/// 何も変えないときは書かない
#[test]
fn each_outcome_carries_its_log_reason() {
    use ClipboardExpiryLog::{ClearFailed, Cleared, Dropped, Set, Waiting};
    let cases = [
        ("写した", ClipboardExpiry::default(), SURE, None),
        ("写し直した", armed(7), SURE, None),
        ("Copy を見た", armed(7), maybe(7), None),
        (
            "印を取った",
            settling(),
            fire(1, writable(7), SETTLE),
            Some(Set),
        ),
        (
            "印を取る時にテキストでない",
            settling(),
            fire(1, NO_TEXT, SETTLE),
            Some(Dropped(DropCause::NoText)),
        ),
        (
            "印を取る時に書けない",
            settling(),
            fire(1, out_of_reach(7), SETTLE),
            Some(Waiting),
        ),
        (
            "期限で消した",
            armed(7),
            fire(2, writable(7), EXPIRY),
            Some(Cleared(ClearCause::Expired)),
        ),
        (
            "期限に書けない",
            armed(7),
            fire(2, out_of_reach(8), EXPIRY),
            Some(Waiting),
        ),
        (
            "期限までに別のもの",
            armed(7),
            fire(2, writable(8), EXPIRY),
            Some(Dropped(DropCause::Replaced)),
        ),
        (
            "期限までにテキストでないもの",
            armed(7),
            fire(2, NO_TEXT, EXPIRY),
            Some(Dropped(DropCause::Replaced)),
        ),
        (
            "消したのに残っている",
            verifying(7),
            fire(3, writable(7), EXPIRY + SETTLE),
            Some(ClearFailed),
        ),
        ("消えていた", verifying(7), fire(3, NO_TEXT, EXPIRY), None),
        ("前に来た", overdue(7), Activated, None),
        ("古いタイマー", armed(7), fire(1, writable(7), SETTLE), None),
        (
            "待っている間のタイマー",
            overdue(7),
            fire(2, writable(7), EXPIRY),
            None,
        ),
        (
            "Copy を見たが書かなかった",
            copied(5),
            fire(1, writable(5), SETTLE),
            Some(Dropped(DropCause::NotWritten)),
        ),
    ];
    check_logs(cases);
}

/// 終了の時にログに書くわけの表
#[test]
fn quitting_carries_its_log_reason() {
    use ClipboardExpiryLog::{Cleared, Dropped};
    let cases = [
        (
            "終了で消した",
            overdue(7),
            Quitting { seen: writable(7) },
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
            "終了の時に前にない",
            armed(7),
            Quitting {
                seen: out_of_reach(7),
            },
            Some(Cleared(ClearCause::QuittingOutOfReach)),
        ),
        (
            "印を取る前に終了したが書いていなかった",
            copied(5),
            Quitting { seen: writable(5) },
            Some(Dropped(DropCause::NotWritten)),
        ),
        (
            "何もない時に終了",
            ClipboardExpiry::default(),
            Quitting { seen: writable(7) },
            None,
        ),
    ];
    check_logs(cases);
}

/// 表の 1 行ずつ、渡して返ったログのわけを確かめる
fn check_logs<const N: usize>(
    cases: [(
        &str,
        ClipboardExpiry,
        ClipboardExpiryEvent,
        Option<ClipboardExpiryLog>,
    ); N],
) {
    for (name, mut expiry, event, expected) in cases {
        let effects = expiry.handle(event);
        assert_eq!(logs(&effects), Vec::from_iter(expected), "{name}");
    }
}

/// 入力の並びの 1 つ。タイマーは、今頼んでいる番号か勝手な番号で、前の時刻から `later` ミリ秒あとに鳴らす
#[derive(Debug, Clone)]
enum Step {
    Written(Writing),
    Fire {
        current: bool,
        serial: u64,
        seen: ClipboardSeen,
        later: u64,
    },
    Activated,
    Quitting(ClipboardSeen),
}

fn seen_with(marks: impl Strategy<Value = Option<u64>>) -> impl Strategy<Value = ClipboardSeen> {
    (
        marks,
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

fn writing() -> impl Strategy<Value = Writing> {
    prop_oneof![
        Just(Writing::Sure),
        proptest::option::of(0u64..3).prop_map(|hash| Writing::Maybe {
            before: hash.map(mark)
        }),
    ]
}

fn step(
    writing: impl Strategy<Value = Writing>,
    marks: impl Strategy<Value = Option<u64>> + Clone,
) -> impl Strategy<Value = Step> {
    prop_oneof![
        writing.prop_map(Step::Written),
        (
            any::<bool>(),
            0u64..6,
            seen_with(marks.clone()),
            0u64..70_000
        )
            .prop_map(|(current, serial, seen, later)| Step::Fire {
                current,
                serial,
                seen,
                later
            }),
        Just(Step::Activated),
        seen_with(marks).prop_map(Step::Quitting),
    ]
}

/// 並びを渡していく（`check` は、渡す前の状態・渡したもの・返ったもの・渡したあとの状態を見る）
fn run(
    steps: Vec<Step>,
    mut check: impl FnMut(
        State,
        ClipboardExpiryEvent,
        &[ClipboardExpiryEffect],
        State,
        u64,
    ) -> Result<(), TestCaseError>,
) -> Result<(), TestCaseError> {
    let mut expiry = ClipboardExpiry::default();
    let mut now = Duration::ZERO;
    for step in steps {
        let started = expiry.serial;
        let event = match step {
            Step::Written(writing) => Written(writing),
            Step::Fire {
                current,
                serial,
                seen,
                later,
            } => {
                now += Duration::from_millis(later);
                fire(if current { started } else { serial }, seen, now)
            }
            Step::Activated => Activated,
            Step::Quitting(seen) => Quitting { seen },
        };
        let before = expiry.state;
        let effects = expiry.handle(event);
        check(before, event, &effects, expiry.state, started)?;
        for effect in &effects {
            if let StartTimer { serial, after } = *effect {
                prop_assert_eq!(serial, started + 1);
                prop_assert!(after <= REMAINING, "{:?}", after);
            }
        }
    }
    Ok(())
}

proptest! {
    /// どんな順で起きても:
    /// (a) 消すのは、今のタイマーが鳴って、期限を付けた印と同じテキストが入っていて書けるときか、終了するときだけ
    /// (b) 古い番号のタイマーは何もしない（状態も変えない）
    /// (c) 知らせは、消すのと一緒にだけ（終了のときは知らせない）
    /// (d) タイマーの番号は頼むたびに 1 増え、待つのは残りの時間まで
    /// (e) ログのわけは、したことと合う
    /// (f) 前にない間の読みでは、期限を捨てない（印を取る前のものも、期限を付けたものも）
    #[test]
    fn clearing_follows_the_mark_and_the_current_timer(
        steps in proptest::collection::vec(step(writing(), proptest::option::of(0u64..3)), 0..40),
    ) {
        run(steps, |before, event, effects, after, started| {
            let clears = effects.contains(&Clear);
            let quitting = matches!(event, Quitting { .. });
            match event {
                TimerFired { serial, seen, .. } if serial == started => {
                    let expected = matches!(before, State::Armed(expiry) if seen.mark == Some(expiry.mark))
                        && seen.reach == ClipboardReach::Writable;
                    prop_assert_eq!(clears, expected, "{:?} {:?}", before, event);
                    if seen.reach == ClipboardReach::OutOfReach
                        && matches!(before, State::Settling(_) | State::Armed(_))
                    {
                        prop_assert!(!matches!(after, State::Idle), "{:?} {:?}", before, event);
                    }
                }
                TimerFired { .. } => {
                    prop_assert!(effects.is_empty(), "{:?} {:?} {:?}", before, event, effects);
                    prop_assert_eq!(after, before);
                }
                Quitting { .. } => prop_assert_eq!(after, State::Idle),
                Written(_) | Activated => prop_assert!(!clears, "{:?} {:?}", event, effects),
            }
            prop_assert_eq!(effects.contains(&NotifyCleared), clears && !quitting);
            let logged = logs(effects);
            prop_assert!(logged.len() <= 1, "{:?}", effects);
            match logged.first().copied() {
                Some(ClipboardExpiryLog::Cleared(cause)) => {
                    prop_assert!(clears);
                    prop_assert_eq!(cause != ClearCause::Expired, quitting);
                    let away = matches!(event, Quitting { seen } if seen.reach == ClipboardReach::OutOfReach);
                    prop_assert_eq!(cause == ClearCause::QuittingOutOfReach, away, "{:?}", event);
                }
                Some(ClipboardExpiryLog::ClearFailed) => {
                    prop_assert!(!clears && after == State::Idle, "{:?}", before);
                }
                Some(ClipboardExpiryLog::Set) => prop_assert!(
                    matches!(after, State::Armed(_))
                        && effects.iter().any(|effect| matches!(effect, StartTimer { after, .. } if *after == REMAINING)),
                    "{:?}", effects
                ),
                Some(ClipboardExpiryLog::Waiting) => prop_assert!(
                    matches!((before, after), (State::Armed(_), State::Overdue(_)) | (State::Settling(_), State::Unsettled(_))),
                    "{:?} {:?}", before, after
                ),
                Some(ClipboardExpiryLog::Dropped(_)) => {
                    prop_assert!(!clears && after == State::Idle && before != State::Idle, "{:?}", before);
                }
                None => prop_assert!(!clears, "{:?} {:?}", event, effects),
            }
            Ok(())
        })?;
    }

    /// 書かなかった Copy・Cut は、どれだけ重ねても、どの順で鳴っても終了しても、ほかのアプリの中身（いつも同じ
    /// テキスト）を消さない
    #[test]
    fn unwritten_copies_never_clear_someone_elses_text(
        steps in proptest::collection::vec(
            step(Just(Writing::Maybe { before: Some(mark(1)) }), Just(Some(1u64))),
            0..40,
        ),
    ) {
        run(steps, |before, event, effects, _, _| {
            prop_assert!(!effects.contains(&Clear), "{:?} {:?} {:?}", before, event, effects);
            Ok(())
        })?;
    }
}
