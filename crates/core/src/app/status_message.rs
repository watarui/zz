//! ステータスバーに一時的に出す知らせと、それを消すタイマーの段取り（sans-IO）。
//!
//! 知らせは重さ（[`Severity`]）を持ち、誤りは長めに出す。タイマーを仕掛けて待つのは Shell で、ここは
//! 今の知らせのためにタイマーをどうするか（[`TimerPlan`]）と、時間が来た知らせを消すかを決める。
//! 知らせには出した順の番号を付け、前の知らせのタイマーが、あとから出た知らせを消さないようにする。

use std::time::Duration;

/// 知らせを出しておく時間（誤りは読む時間を長めに取る）
const MESSAGE_DURATION: Duration = Duration::from_secs(4);
const ERROR_DURATION: Duration = Duration::from_secs(8);

/// 知らせの重さ（誤りは赤く、長めに出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Error,
}

impl Severity {
    /// 状態機械の知らせが誤りかどうかから（Core の知らせは `is_error` で答える）
    #[must_use]
    pub const fn of_error(is_error: bool) -> Self {
        if is_error { Self::Error } else { Self::Info }
    }

    /// 出しておく時間
    #[must_use]
    pub const fn duration(self) -> Duration {
        match self {
            Self::Info => MESSAGE_DURATION,
            Self::Error => ERROR_DURATION,
        }
    }
}

/// 消すタイマーをどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerPlan {
    /// 知らせがない: 仕掛けてあるタイマーを捨てる
    Cancel,
    /// 今の知らせのためのタイマーがもうある
    Keep,
    /// 番号 `serial` の知らせを、`after` だけ待ってから消す（[`StatusMessages::expire`] に `serial` を渡す）
    Start { serial: u64, after: Duration },
}

/// 出している知らせ
#[derive(Debug)]
struct ShownNotice {
    /// 見せる文（Shell が今の言語にしたもの）
    text: String,
    severity: Severity,
    /// 出した順の番号
    serial: u64,
}

/// 出している知らせと、仕掛けてあるタイマーがどの知らせのためのものか
#[derive(Debug, Default)]
pub struct StatusMessages {
    current: Option<ShownNotice>,
    /// 最後に出した知らせの番号
    serial: u64,
    /// 仕掛けてあるタイマーの、知らせの番号
    armed: Option<u64>,
}

impl StatusMessages {
    /// 知らせを出す（前の知らせは消える）
    pub fn show(&mut self, text: String, severity: Severity) {
        self.serial += 1;
        self.current = Some(ShownNotice {
            text,
            severity,
            serial: self.serial,
        });
    }

    /// 出ている知らせを消す（次の操作を始めたとき）
    pub fn clear(&mut self) {
        self.current = None;
    }

    /// 出ている知らせの文
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.current.as_ref().map(|message| message.text.as_str())
    }

    /// 出ている知らせが誤りか
    #[must_use]
    pub fn shows_error(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|message| message.severity == Severity::Error)
    }

    /// 消すタイマーをどうするか（仕掛けてあるタイマーと、今の知らせから決める）。
    /// Shell は返したとおりにする（[`TimerPlan::Start`] なら仕掛け、[`TimerPlan::Cancel`] なら捨てる）ので、
    /// そうしたものとして覚える
    pub fn plan_timer(&mut self) -> TimerPlan {
        let plan = match &self.current {
            None => TimerPlan::Cancel,
            Some(message) if self.armed == Some(message.serial) => TimerPlan::Keep,
            Some(message) => TimerPlan::Start {
                serial: message.serial,
                after: message.severity.duration(),
            },
        };
        match plan {
            TimerPlan::Cancel => self.armed = None,
            TimerPlan::Keep => {}
            TimerPlan::Start { serial, .. } => self.armed = Some(serial),
        }
        plan
    }

    /// 番号 `serial` の知らせのタイマーが来た: その知らせがまだ出ていれば消す。消したら true
    pub fn expire(&mut self, serial: u64) -> bool {
        let current = self
            .current
            .as_ref()
            .is_some_and(|message| message.serial == serial);
        if current {
            self.current = None;
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_newer_message_replaces_the_older_one() {
        let mut messages = StatusMessages::default();
        assert_eq!(messages.text(), None);
        messages.show("first".to_string(), Severity::Info);
        assert!(!messages.shows_error());
        messages.show("second".to_string(), Severity::Error);
        assert_eq!(messages.text(), Some("second"));
        assert!(messages.shows_error());
    }

    #[test]
    fn the_timer_is_cancelled_without_a_message() {
        let mut messages = StatusMessages::default();
        assert_eq!(messages.plan_timer(), TimerPlan::Cancel);
    }

    #[test]
    fn errors_stay_longer_than_information() {
        let mut messages = StatusMessages::default();
        messages.show("saved".to_string(), Severity::Info);
        assert_eq!(
            messages.plan_timer(),
            TimerPlan::Start {
                serial: 1,
                after: MESSAGE_DURATION
            }
        );
        messages.show("failed".to_string(), Severity::Error);
        assert_eq!(
            messages.plan_timer(),
            TimerPlan::Start {
                serial: 2,
                after: ERROR_DURATION
            }
        );
    }

    /// 同じ知らせのタイマーは仕掛け直さない。消えたら捨て、次の知らせでまた仕掛ける
    #[test]
    fn a_timer_is_started_once_per_message() {
        let mut messages = StatusMessages::default();
        messages.show("saved".to_string(), Severity::Info);
        assert!(matches!(messages.plan_timer(), TimerPlan::Start { .. }));
        assert_eq!(messages.plan_timer(), TimerPlan::Keep);
        messages.clear();
        assert_eq!(messages.plan_timer(), TimerPlan::Cancel);
        messages.show("saved".to_string(), Severity::Info);
        assert!(matches!(
            messages.plan_timer(),
            TimerPlan::Start { serial: 2, .. }
        ));
    }

    #[test]
    fn expiring_an_older_message_keeps_the_newer_one() {
        let mut messages = StatusMessages::default();
        messages.show("first".to_string(), Severity::Info);
        messages.show("second".to_string(), Severity::Info);
        assert!(!messages.expire(1));
        assert_eq!(messages.text(), Some("second"));
        assert!(messages.expire(2));
        assert_eq!(messages.text(), None);
        // 消えたあとに同じ番号のタイマーが届いても、何もしない
        assert!(!messages.expire(2));
    }

    /// 操作の並び（出す・消す・タイマーを決める・タイマーが来る）
    #[derive(Debug, Clone)]
    enum Step {
        Show(bool),
        Clear,
        Plan,
        Expire(u64),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            any::<bool>().prop_map(Step::Show),
            Just(Step::Clear),
            Just(Step::Plan),
            (0u64..8).prop_map(Step::Expire),
        ]
    }

    proptest! {
        /// どんな順で起きても: 知らせが出ていればタイマーは今の知らせのためのもの（決め直せば `Keep`）、
        /// 出ていなければ捨てる。タイマーが来て消えるのは、その番号の知らせだけ
        #[test]
        fn the_timer_always_follows_the_current_message(steps in proptest::collection::vec(step(), 0..20)) {
            let mut messages = StatusMessages::default();
            for step in steps {
                match step {
                    Step::Show(error) => messages.show("x".to_string(), Severity::of_error(error)),
                    Step::Clear => messages.clear(),
                    Step::Plan => {
                        messages.plan_timer();
                    }
                    Step::Expire(serial) => {
                        let shown = messages.current.as_ref().map(|message| message.serial);
                        let expired = messages.expire(serial);
                        prop_assert_eq!(expired, shown == Some(serial));
                    }
                }
            }
            let shown = messages.current.as_ref().map(|message| message.serial);
            let plan = messages.plan_timer();
            match (shown, plan) {
                (Some(shown), TimerPlan::Start { serial, .. }) => prop_assert_eq!(serial, shown),
                (Some(_), TimerPlan::Keep) | (None, TimerPlan::Cancel) => {}
                (shown, plan) => prop_assert!(false, "{shown:?} {plan:?}"),
            }
            if shown.is_some() {
                prop_assert_eq!(messages.plan_timer(), TimerPlan::Keep);
            }
        }
    }
}
