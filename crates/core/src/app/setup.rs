//! 初期設定（sans-IO）: 言語・キー・テーマの 3 つを、パレットで順に聞く。
//!
//! 設定ファイルがまだない起動（初めての起動）のときに自動で 1 度、あとはコマンドから始める。どちらも同じ 3 つを
//! 同じ順で聞く。行を決めるたびにその値をその場で当て（[`SetupEffect::Apply`]）、設定ファイルへ書くのは終わった
//! ときの 1 回だけ（[`SetupEffect::Write`]。途中で書くと、設定の読み直しがテーマの仮当てを巻き戻す）。
//! 途中で閉じたら、選び終えた分だけを書く。
//!
//! ここは進み（どの段か・何を選んだか）だけを持つ。パレットを開く・画面に当てる・書く・知らせるのは Shell。
//! 設定ファイルがあったか・起動の種類・OS の言語も読まない（Shell が値で渡す: [`offers`]・[`seed`]）。

use crate::cli::Launch;
use crate::config::edit::Edited;
use crate::config::{ConfigEnum, KeyStyle, edit};
use crate::i18n::{Message, UiLanguage};
use crate::user_text::UserText;

/// 1 つ目のパレットの見出し。言語を選ぶ前に出るので訳さず、両方の言語を並べて書く
pub const LANGUAGE_HEADING: &str = "Language / 言語";

/// 聞く順
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupStep {
    Language,
    Keys,
    Theme,
}

impl SetupStep {
    /// 聞く順に並べた、すべての段
    pub const ALL: [Self; 3] = [Self::Language, Self::Keys, Self::Theme];

    /// 何番目か（1 から）
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::Language => 1,
            Self::Keys => 2,
            Self::Theme => 3,
        }
    }

    /// 次の段（最後の段なら `None`）
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self {
            Self::Language => Some(Self::Keys),
            Self::Keys => Some(Self::Theme),
            Self::Theme => None,
        }
    }
}

/// 選んだ値（テーマの名前は利用者が置いたファイルの名前でありうるので、利用者の文字として包む）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupChoice {
    Language(UiLanguage),
    Keys(KeyStyle),
    Theme(UserText),
}

impl SetupChoice {
    /// どの段の値か
    #[must_use]
    pub const fn step(&self) -> SetupStep {
        match self {
            Self::Language(_) => SetupStep::Language,
            Self::Keys(_) => SetupStep::Keys,
            Self::Theme(_) => SetupStep::Theme,
        }
    }
}

/// 設定ファイルのどのキーか（`section` が `None` なら、いちばん上のキー）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingKey {
    pub section: Option<&'static str>,
    pub key: &'static str,
}

impl SetupChoice {
    /// この値を書く、設定ファイルのキー
    #[must_use]
    pub const fn key(&self) -> SettingKey {
        match self {
            Self::Language(_) => SettingKey {
                section: Some("ui"),
                key: "language",
            },
            Self::Keys(_) => SettingKey {
                section: None,
                key: "keymap",
            },
            Self::Theme(_) => SettingKey {
                section: Some("theme"),
                key: "preset",
            },
        }
    }

    /// 設定ファイルに書く値（TOML の文字列の中身。テーマの名前は利用者の文字なので、ログには書かない）
    #[must_use]
    pub fn value(&self) -> &str {
        match self {
            Self::Language(language) => config_name(*language),
            Self::Keys(keys) => config_name(*keys),
            Self::Theme(name) => name.as_str(),
        }
    }

    /// 設定ファイルの文 `text` に、この値を書いたテキストを返す（コメント・並び・ほかの値は残す）
    #[must_use]
    pub fn written_into(&self, text: &str) -> Edited {
        let SettingKey { section, key } = self.key();
        match section {
            Some(section) => edit::set_string(text, section, key, self.value()),
            None => edit::set_root_string(text, key, self.value()),
        }
    }
}

/// 設定ファイルの文 `text` に、選んだ値を順に当てたテキストを返す（1 つでも書けなければ
/// [`Edited::Unwritable`]）。
///
/// 選んだ分は、終わりに 1 回で書く（途中の値だけが書かれた設定ファイルを作らない）ので、書く側は、書く直前に
/// 読んだ文にこれを当てて、その 1 つのテキストを書く
#[must_use]
pub fn written_into(text: &str, choices: &[SetupChoice]) -> Edited {
    let mut out = text.to_string();
    for choice in choices {
        match choice.written_into(&out) {
            Edited::Text(text) => out = text,
            Edited::Unwritable => return Edited::Unwritable,
        }
    }
    Edited::Text(out)
}

/// 設定ファイルに書く名前（表にない値はない。あっても空の名前を返すだけにする）
fn config_name<E: ConfigEnum + PartialEq>(value: E) -> &'static str {
    E::CHOICES
        .iter()
        .find(|(_, choice)| *choice == value)
        .map_or("", |(name, _)| name)
}

/// 何で始めたか（ログと、最初に選んでおく行に効く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupOrigin {
    /// 初めての起動で、自動で出した
    FirstRun,
    /// コマンドで開き直した
    Command,
}

/// 始めるときの、今の設定の値（各段で、最初に選んでおく行になる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupValues {
    pub language: UiLanguage,
    pub keys: KeyStyle,
    /// 今のテーマの名前
    pub theme: UserText,
}

/// 初期設定に起きたこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupEvent {
    /// 始める（動いている間に来たら、1 つ目からやり直す。選び終えた分は捨てない）
    Started {
        origin: SetupOrigin,
        current: SetupValues,
    },
    /// 今の段の行を決めた
    Chose(SetupChoice),
    /// 利用者が、何も選ばずに閉じた（Esc・外を押す）
    Dismissed,
    /// ほかの事情でパレットが閉じられた（タブが移った・ほかのパレットを開いた）。することは [`Self::Dismissed`] と
    /// 同じ（選び終えた分だけ書く）
    Interrupted,
    /// 聞いている途中で zz が終わる・ウインドウが閉じる。選び終えた分は書くが、知らせる先はもうないので
    /// 知らせは出さない
    Exited,
}

/// Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupEffect {
    /// この段のパレットを開く。`index`／`of` は見出しの「何番目／いくつ中」、`selected` は最初に選んでおく行の値
    Ask {
        step: SetupStep,
        index: u8,
        of: u8,
        selected: SetupChoice,
    },
    /// その場で画面に当てる（設定ファイルには、まだ書かない）
    Apply(SetupChoice),
    /// 終わり: 選んだ分を、この順に設定ファイルへ書く（1 つも選んでいなければ、この依頼は出さない）
    Write(Vec<SetupChoice>),
    /// 終わりの知らせ（選び終えた／途中で閉じた。どちらも開き直し方を添える）
    Notify(Message),
}

/// 初期設定の進み（ウインドウに 1 つ。動いていないときは空）
#[derive(Debug, Default)]
pub struct Setup {
    run: Option<Run>,
}

/// 始めてから終わるまで
#[derive(Debug)]
struct Run {
    step: SetupStep,
    origin: SetupOrigin,
    /// 各段で最初に選んでおく値（始めたときの値。決めるたびに、決めた値に替える）
    current: SetupValues,
    /// 決めた値（当て終えていて、終わりに書くもの）
    chosen: Chosen,
}

/// 段ごとの、決めた値
#[derive(Debug, Default)]
struct Chosen {
    language: Option<UiLanguage>,
    keys: Option<KeyStyle>,
    theme: Option<UserText>,
}

impl Chosen {
    /// 聞く順に並べる
    fn into_choices(self) -> Vec<SetupChoice> {
        let mut choices = Vec::new();
        choices.extend(self.language.map(SetupChoice::Language));
        choices.extend(self.keys.map(SetupChoice::Keys));
        choices.extend(self.theme.map(SetupChoice::Theme));
        choices
    }
}

impl Run {
    /// 今の段のパレットを開く依頼
    fn ask(&self) -> SetupEffect {
        let selected = match self.step {
            SetupStep::Language => SetupChoice::Language(self.current.language),
            SetupStep::Keys => SetupChoice::Keys(match self.origin {
                // 初めての起動では、設定に何が書いてあっても「ふつうのキー」を選んでおく
                SetupOrigin::FirstRun => self.chosen.keys.unwrap_or(KeyStyle::Plain),
                SetupOrigin::Command => self.current.keys,
            }),
            SetupStep::Theme => SetupChoice::Theme(self.current.theme.clone()),
        };
        SetupEffect::Ask {
            step: self.step,
            index: self.step.index(),
            of: SetupStep::Theme.index(),
            selected,
        }
    }

    /// 決めた値を覚える（次に同じ段を開いたときに選んでおく値にもする）
    fn remember(&mut self, choice: &SetupChoice) {
        match choice {
            SetupChoice::Language(language) => {
                self.current.language = *language;
                self.chosen.language = Some(*language);
            }
            SetupChoice::Keys(keys) => {
                self.current.keys = *keys;
                self.chosen.keys = Some(*keys);
            }
            SetupChoice::Theme(theme) => {
                self.current.theme = theme.clone();
                self.chosen.theme = Some(theme.clone());
            }
        }
    }
}

/// 終わりの依頼: 選んだ分があれば書き、知らせる
fn finish(chosen: Chosen, notice: Message) -> Vec<SetupEffect> {
    let choices = chosen.into_choices();
    let mut effects = Vec::new();
    if !choices.is_empty() {
        effects.push(SetupEffect::Write(choices));
    }
    effects.push(SetupEffect::Notify(notice));
    effects
}

impl Setup {
    /// 起きたことを受けて、Shell にしてほしいことを返す。動いていないときの「決めた」「閉じた」と、今の段と
    /// 違う種類の「決めた」には何も返さない（total function）
    pub fn handle(&mut self, event: SetupEvent) -> Vec<SetupEffect> {
        match event {
            SetupEvent::Started { origin, current } => {
                // やり直しでも、選び終えた分は当たっているので、終わりに書くものとして持ち越す
                let chosen = self.run.take().map_or_default(|run| run.chosen);
                let run = Run {
                    step: SetupStep::Language,
                    origin,
                    current,
                    chosen,
                };
                let ask = run.ask();
                self.run = Some(run);
                vec![ask]
            }
            SetupEvent::Chose(choice) => {
                let Some(run) = self.run.as_mut().filter(|run| run.step == choice.step()) else {
                    return Vec::new();
                };
                run.remember(&choice);
                let mut effects = vec![SetupEffect::Apply(choice)];
                if let Some(next) = run.step.next() {
                    run.step = next;
                    effects.push(run.ask());
                } else if let Some(run) = self.run.take() {
                    effects.extend(finish(
                        run.chosen,
                        Message::new(
                            "Setup finished. To run it again: \"zz: setup\" in the command palette",
                        ),
                    ));
                }
                effects
            }
            SetupEvent::Dismissed | SetupEvent::Interrupted => match self.run.take() {
                Some(run) => finish(
                    run.chosen,
                    Message::new(
                        "Setup closed. To run it again: \"zz: setup\" in the command palette",
                    ),
                ),
                None => Vec::new(),
            },
            // 終わるときは、決めた分を書くだけ（知らせる先がもうない）
            SetupEvent::Exited => match self.run.take() {
                Some(run) => match run.chosen.into_choices() {
                    choices if choices.is_empty() => Vec::new(),
                    choices => vec![SetupEffect::Write(choices)],
                },
                None => Vec::new(),
            },
        }
    }

    /// 聞いている途中か
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// 今、聞いている段（動いていなければ `None`）
    #[must_use]
    pub fn step(&self) -> Option<SetupStep> {
        self.run.as_ref().map(|run| run.step)
    }
}

/// 言語の段の 1 行。`title` は訳さない（その言語での、その言語の名前）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageRow {
    pub language: UiLanguage,
    pub title: &'static str,
    /// 絞り込みで、題のほかに探す語
    pub words: &'static str,
}

/// 言語の段に並べる行（上から）
pub const LANGUAGE_ROWS: [LanguageRow; 2] = [
    LanguageRow {
        language: UiLanguage::En,
        title: "English",
        words: "en english",
    },
    LanguageRow {
        language: UiLanguage::Ja,
        title: "日本語",
        words: "ja japanese nihongo",
    },
];

/// キーの段の 1 行。`title` と `detail` は英語の文（Shell が訳して出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeysRow {
    pub keys: KeyStyle,
    pub title: &'static str,
    /// 題の横に、控えめに出す説明
    pub detail: &'static str,
    /// 絞り込みで、題と説明のほかに探す語
    pub words: &'static str,
}

/// キーの段に並べる行（上から）。Vim を知らない人が読んで選べるよう、「ふつう」を上に置く
pub const KEYS_ROWS: [KeysRow; 2] = [
    KeysRow {
        keys: KeyStyle::Plain,
        title: crate::text!("Standard keys"),
        detail: crate::text!("Type right away, like most editors"),
        words: "standard plain normal",
    },
    KeysRow {
        keys: KeyStyle::Vim,
        title: crate::text!("Vim keys"),
        detail: crate::text!("Modal editing, for people who use Vim"),
        words: "vim modal",
    },
];

/// 初めての起動で、自動で出すか。
///
/// 出すのは、起動の前に設定ファイルがなく、ふつうの起動のときだけ（ファイルを渡した起動でも出す）。差分ビューア
/// としての起動と、ほかの zz がセッションを持っているときは出さない
#[must_use]
pub const fn offers(config_existed: bool, launch: Launch) -> bool {
    match launch {
        Launch::Normal => !config_existed,
        Launch::DiffOnly | Launch::SessionHeld => false,
    }
}

/// 初めての起動で作る設定ファイルに、先に書く値
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seed {
    pub language: UiLanguage,
    pub keymap: KeyStyle,
}

impl Seed {
    /// 先に書く値（言語・キーの順）
    #[must_use]
    pub const fn choices(self) -> [SetupChoice; 2] {
        [
            SetupChoice::Language(self.language),
            SetupChoice::Keys(self.keymap),
        ]
    }

    /// 設定ファイルの文 `text`（書いたばかりのひな形）に、先に書く値を当てたテキストを返す
    #[must_use]
    pub fn written_into(self, text: &str) -> Edited {
        written_into(text, &self.choices())
    }
}

/// 初めての起動で先に書く値を、OS の言語（`ja-JP`・`ja_JP.UTF-8` など。取れなければ `None`）から決める。
///
/// 言語は、OS が日本語なら日本語、ほかは英語。キーは、OS の言語によらず「ふつうのキー」（何も選ばずに閉じた人が、
/// Normal モードで字を打てずに困らないように。設定ファイルに `keymap` の行がないときの既定は Vim のまま）
#[must_use]
pub fn seed(os_locale: Option<&str>) -> Seed {
    Seed {
        language: os_locale.map_or(UiLanguage::En, language_of_locale),
        keymap: KeyStyle::Plain,
    }
}

/// OS の言語の名前（BCP 47 の `ja-JP`、POSIX の `ja_JP.UTF-8`）の、頭の言語の部分から決める。
/// 大文字と小文字は区別しない。読めないものは英語（total function）
fn language_of_locale(locale: &str) -> UiLanguage {
    let language = locale
        .trim()
        .split(['-', '_', '.', '@'])
        .next()
        .unwrap_or_default();
    if language.eq_ignore_ascii_case("ja") {
        UiLanguage::Ja
    } else {
        UiLanguage::En
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::config::{AppConfig, TEMPLATE, UiConfig, parse};

    const FINISHED: &str = "Setup finished. To run it again: \"zz: setup\" in the command palette";
    const CLOSED: &str = "Setup closed. To run it again: \"zz: setup\" in the command palette";

    fn values(language: UiLanguage, keys: KeyStyle, theme: &str) -> SetupValues {
        SetupValues {
            language,
            keys,
            theme: UserText::new(theme.to_string()),
        }
    }

    fn started(origin: SetupOrigin) -> SetupEvent {
        SetupEvent::Started {
            origin,
            current: values(UiLanguage::En, KeyStyle::Plain, "zz"),
        }
    }

    fn theme(name: &str) -> SetupChoice {
        SetupChoice::Theme(UserText::new(name.to_string()))
    }

    fn ask(step: SetupStep, selected: SetupChoice) -> SetupEffect {
        SetupEffect::Ask {
            step,
            index: step.index(),
            of: 3,
            selected,
        }
    }

    fn notify(text: &'static str) -> SetupEffect {
        SetupEffect::Notify(Message::new(text))
    }

    /// 書き換えたテキスト（この書き方では書けない、となったら落ちる）
    fn writable(edited: Edited) -> String {
        match edited {
            Edited::Text(text) => text,
            Edited::Unwritable => panic!("設定ファイルに書けなかった"),
        }
    }

    /// Event を順に入れて、最後の Event に返ったもの
    fn last_effects(setup: &mut Setup, events: Vec<SetupEvent>) -> Vec<SetupEffect> {
        let mut last = Vec::new();
        for event in events {
            last = setup.handle(event);
        }
        last
    }

    #[test]
    fn starting_asks_the_language_first() {
        let mut setup = Setup::default();
        assert!(!setup.is_running());
        assert_eq!(
            setup.handle(started(SetupOrigin::FirstRun)),
            [ask(
                SetupStep::Language,
                SetupChoice::Language(UiLanguage::En)
            )]
        );
        assert!(setup.is_running());
        assert_eq!(setup.step(), Some(SetupStep::Language));
    }

    #[test]
    fn choosing_applies_and_asks_the_next_step() {
        let mut setup = Setup::default();
        setup.handle(started(SetupOrigin::FirstRun));
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja))),
            [
                SetupEffect::Apply(SetupChoice::Language(UiLanguage::Ja)),
                ask(SetupStep::Keys, SetupChoice::Keys(KeyStyle::Plain)),
            ]
        );
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Vim))),
            [
                SetupEffect::Apply(SetupChoice::Keys(KeyStyle::Vim)),
                ask(SetupStep::Theme, theme("zz")),
            ]
        );
        assert_eq!(setup.step(), Some(SetupStep::Theme));
    }

    /// 3 つを順に選ぶと、最後に 3 つとも聞いた順で書き、終えたと知らせる
    #[test]
    fn choosing_all_three_writes_them_in_order() {
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![
                started(SetupOrigin::FirstRun),
                SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)),
                SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Vim)),
                SetupEvent::Chose(theme("Ayu Dark")),
            ],
        );
        assert_eq!(
            effects,
            [
                SetupEffect::Apply(theme("Ayu Dark")),
                SetupEffect::Write(vec![
                    SetupChoice::Language(UiLanguage::Ja),
                    SetupChoice::Keys(KeyStyle::Vim),
                    theme("Ayu Dark"),
                ]),
                notify(FINISHED),
            ]
        );
        assert!(!setup.is_running());
        assert_eq!(setup.step(), None);
    }

    /// 1 つ目で閉じたら、何も書かず、知らせだけ
    #[test]
    fn dismissing_at_the_first_step_only_notifies() {
        for close in [SetupEvent::Dismissed, SetupEvent::Interrupted] {
            let mut setup = Setup::default();
            let effects = last_effects(&mut setup, vec![started(SetupOrigin::FirstRun), close]);
            assert_eq!(effects, [notify(CLOSED)]);
            assert!(!setup.is_running());
        }
    }

    /// 聞いている途中で zz が終わるときも、決めた分だけを 1 回で書く（知らせは出さない）
    #[test]
    fn exiting_midway_writes_what_was_chosen_without_notifying() {
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![
                started(SetupOrigin::FirstRun),
                SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)),
                SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Plain)),
                SetupEvent::Exited,
            ],
        );
        assert_eq!(
            effects,
            [SetupEffect::Write(vec![
                SetupChoice::Language(UiLanguage::Ja),
                SetupChoice::Keys(KeyStyle::Plain),
            ])]
        );
        assert!(!setup.is_running());
        // 1 つも決めていなければ、何も書かない
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![started(SetupOrigin::Command), SetupEvent::Exited],
        );
        assert_eq!(effects, []);
        // 終わったあとの「終わる」でも、もう 1 度書かない
        assert_eq!(setup.handle(SetupEvent::Exited), []);
    }

    /// 途中で閉じたら、選び終えた分だけを書く
    #[test]
    fn dismissing_midway_writes_what_was_chosen() {
        for close in [SetupEvent::Dismissed, SetupEvent::Interrupted] {
            let mut setup = Setup::default();
            let effects = last_effects(
                &mut setup,
                vec![
                    started(SetupOrigin::FirstRun),
                    SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)),
                    close.clone(),
                ],
            );
            assert_eq!(
                effects,
                [
                    SetupEffect::Write(vec![SetupChoice::Language(UiLanguage::Ja)]),
                    notify(CLOSED),
                ]
            );

            let mut setup = Setup::default();
            let effects = last_effects(
                &mut setup,
                vec![
                    started(SetupOrigin::FirstRun),
                    SetupEvent::Chose(SetupChoice::Language(UiLanguage::En)),
                    SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Plain)),
                    close,
                ],
            );
            assert_eq!(
                effects,
                [
                    SetupEffect::Write(vec![
                        SetupChoice::Language(UiLanguage::En),
                        SetupChoice::Keys(KeyStyle::Plain),
                    ]),
                    notify(CLOSED),
                ]
            );
        }
    }

    #[test]
    fn events_while_idle_do_nothing() {
        let mut setup = Setup::default();
        for event in [
            SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)),
            SetupEvent::Chose(theme("zz")),
            SetupEvent::Dismissed,
            SetupEvent::Interrupted,
            SetupEvent::Exited,
        ] {
            assert_eq!(setup.handle(event), []);
            assert!(!setup.is_running());
        }
    }

    /// 終わったあとに遅れて届いた「閉じた」では、もう 1 度書かない
    #[test]
    fn dismissing_after_the_end_does_nothing() {
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![
                started(SetupOrigin::Command),
                SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)),
                SetupEvent::Dismissed,
                SetupEvent::Dismissed,
            ],
        );
        assert_eq!(effects, []);
    }

    /// 今の段と違う種類の値では、当てず、段も進めない
    #[test]
    fn choice_of_another_step_is_ignored() {
        let mut setup = Setup::default();
        setup.handle(started(SetupOrigin::FirstRun));
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Vim))),
            []
        );
        assert_eq!(setup.handle(SetupEvent::Chose(theme("zz"))), []);
        assert_eq!(setup.step(), Some(SetupStep::Language));
        // 捨てた値は、閉じたときにも書かない
        assert_eq!(setup.handle(SetupEvent::Dismissed), [notify(CLOSED)]);
    }

    /// 開き直すと、どの段も今の値の行を選んだ状態で始まる
    #[test]
    fn reopening_preselects_the_current_values() {
        let mut setup = Setup::default();
        let current = values(UiLanguage::Ja, KeyStyle::Vim, "Ayu Mirage");
        assert_eq!(
            setup.handle(SetupEvent::Started {
                origin: SetupOrigin::Command,
                current,
            }),
            [ask(
                SetupStep::Language,
                SetupChoice::Language(UiLanguage::Ja)
            )]
        );
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja))),
            [
                SetupEffect::Apply(SetupChoice::Language(UiLanguage::Ja)),
                ask(SetupStep::Keys, SetupChoice::Keys(KeyStyle::Vim)),
            ]
        );
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Vim))),
            [
                SetupEffect::Apply(SetupChoice::Keys(KeyStyle::Vim)),
                ask(SetupStep::Theme, theme("Ayu Mirage")),
            ]
        );
    }

    /// 初めての起動では、設定の値が Vim でも「ふつうのキー」を選んでおく（先に書く値を書けなかったときも）
    #[test]
    fn first_run_preselects_standard_keys() {
        let mut setup = Setup::default();
        setup.handle(SetupEvent::Started {
            origin: SetupOrigin::FirstRun,
            current: values(UiLanguage::En, KeyStyle::Vim, "zz"),
        });
        let effects = setup.handle(SetupEvent::Chose(SetupChoice::Language(UiLanguage::En)));
        assert_eq!(
            effects.last(),
            Some(&ask(SetupStep::Keys, SetupChoice::Keys(KeyStyle::Plain)))
        );
    }

    /// 動いている間に始め直すと 1 つ目から。選び終えた分は、終わりに書く
    #[test]
    fn restarting_midway_keeps_what_was_chosen() {
        let mut setup = Setup::default();
        setup.handle(started(SetupOrigin::FirstRun));
        setup.handle(SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)));
        assert_eq!(
            setup.handle(SetupEvent::Started {
                origin: SetupOrigin::Command,
                current: values(UiLanguage::Ja, KeyStyle::Plain, "zz"),
            }),
            [ask(
                SetupStep::Language,
                SetupChoice::Language(UiLanguage::Ja)
            )]
        );
        assert_eq!(
            setup.handle(SetupEvent::Dismissed),
            [
                SetupEffect::Write(vec![SetupChoice::Language(UiLanguage::Ja)]),
                notify(CLOSED),
            ]
        );
    }

    /// 終わったあとに始めると、前の回に選んだ分は持ち越さない
    #[test]
    fn a_new_run_starts_empty() {
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![
                started(SetupOrigin::FirstRun),
                SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja)),
                SetupEvent::Dismissed,
                started(SetupOrigin::Command),
                SetupEvent::Dismissed,
            ],
        );
        assert_eq!(effects, [notify(CLOSED)]);
    }

    #[test]
    fn steps_are_numbered_in_asking_order() {
        assert_eq!(SetupStep::ALL.map(SetupStep::index), [1, 2, 3]);
        assert_eq!(
            SetupStep::ALL.map(SetupStep::next),
            [Some(SetupStep::Keys), Some(SetupStep::Theme), None]
        );
    }

    /// 行の並びと文（画面に出る文は、ここが正）
    #[test]
    fn rows_are_listed_with_their_texts() {
        assert_eq!(
            LANGUAGE_ROWS.map(|row| (row.language, row.title)),
            [(UiLanguage::En, "English"), (UiLanguage::Ja, "日本語")]
        );
        assert_eq!(
            KEYS_ROWS.map(|row| (row.keys, row.title, row.detail)),
            [
                (
                    KeyStyle::Plain,
                    "Standard keys",
                    "Type right away, like most editors"
                ),
                (
                    KeyStyle::Vim,
                    "Vim keys",
                    "Modal editing, for people who use Vim"
                ),
            ]
        );
        assert_eq!(LANGUAGE_HEADING, "Language / 言語");
    }

    /// 自動で出すのは、設定ファイルがなかった、ふつうの起動だけ
    #[test]
    fn offers_only_on_a_normal_launch_without_a_config_file() {
        let table = [
            (false, Launch::Normal, true),
            (false, Launch::DiffOnly, false),
            (false, Launch::SessionHeld, false),
            (true, Launch::Normal, false),
            (true, Launch::DiffOnly, false),
            (true, Launch::SessionHeld, false),
        ];
        for (config_existed, launch, expected) in table {
            assert_eq!(
                offers(config_existed, launch),
                expected,
                "{config_existed} {launch:?}"
            );
        }
    }

    #[test]
    fn seed_reads_japanese_from_the_os_locale() {
        let table = [
            (Some("ja"), UiLanguage::Ja),
            (Some("ja-JP"), UiLanguage::Ja),
            (Some("ja_JP"), UiLanguage::Ja),
            (Some("ja_JP.UTF-8"), UiLanguage::Ja),
            (Some("ja_JP.eucJP@cjk"), UiLanguage::Ja),
            (Some("ja.UTF-8"), UiLanguage::Ja),
            (Some("ja@x"), UiLanguage::Ja),
            (Some("JA"), UiLanguage::Ja),
            (Some("Ja-jp"), UiLanguage::Ja),
            (Some(" ja-JP\n"), UiLanguage::Ja),
            (Some("en-US"), UiLanguage::En),
            (Some("en_US.UTF-8"), UiLanguage::En),
            (Some("C"), UiLanguage::En),
            (Some("C.UTF-8"), UiLanguage::En),
            (Some("POSIX"), UiLanguage::En),
            (Some(""), UiLanguage::En),
            (Some("   "), UiLanguage::En),
            (None, UiLanguage::En),
            // `ja` で始まる別の語・言語の部分が `ja` でないもの
            (Some("jam"), UiLanguage::En),
            (Some("jav-ID"), UiLanguage::En),
            (Some("j"), UiLanguage::En),
            (Some("en-JA"), UiLanguage::En),
            (Some("-ja"), UiLanguage::En),
            (Some("_ja_JP"), UiLanguage::En),
            // 壊れた字・ASCII でない字
            (Some("ja\0JP"), UiLanguage::En),
            (Some("\u{fffd}\u{fffd}"), UiLanguage::En),
            (Some("ｊａ"), UiLanguage::En),
            (Some("日本語"), UiLanguage::En),
        ];
        for (locale, language) in table {
            assert_eq!(seed(locale).language, language, "{locale:?}");
        }
    }

    /// 初めての起動のキーは、OS の言語によらず「ふつうのキー」
    #[test]
    fn seed_starts_with_standard_keys() {
        for locale in [None, Some("ja-JP"), Some("en-US"), Some("")] {
            assert_eq!(seed(locale).keymap, KeyStyle::Plain, "{locale:?}");
        }
    }

    /// 選んだ値は、決まったキーに、設定ファイルで読める名前で書く
    #[test]
    fn choices_name_their_setting() {
        let table = [
            (
                SetupChoice::Language(UiLanguage::En),
                Some("ui"),
                "language",
                "en",
            ),
            (
                SetupChoice::Language(UiLanguage::Ja),
                Some("ui"),
                "language",
                "ja",
            ),
            (SetupChoice::Keys(KeyStyle::Vim), None, "keymap", "vim"),
            (SetupChoice::Keys(KeyStyle::Plain), None, "keymap", "plain"),
            (theme("Ayu Dark"), Some("theme"), "preset", "Ayu Dark"),
        ];
        for (choice, section, key, value) in table {
            assert_eq!(choice.key(), SettingKey { section, key }, "{choice:?}");
            assert_eq!(choice.value(), value, "{choice:?}");
        }
    }

    /// ひな形に先に書く値を当てると、その 2 つだけが既定と違い、行は増えない（足さずに置き換える）
    #[test]
    fn seed_changes_only_its_two_values_in_the_template() {
        let seed = Seed {
            language: UiLanguage::Ja,
            keymap: KeyStyle::Plain,
        };
        let text = writable(seed.written_into(TEMPLATE));
        assert_eq!(text.lines().count(), TEMPLATE.lines().count());
        let changed: Vec<(&str, &str)> = TEMPLATE
            .lines()
            .zip(text.lines())
            .filter(|(before, after)| before != after)
            .collect();
        assert_eq!(
            changed,
            [
                (
                    "keymap = \"vim\"                   # Keys: \"vim\" / \"plain\" (no Vim). Also switched by clicking the mode in the status bar",
                    "keymap = \"plain\"                 # Keys: \"vim\" / \"plain\" (no Vim). Also switched by clicking the mode in the status bar",
                ),
                (
                    "language = \"en\"                  # UI language (menus and messages): \"en\" / \"ja\"",
                    "language = \"ja\"                  # UI language (menus and messages): \"en\" / \"ja\"",
                ),
            ]
        );
        let outcome = parse(&text).unwrap();
        assert_eq!(outcome.warnings, []);
        let expected = AppConfig {
            keymap: KeyStyle::Plain,
            ui: UiConfig {
                language: UiLanguage::Ja,
            },
            ..AppConfig::default()
        };
        assert_eq!(outcome.config, expected);
    }

    /// OS が日本語でないときの先に書く値は、ひな形のキーの行だけを変える
    #[test]
    fn seed_for_english_changes_only_the_keymap() {
        let text = writable(seed(Some("en-US")).written_into(TEMPLATE));
        let outcome = parse(&text).unwrap();
        assert_eq!(outcome.warnings, []);
        let expected = AppConfig {
            keymap: KeyStyle::Plain,
            ..AppConfig::default()
        };
        assert_eq!(outcome.config, expected);
    }

    /// 3 つとも書いた設定を読むと、選んだ値になる（空の設定ファイルに書いても）
    #[test]
    fn written_choices_are_read_back() {
        let choices = [
            SetupChoice::Language(UiLanguage::Ja),
            SetupChoice::Keys(KeyStyle::Plain),
            theme("Ayu Dark"),
        ];
        for start in [
            TEMPLATE,
            "",
            "# only a comment\n",
            "[theme]\npreset = \"zz\"\n",
        ] {
            let text = writable(written_into(start, &choices));
            let outcome = parse(&text).unwrap();
            assert_eq!(outcome.warnings, [], "{start:?}");
            assert_eq!(outcome.config.ui.language, UiLanguage::Ja, "{start:?}");
            assert_eq!(outcome.config.keymap, KeyStyle::Plain, "{start:?}");
            assert_eq!(
                outcome.config.theme.preset.as_str(),
                "Ayu Dark",
                "{start:?}"
            );
        }
    }

    fn any_values() -> impl Strategy<Value = SetupValues> {
        (any_language(), any_keys(), "[a-zあ-う ]{0,6}").prop_map(|(language, keys, theme)| {
            SetupValues {
                language,
                keys,
                theme: UserText::new(theme),
            }
        })
    }

    fn any_language() -> impl Strategy<Value = UiLanguage> {
        prop_oneof![Just(UiLanguage::En), Just(UiLanguage::Ja)]
    }

    fn any_keys() -> impl Strategy<Value = KeyStyle> {
        prop_oneof![Just(KeyStyle::Vim), Just(KeyStyle::Plain)]
    }

    fn any_event() -> impl Strategy<Value = SetupEvent> {
        let origin = prop_oneof![Just(SetupOrigin::FirstRun), Just(SetupOrigin::Command)];
        prop_oneof![
            (origin, any_values())
                .prop_map(|(origin, current)| SetupEvent::Started { origin, current }),
            any_language().prop_map(|language| SetupEvent::Chose(SetupChoice::Language(language))),
            any_keys().prop_map(|keys| SetupEvent::Chose(SetupChoice::Keys(keys))),
            "[a-zあ-う ]{0,6}"
                .prop_map(|name| SetupEvent::Chose(SetupChoice::Theme(UserText::new(name)))),
            Just(SetupEvent::Dismissed),
            Just(SetupEvent::Interrupted),
            Just(SetupEvent::Exited),
        ]
    }

    proptest! {
        /// 勝手な Event の並びで panic せず、当てたものと書くものが食い違わない
        #[test]
        fn handle_keeps_applied_and_written_values_in_step(
            events in prop::collection::vec(any_event(), 0..40),
        ) {
            let mut setup = Setup::default();
            // 始めてから終わるまでに当てた値（段ごとの最後のもの。聞く順）
            let mut applied: [Option<SetupChoice>; 3] = [None, None, None];
            // 最後に聞いた段の番号（動いていなければ 0）
            let mut asked = 0;
            for event in events {
                let was_running = setup.is_running();
                let is_start = matches!(event, SetupEvent::Started { .. });
                let effects = setup.handle(event);
                if !was_running && !is_start {
                    prop_assert_eq!(&effects, &[]);
                }
                let mut wrote = false;
                for effect in &effects {
                    match effect {
                        SetupEffect::Ask { step, index, of, selected } => {
                            prop_assert_eq!(*index, step.index());
                            prop_assert_eq!(*of, 3);
                            prop_assert_eq!(selected.step(), *step);
                            // 始めたら 1 つ目、決めたら次の 1 つ
                            prop_assert_eq!(*index, if is_start { 1 } else { asked + 1 });
                            asked = *index;
                            prop_assert_eq!(setup.step(), Some(*step));
                        }
                        SetupEffect::Apply(choice) => {
                            applied[usize::from(choice.step().index()) - 1] = Some(choice.clone());
                        }
                        SetupEffect::Write(choices) => {
                            prop_assert!(!wrote, "1 度に 2 つ書いた");
                            wrote = true;
                            prop_assert!(!choices.is_empty());
                            let expected: Vec<SetupChoice> =
                                applied.iter().flatten().cloned().collect();
                            prop_assert_eq!(choices, &expected);
                        }
                        SetupEffect::Notify(_) => {
                            // 知らせは終わりにだけ、最後に出る
                            prop_assert!(!setup.is_running());
                            prop_assert_eq!(effects.last(), Some(effect));
                        }
                    }
                }
                if !setup.is_running() {
                    // 終わったのに書いていなければ、当てたものがなかった
                    if was_running && !wrote {
                        prop_assert!(applied.iter().all(Option::is_none));
                    }
                    applied = [None, None, None];
                    asked = 0;
                }
            }
        }

        /// OS の言語の名前が何であっても panic せず、日本語になるのは頭の言語の部分が `ja` のときだけ
        #[test]
        fn seed_is_total(locale in "\\PC{0,12}") {
            let language = seed(Some(&locale)).language;
            let head = locale.trim().to_ascii_lowercase();
            let japanese = head == "ja"
                || ["ja-", "ja_", "ja.", "ja@"].iter().any(|prefix| head.starts_with(prefix));
            prop_assert_eq!(language == UiLanguage::Ja, japanese);
        }
    }
}
