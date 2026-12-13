//! 状態ファイル（`state.toml`）の中身: 初期設定を済ませたかの印と、アプリの中で選んだ言語・キー・テーマ。
//!
//! zz は設定ファイル（`config.toml`）を書き換えない。初期設定・テーマの選択で選んだ値は、この状態ファイルに
//! 保存する。キーの名前は設定ファイルと同じ（`ui.language`・`keymap`・`theme.preset`）。効く値は、設定ファイルに
//! 書いてあるものが勝ち、書いていないものだけこのファイルの値になる（[`SettingChoices::or`]）。
//!
//! 読む・書く形は [`StateFile::parse`]・[`StateFile::to_toml`]（`parse(to_toml(x)) == x`）。ファイルの置き場と
//! 読み書きは Shell（`state_store`）。

use toml::{Table, Value};

use super::setup::{Seed, SetupChoice};
use crate::config::{ConfigEnum, NonBlank, SettingChoices};

/// ファイルの頭に書くコメント
const HEADER: &str = "# zz state: the language, keys and theme chosen in the app (setup, theme selection). zz rewrites this file.\n\
# To fix a value, write it in config.toml instead: a key written there wins over this file.\n";

/// 初期設定を済ませた印のキーと値
const SETUP: &str = "setup";
const DONE: &str = "done";

/// 初期設定を済ませたか（済ませていなければ、セッションを持つ zz が、起動のときに自動で出す）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetupMark {
    /// まだ（初めての起動か、ほかの zz がセッションを持っていて出さなかったか、聞いている途中でほかの事情で
    /// パレットが閉じた）
    #[default]
    NotDone,
    /// 済ませた（最後まで選んだ・Esc などで途中でやめた・聞いている途中で終わった。どれも次の起動では出さない）
    Done,
}

/// 状態ファイルの中身（ない・読めないときは [`Default`]: 印なし・値なし）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateFile {
    pub setup: SetupMark,
    /// アプリの中で選んだ値（設定ファイルに書いてあるキーは、そちらが勝つ）
    pub choices: SettingChoices,
}

/// 状態ファイルを読めなかったわけ（ログに書く。値は引かない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFileProblem {
    /// TOML として読めない。`line` は 1 始まり（分からなければ 0）
    Syntax { line: usize },
}

impl StateFile {
    /// ファイルの中身を読む。知らないキーと読めない値は読み飛ばす（その値は選んでいないのと同じ）。
    ///
    /// # Errors
    ///
    /// TOML として読めなければ [`StateFileProblem::Syntax`]
    pub fn parse(text: &str) -> Result<Self, StateFileProblem> {
        let root: Table = text.parse().map_err(|error: toml::de::Error| {
            let line = error.span().map_or(0, |span| {
                text.get(..span.start).unwrap_or(text).matches('\n').count() + 1
            });
            StateFileProblem::Syntax { line }
        })?;
        let setup = match root.get(SETUP).and_then(Value::as_str) {
            Some(DONE) => SetupMark::Done,
            _ => SetupMark::NotDone,
        };
        Ok(Self {
            setup,
            choices: SettingChoices::read(&root),
        })
    }

    /// ファイルに書く中身: 頭のコメント、印（済ませたときだけ）、キー、`[ui]` の言語、`[theme]` のテーマ
    /// （書いていない値と、空になる節は書かない）
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out = String::from(HEADER);
        if self.setup == SetupMark::Done {
            push_line(&mut out, SETUP, DONE);
        }
        if let Some(keymap) = self.choices.keymap {
            push_line(&mut out, "keymap", config_name(keymap));
        }
        if let Some(language) = self.choices.language {
            out.push_str("\n[ui]\n");
            push_line(&mut out, "language", config_name(language));
        }
        if let Some(theme) = &self.choices.theme {
            out.push_str("\n[theme]\n");
            push_line(&mut out, "preset", theme.as_str());
        }
        out
    }

    /// 選んだ値を入れる（テーマの選択。前の値に上書きする。空のテーマの名前は入れない）
    #[must_use]
    pub fn with_choices(mut self, choices: &[SetupChoice]) -> Self {
        for choice in choices {
            match choice {
                SetupChoice::Language(language) => self.choices.language = Some(*language),
                SetupChoice::Keys(keys) => self.choices.keymap = Some(*keys),
                SetupChoice::Theme(name) => {
                    if let Some(name) = NonBlank::parse(name.as_str()) {
                        self.choices.theme = Some(name);
                    }
                }
            }
        }
        self
    }

    /// 初期設定を終えた: 選んだ値を入れて、済ませた印を付ける（1 つも選んでいなくても印は付ける）
    #[must_use]
    pub fn finished_setup(self, choices: &[SetupChoice]) -> Self {
        Self {
            setup: SetupMark::Done,
            ..self.with_choices(choices)
        }
    }

    /// 初めての起動の最初の値（[`Seed`]）を、まだ選んでいない言語・キーにだけ入れる。設定ファイルに書いてある
    /// キー（`written`）には入れない（そちらが勝つので、入れても効かず、あとで設定ファイルから消したときに、
    /// 選んでいない値が効いてしまう）
    #[must_use]
    pub fn seeded(mut self, seed: Seed, written: &SettingChoices) -> Self {
        if written.language.is_none() {
            self.choices.language.get_or_insert(seed.language);
        }
        if written.keymap.is_none() {
            self.choices.keymap.get_or_insert(seed.keymap);
        }
        self
    }
}

/// `key = "value"` の 1 行（値は TOML の文字列にする）
fn push_line(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&Value::String(value.to_string()).to_string());
    out.push('\n');
}

/// ファイルに書く名前（表にない値はない。あっても空の名前を返すだけにする）
fn config_name<E: ConfigEnum + PartialEq>(value: E) -> &'static str {
    E::CHOICES
        .iter()
        .find(|(_, choice)| *choice == value)
        .map_or("", |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::config::KeyStyle;
    use crate::i18n::UiLanguage;
    use crate::user_text::UserText;

    fn theme(name: &str) -> SetupChoice {
        SetupChoice::Theme(UserText::new(name.to_string()))
    }

    fn full() -> StateFile {
        StateFile {
            setup: SetupMark::Done,
            choices: SettingChoices {
                language: Some(UiLanguage::Ja),
                keymap: Some(KeyStyle::Plain),
                theme: NonBlank::parse("Ayu Dark"),
            },
        }
    }

    #[test]
    fn writes_the_mark_and_the_choices_under_the_keys_of_the_settings_file() {
        assert_eq!(
            full().to_toml(),
            format!(
                "{HEADER}setup = \"done\"\nkeymap = \"plain\"\n\n[ui]\nlanguage = \"ja\"\n\n[theme]\npreset = \"Ayu Dark\"\n"
            )
        );
        // 何もなければ頭のコメントだけ
        assert_eq!(StateFile::default().to_toml(), HEADER);
        assert_eq!(StateFile::parse(HEADER), Ok(StateFile::default()));
    }

    #[test]
    fn reads_back_what_it_wrote() {
        for state in [
            full(),
            StateFile::default(),
            StateFile {
                setup: SetupMark::NotDone,
                ..full()
            },
            StateFile::default().with_choices(&[theme("my \"quoted\" theme \\ ")]),
        ] {
            assert_eq!(StateFile::parse(&state.to_toml()), Ok(state.clone()));
        }
    }

    /// 印は `setup = "done"` のときだけ。知らないキーと読めない値は読み飛ばす
    #[test]
    fn unknown_keys_and_values_that_cannot_be_read_are_skipped() {
        let state = StateFile::parse(
            "setup = \"maybe\"\nkeymap = \"emacs\"\nfuture = 1\n[ui]\nlanguage = \"ja\"\n",
        )
        .unwrap();
        assert_eq!(state.setup, SetupMark::NotDone);
        assert_eq!(
            state.choices,
            SettingChoices {
                language: Some(UiLanguage::Ja),
                ..SettingChoices::default()
            }
        );
        assert_eq!(
            StateFile::parse("setup = true\n").unwrap().setup,
            SetupMark::NotDone
        );
    }

    #[test]
    fn a_text_that_is_not_toml_is_a_problem_with_its_line() {
        assert_eq!(
            StateFile::parse("setup = \"done\"\nkeymap = = \n"),
            Err(StateFileProblem::Syntax { line: 2 })
        );
    }

    /// 選んだ値は前の値に上書きする。初期設定を終えると、1 つも選んでいなくても印が付く
    #[test]
    fn choices_replace_the_old_values_and_finishing_marks_the_setup() {
        let state = full().with_choices(&[SetupChoice::Keys(KeyStyle::Vim), theme("One Light")]);
        assert_eq!(state.choices.keymap, Some(KeyStyle::Vim));
        assert_eq!(state.choices.theme, NonBlank::parse("One Light"));
        assert_eq!(state.choices.language, Some(UiLanguage::Ja));
        // 空のテーマの名前は入れない
        assert_eq!(
            full().with_choices(&[theme("  ")]).choices.theme,
            NonBlank::parse("Ayu Dark")
        );
        let finished = StateFile::default().finished_setup(&[]);
        assert_eq!(finished.setup, SetupMark::Done);
        assert_eq!(finished.choices, SettingChoices::default());
        // テーマの選択では印を変えない
        assert_eq!(
            StateFile::default().with_choices(&[theme("zz")]).setup,
            SetupMark::NotDone
        );
    }

    /// 最初の値は、まだ選んでいない値と、設定ファイルに書いていないキーにだけ入れる
    #[test]
    fn the_seed_fills_only_what_is_not_chosen_or_written() {
        let seed = Seed {
            language: UiLanguage::Ja,
            keymap: KeyStyle::Plain,
        };
        let seeded = StateFile::default().seeded(seed, &SettingChoices::default());
        assert_eq!(seeded.choices.language, Some(UiLanguage::Ja));
        assert_eq!(seeded.choices.keymap, Some(KeyStyle::Plain));
        assert_eq!(seeded.setup, SetupMark::NotDone);
        // 選んであれば、そのまま
        let chosen = StateFile::default()
            .with_choices(&[SetupChoice::Keys(KeyStyle::Vim)])
            .seeded(seed, &SettingChoices::default());
        assert_eq!(chosen.choices.keymap, Some(KeyStyle::Vim));
        assert_eq!(chosen.choices.language, Some(UiLanguage::Ja));
        // 設定ファイルに書いてあるキーには入れない
        let written = SettingChoices {
            keymap: Some(KeyStyle::Vim),
            ..SettingChoices::default()
        };
        let skipped = StateFile::default().seeded(seed, &written);
        assert_eq!(skipped.choices.keymap, None);
        assert_eq!(skipped.choices.language, Some(UiLanguage::Ja));
    }

    proptest! {
        /// どんな文字でも panic せず、読めたものは書いて読み直しても同じ
        #[test]
        fn parse_is_total_and_round_trips(text in "\\PC{0,40}") {
            if let Ok(state) = StateFile::parse(&text) {
                prop_assert_eq!(StateFile::parse(&state.to_toml()), Ok(state));
            }
        }

        /// どんなテーマの名前でも、書いて読み直せる
        #[test]
        fn any_theme_name_round_trips(name in "\\PC{1,20}") {
            let state = StateFile::default().with_choices(&[theme(&name)]);
            prop_assert_eq!(StateFile::parse(&state.to_toml()), Ok(state));
        }
    }
}
