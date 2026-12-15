//! Vim のコマンドライン（`/` `?` `:`）の入力欄。
//!
//! - `/` `?`（検索）はステータスバーの左（モード表示の右）に出す。本文を見ながら打つので、本文に重ねない
//! - `:`（Ex コマンド）はコマンドパレットと同じ位置に浮かせたバーに出す（視線を動かさずに済む）
//!
//! 入力欄（gpui-component の Input）にするので、日本語も入力できる。入力のたびに
//! Vim に [`Event::CommandLineChanged`] を渡し（インクリメンタルサーチ）、Enter で確定、Escape で閉じる。

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, Keystroke, ParentElement, Pixels, Styled, Subscription, TestSupportExt as _,
    Window, div, prelude::FluentBuilder as _, px,
};
use zz_core::key::{Key, KeyInput, Millis, Modifier};
use zz_core::vim::{CommandLineKind, Event, keymap};

/// `:` のバーの幅と、本文の上端からの位置（コマンドパレットの検索欄と重なる位置）
const EX_BAR_WIDTH: Pixels = px(720.);
const EX_BAR_TOP: Pixels = px(11.);

use super::DocumentView;
use crate::actions::{COMMAND_LINE_CONTEXT, CancelCommandLine};

/// コマンドラインの入力欄（テストで位置を読む）
pub(super) const INPUT_ID: &str = "command-line-input";

/// Vim の `:` の入力をどこに出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExUi {
    /// この画面に浮かせたバー（差分ビューアの中など、パレットのない所）
    Bar,
    /// タブの並びのパレット（`open` は出している間）
    Palette { open: bool },
}

pub(super) fn create(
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
                this.send_to_vim(Event::CommandLineChanged(text.as_str().into()), window, cx);
            }
            InputEvent::PressEnter { .. } => {
                let text = input.read(cx).value();
                this.submit_command_line(&text, window, cx);
            }
            _ => {}
        },
    );
    (input, subscription)
}

impl DocumentView {
    /// コマンドラインを開いた: Vim が入れておく入力（Visual モードから開いた `:` の `'<,'>`、回数を付けた `3:` の範囲
    /// `.,.+2`。ほかは空）を入れる
    pub(super) fn fill_command_line(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .vim
            .machine
            .command_line()
            .map_or_else(String::new, |(_, text)| text.to_string());
        self.vim
            .command_line
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    pub(super) fn cancel_command_line(
        &mut self,
        _: &CancelCommandLine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vim.machine.command_line().is_some() {
            self.send_to_vim(Event::CommandLineCancelled, window, cx);
        }
    }

    /// ステータスバーに出す検索（`/` `?`）の入力欄。`:` は [`Self::render_ex_bar`] に出すので `None`
    pub(super) fn render_command_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (prompt, _) = self.vim.machine.command_line()?;
        (prompt != CommandLineKind::Ex)
            .then(|| self.command_line_input(prompt, cx).into_any_element())
    }

    /// タブの並びのパレットで `:` を受ける（差分ビューアの中では使わず、浮かせたバーに出す）
    pub fn use_ex_palette(&mut self) {
        self.vim.ex_ui = ExUi::Palette { open: false };
    }

    /// パレットで決めた Ex コマンドを実行する
    pub fn submit_ex_palette(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.ex_ui = ExUi::Palette { open: false };
        if self.vim.machine.command_line().is_some() {
            self.submit_command_line(text, window, cx);
        }
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// コマンドラインで決めた（入力欄の Enter・パレット）。`:` なら、決めた順序（最近の一覧・表のコマンド `:B11`・
    /// Vim）はテキストのタブと共に使う [`crate::ex_palette::submit`] に任せる。検索の `/` `?` は Vim に渡す
    fn submit_command_line(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.vim.machine.command_line(),
            Some((CommandLineKind::Ex, _))
        ) {
            crate::ex_palette::submit(self, text, window, cx);
            return;
        }
        self.send_to_vim(Event::CommandLineSubmitted(text.into()), window, cx);
        // 表表示なら、エディタのカーソルのセルへ付いていく
        self.table_follow_editor_later(window, cx);
    }

    /// パレットを実行せずに閉じた: Vim のコマンドラインも閉じる
    pub fn cancel_ex_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.ex_ui = ExUi::Palette { open: false };
        if self.vim.machine.command_line().is_some() {
            self.send_to_vim(Event::CommandLineCancelled, window, cx);
        }
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// `:` の入力欄を、コマンドパレットと同じ位置・見た目のバーに浮かせて出す（パレットのない所）
    pub(super) fn render_ex_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (prompt, _) = self.vim.machine.command_line()?;
        if prompt != CommandLineKind::Ex || self.vim.ex_ui != ExUi::Bar {
            return None;
        }
        let theme = cx.theme();
        let bar = h_flex()
            .w(EX_BAR_WIDTH)
            .max_w_full()
            .h(px(40.))
            .px_3()
            .gap_2()
            .rounded_md()
            .bg(theme.popover)
            .shadow_lg()
            .text_sm()
            .child(self.command_line_input(prompt, cx));
        Some(
            div()
                .absolute()
                .top(EX_BAR_TOP)
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }

    /// 記号と入力欄
    fn command_line_input(
        &self,
        prompt: CommandLineKind,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement + use<> {
        let ex = prompt == CommandLineKind::Ex;
        h_flex()
            .key_context(COMMAND_LINE_CONTEXT)
            .flex_1()
            .min_w_0()
            .on_action(cx.listener(Self::cancel_command_line))
            // 空のまま BackSpace を押したら閉じる（Vim と同じ）。Enter の別名の Ctrl と文字（`Ctrl-J` `Ctrl-M`）は、
            // 入力欄の Enter と同じに確定する
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "backspace"
                    && this.vim.command_line.read(cx).value().is_empty()
                {
                    this.send_to_vim(Event::CommandLineCancelled, window, cx);
                    cx.stop_propagation();
                } else if is_enter_alias(&event.keystroke) {
                    let text = this.vim.command_line.read(cx).value();
                    this.submit_command_line(&text, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().child(prompt.symbol().to_string()))
            .child(
                div()
                    .id(INPUT_ID)
                    .flex_1()
                    .min_w_0()
                    .child(
                        Input::new(&self.vim.command_line)
                            .appearance(false)
                            .map(|input| if ex { input.small() } else { input.xsmall() })
                            .w_full(),
                    )
                    .test_support(),
            )
    }
}

impl crate::ex_palette::ExPaletteOwner for DocumentView {
    fn submit_to_vim(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.send_to_vim(Event::CommandLineSubmitted(text.into()), window, cx);
    }
}

/// Enter の別名の Ctrl と文字か。Vim のコマンドライン（パレットの `:` も）は、打つモードと同じく読み替える
/// （Core の [`keymap::control_alias`]。`Ctrl-J` `Ctrl-M`）
pub(crate) fn is_enter_alias(keystroke: &Keystroke) -> bool {
    matches!(
        crate::key_route::key_input(keystroke, Millis(0)),
        Some(KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            ..
        }) if keymap::control_alias(ch, true) == Some(Key::Enter)
    )
}
