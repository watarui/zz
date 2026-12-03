//! Vim のコマンドライン（`/` `?` `:`）の入力欄。ステータスバーの左に出す。
//!
//! 入力欄（gpui-component の Input）にするので、日本語も入力できる。入力のたびに
//! Vim に [`Event::CommandLineChanged`] を渡し（インクリメンタルサーチ）、Enter で確定、Escape で閉じる。

use gpui_kit::component::{
    Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, ParentElement, Styled, Subscription, Window, div,
};
use zz_core::vim::Event;

use super::DocumentView;

gpui_kit::actions!(
    zz,
    [
        /// コマンドラインを閉じる（`Escape`）
        CancelCommandLine,
    ]
);

/// コマンドラインのキーの文脈
pub const CONTEXT: &str = "VimCommandLine";

pub fn create(
    window: &mut Window,
    cx: &mut Context<DocumentView>,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx));
    let subscription = cx.subscribe_in(
        &input,
        window,
        |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value();
                this.send(Event::CommandLineChanged(&text), window, cx);
            }
            InputEvent::PressEnter { .. } => {
                let text = input.read(cx).value();
                this.send(Event::CommandLineSubmitted(&text), window, cx);
                // 表表示なら、`:10` などで動いたエディタのカーソルのセルへ付いていく
                this.grid_follow_editor_later(window, cx);
            }
            _ => {}
        },
    );
    (input, subscription)
}

impl DocumentView {
    /// コマンドラインを開いた: Vim が持っている入力（`:'<,'>` など）を入れる
    pub(super) fn fill_command_line(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .vim
            .command_line()
            .map_or_else(String::new, |(_, text)| text.to_string());
        self.command_line
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    pub(super) fn cancel_command_line(
        &mut self,
        _: &CancelCommandLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vim.command_line().is_some() {
            self.send(Event::CommandLineCancelled, window, cx);
        }
    }

    /// 開いていればコマンドラインの入力欄（記号と入力欄）
    pub(super) fn render_command_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (prompt, _) = self.vim.command_line()?;
        Some(
            h_flex()
                .key_context(CONTEXT)
                .flex_1()
                .on_action(cx.listener(Self::cancel_command_line))
                // 空のまま BackSpace を押したら閉じる（Vim と同じ）
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "backspace"
                        && this.command_line.read(cx).value().is_empty()
                    {
                        this.send(Event::CommandLineCancelled, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(div().child(prompt.symbol().to_string()))
                .child(
                    Input::new(&self.command_line)
                        .appearance(false)
                        .xsmall()
                        .flex_1(),
                )
                .into_any_element(),
        )
    }
}
