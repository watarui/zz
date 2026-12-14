//! エラーの知らせを、OS の通知（通知センター）にも出すか（設定の `window.os_notifications`。sans-IO）。
//!
//! 出すのはエラーの知らせだけで、ステータスバーにはいつもどおり出す（ここが決めるのは OS の通知だけ）。zz の
//! ウインドウが前にあるときも出す。同じ本文が [`REPEAT_WINDOW`] のうちに続いたら、2 つ目からは出さない（Vim の
//! `n` を押し続けたときの `E486` などで、通知があふれないように）。続いている間は、最後に来た時から数え直す。
//!
//! 時刻は Shell が渡す（ここは時計を読まない）。OS の通知に出すのは Shell（`Host::notify_os`）。

use std::time::{Duration, Instant};

use crate::app::status_notice::Severity;
use crate::config::AppConfig;
use crate::user_text::UserText;

/// 同じ本文をまとめる間。前に同じ本文が来てからこれより短ければ、OS の通知に出さない
pub const REPEAT_WINDOW: Duration = Duration::from_secs(10);

/// OS の通知の見出し
pub const TITLE: &str = "zz";

/// 最後に来た本文と、その時刻（出さなかったものも）
#[derive(Debug)]
struct Seen {
    notification: UserText,
    at: Instant,
}

/// OS の通知に出したもの（同じ本文をまとめるため）
#[derive(Debug, Default)]
pub struct OsNotices {
    last: Option<Seen>,
}

impl OsNotices {
    /// ステータスバーに知らせ（文 `text`・重さ `severity`）を `now` に出した: OS の通知に出す本文（Shell が今の言語に
    /// した知らせの文そのまま）を返す（出さないなら `None`）。設定が OFF・エラーでない知らせは出さず、まとめるための
    /// 記録にも入れない
    pub fn noticed(
        &mut self,
        config: &AppConfig,
        severity: Severity,
        text: &str,
        now: Instant,
    ) -> Option<UserText> {
        if !config.window.os_notifications || severity != Severity::Error {
            return None;
        }
        let notification = UserText::from(text);
        let repeated = self.last.as_ref().is_some_and(|last| {
            last.notification == notification
                && now.saturating_duration_since(last.at) < REPEAT_WINDOW
        });
        self.last = Some(Seen {
            notification: notification.clone(),
            at: now,
        });
        (!repeated).then_some(notification)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> AppConfig {
        let mut config = AppConfig::default();
        config.window.os_notifications = true;
        config
    }

    fn notice(text: &str) -> UserText {
        UserText::from(text)
    }

    /// 設定が ON なら、エラーの知らせを、その文のまま OS の通知に出す
    #[test]
    fn errors_go_to_the_os_when_configured() {
        let mut notices = OsNotices::default();
        let now = Instant::now();
        assert_eq!(
            notices.noticed(&on(), Severity::Error, "E486", now),
            Some(notice("E486"))
        );
    }

    /// 情報の知らせは出さない
    #[test]
    fn info_notices_stay_in_the_status_bar() {
        let mut notices = OsNotices::default();
        let now = Instant::now();
        assert_eq!(notices.noticed(&on(), Severity::Info, "Saved", now), None);
    }

    /// 設定が OFF（既定）なら出さない
    #[test]
    fn nothing_goes_to_the_os_by_default() {
        let mut notices = OsNotices::default();
        let config = AppConfig::default();
        assert!(!config.window.os_notifications);
        let now = Instant::now();
        assert_eq!(notices.noticed(&config, Severity::Error, "E486", now), None);
    }

    /// 同じ本文が 10 秒のうちに続いたら、2 つ目からは出さない。続いている間は最後に来た時から数え直し、10 秒
    /// あいたらまた出す。違う本文は出す
    #[test]
    fn the_same_text_within_ten_seconds_is_posted_once() {
        let mut notices = OsNotices::default();
        let start = Instant::now();
        let mut at = |seconds: u64, text: &str| {
            notices.noticed(
                &on(),
                Severity::Error,
                text,
                start + Duration::from_secs(seconds),
            )
        };
        assert_eq!(at(0, "E486"), Some(notice("E486")));
        assert_eq!(at(9, "E486"), None);
        assert_eq!(at(18, "E486"), None);
        assert_eq!(at(28, "E486"), Some(notice("E486")));
        assert_eq!(at(29, "E492"), Some(notice("E492")));
        assert_eq!(at(30, "E486"), Some(notice("E486")));
    }

    /// 情報の知らせと、設定が OFF の間のエラーは、まとめるための記録に入れない
    #[test]
    fn notices_not_posted_do_not_break_a_repeat() {
        let mut notices = OsNotices::default();
        let start = Instant::now();
        let off = AppConfig::default();
        assert_eq!(
            notices.noticed(&on(), Severity::Error, "E486", start),
            Some(notice("E486"))
        );
        let later = start + Duration::from_secs(1);
        notices.noticed(&on(), Severity::Info, "Saved", later);
        notices.noticed(&off, Severity::Error, "E492", later);
        assert_eq!(notices.noticed(&on(), Severity::Error, "E486", later), None);
    }
}
