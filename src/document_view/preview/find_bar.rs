//! 文書の画面のプレビューの中の検索。探す・塗るのは、テキストのタブと共に使う [`crate::preview_pane::run_find`] で、
//! ここは返った頼み（置き換えを断った・フォーカスを戻す・知らせる）を文書の画面に当てる。

use gpui_kit::{Context, Entity, Window};
use zz_core::app::document::Verdict;
use zz_core::app::find::FindEvent;

use super::super::{Body, DocumentView};
use crate::preview_pane::{self, PreviewFindEffect, PreviewPane};

impl DocumentView {
    /// プレビューで、検索バーに起きたことを渡す（探す相手は描いた文字）。置き換えは断って知らせ、
    /// [`Verdict::Block`] を返す（ボタンのログに出す）
    pub(in super::super) fn run_find_in_preview(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let Body::Preview(pane) = &self.body else {
            return Verdict::Allow;
        };
        let pane = pane.clone();
        let found = preview_pane::run_find(&pane, &mut self.find, event, window, cx);
        for effect in found.effects {
            match effect {
                PreviewFindEffect::EditRefused => self.show_edit_blocked(),
                PreviewFindEffect::FocusText => self.sync_focus(window, cx),
                PreviewFindEffect::Notify(notice) => self.show_notice(&notice),
            }
        }
        cx.notify();
        found.verdict
    }

    /// プレビューを開いたとき: 描いた文字が変わったら探し直すよう見張り、開いている検索バーを描いた文字で探し直す
    pub(super) fn start_preview_find(
        &mut self,
        pane: &Entity<PreviewPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        preview_pane::watch_rendered(pane, window, cx, Self::preview_rendered_changed);
        if self.find.is_open() {
            self.run_find_in_preview(FindEvent::TextChanged, window, cx);
        }
    }

    /// プレビューの描いた文字が変わったかもしれない（`TextViewState` が描き直しを頼んだ）: 変わっていて、検索バーを
    /// 開いていれば探し直す（塗るだけの描き直しでは探さない）
    fn preview_rendered_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Preview(pane) = &self.body else {
            return;
        };
        if self.find.is_open() && pane.read(cx).rendered_changed(cx) {
            self.run_find_in_preview(FindEvent::TextChanged, window, cx);
        }
    }
}
