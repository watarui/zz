//! Shift を 2 回続けて押すと、すべてを検索（Search Everywhere）を開く。その見張り（sans-IO の状態機械）。
//!
//! Shift だけを押して離したこと（[`DoubleShiftEvent::ShiftTapped`]）が、間にほかの入力を挟まずに
//! [`MAX_INTERVAL`] 以内（ちょうども含む）に 2 回続いたら開く（[`DoubleShift::handle`] が `true` を返す）。
//! 開いたら数え直すので、3 回目は新しい 1 回目になる（4 回続けて押すと 2 回開く）。
//!
//! - 左右の Shift は区別しない（どちらも同じ [`DoubleShiftEvent::ShiftTapped`]）。
//! - ほかのキー・マウスの押下・スクロール・ウインドウが前面でなくなったことで数え直す（Shift + 文字のあとの Shift を
//!   2 回に数えない）。
//! - Shift を押しながらのクリック（[`DoubleShiftEvent::ShiftClicked`]）・スクロール（[`DoubleShiftEvent::ShiftScrolled`]）の
//!   あとは、その Shift を離した打鍵を 1 回目に数えない。GPUI は、修飾キー 1 つだけを押して離すと、間にクリックや
//!   スクロールがあっても Shift だけの打鍵を配る（ほかのキーの押下だけを見ている）。数え直すだけでは、クリックや
//!   スクロールのあとに離した Shift が 1 回目になり、続けて 1 回押すと開いてしまう。
//! - 時計は持たない。時刻は Shell が [`Millis`]（単調に増える時刻。Vim の `jk` の待ちと同じもの）で渡す。
//!   前の時刻より前の時刻が来たら（時計が戻ったら）、間が分からないので開かずに新しい 1 回目にする。
//! - 設定で止めているとき（`palette.double_shift = false`）と、日本語入力の変換中は、Shell が入力を渡さない
//!   （キーガイドの設定を画面の側で見るのと同じ。状態機械は設定を持たない）。変換中に押したキーは、
//!   数え直すために [`DoubleShiftEvent::KeyPressed`] として渡してよい。
//! - 「いま Shift が押されているか」は持たない（OS が前に出ると、離した知らせが来ないことがあるため）。

use std::time::Duration;

use crate::command::CommandId;
use crate::key::Millis;

/// 2 回の Shift の間の長さの上限（1 回目を離してから 2 回目を離すまで。ちょうどこの長さなら開く）
pub const MAX_INTERVAL: Duration = Duration::from_millis(350);

/// Shift 2 回で開く（開いていれば閉じる）コマンド。キーの台帳は、このコマンドの行に Shift 2 回を足す
/// （Shift 2 回はキーの割り当てではなく、ウインドウの見張りが受けるので、コマンドの表の既定のキーには書けない）
pub const COMMAND: CommandId = CommandId::ToggleSearchEverywhere;

/// キーの台帳での Shift 2 回の書き方（GPUI の書き方で 2 打鍵。割り当てとしては使わない）
pub const KEYS: &str = "shift shift";

/// 見張りへの入力
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoubleShiftEvent {
    /// Shift だけを押して離した（ほかのキーを挟んでいない。左右は問わない）。時刻は離したとき
    ShiftTapped(Millis),
    /// Shift だけの 1 打鍵でないキーを押した（Shift と一緒に押したキーも）
    KeyPressed,
    /// マウスのボタンを押した（Shift を押していない）
    MousePressed,
    /// Shift を押しながらマウスのボタンを押した。数え直し、そのあとに来る [`DoubleShiftEvent::ShiftTapped`]
    /// （このクリックの Shift を離したもの）を 1 回目に数えない
    ShiftClicked,
    /// スクロールした（ホイール・トラックパッド。Shift を押していない）
    Scrolled,
    /// Shift を押しながらスクロールした。[`DoubleShiftEvent::ShiftClicked`] と同じく、数え直し、
    /// そのあとに来る [`DoubleShiftEvent::ShiftTapped`]（このスクロールの Shift を離したもの）を 1 回目に数えない
    ShiftScrolled,
    /// ウインドウが前面でなくなった
    WindowDeactivated,
}

/// Shift 2 回の見張り。覚えているのは、次の Shift をどう数えるかだけ
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DoubleShift {
    waiting: Waiting,
}

/// 次の Shift の数え方（「1 回目の時刻」と「押していた Shift を待っている」を並べず、起きうる組み合わせだけにする）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Waiting {
    /// 次の Shift が 1 回目
    #[default]
    First,
    /// 1 回目の Shift を離した時刻。次の Shift が間に合えば 2 回目
    Second(Millis),
    /// Shift を押しながらクリック・スクロールした。次の Shift はそのとき押していた Shift を離したもので、数えない
    HeldRelease,
}

impl DoubleShift {
    /// 入力を 1 つ受け取る。Shift が 2 回続いたら `true`（すべてを検索を開く。開いていれば閉じる）
    #[must_use]
    pub fn handle(&mut self, event: DoubleShiftEvent) -> bool {
        use DoubleShiftEvent::{
            KeyPressed, MousePressed, Scrolled, ShiftClicked, ShiftScrolled, ShiftTapped,
            WindowDeactivated,
        };
        let (waiting, opened) = match (self.waiting, event) {
            (_, KeyPressed | MousePressed | Scrolled | WindowDeactivated)
            | (Waiting::HeldRelease, ShiftTapped(_)) => (Waiting::First, false),
            (_, ShiftClicked | ShiftScrolled) => (Waiting::HeldRelease, false),
            (Waiting::Second(first), ShiftTapped(at)) if in_time(first, at) => {
                (Waiting::First, true)
            }
            (Waiting::First | Waiting::Second(_), ShiftTapped(at)) => (Waiting::Second(at), false),
        };
        self.waiting = waiting;
        opened
    }
}

/// 1 回目から `at` までが上限まで（時計が戻ったら、間が分からないので間に合わない）
fn in_time(first: Millis, at: Millis) -> bool {
    at.0.checked_sub(first.0)
        .is_some_and(|since| Duration::from_millis(since) <= MAX_INTERVAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    use DoubleShiftEvent::{
        KeyPressed, MousePressed, Scrolled, ShiftClicked, ShiftScrolled, ShiftTapped,
        WindowDeactivated,
    };

    fn tap(at: u64) -> DoubleShiftEvent {
        ShiftTapped(Millis(at))
    }

    /// 入力を順に渡し、開いた入力の番号を返す
    fn opened(events: &[DoubleShiftEvent]) -> Vec<usize> {
        let mut watch = DoubleShift::default();
        events
            .iter()
            .enumerate()
            .filter_map(|(index, &event)| watch.handle(event).then_some(index))
            .collect()
    }

    /// 表: 入力の並びと、開く入力の番号
    #[test]
    fn opens_on_two_shifts_in_time_with_nothing_between() {
        let cases: &[(&str, &[DoubleShiftEvent], &[usize])] = &[
            ("1 回では開かない", &[tap(0)], &[]),
            ("すぐに 2 回", &[tap(0), tap(120)], &[1]),
            ("ちょうど 350 ms", &[tap(1_000), tap(1_350)], &[1]),
            ("351 ms は遅い", &[tap(1_000), tap(1_351)], &[]),
            (
                "遅れた 2 回目が新しい 1 回目",
                &[tap(0), tap(500), tap(800)],
                &[2],
            ),
            ("間にほかのキー", &[tap(0), KeyPressed, tap(100)], &[]),
            ("間にマウス", &[tap(0), MousePressed, tap(100)], &[]),
            ("間にスクロール", &[tap(0), Scrolled, tap(100)], &[]),
            (
                "間にウインドウが後ろへ",
                &[tap(0), WindowDeactivated, tap(100)],
                &[],
            ),
            (
                "挟んだあとの 2 回は開く",
                &[tap(0), KeyPressed, tap(100), tap(200)],
                &[3],
            ),
            ("3 回目は新しい 1 回目", &[tap(0), tap(100), tap(200)], &[1]),
            (
                "4 回で 2 度開く",
                &[tap(0), tap(100), tap(200), tap(300)],
                &[1, 3],
            ),
            ("同じ時刻でも 2 回", &[tap(5), tap(5)], &[1]),
            (
                "時計が戻ったら開かない",
                &[tap(1_000), tap(900), tap(1_000)],
                &[2],
            ),
            (
                "Shift 以外だけ",
                &[
                    KeyPressed,
                    MousePressed,
                    ShiftClicked,
                    Scrolled,
                    ShiftScrolled,
                    WindowDeactivated,
                ],
                &[],
            ),
            (
                "Shift + クリックのあとの Shift 1 回では開かない",
                &[ShiftClicked, tap(0), tap(100)],
                &[],
            ),
            (
                "Shift + クリックのあとも 2 回押せば開く",
                &[ShiftClicked, tap(0), tap(100), tap(200)],
                &[3],
            ),
            (
                "1 回目のあとに Shift + クリック",
                &[tap(0), ShiftClicked, tap(100), tap(200), tap(300)],
                &[4],
            ),
            (
                "押したまま 2 度クリックしても、数えないのは離した 1 回だけ",
                &[ShiftClicked, ShiftClicked, tap(0), tap(100), tap(200)],
                &[4],
            ),
            (
                "Shift + クリックのあとにほかのキー（離した Shift は来ない）",
                &[ShiftClicked, KeyPressed, tap(0), tap(100)],
                &[3],
            ),
            (
                "Shift + クリックのあとに後ろへ",
                &[ShiftClicked, WindowDeactivated, tap(0), tap(100)],
                &[3],
            ),
            (
                "Shift を押さないクリックは数え直すだけ",
                &[MousePressed, tap(0), tap(100)],
                &[2],
            ),
        ];
        for (name, events, expected) in cases {
            assert_eq!(opened(events), *expected, "{name}");
        }
    }

    /// 表: スクロールは、クリックと同じに数える（Shift を押さなければ数え直すだけ。Shift を押しながらなら、
    /// そのとき押していた Shift を離した打鍵を 1 回目に数えない）
    #[test]
    fn scrolls_count_like_clicks() {
        let cases: &[(&str, &[DoubleShiftEvent], &[usize])] = &[
            (
                "Shift + スクロールのあとの Shift 1 回では開かない",
                &[ShiftScrolled, tap(0), tap(100)],
                &[],
            ),
            (
                "Shift + スクロールのあとも 2 回押せば開く",
                &[ShiftScrolled, tap(0), tap(100), tap(200)],
                &[3],
            ),
            (
                "1 回目のあとに Shift + スクロール",
                &[tap(0), ShiftScrolled, tap(100), tap(200), tap(300)],
                &[4],
            ),
            (
                "押したままスクロールが続いても、数えないのは離した 1 回だけ",
                &[
                    ShiftScrolled,
                    ShiftScrolled,
                    ShiftScrolled,
                    tap(0),
                    tap(100),
                    tap(200),
                ],
                &[5],
            ),
            (
                "Shift を離したあとも続くスクロールは数え直すだけ",
                &[ShiftScrolled, tap(0), Scrolled, tap(100), tap(200)],
                &[4],
            ),
            (
                "Shift を押さないスクロールは数え直すだけ",
                &[Scrolled, tap(0), tap(100)],
                &[2],
            ),
        ];
        for (name, events, expected) in cases {
            assert_eq!(opened(events), *expected, "{name}");
        }
    }

    /// 入力（Shift のあいだの間と、ほかの入力）を作る: Shift は前の Shift からの間（0〜700 ms）で時刻を進める
    #[derive(Debug, Clone, Copy)]
    enum Step {
        Tap(u64),
        Other(DoubleShiftEvent),
    }

    fn steps() -> impl Strategy<Value = Vec<Step>> {
        let step = prop_oneof![
            4 => (0u64..700).prop_map(Step::Tap),
            1 => Just(Step::Other(KeyPressed)),
            1 => Just(Step::Other(MousePressed)),
            1 => Just(Step::Other(ShiftClicked)),
            1 => Just(Step::Other(Scrolled)),
            1 => Just(Step::Other(ShiftScrolled)),
            1 => Just(Step::Other(WindowDeactivated)),
        ];
        prop::collection::vec(step, 0..40)
    }

    /// 時刻を足して、入力の並びにする（時刻は単調に増える）
    fn events(steps: &[Step]) -> Vec<DoubleShiftEvent> {
        let mut now = 1_000;
        steps
            .iter()
            .map(|step| match *step {
                Step::Tap(gap) => {
                    now += gap;
                    tap(now)
                }
                Step::Other(event) => event,
            })
            .collect()
    }

    fn time(event: DoubleShiftEvent) -> Option<u64> {
        match event {
            ShiftTapped(Millis(at)) => Some(at),
            _ => None,
        }
    }

    proptest! {
        /// 開くのは Shift のときだけで、すぐ前の入力も Shift、その間は上限まで。続けて 2 度は開かない
        /// （開いた Shift は、次の組の 1 回目にならない）。1 回目の Shift は、Shift + クリック・Shift + スクロールの
        /// すぐあとのものでない
        #[test]
        fn opens_only_right_after_a_shift_in_time(steps in steps()) {
            let events = events(&steps);
            let opened = opened(&events);
            for &index in &opened {
                prop_assert!(index >= 1);
                let (Some(before), Some(now)) = (time(events[index - 1]), time(events[index])) else {
                    return Err(TestCaseError::fail(format!("Shift 以外で開いた: {index}")));
                };
                prop_assert!(Duration::from_millis(now - before) <= MAX_INTERVAL);
                prop_assert!(!opened.contains(&(index - 1)));
                prop_assert!(
                    index < 2 || !matches!(events[index - 2], ShiftClicked | ShiftScrolled)
                );
            }
        }

        /// どの入力のあとでも、Shift を押しながらのクリック・スクロール（いくつ続いても）のあとの 2 回の Shift では
        /// 開かず（1 回目はそのとき押していた Shift を離したもの）、もう 1 回続ければ開く
        #[test]
        fn the_shift_held_for_a_click_or_a_scroll_is_not_a_first_tap(
            steps in steps(),
            held in prop::collection::vec(
                prop_oneof![Just(ShiftClicked), Just(ShiftScrolled)],
                1..4,
            ),
            gaps in prop::collection::vec(0u64..=350, 3),
        ) {
            let mut events = events(&steps);
            let mut now = events.iter().rev().find_map(|&event| time(event)).unwrap_or(1_000);
            events.extend(held);
            for gap in gaps {
                now += gap;
                events.push(tap(now));
            }
            let last = events.len() - 1;
            prop_assert_eq!(
                opened(&events).into_iter().filter(|&index| index + 3 > last).collect::<Vec<_>>(),
                vec![last]
            );
        }

        /// 上限までの間で続けて押した Shift は、2 回ごとに 1 度開く（ほかの入力を挟むと数え直す）
        #[test]
        fn quick_shifts_open_every_second_time(gaps in prop::collection::vec(0u64..=350, 1..12)) {
            let steps: Vec<Step> = gaps.iter().map(|&gap| Step::Tap(gap)).collect();
            let events = events(&steps);
            let expected: Vec<usize> = (0..events.len()).filter(|index| index % 2 == 1).collect();
            prop_assert_eq!(opened(&events), expected);
            let mut interrupted = events.clone();
            interrupted.insert(1, KeyPressed);
            prop_assert!(!opened(&interrupted).contains(&2));
        }

        /// どの入力のあとでも、上限を超えてから押した Shift では開かない
        #[test]
        fn a_late_shift_never_opens(steps in steps(), late in 351u64..5_000) {
            let mut events = events(&steps);
            let last = events.iter().rev().find_map(|&event| time(event)).unwrap_or(1_000);
            events.push(tap(last + late));
            prop_assert!(!opened(&events).contains(&(events.len() - 1)));
        }
    }
}
