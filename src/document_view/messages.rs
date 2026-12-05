//! ステータスバーに一時的に出す知らせ。
//!
//! 知らせは重さ（[`Severity`]）を持ち、誤りは赤く、長めに出す。状態機械が返す知らせ（`…Notice`）は
//! [`Notice`] で文と重さに直す（どの知らせを誤りとして見せるかを、ここ 1 か所で決める）。
//! 出している知らせとそれを消すタイマーは [`Messages`] が持ち、タイマーを仕掛けるかどうかは
//! GPUI に触らない [`Messages::plan_timer`] で決める。

use std::time::Duration;

use gpui_kit::{Context, Task};
use zz_core::app::ai::AiNotice;
use zz_core::app::document::DocumentNotice;
use zz_core::app::find::FindNotice;

use super::DocumentView;

/// 知らせを出しておく時間（誤りは読む時間を長めに取る）
const MESSAGE_DURATION: Duration = Duration::from_secs(4);
const ERROR_DURATION: Duration = Duration::from_secs(8);

/// 知らせの重さ（誤りは赤く、長めに出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Severity {
    Info,
    Error,
}

impl Severity {
    /// 状態機械の知らせが誤りかどうかから（`zz-core` の知らせは `is_error` で答える）
    const fn of_error(is_error: bool) -> Self {
        if is_error { Self::Error } else { Self::Info }
    }

    /// 出しておく時間
    const fn duration(self) -> Duration {
        match self {
            Self::Info => MESSAGE_DURATION,
            Self::Error => ERROR_DURATION,
        }
    }
}

/// 状態機械が返す知らせ: 見せる文（今の言語）と重さ
pub(super) trait Notice {
    fn text(&self) -> String;
    fn severity(&self) -> Severity;
}

impl Notice for AiNotice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }
}

impl Notice for FindNotice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        match self {
            Self::NotFound => Severity::Error,
            Self::Replaced(_) => Severity::Info,
        }
    }
}

impl Notice for DocumentNotice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        match self {
            Self::EditBlocked | Self::SaveBlocked => Severity::Error,
            Self::ReadOnly | Self::Editable => Severity::Info,
        }
    }
}

/// Vim の知らせ（Vim と同じ英語の文面のまま出す）
impl Notice for zz_core::vim::Notice {
    fn text(&self) -> String {
        self.to_string()
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }
}

impl Notice for zz_core::app::grid::Notice {
    fn text(&self) -> String {
        crate::i18n::render(&self.message())
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }
}

/// ステータスバーに一時的に出す知らせ
struct Message {
    text: String,
    severity: Severity,
    /// 知らせた順の番号（消すタイマーが、あとから出た知らせを消さないように）
    serial: u64,
}

/// 消すタイマーをどうするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimerPlan {
    /// 知らせがない: 仕掛けてあるタイマーを捨てる
    Cancel,
    /// 今の知らせのためのタイマーがもうある
    Keep,
    /// 番号 `serial` の知らせを、`after` だけ待ってから消す
    Start { serial: u64, after: Duration },
}

/// 出している知らせと、それを消すタイマー
#[derive(Default)]
pub(super) struct Messages {
    current: Option<Message>,
    /// 最後に出した知らせの番号
    serial: u64,
    /// 知らせを消すタイマー（どの知らせのためのものか）
    timer: Option<(u64, Task<()>)>,
}

impl Messages {
    fn show(&mut self, text: String, severity: Severity) {
        self.serial += 1;
        self.current = Some(Message {
            text,
            severity,
            serial: self.serial,
        });
    }

    fn clear(&mut self) {
        self.current = None;
    }

    pub(super) fn text(&self) -> Option<&str> {
        self.current.as_ref().map(|message| message.text.as_str())
    }

    pub(super) fn shows_error(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|message| message.severity == Severity::Error)
    }

    /// 消すタイマーをどうするか（仕掛けてあるタイマーと、今の知らせから決める）
    fn plan_timer(&self) -> TimerPlan {
        let Some(message) = &self.current else {
            return TimerPlan::Cancel;
        };
        if self
            .timer
            .as_ref()
            .is_some_and(|(serial, _)| *serial == message.serial)
        {
            return TimerPlan::Keep;
        }
        TimerPlan::Start {
            serial: message.serial,
            after: message.severity.duration(),
        }
    }

    /// 番号 `serial` の知らせがまだ出ていれば消す。消したら true
    fn expire(&mut self, serial: u64) -> bool {
        let current = self
            .current
            .as_ref()
            .is_some_and(|message| message.serial == serial);
        if current {
            self.current = None;
        }
        current
    }

    /// 出ている知らせを、しばらくしたら消す
    fn schedule_clear(&mut self, cx: &mut Context<DocumentView>) {
        match self.plan_timer() {
            TimerPlan::Cancel => self.timer = None,
            TimerPlan::Keep => {}
            TimerPlan::Start { serial, after } => {
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(after).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.messages.expire(serial) {
                            cx.notify();
                        }
                    });
                });
                self.timer = Some((serial, task));
            }
        }
    }
}

impl DocumentView {
    /// ステータスバーに知らせを出す（設定ファイルの問題など）
    pub fn show_message(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notify_message(text, Severity::of_error(error));
        cx.notify();
    }

    /// 知らせを出す（描き直しは呼んだ側が頼む）
    pub(super) fn notify_message(&mut self, text: impl Into<String>, severity: Severity) {
        self.messages.show(text.into(), severity);
    }

    /// 状態機械が返した知らせを出す（描き直しは呼んだ側が頼む）
    pub(super) fn notify(&mut self, notice: &impl Notice) {
        self.notify_message(notice.text(), notice.severity());
    }

    /// 読み取り専用なので編集を止めた、と知らせる
    pub(super) fn notify_edit_blocked(&mut self) {
        self.notify(&DocumentNotice::EditBlocked);
    }

    /// 出ている知らせを消す（次の操作を始めたとき）
    pub(super) fn clear_message(&mut self) {
        self.messages.clear();
    }

    /// 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）
    pub(super) fn schedule_message_clear(&mut self, cx: &mut Context<Self>) {
        self.messages.schedule_clear(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_message_replaces_older_one_with_new_serial() {
        let mut messages = Messages::default();
        assert_eq!(messages.text(), None);
        messages.show("first".to_string(), Severity::Info);
        let first = messages.current.as_ref().map(|message| message.serial);
        assert!(!messages.shows_error());
        messages.show("second".to_string(), Severity::Error);
        let second = messages.current.as_ref().map(|message| message.serial);
        assert_eq!(messages.text(), Some("second"));
        assert!(messages.shows_error());
        assert_ne!(first, second);
    }

    #[test]
    fn timer_is_cancelled_without_message() {
        let messages = Messages::default();
        assert_eq!(messages.plan_timer(), TimerPlan::Cancel);
    }

    #[test]
    fn errors_stay_longer_than_information() {
        let mut messages = Messages::default();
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

    #[test]
    fn expiring_an_older_message_keeps_the_newer_one() {
        let mut messages = Messages::default();
        messages.show("first".to_string(), Severity::Info);
        messages.show("second".to_string(), Severity::Info);
        assert!(!messages.expire(1));
        assert_eq!(messages.text(), Some("second"));
        assert!(messages.expire(2));
        assert_eq!(messages.text(), None);
        // 消えたあとに同じ番号のタイマーが届いても、何もしない
        assert!(!messages.expire(2));
    }

    #[test]
    fn notices_map_to_severity() {
        assert_eq!(FindNotice::NotFound.severity(), Severity::Error);
        assert_eq!(FindNotice::Replaced(2).severity(), Severity::Info);
        assert_eq!(DocumentNotice::EditBlocked.severity(), Severity::Error);
        assert_eq!(DocumentNotice::ReadOnly.severity(), Severity::Info);
        assert_eq!(DocumentNotice::Editable.severity(), Severity::Info);
        assert_eq!(AiNotice::NoChange.severity(), Severity::Info);
        assert_eq!(AiNotice::TextChanged.severity(), Severity::Error);
        assert_eq!(
            zz_core::vim::Notice::LinesYanked(3).severity(),
            Severity::Info
        );
        assert_eq!(zz_core::vim::Notice::MarkNotSet.severity(), Severity::Error);
    }
}
