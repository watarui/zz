//! キー: タブの画面と同じく、ほかのどこよりも先にキーを受け取り（`intercept_keystrokes`）、`key_route` の振り分け
//! （利用者が割り当てたキー・元に戻す / やり直す・Vim）に従って、Vim のキーを Core の `HeadlessEditor::press` に渡す。
//! 受けなかったキーは、アプリのショートカットに任せる。

use gpui_kit::{App, Context, Keystroke, KeystrokeEvent, Window};
use zz_core::config::KeyStyle;
use zz_core::key::{Key, KeyInput, Modifier};
use zz_core::vim::{Event, ModeKind, Taken};

use super::{ClipboardState, MessageLine, TextTab};
use crate::key_route::{
    HistoryKeys, KeyRoute, UserKeys, alias_of, app_binds, route, types_text, vim_takes_alias,
};

impl TextTab {
    /// ほかのどこよりも先にキーを受け取る（受けたキーは、ほかへ伝えない）
    pub(super) fn intercept_keys(cx: &mut Context<Self>) -> gpui_kit::Subscription {
        let weak = cx.entity().downgrade();
        cx.intercept_keystrokes(move |event, window, cx| {
            let Some(this) = weak.upgrade() else { return };
            if this.update(cx, |this, cx| this.handle_key(event, window, cx)) {
                cx.stop_propagation();
            }
        })
    }

    /// キーを処理する。処理した（アプリに渡さない）なら true
    fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // 日本語の変換中は、キーを IME に任せる
        if !self.has_focus(window, cx) || self.editor.composition().is_some() {
            return false;
        }
        // 利用者が割り当てたキーは、Vim より先にアプリが受ける
        if cx
            .try_global::<UserKeys>()
            .is_some_and(|keys| keys.takes(&event.keystroke, &window.context_stack()))
        {
            return false;
        }
        log::trace!(
            "input.key keystroke={} view=text_tab",
            crate::logger::value(format_args!("{:?}", event.keystroke))
        );
        let vim = match self.config.keymap {
            KeyStyle::Vim => Some(self.editor.mode()),
            KeyStyle::Plain => None,
        };
        let history = HistoryKeys::with_shortcuts(&self.config.keys.shortcuts);
        let has_selection = !self.editor.selection().is_empty();
        let to = route(
            &event.keystroke,
            vim,
            has_selection,
            self.clock.now(),
            &history,
        );
        let to = give_way_to_app(&event.keystroke, to, vim, window, cx);
        // 文字を打てるモードで打った文字は、IME の受け口が確定した文字として受ける（[`super::ime`]）
        if matches!(to, KeyRoute::Vim(_)) && self.takes_text_input() && types_text(&event.keystroke)
        {
            return false;
        }
        match to {
            KeyRoute::Pass | KeyRoute::Deselect | KeyRoute::List(_) => false,
            KeyRoute::Undo => self.rewind_key('u', Modifier::None, window, cx),
            KeyRoute::Redo => self.rewind_key('r', Modifier::Control, window, cx),
            KeyRoute::Vim(input) => self.press(input, window, cx),
        }
    }

    /// 元に戻す・やり直すのショートカット: Normal モードなら、Vim の `u`・`Ctrl-R` として渡す。ほかのモードでは
    /// 受けない（Core の画面のないエディタは、Vim を通さずに元に戻す入口を持たない）
    fn rewind_key(
        &mut self,
        key: char,
        modifier: Modifier,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.editor.mode() != ModeKind::Normal {
            return false;
        }
        let input = KeyInput {
            key: Key::Char(key),
            modifier,
            at: self.clock.now(),
        };
        self.press(input, window, cx)
    }

    /// Core にキーを渡し、返った依頼を実行する。だれかが受けたら true
    pub(super) fn press(
        &mut self,
        input: KeyInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.message = MessageLine::Empty;
        self.read_clipboard(cx);
        self.prepare(cx);
        let pressed = self.editor.press(input);
        let taken = pressed.taken;
        self.after_press(pressed.requests, window, cx);
        taken != Taken::Nobody
    }

    /// このタブで写したあと・選んだあとに読んでいない OS のクリップボードを読み、Vim のレジスタに渡す
    /// （`p` が、ほかでコピーしたものを貼るように）
    fn read_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.clipboard == ClipboardState::Read {
            return;
        }
        self.clipboard = ClipboardState::Read;
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let handled = self
            .editor
            .handle(Event::ClipboardRead(text.as_str().into()));
        // クリップボードを読んでもテキストは変わらず、返る依頼もない
        drop(handled);
    }
}

/// ほかのキーの別名の Ctrl と文字は、今の文脈に割り当てがあれば、Vim に渡さずアプリに任せる（タブの画面と同じ）
fn give_way_to_app(
    keystroke: &Keystroke,
    to: KeyRoute,
    vim: Option<ModeKind>,
    window: &Window,
    cx: &App,
) -> KeyRoute {
    let typing = vim.is_some_and(ModeKind::types_text);
    let alias = match to {
        KeyRoute::Vim(input) => alias_of(input, typing),
        _ => None,
    };
    let binds = alias.is_some_and(|alias| app_binds(keystroke, alias, window, cx));
    if vim_takes_alias(alias, binds) {
        to
    } else {
        KeyRoute::Pass
    }
}
