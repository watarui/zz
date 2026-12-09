//! 設定の監視と反映。
//!
//! 設定ファイルの更新日時を一定の間隔で見て、変わったら読み直す。読み直した設定は、配色・ログ・言語・
//! キーの割り当て・メニュー・最近使ったファイルの上限と、開いているすべてのタブに当てる。
//! 構文の誤りなどで使えない設定は当てず、今の設定のままにして知らせる。
//! 実行中に切り替えたキーの流儀（Vim を使うか）は、読み直した設定の上に重ねる。
//! 実行中に切り替えたタブバーのスタイルも残すが、設定ファイルのスタイルを書き換えたときはそちらに従う。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Task, Window};
use zz_core::app::status_notice::Severity;
use zz_core::config::KeyStyle;
use zz_core::i18n::Message;
use zz_core::message;

use super::Workspace;
use crate::config_file::Loaded;
use crate::document_view::Shown;
use crate::host::Host;
use crate::tab_content::TabContent;

/// 設定ファイルが変わったかを見る間隔
pub(super) const CONFIG_POLL: Duration = Duration::from_secs(1);

/// 設定ファイルの更新日時を見続け、変わったら読み直してすべてのタブに反映する。
/// 返した `Task` を捨てると止まる
pub(super) fn watch_config(
    host: Arc<dyn Host>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let mut last = host.config_modified();
        loop {
            cx.background_executor().timer(CONFIG_POLL).await;
            let now = host.config_modified();
            if now == last {
                continue;
            }
            last = now;
            let loaded = host.load_config();
            let applied =
                this.update_in(cx, |this, window, cx| this.apply_config(loaded, window, cx));
            if applied.is_err() {
                break;
            }
        }
    })
}

impl Workspace {
    /// 今の設定（`self.config`）を配色とすべてのタブに当てる
    pub(super) fn push_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::theme::apply(&self.config, window, cx);
        for content in self.all_contents() {
            let config = self.config.clone();
            match content {
                TabContent::Document(view) => {
                    view.update(cx, |view, cx| view.set_config(config, window, cx));
                }
                TabContent::Diff(view) => {
                    view.update(cx, |view, cx| view.set_config(config, window, cx));
                }
            }
        }
        cx.notify();
    }

    /// Vim の操作を ON / OFF にする（キーの流儀を Vim と Plain で入れ替える。すべてのタブ。設定ファイルは書き換えない）。
    /// 切り替えた値は [`Self::keymap`] に覚えておき、設定を読み直しても戻さない
    pub(super) fn toggle_vim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keymap = match self.config.keymap {
            KeyStyle::Vim => KeyStyle::Plain,
            KeyStyle::Plain => KeyStyle::Vim,
        };
        self.keymap = Some(keymap);
        self.config.keymap = keymap;
        self.push_config(window, cx);
    }

    /// 読み直した設定を当て、結果（問題があればその中身）を選んでいるタブで知らせる。
    /// 使えない設定（構文の誤りなど）なら、今の設定のままにして知らせるだけにする
    fn apply_config(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let (mut config, mut problems) = match loaded {
            Loaded::Usable { config, problems } => (*config, problems),
            Loaded::Unusable { problem } => {
                self.show_error(
                    &message!(
                        "Settings not reloaded (keeping the current ones): {}",
                        crate::i18n::render(&problem)
                    ),
                    cx,
                );
                return;
            }
        };
        // 実行中に切り替えたキーの流儀は、読み直した設定の上に重ねる
        config.keymap = self.keymap.unwrap_or(config.keymap);
        self.follow_tab_style(config.window.tab_style);
        self.config = config;
        crate::logger::set_level(self.config.log.level);
        crate::i18n::set_language(self.config.ui.language);
        // 数えないことにしたら、貯めたものを捨てて、数えるのも書くのも止める
        crate::usage::tally(cx).set_enabled(self.config.usage.enabled);
        // 割り当て直したキー（`[keys.shortcuts]`）が変わったかもしれない
        crate::shortcuts::apply_shortcuts(&self.config.keys.shortcuts, cx);
        // 言語・キーが変わったかもしれないので、メニューを作り直す
        self.recent.refresh_menus(cx);
        // 置いたばかりのテーマファイルも使えるように、テーマと言語の定義ファイルも読み直す
        // （開いているタブは、下の push_config で新しい定義に差し替わる）
        problems.extend(self.host.reload_definitions(cx));
        self.recent.set_limit(&self.config, cx);
        self.push_config(window, cx);
        if problems.is_empty() {
            self.show_info(&Message::new("Settings reloaded"), cx);
        } else {
            self.post_notice(Shown::joined(&problems, Severity::Error), cx);
        }
    }
}
