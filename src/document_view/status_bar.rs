//! ステータスバー（左: モード・git・打ちかけのキー・知らせ、または検索の間はモードと入力欄。右: 選択の要約・位置とメニュー）。
//!
//! 知らせそのもの（出す・消す）は `messages`。

use gpui_kit::base::input::RopeExt as _;
use gpui_kit::component::{ActiveTheme, h_flex, tooltip::Tooltip};
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, div, px, rgb,
};
use zz_core::config::Keymap;
use zz_core::config::mode_colors::Badge;
use zz_core::vim::ModeKind;

use super::DocumentView;
use crate::actions::ToggleVim;
use crate::i18n::t;

/// ステータスバーを誰が描くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusBar {
    /// この画面の下に自分で描く
    Own,
    /// 外側が描く（差分を左右に並べるとき、2 つの画面で 1 本にする）
    Hosted,
}

/// 左下のモード表示（テストで位置を読む）
pub(super) const MODE_BADGE_ID: &str = "mode";
/// ステータスバーの右側（位置とメニュー。テストで位置を読む）
pub(super) const RIGHT_ID: &str = "status-right";
/// ステータスバーの右側のうち、縮めないもの（位置とメニュー。テストで位置を読む）
pub(super) const FIXED_ID: &str = "status-fixed";

/// 選択の要約（位置の左。選んでいる間だけ描く。テストで描いたかを見る）
pub(super) const SUMMARY_ID: &str = "selection-summary";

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
    pub(super) fn shown_mode(&self, cx: &App) -> ModeKind {
        match (self.body.table().map(|pane| pane.read(cx)), self.vim.mode()) {
            (Some(pane), mode) if mode != ModeKind::Command => pane.mode(),
            (_, mode) => mode,
        }
    }

    /// モード表示の右に出す文字（打ちかけのキーと知らせ）
    pub(super) fn status(&self, cx: &App) -> String {
        let pending = match (
            self.config.keymap,
            self.body.table().map(|pane| pane.read(cx)),
        ) {
            (Keymap::Plain, _) => String::new(),
            (Keymap::Vim, Some(pane)) => pane.pending_keys(),
            (Keymap::Vim, None) => self.vim.machine.pending_keys(),
        };
        // マクロを記録している間は、打ちかけのキーの前に出す（Vim の「recording @a」）
        let pending = match (self.config.keymap, self.vim.machine.recording_macro()) {
            (Keymap::Vim, Some(register)) => {
                let recording = crate::i18n::tf!("Recording @{}", register);
                format!("{recording} {pending}").trim_end().to_string()
            }
            (Keymap::Vim, None) | (Keymap::Plain, _) => pending,
        };
        // AI の返事を待っている間は、知らせの前に出す（知らせは時間で消えるが、これは返事が届くまで出す）
        let pending = match self.chat_status() {
            Some(asking) => format!("{pending} {asking}").trim_start().to_string(),
            None => pending,
        };
        status_text(pending, self.messages.text())
    }

    /// モード表示を描く色（Vim が OFF のときと、設定の `vim.mode_colors` が OFF のときは `None`）
    pub(super) fn mode_badge(&self, cx: &App) -> Option<Badge> {
        match self.config.keymap {
            Keymap::Vim => crate::theme::mode_badge(self.shown_mode(cx), cx),
            Keymap::Plain => None,
        }
    }

    /// ステータスバー左のモード表示。押すと Vim を ON / OFF にする
    fn render_mode_badge(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let label = match self.config.keymap {
            Keymap::Vim => self.shown_mode(cx).display_name(),
            Keymap::Plain => "VIM OFF",
        };
        // ステータスバーの左下の角を、高さいっぱいにモードの色で塗る（ボタンの形にはしない）
        let badge = div()
            .id(MODE_BADGE_ID)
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
                .text_color(rgb(colors.text.to_u32()))
                .test_support(),
            None => badge.text_color(theme.muted_foreground).test_support(),
        }
    }

    /// ステータスバーに出す位置 `行:列`（どちらも 1 始まり。`zz 名前:行:列` で開くときの書き方と同じ形）。
    /// テキストは行と列（文字で数える）、表表示は表の行と列。差分の一覧は一覧の中の行と列（ふつうの文書と同じ）。
    ///
    /// 選んでいる間も、カーソルを描いている所の位置を出す（選んだ広さは選択の要約が出す）。Vim の Visual モードでは、
    /// エディタコンポーネントの選択の端はカーソルの文字の後ろにあるので、描いているブロックカーソルの文字で数える
    pub(super) fn position(&self, cx: &App) -> String {
        self.body.table().map_or_else(
            || {
                let offset = self.shown_cursor(cx);
                let position = self.state.read(cx).text().offset_to_position(offset);
                format!("{}:{}", position.line + 1, position.character + 1)
            },
            |pane| pane.read(cx).position(),
        )
    }

    /// ステータスバー（左: モード・打ちかけのキー・知らせ、または検索の間はモードと入力欄。右: 選択の要約・位置とメニュー）
    pub fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let position = self.position(cx);
        let summary = self
            .selection_summary(cx)
            // 幅が足りなければ、折り返さずに切り詰める（縮むのは要約だけ）
            .map(|summary| {
                div()
                    .id(SUMMARY_ID)
                    .min_w_0()
                    .truncate()
                    .child(summary)
                    .test_support()
            });
        let command_line = self.render_command_line(cx);
        let menus = self.render_status_menus(cx);
        let git = self.render_git_menu(cx);
        let mode_badge = self.render_mode_badge(cx);
        let theme = cx.theme();
        let status_color =
            if self.messages.shows_error() && self.vim.machine.command_line().is_none() {
                theme.danger
            } else {
                theme.foreground
            };
        // 右側は、要約の分だけ縮められる。位置とメニューは縮めない（要約が長くても押し出されない）
        let right = h_flex()
            .id(RIGHT_ID)
            .min_w_0()
            .gap_2()
            .pr_3()
            .items_center()
            .text_color(theme.muted_foreground)
            .children(summary)
            .child(
                h_flex()
                    .id(FIXED_ID)
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(position)
                    .children(menus)
                    .test_support(),
            )
            .test_support();
        let left = match command_line {
            // 検索の間もモード表示（COMMAND）を残し、その右の入力欄は右側までの残りの幅を使う
            Some(command_line) => h_flex()
                .flex_1()
                .min_w_0()
                .items_stretch()
                .gap_2()
                .child(mode_badge)
                .child(command_line)
                .into_any_element(),
            None => h_flex()
                .items_stretch()
                .gap_2()
                .child(mode_badge)
                .children(git)
                .child(h_flex().text_color(status_color).child(self.status(cx)))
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
