//! 表示と読み取り専用の切り替え（メニューバー・ショートカットから来る Action）を、付帯情報へのイベントにして渡す。
//! 文書の画面とテキストのタブが共に使う。
//!
//! どれも付帯情報の状態機械に [`DocumentEvent`] を渡すだけ。コマンドパレットは同じイベントを直接渡す。

use gpui_kit::{Context, InteractiveElement, Window};
use zz_core::app::document::DocumentEvent;
use zz_core::vim::{Toggle, VimOption};

use crate::actions::{
    ToggleHighlight, ToggleInvisibles, ToggleLineNumbers, ToggleReadOnly, ToggleSoftWrap,
};

/// 付帯情報へのイベントを受ける、タブの画面の入口
pub type SendDocument<T> = fn(&mut T, DocumentEvent, &mut Window, &mut Context<T>);

/// `element` に表示と読み取り専用の切り替えの Action を受けさせ、付帯情報へのイベントにして `send` に渡す
pub fn on_view_toggles<T: 'static, E: InteractiveElement>(
    element: E,
    send: SendDocument<T>,
    cx: &mut Context<T>,
) -> E {
    let flip = |option| DocumentEvent::SetOption(option, Toggle::Flip);
    element
        .on_action(cx.listener(move |this, _: &ToggleSoftWrap, window, cx| {
            send(this, flip(VimOption::Wrap), window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ToggleLineNumbers, window, cx| {
            send(this, flip(VimOption::LineNumbers), window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ToggleInvisibles, window, cx| {
            send(this, flip(VimOption::Invisibles), window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ToggleHighlight, window, cx| {
            send(this, flip(VimOption::Highlight), window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ToggleReadOnly, window, cx| {
            send(this, DocumentEvent::ToggleReadOnly, window, cx);
        }))
}
