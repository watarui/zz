//! 初期設定: 言語・キー・テーマの 3 つを、パレットで順に聞く。
//!
//! 進み（どの段か・何を選んだか）は `zz-core` の状態機械（[`zz_core::app::setup`]）が持ち、ここはその依頼を実行する。
//! - 聞く: その段のパレットを開く（言語とキーは決まった行の一覧、テーマはテーマの選択と同じ一覧）。いちばん上に
//!   「何番目の何を聞いているか」の見出しを出す
//! - 当てる: 決めた値を、その場でメモリの設定に入れて画面に当てる（状態ファイルには、まだ書かない）
//! - 書く: 終わったとき（尋ねる段を決め終えた・途中で閉じた・聞いている途中で終わる）に、選んだ分と、済ませた印を
//!   状態ファイルへ 1 回で書く（`Workspace::save_choices`）。1 つも選んでいなくても、印だけは書く（次の起動で
//!   出さない）。ほかの事情でパレットが閉じたとき（タブが移った・ほかのパレットを開いた）は、選んだ分だけを書き、
//!   印は書かない（次の起動でもう 1 度出す）。zz は設定ファイルを書き換えない。設定ファイルに違う値が書いてある
//!   キーは、そちらが勝つので、設定ファイルの値に当て直して知らせる（`Workspace::follow_settings_file`）
//! - 知らせる: 終わりに、開き直し方を 1 行（書けなかったら、そのわけ）
//!
//! パレットを選ばずに閉じた（Esc・外を押す・タブを移る・ほかのパレットを開く）ことは、パレットの入れ物
//! （[`super::palette_control`]）が伝える。初期設定は、タブの中身も名前も読まず、どこにも書かない（書くのは、
//! 状態ファイルの 3 つの値と印だけ）。

use gpui_kit::{App, Context, SharedString, Window};
use zz_core::app::setup::{
    KEYS_ROWS, LANGUAGE_HEADING, LANGUAGE_ROWS, SetupChoice, SetupEffect, SetupEvent, SetupOrigin,
    SetupStep, SetupValues,
};
use zz_core::app::status_notice::Severity;
use zz_core::config::NonBlank;
use zz_core::i18n::Message;

use super::Workspace;
use super::config_watch::{Saved, SavedBy, choice_name, log_saved};
use super::palette_control::{OpenPalette, PaletteScope};
use super::palette_sources::theme_choices;
use crate::document_view::Shown;
use crate::i18n::{t, tf};
use crate::palette_view::{Choice, PaletteContent};

impl Workspace {
    /// 初期設定を始める（聞いている途中なら、1 つ目からやり直す）。設定ファイルにキーが書いてある段を知るため、
    /// 書く直前と同じく設定ファイルを読み（I/O ワーカーで）、読み終えてから始める
    pub(crate) fn start_setup(
        &mut self,
        origin: SetupOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reading = self.host.read_config();
        cx.spawn_in(window, async move |this, cx| {
            let written = SetupStep::written_in(&reading.await.written());
            let _ = this.update_in(cx, |this, window, cx| {
                this.begin_setup(origin, written, window, cx);
            });
        })
        .detach();
    }

    /// 初期設定を始める（`written` は、設定ファイルにキーが書いてある段。自動で出したときは、その段を尋ねない）
    fn begin_setup(
        &mut self,
        origin: SetupOrigin,
        written: Vec<SetupStep>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::debug!(
            "setup.started by={}",
            match origin {
                SetupOrigin::FirstRun => "first_run",
                SetupOrigin::Command => "command",
            }
        );
        // やり直し: 開いている段のパレットは、「閉じた」と伝えずに片付ける（伝えると、そこで終わってしまう）
        if let Some(OpenPalette {
            scope: PaletteScope::Setup(_),
            ..
        }) = self.palette
        {
            self.palette = None;
            crate::theme::apply(&self.config, window, cx);
        }
        let current = SetupValues {
            language: self.config.ui.language,
            keys: self.config.keymap,
            theme: self.config.theme.preset.as_str().into(),
        };
        self.setup_event(
            SetupEvent::Started {
                origin,
                current,
                written,
            },
            window,
            cx,
        );
    }

    /// 初期設定に起きたことを状態機械に渡し、返った依頼を実行する
    pub(super) fn setup_event(
        &mut self,
        event: SetupEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by = match event {
            SetupEvent::Dismissed => "dismissed",
            SetupEvent::Interrupted => "interrupted",
            SetupEvent::Exited => "exited",
            SetupEvent::Started { .. } | SetupEvent::Chose(_) => "done",
        };
        let shape = crate::logger::shape_at(log::Level::Debug, &event);
        let effects = self.setup.handle(event);
        if let Some(shape) = shape {
            log::debug!(
                "setup.handled {shape} -> {}",
                crate::logger::shape(&effects)
            );
        }
        // 終わりの依頼は「書く」→「知らせる」の順に来る。知らせるのは、書き終えてから
        let mut write = None;
        for effect in effects {
            match effect {
                SetupEffect::Ask {
                    step,
                    index,
                    of,
                    selected,
                } => self.ask_setup(step, index, of, &selected, window, cx),
                SetupEffect::Apply(choice) => self.apply_setup(&choice, window, cx),
                SetupEffect::Write { choices, mark } => write = Some((choices, mark)),
                SetupEffect::Notify(message) => match write.take() {
                    Some((choices, mark)) => {
                        let chosen = choices.len();
                        self.save_choices(
                            choices,
                            SavedBy::Setup(mark),
                            window,
                            cx,
                            move |this, saved, _, cx| {
                                this.finish_setup(by, chosen, saved, message, cx);
                            },
                        );
                    }
                    None => self.finish_setup(by, 0, Saved::Written(None), message, cx),
                },
            }
        }
    }

    /// 終わりに選んだ値を書いたあと（`saved`）、開き直し方の知らせ `message`（書けなかったら、そのわけ）を出す
    fn finish_setup(
        &mut self,
        by: &str,
        chosen: usize,
        saved: Saved,
        message: Message,
        cx: &mut Context<Self>,
    ) {
        let written = match saved {
            Saved::Written(_) => chosen,
            Saved::Failed(_) => 0,
        };
        log::debug!("setup.finished by={by} chosen={chosen} written={written}");
        match saved {
            Saved::Failed(failure) => self.show_error(&failure, cx),
            Saved::Written(None) => self.show_info(&message, cx),
            // 設定ファイルの値が勝って効かなかったキーも、終わりの知らせに並べる
            Saved::Written(Some(precedence)) => {
                self.post_notice(Shown::joined(&[message, precedence], Severity::Info), cx);
            }
        }
    }

    /// zz が終わる・ウインドウが閉じるときに、聞いている途中なら、決めた分と済ませた印を状態ファイルへ 1 回で書くよう
    /// 頼む（書き終えるのは、終わる前の待ち: [`Self::wait_for_data_writes`]）。
    ///
    /// 知らせる先（画面）はもう閉じるので、知らせは出さずログだけ残す。決めた値が 1 つもなくても、印は書く
    pub(super) fn write_setup_on_exit(&mut self) {
        for effect in self.setup.handle(SetupEvent::Exited) {
            let SetupEffect::Write { choices, mark } = effect else {
                continue;
            };
            let by = SavedBy::Setup(mark);
            let chosen = choices.len();
            let saving = self.host.change_state(by.change(&choices));
            self.exit_data_writes.push(Box::pin(async move {
                let saved = saving.await;
                log_saved(by, chosen, &saved);
                log::debug!(
                    "setup.finished by=exited chosen={chosen} written={}",
                    if saved.is_ok() { chosen } else { 0 }
                );
            }));
        }
    }

    /// 段のパレットを開き、見出しを付ける。`selected` の行を選んでおく
    fn ask_setup(
        &mut self,
        step: SetupStep,
        index: u8,
        of: u8,
        selected: &SetupChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content = match step {
            SetupStep::Language => PaletteContent::Choices {
                rows: LANGUAGE_ROWS
                    .iter()
                    .map(|row| Choice {
                        title: row.title.into(),
                        detail: SharedString::default(),
                        words: vec![row.words.into()],
                    })
                    .collect(),
                current: LANGUAGE_ROWS
                    .iter()
                    .position(|row| SetupChoice::Language(row.language) == *selected)
                    .unwrap_or_default(),
                placeholder: SharedString::default(),
            },
            SetupStep::Keys => PaletteContent::Choices {
                rows: KEYS_ROWS
                    .iter()
                    .map(|row| Choice {
                        title: t(row.title).into(),
                        detail: t(row.detail).into(),
                        words: vec![row.words.into()],
                    })
                    .collect(),
                current: KEYS_ROWS
                    .iter()
                    .position(|row| SetupChoice::Keys(row.keys) == *selected)
                    .unwrap_or_default(),
                placeholder: SharedString::default(),
            },
            // テーマの選択と同じ一覧（今当たっているテーマの行から始まり、動かすと仮に当たる）
            SetupStep::Theme => {
                self.reread_themes(window, cx);
                theme_choices(cx)
            }
        };
        self.open_palette(PaletteScope::Setup(step), |_, _, _| content, window, cx);
        // 1 つ目の題だけは訳さない（言語を選ぶ前なので、両方の言語で書いてある）
        let title = match step {
            SetupStep::Language => LANGUAGE_HEADING,
            SetupStep::Keys => t("Key style"),
            SetupStep::Theme => t("Theme"),
        };
        let heading = tf!("Setup {}/{} · {}", index, of, title);
        if let Some(open) = &self.palette {
            open.view.update(cx, |view, cx| {
                view.set_heading(heading.into(), t("Esc: close").into(), cx);
            });
        }
    }

    /// 言語かキーの段で、`row` 行目（並べた順でなく、渡した並びの何番目か）を決めた、という出来事。
    /// 開いているのがその段のパレットでなければ `None`
    pub(super) fn setup_row_chosen(&self, row: usize) -> Option<SetupEvent> {
        let choice = match self.palette.as_ref()?.scope {
            PaletteScope::Setup(SetupStep::Language) => {
                SetupChoice::Language(LANGUAGE_ROWS.get(row)?.language)
            }
            PaletteScope::Setup(SetupStep::Keys) => SetupChoice::Keys(KEYS_ROWS.get(row)?.keys),
            _ => return None,
        };
        Some(SetupEvent::Chose(choice))
    }

    /// テーマの段で、テーマ `name` を決めた、という出来事
    pub(super) fn setup_theme_chosen(&self, name: &NonBlank, cx: &App) -> SetupEvent {
        // 今の行のまま決めたら、設定に書いてある名前のままにする。パレットを閉じたあとなので、
        // 今のテーマは設定のテーマ。明暗を OS に合わせる名前を、いま当たっている片方の名前で
        // 書き換えると、OS の明暗が変わっても付いていかなくなる
        let name = if crate::theme::current(cx).as_ref() == name.as_str() {
            self.config.theme.preset.as_str()
        } else {
            name.as_str()
        };
        SetupEvent::Chose(SetupChoice::Theme(name.into()))
    }

    /// 決めた値を、その場で画面に当てる（状態ファイルには、終わりにまとめて書く）
    fn apply_setup(&mut self, choice: &SetupChoice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            SetupChoice::Language(language) => {
                log::debug!("setup.chose step=language value={}", choice_name(*language));
            }
            SetupChoice::Keys(keys) => {
                log::debug!("setup.chose step=keys value={}", choice_name(*keys));
                // 書くまでの間に設定を読み直しても、選んだキーのままにする（書けたら外す: [`Self::save_choices`]）
                self.keymap = Some(*keys);
            }
            // 名前を書くのは同梱のテーマだけ（利用者が置いたテーマの名前は書かない）
            SetupChoice::Theme(name) => {
                if crate::theme::is_bundled(name.as_str()) {
                    log::debug!(
                        "setup.chose step=theme builtin=true name={}",
                        crate::logger::value(name.as_str())
                    );
                } else {
                    log::debug!("setup.chose step=theme builtin=false");
                }
            }
        }
        self.set_choice(choice, cx);
        self.push_config(window, cx);
    }
}
