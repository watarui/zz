//! Vim の Ex コマンドのうち、タブの見せ方に触れる依頼を実行する（`:set`）。
//!
//! 付帯情報に渡して見せ方を替え、Vim の設定を当て直すだけ（テキストは変えない）。

use gpui_kit::{Context, Window};
use zz_core::app::document::DocumentEvent;

use super::TextTab;

impl TextTab {
    /// `:set`（`:set preview` を除く）と `:set ts`: 付帯情報に渡し（見せ方・表・色付けを合わせ直す）、Vim の設定を
    /// 当て直す（`:set ts` の幅は、`>>` と Insert モードの Tab の幅にもなる）
    pub(super) fn set_option(
        &mut self,
        event: DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(event, window, cx);
        let settings = self
            .document
            .vim_settings(&self.config, crate::registry::leader(&self.config));
        self.editor.set_settings(settings);
    }
}
