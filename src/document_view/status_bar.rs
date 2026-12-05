//! ステータスバー（左: モード・git・打ちかけのキー・知らせ、またはコマンドライン。右: 位置とメニュー）。
//!
//! 知らせそのもの（出す・消す）は `messages`。

use gpui_kit::component::{ActiveTheme, h_flex, tooltip::Tooltip};
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, div, px, rgb,
};
use zz_core::config::mode_colors::Badge;
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::grid::GridPane;
use crate::i18n::t;
use crate::workspace::ToggleVim;

/// ステータスバーを誰が描くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusBar {
    /// この画面の下に自分で描く
    Own,
    /// 外側が描く（差分を左右に並べるとき、2 つの画面で 1 本にする）
    Hosted,
}

/// モード表示の右に出す文字（打ちかけのキーと知らせ）
fn status_text(pending: String, message: Option<&str>) -> String {
    match message {
        Some(message) if pending.is_empty() => message.to_string(),
        Some(message) => format!("{pending}  {message}"),
        None => pending,
    }
}

impl DocumentView {
    /// ステータスバーを外側に任せる（[`Self::render_status_bar`] を外側が呼んで描く）
    pub fn host_status_bar(&mut self, cx: &mut Context<Self>) {
        self.status_bar = StatusBar::Hosted;
        cx.notify();
    }

    /// ステータスバーに出すモード（表表示なら表のモード。コマンドラインを開いている間はどちらでも COMMAND）
    pub(super) fn shown_mode(&self) -> ModeKind {
        match (&self.grid, self.vim.mode()) {
            (Some(pane), mode) if mode != ModeKind::Command => pane.mode(),
            (_, mode) => mode,
        }
    }

    /// モード表示の右に出す文字（打ちかけのキーと知らせ）
    pub(super) fn status(&self) -> String {
        let pending = match &self.grid {
            _ if !self.vim_enabled() => String::new(),
            Some(pane) => pane.pending_keys(),
            None => self.vim.pending_keys(),
        };
        // マクロを記録している間は、打ちかけのキーの前に出す（Vim の「recording @a」）
        let pending = match self.vim.recording_macro() {
            Some(register) if self.vim_enabled() => {
                let recording = crate::i18n::tf!("Recording @{}", register);
                format!("{recording} {pending}").trim_end().to_string()
            }
            _ => pending,
        };
        status_text(pending, self.messages.text())
    }

    /// モード表示を描く色（Vim が OFF のときと、設定の `vim.mode_colors` が OFF のときは `None`）
    pub(super) fn mode_badge(&self, cx: &App) -> Option<Badge> {
        if !self.vim_enabled() {
            return None;
        }
        crate::theme::mode_badge(self.shown_mode(), cx)
    }

    /// ステータスバー左のモード表示。押すと Vim を ON / OFF にする
    fn render_mode_badge(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let label = if self.vim_enabled() {
            self.shown_mode().display_name()
        } else {
            "VIM OFF"
        };
        // ステータスバーの左下の角を、高さいっぱいにモードの色で塗る（ボタンの形にはしない）
        let badge = div()
            .id("mode")
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new(t("Toggle Vim on / off")).build(window, cx))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleVim), cx))
            .child(label);
        match self.mode_badge(cx) {
            Some(colors) => badge
                .bg(rgb(colors.background.to_u32()))
                .text_color(rgb(colors.text.to_u32())),
            None => badge.text_color(theme.muted_foreground),
        }
    }

    /// ステータスバー（左: モード・打ちかけのキー・知らせ、またはコマンドライン。右: 位置とメニュー）
    pub fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let position = self.grid.as_ref().map_or_else(
            || {
                let position = self.state.read(cx).cursor_position();
                crate::i18n::tf!("Ln {}, Col {}", position.line + 1, position.character + 1)
            },
            GridPane::position,
        );
        let command_line = self.render_command_line(cx);
        let menus = self.render_status_menus(cx);
        let git = self.render_git_menu(cx);
        let mode_badge = self.render_mode_badge(cx);
        let theme = cx.theme();
        let status_color = if self.messages.shows_error() && self.vim.command_line().is_none() {
            theme.danger
        } else {
            theme.foreground
        };
        let right = h_flex()
            .gap_2()
            .pr_3()
            .items_center()
            .text_color(theme.muted_foreground)
            .child(position)
            .children(menus);
        let left = match command_line {
            Some(command_line) => h_flex().pl_3().child(command_line).into_any_element(),
            None => h_flex()
                .items_stretch()
                .gap_2()
                .child(mode_badge)
                .children(git)
                .child(h_flex().text_color(status_color).child(self.status()))
                .into_any_element(),
        };
        h_flex()
            .h(px(28.))
            .flex_none()
            .items_stretch()
            .justify_between()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .child(left)
            .child(right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_shows_pending_keys_before_message() {
        assert_eq!(status_text(String::new(), None), "");
        assert_eq!(status_text("2d".to_string(), None), "2d");
        assert_eq!(status_text(String::new(), Some("Saved")), "Saved");
        assert_eq!(status_text("2d".to_string(), Some("Saved")), "2d  Saved");
    }
}
