//! ステータスバーに一時的に出す知らせ。
//!
//! 知らせは重さ（[`Severity`]）を持ち、誤りは赤く、長めに出す。状態機械が返す知らせ（`…Notice`）は
//! [`Notice`] で文と重さに直す（どの知らせを誤りとして見せるかを、ここ 1 か所で決める）。
//! 出している知らせと、それを消すタイマーをどうするかは Core の [`StatusNotices`]（sans-IO）が決め、
//! ここはタイマー（GPUI の `Task`）を仕掛けて持つだけ。

use gpui_kit::{Context, Task};
use zz_core::app::document::DocumentNotice;
use zz_core::app::find::FindNotice;
pub(super) use zz_core::app::status_notice::Severity;
use zz_core::app::status_notice::{StatusNotices, TimerPlan};
use zz_core::i18n::{UiLanguage, translate};
use zz_core::sheet::edit::{Order, Sort};
use zz_core::sheet::sort_query::Sorted;

use super::DocumentView;

/// 状態機械が返す知らせ: 見せる文（今の言語）と重さ
pub(super) trait Notice {
    fn text(&self) -> String;
    fn severity(&self) -> Severity;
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
            Self::EditBlocked
            | Self::PreviewBlocksEdit
            | Self::SaveBlocked
            | Self::ChangedOnDisk(_) => Severity::Error,
            Self::ReadOnly | Self::Editable | Self::TrackedReadOnly | Self::SlowSoftWrap => {
                Severity::Info
            }
        }
    }
}

/// Vim の知らせ（Vim と同じ英語の文面のまま出す。Vim にはない zz の知らせだけ訳す）
impl Notice for zz_core::vim::Notice {
    fn text(&self) -> String {
        self.message()
            .map_or_else(|| self.to_string(), |message| crate::i18n::render(&message))
    }

    fn severity(&self) -> Severity {
        Severity::of_error(self.is_error())
    }
}

impl Notice for zz_core::app::table::Notice {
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

/// 並べ替えた鍵の並びを、その言語の文にする: `Sorted by B, then D (Newest First)`。
/// 鍵の数だけ言葉をつなぐので、鍵ごとに訳してからつなぐ。並べ方の言葉はメニューと同じ（[`Sort::label`]）で、
/// 自動の昇順は、ふつうの並べ方なので書かない。言語を引数で受けるのは、どちらの言語の文もテストで確かめるため
fn sorted_text(sorted: &Sorted, language: UiLanguage) -> String {
    let keys: Vec<String> = sorted
        .keys()
        .iter()
        .map(|(name, sort)| {
            if *sort == Sort::from(Order::Ascending) {
                return name.clone();
            }
            let label = translate(language, sort.label());
            zz_core::message!("{} ({})", name, label).render(language)
        })
        .collect();
    let separator = translate(language, zz_core::text!(", then "));
    zz_core::message!("Sorted by {}", keys.join(separator)).render(language)
}

/// 出している知らせと、それを消すタイマー
#[derive(Default)]
pub(super) struct Notices {
    board: StatusNotices,
    /// 知らせを消すタイマー（捨てると止まる）
    timer: Option<Task<()>>,
}

impl Notices {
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
                        if this.notices.board.expire(serial) {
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
    pub fn post_notice_text(
        &mut self,
        text: impl Into<String>,
        error: bool,
        cx: &mut Context<Self>,
    ) {
        self.show_notice_text(text, Severity::of_error(error));
        cx.notify();
    }

    /// 知らせを出す（描き直しは呼んだ側が頼む）
    pub(super) fn show_notice_text(&mut self, text: impl Into<String>, severity: Severity) {
        self.notices.show(text.into(), severity);
    }

    /// 状態機械が返した知らせを出す（描き直しは呼んだ側が頼む）
    pub(super) fn show_notice(&mut self, notice: &impl Notice) {
        self.show_notice_text(notice.text(), notice.severity());
    }

    /// 編集を止めた（読み取り専用のタブ・プレビューの間）と知らせる
    pub(super) fn show_edit_blocked(&mut self) {
        self.show_notice(&self.document.blocked_edit_notice());
    }

    /// 出している知らせの文（ほかのモジュールのテストで確かめる）
    #[cfg(test)]
    pub fn notice_text(&self) -> Option<&str> {
        self.notices.text()
    }

    /// 出ている知らせを消す（次の操作を始めたとき）
    pub(super) fn clear_notice(&mut self) {
        self.notices.clear();
    }

    /// 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）
    pub(super) fn schedule_notice_clear(&mut self, cx: &mut Context<Self>) {
        self.notices.schedule_clear(cx);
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
        assert_eq!(DocumentNotice::TrackedReadOnly.severity(), Severity::Info);
        assert_eq!(DocumentNotice::SlowSoftWrap.severity(), Severity::Info);
        assert_eq!(
            zz_core::vim::Notice::LinesYanked(3).severity(),
            Severity::Info
        );
        assert_eq!(zz_core::vim::Notice::MarkNotSet.severity(), Severity::Error);
    }

    /// 並べ替えの知らせ: 鍵を大事な順につなぎ、並べ方はメニューと同じ言葉で添える（自動の昇順は添えない）
    #[test]
    fn sorted_notice_joins_the_keys_in_each_language() {
        use zz_core::sheet::sort_query::{SortQuery, describe};
        use zz_core::sheet::{Delimiter, Sheet};

        let text = "Name,Age,Date\nb,30,2026-01-02\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let sorted = |query: &str| {
            let keys = SortQuery::parse(query)
                .resolve(&sheet)
                .ready()
                .expect("keys");
            describe(&keys)
        };
        let all = sorted("B -C:date A:az");
        assert_eq!(
            sorted_text(&all, UiLanguage::En),
            "Sorted by B, then C (Newest First), then A (A to Z)"
        );
        assert_eq!(
            sorted_text(&all, UiLanguage::Ja),
            "並べ替え: B → C（新しい順） → A（A から Z）"
        );
        assert_eq!(
            sorted_text(&sorted("-B A:len"), UiLanguage::En),
            "Sorted by B (Descending), then A (Shortest First)"
        );
        assert_eq!(all.severity(), Severity::Info);
    }
}
