//! 設定の監視と反映。
//!
//! 設定ファイルの更新日時を一定の間隔で見て、変わったら読み直す。読み直した設定は、配色・ログ・言語・
//! メニュー・最近使ったファイルの上限と、開いているすべてのタブに当てる。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Task, Window};

use super::Workspace;
use crate::host::Host;
use crate::i18n::t;
use crate::pane::Pane;

/// 設定ファイルが変わったかを見る間隔
const CONFIG_POLL: Duration = Duration::from_secs(1);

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
        for pane in self.all_panes() {
            let config = self.config.clone();
            match pane {
                Pane::Document(view) => {
                    view.update(cx, |view, cx| view.set_config(config, window, cx));
                }
                Pane::Diff(view) => {
                    view.update(cx, |view, cx| view.set_config(config, window, cx));
                }
            }
        }
        cx.notify();
    }

    /// Vim の操作を ON / OFF にする（すべてのタブ。設定ファイルは書き換えない）
    pub(super) fn toggle_vim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.vim.enabled = !self.config.vim.enabled;
        self.push_config(window, cx);
    }

    /// 読み直した設定を当て、結果（問題があればその中身）を選んでいるタブで知らせる
    fn apply_config(
        &mut self,
        loaded: crate::config_file::Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config = loaded.config;
        crate::logger::set_level(self.config.log.level);
        crate::i18n::set_language(self.config.ui.language);
        // 言語が変わったかもしれないので、メニューを作り直す
        self.recent.refresh_menus(cx);
        // 置いたばかりのテーマファイルも使えるように読み直す
        let mut problems = loaded.problems;
        problems.extend(crate::theme::load(cx));
        // 言語の定義ファイルも読み直す（開いているタブは、下の push_config で新しい定義に差し替わる）
        problems.extend(crate::languages::load());
        self.recent.set_limit(&self.config, cx);
        self.push_config(window, cx);
        if problems.is_empty() {
            self.inform(t("Settings reloaded"), cx);
        } else {
            self.tell(problems.join(" / "), cx);
        }
    }
}
