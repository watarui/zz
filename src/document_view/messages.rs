//! ステータスバーに一時的に出す知らせ。
//!
//! 知らせは重さ（[`Severity`]）を持ち、誤りは赤く、長めに出す。状態機械が返す知らせ（`…Notice`）は
//! [`Notice`] で文と重さに直す（どの知らせを誤りとして見せるかを、ここ 1 か所で決める）。
//! 出している知らせと、それを消すタイマーをどうするかは Core の [`StatusMessages`]（sans-IO）が決め、
//! ここはタイマー（GPUI の `Task`）を仕掛けて持つだけ。

use gpui_kit::{Context, Task};
use zz_core::app::ai::AiNotice;
use zz_core::app::document::DocumentNotice;
use zz_core::app::find::FindNotice;
pub(super) use zz_core::app::status_message::Severity;
use zz_core::app::status_message::{StatusMessages, TimerPlan};
use zz_core::i18n::{Language, translate};
use zz_core::sheet::edit::{Order, Sort};
use zz_core::sheet::sort::Sorted;

use super::DocumentView;
use super::grid::sort_label;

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

/// 並べ替えバーで並べ替えた知らせ
impl Notice for Sorted {
    fn text(&self) -> String {
        sorted_text(self, crate::i18n::language())
    }

    fn severity(&self) -> Severity {
        Severity::Info
    }
}

/// 並べ替えた鍵の並びを、その言語の文にする: `Sorted by Age, then Date (Newest First)`。
/// 鍵の数だけ言葉をつなぐので、鍵ごとに訳してからつなぐ。並べ方の言葉はメニューと同じ（[`sort_label`]）で、
/// 自動の昇順は、ふつうの並べ方なので書かない。言語を引数で受けるのは、どちらの言語の文もテストで確かめるため
fn sorted_text(sorted: &Sorted, language: Language) -> String {
    let keys: Vec<String> = sorted
        .keys()
        .iter()
        .map(|(name, sort)| {
            if *sort == Sort::from(Order::Ascending) {
                return name.clone();
            }
            let label = translate(language, sort_label(*sort));
            zz_core::message!("{} ({})", name, label).render(language)
        })
        .collect();
    let separator = translate(language, zz_core::text!(", then "));
    zz_core::message!("Sorted by {}", keys.join(separator)).render(language)
}

/// 出している知らせと、それを消すタイマー
#[derive(Default)]
pub(super) struct Messages {
    board: StatusMessages,
    /// 知らせを消すタイマー（捨てると止まる）
    timer: Option<Task<()>>,
}

impl Messages {
    fn show(&mut self, text: String, severity: Severity) {
        self.board.show(text, severity);
    }

    fn clear(&mut self) {
        self.board.clear();
    }

    pub(super) fn text(&self) -> Option<&str> {
        self.board.text()
    }

    pub(super) fn shows_error(&self) -> bool {
        self.board.shows_error()
    }

    /// 出ている知らせを、しばらくしたら消す
    fn schedule_clear(&mut self, cx: &mut Context<DocumentView>) {
        match self.board.plan_timer() {
            TimerPlan::Cancel => self.timer = None,
            TimerPlan::Keep => {}
            TimerPlan::Start { serial, after } => {
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(after).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.messages.board.expire(serial) {
                            cx.notify();
                        }
                    });
                });
                self.timer = Some(task);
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

    /// 並べ替えの知らせ: 鍵を大事な順につなぎ、並べ方はメニューと同じ言葉で添える（自動の昇順は添えない）
    #[test]
    fn sorted_notice_joins_the_keys_in_each_language() {
        use zz_core::sheet::edit::SortBy;
        use zz_core::sheet::sort::{SortQuery, describe};
        use zz_core::sheet::{Delimiter, Sheet};

        let text = "Name,Age,Date\nb,30,2026-01-02\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let sorted = |query: &str, header: Option<usize>| {
            let keys = SortQuery::parse(query)
                .resolve(&sheet, text, header)
                .ready()
                .expect("keys");
            describe(&sheet, text, header, &keys)
        };
        let all = sorted("Age -Date:date Name:az", Some(0));
        assert_eq!(
            sorted_text(&all, Language::En),
            "Sorted by Age, then Date (Newest First), then Name (A to Z)"
        );
        assert_eq!(
            sorted_text(&all, Language::Ja),
            "並べ替え: Age → Date（新しい順） → Name（A から Z）"
        );
        assert_eq!(
            sorted_text(&sorted("-2 1:len", None), Language::En),
            "Sorted by 2 (Descending), then 1 (Shortest First)"
        );
        assert_eq!(all.severity(), Severity::Info);
        // 並べ方の言葉は、メニューの 10 通りのどれにもある
        for by in [
            SortBy::Auto,
            SortBy::Text,
            SortBy::Number,
            SortBy::Date,
            SortBy::Length,
        ] {
            for order in [Order::Ascending, Order::Descending] {
                assert!(!sort_label(Sort::new(by, order)).is_empty());
            }
        }
    }
}
