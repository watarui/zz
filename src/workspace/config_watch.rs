//! 設定の監視と反映。
//!
//! 設定ファイルの更新日時を一定の間隔で見て、変わったら読み直す。読み直した設定は、配色・ログ・言語・
//! キーの割り当て・メニュー・最近使ったファイルの上限と、開いているすべてのタブに当てる。
//! 構文の誤りなどで使えない設定は当てず、今の設定のままにして知らせる。
//! 実行中に切り替えたキーの流儀（Vim を使うか）は、読み直した設定の上に重ねる。
//! 実行中に切り替えたタブバーのスタイルも残すが、設定ファイルのスタイルを書き換えたときはそちらに従う。
//!
//! 設定ファイル・テーマと言語の定義は、どれも I/O ワーカーが読む（画面のスレッドではファイルに触らない）。更新日時を見るのは確かめるだけの仕事で、前の回が終わっていなければ次を頼まない。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Task, Window};
use zz_core::app::status_notice::Severity;
use zz_core::config::{AppConfig, ConfigEnum, KeyStyle};
use zz_core::i18n::Message;
use zz_core::message;

use super::Workspace;
use super::tab_slot::{LoadingSource, TabSlot};
use crate::host::{Answer, Definitions, Host, Loaded, UnusableReason};
use crate::notices::Shown;
use crate::tab_content::TabContent;

/// 読み直したもの: 使える設定と、テーマと言語の定義
struct Reread {
    config: AppConfig,
    /// 設定ファイルの問題（知らせること）
    problems: Vec<Message>,
    definitions: Definitions,
}

/// 設定ファイルが変わったかを見る間隔
pub(super) const CONFIG_POLL: Duration = Duration::from_secs(1);

/// 設定ファイルの更新日時を見続け、変わったら読み直してすべてのタブに反映する（読むのは I/O ワーカー。更新日時を
/// 見る仕事が終わるまで、次の回を頼まない）。返した `Task` を捨てると止まる
pub(super) fn watch_config(
    host: Arc<dyn Host>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let mut last = match host.check_config().await {
            Answer::Done(modified) => modified,
            Answer::Merged => None,
        };
        loop {
            cx.background_executor().timer(CONFIG_POLL).await;
            let Answer::Done(now) = host.check_config().await else {
                continue;
            };
            if now == last {
                continue;
            }
            last = now;
            let applied = match host.read_config().await {
                Loaded::Unusable { problem, reason } => this.update_in(cx, |this, _, cx| {
                    this.keep_config(&problem, &reason, cx);
                }),
                Loaded::Usable { config, problems } => {
                    let definitions = host.read_definitions().await;
                    let reread = Reread {
                        config: *config,
                        problems,
                        definitions,
                    };
                    this.update_in(cx, |this, window, cx| this.apply_config(reread, window, cx))
                }
            };
            if applied.is_err() {
                break;
            }
        }
    })
}

/// 読み直した設定で変わったもの（ログの `config.reloaded` の値）
struct Changed {
    /// 配色（`[theme]`）
    theme: bool,
    /// キーの流儀（実行中に切り替えたものを重ねたあとの `keymap`）か、キーの割り当て（`[keys]`）
    keymap: bool,
}

impl Changed {
    fn between(old: &AppConfig, new: &AppConfig) -> Self {
        Self {
            theme: old.theme != new.theme,
            keymap: old.keymap != new.keymap || old.keys != new.keys,
        }
    }
}

/// 設定ファイルに書く名前（ログの値）
pub(super) fn choice_name<E: ConfigEnum + PartialEq>(value: E) -> &'static str {
    E::CHOICES
        .iter()
        .find(|(_, choice)| *choice == value)
        .map_or("unknown", |(name, _)| name)
}

impl Workspace {
    /// 今の設定（`self.config`）を配色とすべてのタブに当てる
    pub(super) fn push_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::theme::apply(&self.config, window, cx);
        for slot in self.slots.values() {
            let config = self.config.clone();
            match slot {
                TabSlot::Shown { content, .. } => match content {
                    TabContent::Text(tab) => {
                        tab.update(cx, |tab, cx| tab.set_config(config, window, cx));
                    }
                    TabContent::Diff(view) => {
                        view.update(cx, |view, cx| view.set_config(config, window, cx));
                    }
                },
                TabSlot::Loading { view, .. } => view.update(cx, |view, _| view.set_config(config)),
                TabSlot::Deferred(_) => {}
            }
        }
        cx.notify();
    }

    /// Vim の操作を ON / OFF にする（キーの流儀を Vim と Plain で入れ替える。すべてのタブ。設定ファイルに書かない
    /// ので、次の起動には残らない）。切り替えた値は [`Self::keymap`] に覚えておき、設定を
    /// 読み直しても戻さない
    pub(super) fn toggle_vim(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keymap = match self.config.keymap {
            KeyStyle::Vim => KeyStyle::Plain,
            KeyStyle::Plain => KeyStyle::Vim,
        };
        self.keymap = Some(keymap);
        self.config.keymap = keymap;
        self.push_config(window, cx);
    }

    /// 読み直した設定が使えない（構文の誤りなど）: 今の設定のままにして知らせる
    fn keep_config(&mut self, problem: &Message, reason: &UnusableReason, cx: &mut Context<Self>) {
        log::warn!("config.reload_failed reason={reason}");
        self.written_theme = None;
        self.show_error(
            &message!(
                "Settings not reloaded (keeping the current ones): {}",
                problem.to_string()
            ),
            cx,
        );
    }

    /// 読み直した設定を当て、結果（問題があればその中身）を選んでいるタブで知らせる
    fn apply_config(&mut self, reread: Reread, window: &mut Window, cx: &mut Context<Self>) {
        let Reread {
            mut config,
            mut problems,
            definitions,
        } = reread;
        // 実行中に切り替えたキーの流儀は、読み直した設定の上に重ねる
        config.keymap = self.keymap.unwrap_or(config.keymap);
        let changed = Changed::between(&self.config, &config);
        // テーマのパレットで書いたテーマを読み直しただけなら、テーマを替えたという知らせを残す
        let written_theme = self
            .written_theme
            .take()
            .is_some_and(|name| config.theme.preset == name);
        let config_problems = problems.len();
        self.config = config;
        crate::logger::set_level(self.config.log.level);
        // 割り当て直したキー（`[keys.shortcuts]`）が変わったかもしれない
        crate::shortcuts::apply_shortcuts(&self.config.keys.shortcuts, cx);
        // 言語・キーが変わったかもしれないので、メニューを作り直す
        self.recent.refresh_menus(cx);
        // 置いたばかりのテーマファイルも使えるように、テーマと言語の定義も読み直してある。ここで登録する
        // （開いているタブは、下の push_config で新しい定義に差し替わる）
        problems.extend(crate::theme::register_read(definitions.themes, cx));
        crate::languages::install(definitions.languages);
        problems.extend(definitions.problems);
        // まだ画面を作っていないタブ（それを読み込んでいるタブも）には設定が届かないので、言語をここで今の定義に差し替える
        let languages = crate::languages::current();
        for slot in self.slots.values_mut() {
            if let TabSlot::Deferred(deferred)
            | TabSlot::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } = slot
            {
                deferred.refresh_language(&languages);
            }
        }
        self.push_config(window, cx);
        log::info!(
            "config.reloaded problems={config_problems} theme_changed={} keymap_changed={} log_level={}",
            changed.theme,
            changed.keymap,
            choice_name(self.config.log.level)
        );
        if problems.is_empty() {
            if !written_theme {
                self.show_info(&Message::new("Settings reloaded"), cx);
            }
        } else {
            self.post_notice(Shown::joined(&problems, Severity::Error), cx);
        }
    }
}
