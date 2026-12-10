//! 初期設定: 言語・キー・テーマの 3 つを、パレットで順に聞く。
//!
//! 進み（どの段か・何を選んだか）は `zz-core` の状態機械（[`zz_core::app::setup`]）が持ち、ここはその依頼を実行する。
//! - 聞く: その段のパレットを開く（言語とキーは決まった行の一覧、テーマはテーマの選択と同じ一覧）。いちばん上に
//!   「何番目の何を聞いているか」の見出しを出す
//! - 当てる: 決めた値を、その場でメモリの設定に入れて画面に当てる（設定ファイルには、まだ書かない）
//! - 書く: 終わったとき（3 つ決めた・途中で閉じた）に、選んだ分だけを設定ファイルへ書く。途中で書くと、設定の
//!   監視が読み直して、3 つ目のテーマの仮当てを巻き戻すため。書いたあとは監視を始め直す（自分が書いた分で読み直すと、
//!   終わりの知らせを `Settings reloaded` が上書きする。メモリの設定は書いた値と同じなので、読み直さなくてよい）
//! - 知らせる: 終わりに、開き直し方を 1 行（書けなかったら、そのわけ）
//!
//! パレットを選ばずに閉じた（Esc・外を押す・タブを移る・ほかのパレットを開く）ことは、パレットの入れ物
//! （[`super::palette_control`]）が伝える。初期設定は、タブの中身も名前も読まず、どこにも書かない（書くのは、
//! 設定ファイルの 3 つの値だけ）。

use gpui_kit::{App, Context, SharedString, Window};
use zz_core::app::setup::{
    KEYS_ROWS, LANGUAGE_HEADING, LANGUAGE_ROWS, SetupChoice, SetupEffect, SetupEvent, SetupOrigin,
    SetupStep, SetupValues,
};
use zz_core::config::NonBlank;
use zz_core::message;

use super::Workspace;
use super::config_watch::choice_name;
use super::palette_control::{OpenPalette, PaletteScope};
use super::palette_sources::{Written, theme_choices};
use crate::i18n::{t, tf};
use crate::palette_view::{Choice, PaletteContent};

impl Workspace {
    /// 初期設定を始める（聞いている途中なら、1 つ目からやり直す）
    pub(crate) fn start_setup(
        &mut self,
        origin: SetupOrigin,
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
        self.setup_event(SetupEvent::Started { origin, current }, window, cx);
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
        // 終わりの依頼は「書く」（選んだものがあれば）→「知らせる」の順に来る
        let mut chosen = 0;
        let mut failure = None;
        let mut written_to = None;
        for effect in effects {
            match effect {
                SetupEffect::Ask {
                    step,
                    index,
                    of,
                    selected,
                } => self.ask_setup(step, index, of, &selected, window, cx),
                SetupEffect::Apply(choice) => self.apply_setup(&choice, window, cx),
                SetupEffect::Write(choices) => {
                    chosen = choices.len();
                    match self.write_setup(&choices, window, cx) {
                        Ok(to) => written_to = Some(to),
                        Err(text) => failure = Some(text),
                    }
                }
                SetupEffect::Notify(message) => {
                    let written = if failure.is_some() { 0 } else { chosen };
                    log::debug!("setup.finished by={by} chosen={chosen} written={written}");
                    match failure.take() {
                        // タブに書いたなら、保存するまでディスクの設定は変わらない（保存が要ると先に言う）
                        None if written_to == Some(Written::Tab) => self.show_info(
                            &message!(
                                "The choices are in the open settings tab: save it to keep them. {}",
                                crate::i18n::render(&message)
                            ),
                            cx,
                        ),
                        None => self.show_info(&message, cx),
                        Some(text) => {
                            self.show_error(
                                &message!("Cannot write the settings file: {}", text),
                                cx,
                            );
                        }
                    }
                }
            }
        }
    }

    /// zz が終わる・ウインドウが閉じるときに、聞いている途中なら、決めた分を設定ファイルへ 1 回で書く。
    ///
    /// 知らせる先（画面）はもう閉じるので、知らせは出さずログだけ残す。設定ファイルをタブで開いていても、その
    /// タブも閉じる（書き換えても保存されない）ので、ディスクに書く。決めた値が 1 つもなければ、何も書かない
    pub(super) fn write_setup_on_exit(&mut self) {
        for effect in self.setup.handle(SetupEvent::Exited) {
            let SetupEffect::Write(choices) = effect else {
                continue;
            };
            let written = self.write_settings_to_disk(&choices);
            if let Err(failure) = &written {
                log::warn!("setup.write_failed reason={}", failure.reason);
            }
            log::debug!(
                "setup.finished by=exited chosen={} written={}",
                choices.len(),
                if written.is_ok() { choices.len() } else { 0 }
            );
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
            SetupStep::Theme => theme_choices(cx),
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

    /// 決めた値を、その場で画面に当てる（設定ファイルには、終わりにまとめて書く）
    fn apply_setup(&mut self, choice: &SetupChoice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            SetupChoice::Language(language) => {
                log::debug!("setup.chose step=language value={}", choice_name(*language));
                self.config.ui.language = *language;
                crate::i18n::set_language(*language);
                // メニューの文も替える
                self.recent.refresh_menus(cx);
            }
            SetupChoice::Keys(keys) => {
                log::debug!("setup.chose step=keys value={}", choice_name(*keys));
                self.config.keymap = *keys;
                // 書くまでの間に設定を読み直しても、選んだキーのままにする（書けたら外す: [`Self::write_setup`]）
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
                if let Some(name) = NonBlank::parse(name.as_str()) {
                    self.config.theme.preset = name;
                }
            }
        }
        self.push_config(window, cx);
    }

    /// 選んだ値を設定ファイルに書き、書いた先を返す（設定ファイルのタブに保存していない変更があれば、そのタブの文に:
    /// [`Self::write_settings`]）。書けなかったら、知らせる文を返す
    fn write_setup(
        &mut self,
        choices: &[SetupChoice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Written, String> {
        // 自分が書いた分では読み直さない（見張りを始め直すのは、ディスクに書く側）
        match self.write_settings(choices, window, cx) {
            Ok(to) => {
                // キーは設定ファイルが正になったので、実行中の切り替えの覚えを消す（残すと、あとで設定ファイルの
                // `keymap` を直しても効かない）。書けなかったら残して、この起動の間は選んだとおりにする
                if choices
                    .iter()
                    .any(|choice| matches!(choice, SetupChoice::Keys(_)))
                {
                    self.keymap = None;
                }
                Ok(to)
            }
            Err(failure) => {
                log::warn!("setup.write_failed reason={}", failure.reason);
                Err(failure.text)
            }
        }
    }
}
