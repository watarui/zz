//! ステータスバー（左: モード・git・打ちかけのキー・知らせ、またはコマンドライン。右: 位置とメニュー）と、
//! そこに一時的に出す知らせ。

use std::time::Duration;

use gpui_kit::component::{ActiveTheme, h_flex, tooltip::Tooltip};
use gpui_kit::{
    Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, Task, div, px, rgb,
};
use zz_core::app::document::DocumentNotice;
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::grid::GridPane;
use crate::i18n::t;
use crate::workspace::ToggleVim;

/// 知らせを出しておく時間（誤りは読む時間を長めに取る）
const MESSAGE_DURATION: Duration = Duration::from_secs(4);
const ERROR_DURATION: Duration = Duration::from_secs(8);

/// ステータスバーを誰が描くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusBar {
    /// この画面の下に自分で描く
    Own,
    /// 外側が描く（差分を左右に並べるとき、2 つの画面で 1 本にする）
    Hosted,
}

/// 知らせの種類（誤りは赤く、長めに出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Severity {
    Info,
    Error,
}

/// ステータスバーに一時的に出す知らせ
struct Message {
    text: String,
    severity: Severity,
    /// 知らせた順の番号（消すタイマーが、あとから出た知らせを消さないように）
    serial: u64,
}

/// 出している知らせと、それを消すタイマー
#[derive(Default)]
pub(super) struct Messages {
    current: Option<Message>,
    /// 最後に出した知らせの番号
    serial: u64,
    /// 知らせを消すタイマー（どの知らせのためのものか）
    timer: Option<(u64, Task<()>)>,
}

impl Messages {
    fn show(&mut self, text: String, severity: Severity) {
        self.serial += 1;
        self.current = Some(Message {
            text,
            severity,
            serial: self.serial,
        });
    }

    fn text(&self) -> Option<&str> {
        self.current.as_ref().map(|message| message.text.as_str())
    }

    fn shows_error(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|message| message.severity == Severity::Error)
    }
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
    /// ステータスバーに知らせを出す（設定ファイルの問題など）
    pub fn show_message(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notify_message(text, error);
        cx.notify();
    }

    /// 知らせを出す（描き直しは呼んだ側が頼む）
    pub(super) fn notify_message(&mut self, text: impl Into<String>, error: bool) {
        let severity = if error {
            Severity::Error
        } else {
            Severity::Info
        };
        self.messages.show(text.into(), severity);
    }

    /// 読み取り専用なので編集を止めた、と知らせる
    pub(super) fn notify_edit_blocked(&mut self) {
        let notice = DocumentNotice::EditBlocked.message();
        self.notify_message(crate::i18n::render(&notice), true);
    }

    /// 出ている知らせを消す（次の操作を始めたとき）
    pub(super) fn clear_message(&mut self) {
        self.messages.current = None;
    }

    /// 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）
    pub(super) fn schedule_message_clear(&mut self, cx: &mut Context<Self>) {
        let Some(message) = &self.messages.current else {
            self.messages.timer = None;
            return;
        };
        let serial = message.serial;
        if self
            .messages
            .timer
            .as_ref()
            .is_some_and(|(s, _)| *s == serial)
        {
            return;
        }
        let duration = match message.severity {
            Severity::Error => ERROR_DURATION,
            Severity::Info => MESSAGE_DURATION,
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                let messages = &mut this.messages;
                if messages
                    .current
                    .as_ref()
                    .is_some_and(|m| m.serial == serial)
                {
                    messages.current = None;
                    cx.notify();
                }
            });
        });
        self.messages.timer = Some((serial, task));
    }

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
    fn status(&self) -> String {
        let pending = match &self.grid {
            _ if !self.vim_enabled() => String::new(),
            Some(pane) => pane.pending_keys(),
            None => self.vim.pending_keys(),
        };
        status_text(pending, self.messages.text())
    }

    /// ステータスバー左のモード表示。押すと Vim を ON / OFF にする
    fn render_mode_badge(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (label, color) = if self.vim_enabled() {
            let mode = self.shown_mode();
            let color = self
                .config
                .vim
                .mode_color(mode)
                .map(|color| Hsla::from(rgb(color.to_u32())));
            (mode.display_name(), color)
        } else {
            ("VIM OFF", None)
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
        match color {
            Some(color) => badge.bg(color).text_color(gpui_kit::white()),
            None => badge.text_color(theme.muted_foreground),
        }
    }

    /// ステータスバー（左: モード・打ちかけのキー・知らせ、またはコマンドライン。右: 位置とメニュー）
    pub fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let position = self.grid.as_ref().map_or_else(
            || {
                let position = self.state.read(cx).cursor_position();
                format!("Ln {}, Col {}", position.line + 1, position.character + 1)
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

    #[test]
    fn newer_message_replaces_older_one_with_new_serial() {
        let mut messages = Messages::default();
        assert_eq!(messages.text(), None);
        messages.show("first".to_string(), Severity::Info);
        let first = messages.current.as_ref().map(|message| message.serial);
        assert!(!messages.shows_error());
        messages.show("second".to_string(), Severity::Error);
        let second = messages.current.as_ref().map(|message| message.serial);
        assert_eq!(messages.text(), Some("second"));
        assert!(messages.shows_error());
        assert_ne!(first, second);
    }
}
