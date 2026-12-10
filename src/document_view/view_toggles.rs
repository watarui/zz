//! 表示と読み取り専用の切り替え（メニューバーから呼ぶ Action）。
//!
//! どれも付帯情報の状態機械に [`DocumentEvent`] を渡すだけ。コマンドパレットは同じイベントを直接渡す。

use gpui_kit::{Context, Window};
use zz_core::app::document::DocumentEvent;
use zz_core::vim::{Toggle, VimOption};

use super::DocumentView;
use crate::actions::{
    ToggleFieldMasking, ToggleHighlight, ToggleInvisibles, ToggleLineNumbers, ToggleReadOnly,
    ToggleSoftWrap,
};

impl DocumentView {
    pub(super) fn toggle_soft_wrap(
        &mut self,
        _: &ToggleSoftWrap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(
            DocumentEvent::SetOption(VimOption::Wrap, Toggle::Flip),
            window,
            cx,
        );
    }

    pub(super) fn toggle_line_numbers(
        &mut self,
        _: &ToggleLineNumbers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(
            DocumentEvent::SetOption(VimOption::LineNumbers, Toggle::Flip),
            window,
            cx,
        );
    }

    pub(super) fn toggle_invisibles(
        &mut self,
        _: &ToggleInvisibles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(
            DocumentEvent::SetOption(VimOption::Invisibles, Toggle::Flip),
            window,
            cx,
        );
    }

    pub(super) fn toggle_highlight(
        &mut self,
        _: &ToggleHighlight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(
            DocumentEvent::SetOption(VimOption::Highlight, Toggle::Flip),
            window,
            cx,
        );
    }

    pub(super) fn toggle_field_masking(
        &mut self,
        _: &ToggleFieldMasking,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(
            DocumentEvent::SetOption(VimOption::Mask, Toggle::Flip),
            window,
            cx,
        );
    }

    pub(super) fn toggle_read_only(
        &mut self,
        _: &ToggleReadOnly,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_document(DocumentEvent::ToggleReadOnly, window, cx);
    }
}
