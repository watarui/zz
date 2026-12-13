//! 設定の監視と反映。
//!
//! 設定ファイルの更新日時を一定の間隔で見て、変わったら読み直す。読み直した設定は、配色・ログ・言語・
//! キーの割り当て・メニュー・最近使ったファイルの上限と、開いているすべてのタブに当てる。
//! 構文の誤りなどで使えない設定は当てず、今の設定のままにして知らせる。
//! 状態ファイルの値（アプリの中で選んだ言語・キー・テーマ）は、設定ファイルに書いていないキーにだけ重ねる
//! （起動のときと同じ）。実行中に切り替えたキーの流儀（Vim を使うか）は、その上に重ねる。
//! 実行中に切り替えたタブバーのスタイルも残すが、設定ファイルのスタイルを書き換えたときはそちらに従う。
//!
//! アプリの中で選んだ値（初期設定・テーマの選択）は、状態ファイルへ書く（[`Workspace::save_choices`]。zz は
//! 設定ファイルを書き換えない）。設定ファイルに違う値が書いてあるキーは、そちらが勝つので、設定ファイルの値に
//! 当て直す（[`Workspace::follow_settings_file`]）。
//!
//! 設定ファイル・状態ファイル・テーマと言語の定義は、どれも I/O ワーカーが読み書きする（画面のスレッドでは
//! ファイルに触らない）。更新日時を見るのは確かめるだけの仕事で、前の回が終わっていなければ次を頼まない。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Task, Window};
use zz_core::app::setup::{self, SetupChoice};
use zz_core::app::state_file::{SetupMark, StateFile};
use zz_core::app::status_notice::Severity;
use zz_core::config::{AppConfig, ConfigEnum, KeyStyle, NonBlank, SettingChoices};
use zz_core::i18n::Message;
use zz_core::message;

use super::Workspace;
use super::tab_slot::TabSlot;
use crate::document_view::Shown;
use crate::host::{Answer, Definitions, Host, Loaded, StateChange, UnusableReason};
use crate::tab_content::TabContent;

/// 選んだ値を状態ファイルに書く入口（ログの `by=` の値）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SavedBy {
    /// 初期設定の終わり（`Done` なら済ませた印も付ける。`NotDone` なら印は変えない）
    Setup(SetupMark),
    /// テーマの選択（印は変えない）
    Theme,
}

impl SavedBy {
    /// ログの値
    const fn name(self) -> &'static str {
        match self {
            Self::Setup(_) => "setup",
            Self::Theme => "theme",
        }
    }

    /// 状態ファイルに入れるもの（`choices` は選んだ値）
    pub(super) fn change(self, choices: &[SetupChoice]) -> StateChange {
        match self {
            Self::Setup(SetupMark::Done) => StateChange::FinishSetup(choices.to_vec()),
            Self::Setup(SetupMark::NotDone) | Self::Theme => StateChange::Choose(choices.to_vec()),
        }
    }
}

/// 選んだ値を状態ファイルへ書いた結果（[`Workspace::save_choices`]）
pub(super) enum Saved {
    /// 書けた。設定ファイルに違う値が書いてあって当て直したキーがあれば、それを知らせる文
    Written(Option<Message>),
    /// 書けなかった（知らせる文）
    Failed(Message),
}

/// 状態ファイルへ書いた・書けなかったことをログに書く（`count` は選んだ値の数）
pub(super) fn log_saved(by: SavedBy, count: usize, saved: &Result<(), Message>) {
    match saved {
        Ok(()) => log::debug!("state.written by={} count={count}", by.name()),
        Err(_) => log::warn!("state.write_failed by={}", by.name()),
    }
}

/// 読み直したもの: 使える設定と、状態ファイルと、テーマと言語の定義
struct Reread {
    config: AppConfig,
    /// 設定ファイルに書いてあるキー
    written: SettingChoices,
    /// 設定ファイルの問題（知らせること）
    problems: Vec<Message>,
    state: StateFile,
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
                Loaded::Usable {
                    config,
                    written,
                    problems,
                } => {
                    let state = host.read_state().await;
                    let definitions = host.read_definitions().await;
                    let reread = Reread {
                        config: *config,
                        written,
                        problems,
                        state,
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
    /// 表示の言語（`ui.language`）
    language: bool,
    /// キーの流儀（実行中に切り替えたものを重ねたあとの `keymap`）か、キーの割り当て（`[keys]`）
    keymap: bool,
}

impl Changed {
    fn between(old: &AppConfig, new: &AppConfig) -> Self {
        Self {
            theme: old.theme != new.theme,
            language: old.ui.language != new.ui.language,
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

    /// Vim の操作を ON / OFF にする（キーの流儀を Vim と Plain で入れ替える。すべてのタブ。設定ファイルにも状態
    /// ファイルにも書かないので、次の起動には残らない）。切り替えた値は [`Self::keymap`] に覚えておき、設定を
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
        self.show_error(
            &message!(
                "Settings not reloaded (keeping the current ones): {}",
                crate::i18n::render(problem)
            ),
            cx,
        );
    }

    /// 読み直した設定を当て、結果（問題があればその中身）を選んでいるタブで知らせる
    fn apply_config(&mut self, reread: Reread, window: &mut Window, cx: &mut Context<Self>) {
        let Reread {
            mut config,
            written,
            mut problems,
            state,
            definitions,
        } = reread;
        // 状態ファイルの値は、設定ファイルに書いていないキーにだけ重ねる（設定ファイルから消したキーは、状態
        // ファイルの値に戻る）。実行中に切り替えたキーの流儀は、その上に重ねる
        written.or(&state.choices).apply_to(&mut config);
        config.keymap = self.keymap.unwrap_or(config.keymap);
        let changed = Changed::between(&self.config, &config);
        let config_problems = problems.len();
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
        // 置いたばかりのテーマファイルも使えるように、テーマと言語の定義も読み直してある。ここで登録する
        // （開いているタブは、下の push_config で新しい定義に差し替わる）
        problems.extend(crate::theme::register_read(definitions.themes, cx));
        crate::languages::install(definitions.languages);
        problems.extend(definitions.problems);
        // 定義に `sensitive` を足した・外したかもしれない。まだ画面を作っていないタブ（読み込んでいるタブも。
        // 読み終えるまでは保存しておいた中身から答える）には設定が届かないので、言語をここで今の定義に差し替える。
        // 最近使ったファイルからは、パスが機微な定義に当たるものを消す（どちらも、開くときと同じく、字面で当たら
        // なければ解いたパスの表の解いたパスでも当てる。ファイルシステムには触らない）。まだ解いていないパスは、
        // I/O ワーカーで解いてから当て直す
        let languages = crate::languages::current();
        for slot in self.slots.values_mut() {
            if let TabSlot::Deferred(deferred) | TabSlot::Loading { deferred, .. } = slot {
                deferred.refresh_language(&languages);
            }
        }
        self.recent.forget_sensitive(&languages, cx);
        self.recent.set_limit(&self.config, cx);
        self.push_config(window, cx);
        self.review_sensitive(window, cx);
        self.resolve_for_sensitive(window, cx);
        log::info!(
            "config.reloaded problems={config_problems} theme_changed={} language_changed={} keymap_changed={} log_level={}",
            changed.theme,
            changed.language,
            changed.keymap,
            choice_name(self.config.log.level)
        );
        if problems.is_empty() {
            self.show_info(&Message::new("Settings reloaded"), cx);
        } else {
            self.post_notice(Shown::joined(&problems, Severity::Error), cx);
        }
    }

    /// 値を、メモリの設定に入れる（言語なら表示とメニューの言語も替える。画面に当てるのは呼ぶ側）
    pub(super) fn set_choice(&mut self, choice: &SetupChoice, cx: &mut Context<Self>) {
        match choice {
            SetupChoice::Language(language) => {
                self.config.ui.language = *language;
                crate::i18n::set_language(*language);
                // メニューの文も替える
                self.recent.refresh_menus(cx);
            }
            SetupChoice::Keys(keys) => self.config.keymap = *keys,
            SetupChoice::Theme(name) => {
                if let Some(name) = NonBlank::parse(name.as_str()) {
                    self.config.theme.preset = name;
                }
            }
        }
    }

    /// 選んだ値（テーマの選択の 1 つ・初期設定で選んだ分）を、状態ファイルへ 1 回で書き（I/O ワーカーで）、書き終えたら
    /// 結果を `then` に渡す。
    ///
    /// 書くのは、書く直前に読んだ状態ファイルに、選んだ値を入れたもの（読むのと書くのを 1 つの仕事にする。覚えている
    /// 中身には入れない。ほかの zz が書いた分を落とさないため）。初期設定の終わりで `SetupMark::Done` なら、済ませた印
    /// も付ける（1 つも選んでいなくても）。書けたら、キーを選んでいれば実行中の切り替えの覚え（[`Self::keymap`]）を
    /// 消し（キーは状態ファイルの値になった）、設定ファイルを読み直して、違う値が書いてあるキーを当て直す
    /// （[`Self::follow_settings_file`]）。書けなかったら覚えを残して、この起動の間は選んだとおりにする
    pub(super) fn save_choices(
        &mut self,
        choices: Vec<SetupChoice>,
        by: SavedBy,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Saved, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let saving = self.host.change_state(by.change(&choices));
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            log_saved(by, choices.len(), &saved);
            let written = match saved {
                Ok(()) => Ok(host.read_config().await.written()),
                Err(message) => Err(message),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let saved = match written {
                    Ok(written) => {
                        if choices
                            .iter()
                            .any(|choice| matches!(choice, SetupChoice::Keys(_)))
                        {
                            this.keymap = None;
                        }
                        Saved::Written(this.follow_settings_file(&written, &choices, window, cx))
                    }
                    Err(message) => Saved::Failed(message),
                };
                then(this, saved, window, cx);
            });
        })
        .detach();
    }

    /// 選んで状態ファイルに書いた値のうち、設定ファイル（`written` はそこに書いてあるキー）に違う値が書いてあって
    /// 効かないものを、設定ファイルの値に当て直す。当て直したら、そのキーを知らせる文を返す
    fn follow_settings_file(
        &mut self,
        written: &SettingChoices,
        choices: &[SetupChoice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Message> {
        let overridden = setup::overridden(written, choices);
        if overridden.is_empty() {
            return None;
        }
        for choice in &overridden {
            self.set_choice(choice, cx);
        }
        self.push_config(window, cx);
        setup::precedence_notice(&overridden)
    }
}
