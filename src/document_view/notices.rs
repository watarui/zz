//! ステータスバーに一時的に出す知らせの、文書の画面の口。
//!
//! 知らせの型（[`Shown`]）と、出している知らせ・消すタイマー・OS の通知（[`Notices`]）は、テキストのタブと共に使う
//! [`crate::notices`] にある。ここは、文書の画面の口（[`DocumentView::show_notice`]）と、描くときにタイマーを仕掛けて
//! OS の通知を出すことだけ。

use gpui_kit::Context;
use zz_core::i18n::Message;

use crate::notices::Notices;
pub(super) use crate::notices::Severity;
pub(crate) use crate::notices::Shown;

use super::DocumentView;

impl DocumentView {
    /// ステータスバーに知らせを出して描き直す（ウインドウからの知らせ。設定ファイルの問題など）
    pub fn post_notice(&mut self, shown: Shown, cx: &mut Context<Self>) {
        self.show_notice(shown);
        cx.notify();
    }

    /// 知らせを出す口（描き直しは呼んだ側が頼む）。状態機械が返した知らせ（`&notice`）もそのまま渡せる。
    ///
    /// 出した知らせをログにも書く: `debug`（エラーは `warn`）の行にはひな形だけ、`trace` の行には全文
    pub(super) fn show_notice(&mut self, shown: impl Into<Shown>) {
        self.notices.post(shown);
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

    /// 出ている知らせが `message` なら消す（計算中の知らせ。計算の間にほかの知らせが出たら、そちらは残す）
    pub(super) fn clear_notice_showing(&mut self, message: &Message) {
        if self.notices.text() == Some(message.to_string().as_str()) {
            self.notices.clear();
        }
    }

    /// 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）
    pub(super) fn schedule_notice_clear(&mut self, cx: &mut Context<Self>) {
        let notices_of: fn(&mut Self) -> &mut Notices = |view| &mut view.notices;
        self.notices.schedule_clear(notices_of, cx);
    }

    /// 前に描いてから出した知らせを、Core が決めたとおりに OS の通知にも出す（描くときに呼ぶ）
    pub(super) fn send_os_notices(&mut self, cx: &mut Context<Self>) {
        self.notices.send_os(&self.config, self.host.as_ref(), cx);
    }
}
