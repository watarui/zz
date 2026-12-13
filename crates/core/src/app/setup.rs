//! 初期設定（sans-IO）: 言語・キー・テーマの 3 つを、パレットで順に聞く。
//!
//! 初期設定をまだ済ませていない起動（状態ファイルに印がない）のときに自動で 1 度、あとはコマンドから始める。
//! 行を決めるたびにその値をその場で当て（[`SetupEffect::Apply`]）、状態ファイルへ書くのは終わったときの 1 回だけ
//! （[`SetupEffect::Write`]。途中の値だけが書かれた状態ファイルを作らない）。途中でやめても、選び終えた分を書き、
//! 済ませた印を付ける（次の起動では出さない）。ただし、利用者がやめたのではなく、ほかの事情でパレットが閉じた
//! ときは（[`SetupEvent::Interrupted`]）、選び終えた分だけを書き、印は付けない（次の起動でもう 1 度出す）。
//!
//! 自動で出したときは、設定ファイルに書いてあるキーを尋ねずに飛ばす（書いてあるキーが勝つので、選んでも効かない）。
//! コマンドで開き直したときは 3 つとも聞き、選んだ値が設定ファイルの値に負けたら、Shell が設定ファイルの値に
//! 当て直して知らせる（[`overridden`]・[`precedence_notice`]）。
//!
//! ここは進み（どの段か・何を選んだか）だけを持つ。パレットを開く・画面に当てる・書く・知らせるのは Shell。
//! 状態ファイル・起動の種類・OS の言語も読まない（Shell が値で渡す: [`offers`]・[`seed`]）。

use crate::cli::Launch;
use crate::config::{ConfigEnum, KeyStyle, SettingChoices};
use crate::i18n::{Message, UiLanguage};
use crate::user_text::UserText;

use super::state_file::SetupMark;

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

    /// この段のキーが `written`（設定ファイル）に書いてあるか
    const fn is_written_in(self, written: &SettingChoices) -> bool {
        match self {
            Self::Language => written.language.is_some(),
            Self::Keys => written.keymap.is_some(),
            Self::Theme => written.theme.is_some(),
        }
    }

    /// キーが `written`（設定ファイル）に書いてある段（聞く順。[`SetupEvent::Started`] に渡す。書いてある値は
    /// 渡さない: テーマの名前は利用者の文字なので、ログに出る出来事に入れない）
    #[must_use]
    pub fn written_in(written: &SettingChoices) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|step| step.is_written_in(written))
            .collect()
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

    /// この値のキー（設定ファイルと状態ファイルで同じ。ドットで節をつないだ名前）
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::Language(_) => "ui.language",
            Self::Keys(_) => "keymap",
            Self::Theme(_) => "theme.preset",
        }
    }

    /// ファイルに書く値（TOML の文字列の中身。テーマの名前は利用者の文字なので、ログには書かない）
    #[must_use]
    pub fn value(&self) -> &str {
        match self {
            Self::Language(language) => config_name(*language),
            Self::Keys(keys) => config_name(*keys),
            Self::Theme(name) => name.as_str(),
        }
    }

    /// `written`（設定ファイル）に、この値と違う値が書いてあれば、その値（そちらが勝つので、この値は効かない）
    fn overridden_by(&self, written: &SettingChoices) -> Option<Self> {
        match self {
            Self::Language(language) => written
                .language
                .filter(|value| value != language)
                .map(Self::Language),
            Self::Keys(keys) => written.keymap.filter(|value| value != keys).map(Self::Keys),
            Self::Theme(name) => written
                .theme
                .as_ref()
                .filter(|value| value.as_str() != name.as_str())
                .map(|value| Self::Theme(value.as_str().into())),
        }
    }
}

/// 選んだ値 `choices` のうち、設定ファイル（`written`）に違う値が書いてあって効かないものの、設定ファイルの値
/// （効く値。選んだ順）。Shell は、これを画面に当て直して、[`precedence_notice`] で知らせる
#[must_use]
pub fn overridden(written: &SettingChoices, choices: &[SetupChoice]) -> Vec<SetupChoice> {
    choices
        .iter()
        .filter_map(|choice| choice.overridden_by(written))
        .collect()
}

/// 設定ファイルの値が勝って効かなかったキー（[`overridden`] が返したもの）を知らせる文
/// （例: `theme.preset in the settings file takes precedence`）。なければ `None`
#[must_use]
pub fn precedence_notice(overridden: &[SetupChoice]) -> Option<Message> {
    let keys: Vec<&str> = overridden.iter().map(SetupChoice::key).collect();
    (!keys.is_empty())
        .then(|| crate::message!("{} in the settings file takes precedence", keys.join(", ")))
}

/// ファイルに書く名前（表にない値はない。あっても空の名前を返すだけにする）
fn config_name<E: ConfigEnum + PartialEq>(value: E) -> &'static str {
    E::CHOICES
        .iter()
        .find(|(_, choice)| *choice == value)
        .map_or("", |(name, _)| name)
}

/// 何で始めたか（ログと、最初に選んでおく行と、聞く段に効く）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupOrigin {
    /// 初めての起動で、自動で出した（設定ファイルに書いてあるキーは尋ねない）
    FirstRun,
    /// コマンドで開き直した（3 つとも聞く）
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
    /// 始める（動いている間に来たら、1 つ目からやり直す。選び終えた分は捨てない）。`written` は、設定ファイルに
    /// キーが書いてある段（[`SetupStep::written_in`]。自動で出したときは、その段を尋ねない）
    Started {
        origin: SetupOrigin,
        current: SetupValues,
        written: Vec<SetupStep>,
    },
    /// 今の段の行を決めた
    Chose(SetupChoice),
    /// 利用者が、何も選ばずに閉じた（Esc・外を押す）
    Dismissed,
    /// ほかの事情でパレットが閉じられた（タブが移った・ほかのパレットを開いた・ほかの zz から渡されたファイルの
    /// タブが開いた）。[`Self::Dismissed`] と同じく選び終えた分だけ書くが、済ませた印は付けない（利用者がやめた
    /// のではないので、次の起動でもう 1 度出す）
    Interrupted,
    /// 聞いている途中で zz が終わる・ウインドウが閉じる。選び終えた分は書くが、知らせる先はもうないので
    /// 知らせは出さない
    Exited,
}

/// Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupEffect {
    /// この段のパレットを開く。`index`／`of` は見出しの「何番目／いくつ中」（尋ねる段だけを数える）、
    /// `selected` は最初に選んでおく行の値
    Ask {
        step: SetupStep,
        index: u8,
        of: u8,
        selected: SetupChoice,
    },
    /// その場で画面に当てる（状態ファイルには、まだ書かない）
    Apply(SetupChoice),
    /// 終わり: 選んだ分（`choices`）をこの順に状態ファイルへ書く。`mark` が [`SetupMark::Done`] なら、初期設定を
    /// 済ませた印も付ける（1 つも選んでいなくても印を付けるので、いつも出す）。[`SetupMark::NotDone`] なら印は
    /// 変えない
    Write {
        choices: Vec<SetupChoice>,
        mark: SetupMark,
    },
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
    /// 尋ねる段（聞く順。自動で出したときは、設定ファイルに書いてある段を除く）
    asked: Vec<SetupStep>,
    /// 今の段が `asked` の何番目か（0 から）
    at: usize,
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

/// 尋ねる段（聞く順）: 自動で出したときは、設定ファイルにキーが書いてある段（`written`）を除く。コマンドでは 3 つとも
fn asked_steps(origin: SetupOrigin, written: &[SetupStep]) -> Vec<SetupStep> {
    SetupStep::ALL
        .into_iter()
        .filter(|step| match origin {
            SetupOrigin::FirstRun => !written.contains(step),
            SetupOrigin::Command => true,
        })
        .collect()
}

impl Run {
    /// 今の段（尋ねる段がなければ `None`）
    fn step(&self) -> Option<SetupStep> {
        self.asked.get(self.at).copied()
    }

    /// 今の段のパレットを開く依頼（尋ねる段が残っていなければ `None`）
    fn ask(&self) -> Option<SetupEffect> {
        let step = self.step()?;
        let selected = match step {
            SetupStep::Language => SetupChoice::Language(self.current.language),
            SetupStep::Keys => SetupChoice::Keys(match self.origin {
                // 初めての起動では、設定に何が書いてあっても「ふつうのキー」を選んでおく
                SetupOrigin::FirstRun => self.chosen.keys.unwrap_or(KeyStyle::Plain),
                SetupOrigin::Command => self.current.keys,
            }),
            SetupStep::Theme => SetupChoice::Theme(self.current.theme.clone()),
        };
        Some(SetupEffect::Ask {
            step,
            index: count(self.at + 1),
            of: count(self.asked.len()),
            selected,
        })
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

/// 段の数（3 より多くはならない）
fn count(steps: usize) -> u8 {
    u8::try_from(steps).unwrap_or(u8::MAX)
}

/// 最後まで選んだ知らせ
fn finished_notice() -> Message {
    Message::new("Setup finished. To run it again: \"zz: setup\" in the command palette")
}

/// 途中で閉じた知らせ
fn closed_notice() -> Message {
    Message::new("Setup closed. To run it again: \"zz: setup\" in the command palette")
}

/// 終わりの依頼: 選んだ分を書き、`mark` が [`SetupMark::Done`] なら印を付けて（1 つも選んでいなくても）、知らせる
fn finish(chosen: Chosen, mark: SetupMark, notice: Message) -> Vec<SetupEffect> {
    vec![
        SetupEffect::Write {
            choices: chosen.into_choices(),
            mark,
        },
        SetupEffect::Notify(notice),
    ]
}

impl Setup {
    /// 起きたことを受けて、Shell にしてほしいことを返す。動いていないときの「決めた」「閉じた」と、今の段と
    /// 違う種類の「決めた」には何も返さない（total function）
    pub fn handle(&mut self, event: SetupEvent) -> Vec<SetupEffect> {
        match event {
            SetupEvent::Started {
                origin,
                current,
                written,
            } => {
                // やり直しでも、選び終えた分は当たっているので、終わりに書くものとして持ち越す
                let chosen = self.run.take().map_or_default(|run| run.chosen);
                let run = Run {
                    asked: asked_steps(origin, &written),
                    at: 0,
                    origin,
                    current,
                    chosen,
                };
                match run.ask() {
                    Some(ask) => {
                        self.run = Some(run);
                        vec![ask]
                    }
                    // 尋ねる段がない（3 つとも設定ファイルに書いてある）: すぐ終える
                    None => finish(run.chosen, SetupMark::Done, finished_notice()),
                }
            }
            SetupEvent::Chose(choice) => {
                let Some(run) = self
                    .run
                    .as_mut()
                    .filter(|run| run.step() == Some(choice.step()))
                else {
                    return Vec::new();
                };
                run.remember(&choice);
                run.at += 1;
                let mut effects = vec![SetupEffect::Apply(choice)];
                match run.ask() {
                    Some(ask) => effects.push(ask),
                    None => {
                        if let Some(run) = self.run.take() {
                            effects.extend(finish(run.chosen, SetupMark::Done, finished_notice()));
                        }
                    }
                }
                effects
            }
            SetupEvent::Dismissed => match self.run.take() {
                Some(run) => finish(run.chosen, SetupMark::Done, closed_notice()),
                None => Vec::new(),
            },
            // 利用者がやめたのではないので、印は付けない（次の起動でもう 1 度出す）
            SetupEvent::Interrupted => match self.run.take() {
                Some(run) => finish(run.chosen, SetupMark::NotDone, closed_notice()),
                None => Vec::new(),
            },
            // 終わるときは、決めた分を書いて印を付けるだけ（知らせる先がもうない）
            SetupEvent::Exited => match self.run.take() {
                Some(run) => vec![SetupEffect::Write {
                    choices: run.chosen.into_choices(),
                    mark: SetupMark::Done,
                }],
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
        self.run.as_ref().and_then(Run::step)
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

/// 起動のときに、自動で出すか。
///
/// 出すのは、初期設定をまだ済ませておらず（状態ファイルに印がない）、設定ファイルに 3 つのキーが書きそろって
/// おらず、セッションを持つふつうの起動のときだけ（ファイルを渡した起動でも出す）。差分ビューアとしての起動と、
/// ほかの zz がセッションを持っているときは出さない（印も付けないので、セッションを持つ zz として起動したときに
/// 出る。同時に起動しても、セッションを持つのは 1 つだけなので 2 つ出ない）
#[must_use]
pub const fn offers(mark: SetupMark, written: &SettingChoices, launch: Launch) -> bool {
    match (mark, launch) {
        (SetupMark::NotDone, Launch::Normal) => !written.is_complete(),
        (SetupMark::Done, _) | (_, Launch::DiffOnly | Launch::SessionHeld) => false,
    }
}

/// 初めての起動の、状態ファイルの最初の値
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seed {
    pub language: UiLanguage,
    pub keymap: KeyStyle,
}

/// 初めての起動の最初の値を、OS の言語（`ja-JP`・`ja_JP.UTF-8` など。取れなければ `None`）から決める。
///
/// 言語は、OS が日本語なら日本語、ほかは英語。キーは、OS の言語によらず「ふつうのキー」（何も選ばずに閉じた人が、
/// Normal モードで字を打てずに困らないように。設定ファイルにも状態ファイルにもキーがないときの既定は Vim のまま）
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
    use crate::config::NonBlank;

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
            written: Vec::new(),
        }
    }

    fn theme(name: &str) -> SetupChoice {
        SetupChoice::Theme(UserText::new(name.to_string()))
    }

    /// 3 つとも尋ねるときの、段 `step` を開く依頼
    fn ask(step: SetupStep, selected: SetupChoice) -> SetupEffect {
        let index = SetupStep::ALL
            .iter()
            .position(|each| *each == step)
            .unwrap()
            + 1;
        SetupEffect::Ask {
            step,
            index: u8::try_from(index).unwrap(),
            of: 3,
            selected,
        }
    }

    /// 選んだ分を書き、済ませた印を付ける依頼
    fn written_and_done(choices: Vec<SetupChoice>) -> SetupEffect {
        SetupEffect::Write {
            choices,
            mark: SetupMark::Done,
        }
    }

    /// 選んだ分を書き、済ませた印は付けない依頼
    fn written_not_done(choices: Vec<SetupChoice>) -> SetupEffect {
        SetupEffect::Write {
            choices,
            mark: SetupMark::NotDone,
        }
    }

    fn notify(text: &'static str) -> SetupEffect {
        SetupEffect::Notify(Message::new(text))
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
                written_and_done(vec![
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

    /// 1 つ目で閉じたら、値は書かず、済ませた印だけを付けて（空の書く依頼）知らせる
    #[test]
    fn dismissing_at_the_first_step_writes_only_the_mark() {
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![started(SetupOrigin::FirstRun), SetupEvent::Dismissed],
        );
        assert_eq!(effects, [written_and_done(vec![]), notify(CLOSED)]);
        assert!(!setup.is_running());
    }

    /// 1 つ目でほかの事情でパレットが閉じたら、値も済ませた印も書かずに（空の書く依頼）知らせる（次の起動でもう
    /// 1 度出す）
    #[test]
    fn interrupting_at_the_first_step_leaves_the_mark_unwritten() {
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![started(SetupOrigin::FirstRun), SetupEvent::Interrupted],
        );
        assert_eq!(effects, [written_not_done(vec![]), notify(CLOSED)]);
        assert!(!setup.is_running());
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
            [written_and_done(vec![
                SetupChoice::Language(UiLanguage::Ja),
                SetupChoice::Keys(KeyStyle::Plain),
            ])]
        );
        assert!(!setup.is_running());
        // 1 つも決めていなくても、済ませた印は付ける（空の書く依頼）
        let mut setup = Setup::default();
        let effects = last_effects(
            &mut setup,
            vec![started(SetupOrigin::FirstRun), SetupEvent::Exited],
        );
        assert_eq!(effects, [written_and_done(vec![])]);
        // 終わったあとの「終わる」でも、もう 1 度書かない
        assert_eq!(setup.handle(SetupEvent::Exited), []);
    }

    /// 途中で閉じたら、選び終えた分だけを書く。Esc などで閉じたら済ませた印を付け、ほかの事情で閉じたら付けない
    #[test]
    fn dismissing_midway_writes_what_was_chosen() {
        for (close, written) in [
            (
                SetupEvent::Dismissed,
                written_and_done as fn(Vec<SetupChoice>) -> SetupEffect,
            ),
            (SetupEvent::Interrupted, written_not_done),
        ] {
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
                    written(vec![SetupChoice::Language(UiLanguage::Ja)]),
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
                    written(vec![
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
        assert_eq!(
            setup.handle(SetupEvent::Dismissed),
            [written_and_done(vec![]), notify(CLOSED)]
        );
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
                written: Vec::new(),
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
            written: Vec::new(),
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
                written: Vec::new(),
            }),
            [ask(
                SetupStep::Language,
                SetupChoice::Language(UiLanguage::Ja)
            )]
        );
        assert_eq!(
            setup.handle(SetupEvent::Dismissed),
            [
                written_and_done(vec![SetupChoice::Language(UiLanguage::Ja)]),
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
        assert_eq!(effects, [written_and_done(vec![]), notify(CLOSED)]);
    }

    /// 設定ファイルに書いてあるキー
    fn written(keymap: bool, theme: bool) -> SettingChoices {
        SettingChoices {
            language: None,
            keymap: keymap.then_some(KeyStyle::Vim),
            theme: theme.then(|| NonBlank::from_static("zz")),
        }
    }

    /// 自動で出したときは、設定ファイルに書いてあるキーの段を尋ねずに飛ばし、見出しの数も尋ねる段だけで数える
    #[test]
    fn the_first_run_skips_the_steps_written_in_the_settings_file() {
        let mut setup = Setup::default();
        let current = values(UiLanguage::En, KeyStyle::Vim, "zz");
        assert_eq!(
            setup.handle(SetupEvent::Started {
                origin: SetupOrigin::FirstRun,
                current,
                written: SetupStep::written_in(&written(true, false)),
            }),
            [SetupEffect::Ask {
                step: SetupStep::Language,
                index: 1,
                of: 2,
                selected: SetupChoice::Language(UiLanguage::En),
            }]
        );
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Language(UiLanguage::Ja))),
            [
                SetupEffect::Apply(SetupChoice::Language(UiLanguage::Ja)),
                SetupEffect::Ask {
                    step: SetupStep::Theme,
                    index: 2,
                    of: 2,
                    selected: theme("zz"),
                },
            ]
        );
        // 飛ばした段の値は受けない
        assert_eq!(
            setup.handle(SetupEvent::Chose(SetupChoice::Keys(KeyStyle::Plain))),
            []
        );
        assert_eq!(
            last_effects(&mut setup, vec![SetupEvent::Chose(theme("Ayu Dark"))]),
            [
                SetupEffect::Apply(theme("Ayu Dark")),
                written_and_done(vec![
                    SetupChoice::Language(UiLanguage::Ja),
                    theme("Ayu Dark")
                ]),
                notify(FINISHED),
            ]
        );
    }

    /// コマンドで開き直したときは、設定ファイルに書いてあっても 3 つとも聞く
    #[test]
    fn the_command_asks_all_three_even_when_written() {
        let mut setup = Setup::default();
        assert_eq!(
            setup.handle(SetupEvent::Started {
                origin: SetupOrigin::Command,
                current: values(UiLanguage::En, KeyStyle::Vim, "zz"),
                written: SetupStep::ALL.to_vec(),
            }),
            [ask(
                SetupStep::Language,
                SetupChoice::Language(UiLanguage::En)
            )]
        );
    }

    /// 3 つとも設定ファイルに書いてあって尋ねる段がなければ、すぐ終える（印を付けて、終えたと知らせる）
    #[test]
    fn a_first_run_with_nothing_to_ask_finishes_at_once() {
        let mut setup = Setup::default();
        assert_eq!(
            setup.handle(SetupEvent::Started {
                origin: SetupOrigin::FirstRun,
                current: values(UiLanguage::En, KeyStyle::Vim, "zz"),
                written: SetupStep::ALL.to_vec(),
            }),
            [written_and_done(vec![]), notify(FINISHED)]
        );
        assert!(!setup.is_running());
    }

    /// 選んだ値が設定ファイルの値に負けて効かないときだけ、設定ファイルの値を返し、そのキーを知らせる
    /// （同じ値なら効いているので言わない）
    #[test]
    fn values_written_differently_in_the_settings_file_win_and_are_named() {
        let file = SettingChoices {
            language: Some(UiLanguage::En),
            ..written(true, true)
        };
        let lost = overridden(&file, &[theme("Ayu Dark")]);
        assert_eq!(lost, [theme("zz")]);
        assert_eq!(
            precedence_notice(&lost),
            Some(crate::message!(
                "{} in the settings file takes precedence",
                "theme.preset"
            ))
        );
        let lost = overridden(
            &file,
            &[
                SetupChoice::Language(UiLanguage::Ja),
                SetupChoice::Keys(KeyStyle::Plain),
                theme("zz"),
            ],
        );
        assert_eq!(
            lost,
            [
                SetupChoice::Language(UiLanguage::En),
                SetupChoice::Keys(KeyStyle::Vim)
            ]
        );
        assert_eq!(
            precedence_notice(&lost),
            Some(crate::message!(
                "{} in the settings file takes precedence",
                "ui.language, keymap"
            ))
        );
        // 同じ値・書いていないキーは言わない
        assert_eq!(
            overridden(&file, &[SetupChoice::Keys(KeyStyle::Vim), theme("zz")]),
            []
        );
        assert_eq!(
            overridden(&SettingChoices::default(), &[theme("Ayu Dark")]),
            []
        );
        assert_eq!(precedence_notice(&[]), None);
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

    /// 自動で出すのは、印がなく、設定ファイルに 3 つ書きそろっていない、セッションを持つふつうの起動だけ
    #[test]
    fn offers_only_on_a_normal_launch_before_the_setup_is_done() {
        let all = SettingChoices {
            language: Some(UiLanguage::En),
            ..written(true, true)
        };
        let table = [
            (
                SetupMark::NotDone,
                SettingChoices::default(),
                Launch::Normal,
                true,
            ),
            (
                SetupMark::NotDone,
                written(true, true),
                Launch::Normal,
                true,
            ),
            (SetupMark::NotDone, all.clone(), Launch::Normal, false),
            (
                SetupMark::NotDone,
                SettingChoices::default(),
                Launch::DiffOnly,
                false,
            ),
            (
                SetupMark::NotDone,
                SettingChoices::default(),
                Launch::SessionHeld,
                false,
            ),
            (
                SetupMark::Done,
                SettingChoices::default(),
                Launch::Normal,
                false,
            ),
            (
                SetupMark::Done,
                SettingChoices::default(),
                Launch::DiffOnly,
                false,
            ),
            (
                SetupMark::Done,
                SettingChoices::default(),
                Launch::SessionHeld,
                false,
            ),
            (SetupMark::Done, all, Launch::Normal, false),
        ];
        for (mark, written, launch, expected) in table {
            assert_eq!(
                offers(mark, &written, launch),
                expected,
                "{mark:?} {written:?} {launch:?}"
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

    /// 設定ファイルにキーが書いてある段を、聞く順に返す
    #[test]
    fn steps_written_in_the_settings_file_are_listed_in_asking_order() {
        assert_eq!(SetupStep::written_in(&SettingChoices::default()), []);
        assert_eq!(
            SetupStep::written_in(&written(true, true)),
            [SetupStep::Keys, SetupStep::Theme]
        );
        assert_eq!(
            SetupStep::written_in(&SettingChoices {
                language: Some(UiLanguage::Ja),
                ..written(false, true)
            }),
            [SetupStep::Language, SetupStep::Theme]
        );
    }

    /// 選んだ値は、決まったキーに、設定ファイルで読める名前で書く
    #[test]
    fn choices_name_their_setting() {
        let table = [
            (SetupChoice::Language(UiLanguage::En), "ui.language", "en"),
            (SetupChoice::Language(UiLanguage::Ja), "ui.language", "ja"),
            (SetupChoice::Keys(KeyStyle::Vim), "keymap", "vim"),
            (SetupChoice::Keys(KeyStyle::Plain), "keymap", "plain"),
            (theme("Ayu Dark"), "theme.preset", "Ayu Dark"),
        ];
        for (choice, key, value) in table {
            assert_eq!(choice.key(), key, "{choice:?}");
            assert_eq!(choice.value(), value, "{choice:?}");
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

    fn any_written() -> impl Strategy<Value = Vec<SetupStep>> {
        (any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(language, keymap, theme)| {
            SetupStep::written_in(&SettingChoices {
                language: language.then_some(UiLanguage::En),
                ..written(keymap, theme)
            })
        })
    }

    fn any_event() -> impl Strategy<Value = SetupEvent> {
        let origin = prop_oneof![Just(SetupOrigin::FirstRun), Just(SetupOrigin::Command)];
        prop_oneof![
            (origin, any_values(), any_written()).prop_map(|(origin, current, written)| {
                SetupEvent::Started {
                    origin,
                    current,
                    written,
                }
            }),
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
            // 最後に聞いた段の番号（動いていなければ 0）と、いくつ中か
            let mut asked = 0;
            let mut of_asked = 0;
            for event in events {
                let was_running = setup.is_running();
                let is_start = matches!(event, SetupEvent::Started { .. });
                // ほかの事情で閉じたときだけ、済ませた印を付けない
                let mark = if event == SetupEvent::Interrupted {
                    SetupMark::NotDone
                } else {
                    SetupMark::Done
                };
                let effects = setup.handle(event);
                if !was_running && !is_start {
                    prop_assert_eq!(&effects, &[]);
                }
                let mut wrote = false;
                for effect in &effects {
                    match effect {
                        SetupEffect::Ask { step, index, of, selected } => {
                            prop_assert!(*of >= 1 && *of <= 3);
                            prop_assert!(*index <= *of);
                            prop_assert_eq!(selected.step(), *step);
                            // 始めたら 1 つ目、決めたら次の 1 つ（いくつ中かは、始めてから変わらない）
                            prop_assert_eq!(*index, if is_start { 1 } else { asked + 1 });
                            if !is_start {
                                prop_assert_eq!(*of, of_asked);
                            }
                            asked = *index;
                            of_asked = *of;
                            prop_assert_eq!(setup.step(), Some(*step));
                        }
                        SetupEffect::Apply(choice) => {
                            let slot = SetupStep::ALL
                                .iter()
                                .position(|step| *step == choice.step())
                                .unwrap_or_default();
                            applied[slot] = Some(choice.clone());
                        }
                        SetupEffect::Write { choices, mark: written_mark } => {
                            prop_assert!(!wrote, "1 度に 2 つ書いた");
                            wrote = true;
                            prop_assert_eq!(*written_mark, mark);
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
                    // 終わったら（尋ねる段がなくてすぐ終えたときも）、いつも書く（ほかの事情で閉じたときのほかは、
                    // 済ませた印を付ける）
                    if was_running || is_start {
                        prop_assert!(wrote, "終わったのに書いていない");
                    }
                    applied = [None, None, None];
                    asked = 0;
                    of_asked = 0;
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
