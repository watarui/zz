//! アプリの中でも選べる 3 つの設定（言語・キー・テーマ）の値を、書いてあるものだけ持つ形。
//!
//! 設定ファイル（`config.toml`）に書いてある分（[`super::ParseOutcome::written`]）と、状態ファイルに保存した分
//! （初期設定・テーマの選択で選んだ値）の、どちらもこの形で持つ。効く値は、設定ファイルに書いてあるものを勝たせて
//! 重ねる（[`SettingChoices::or`] → [`SettingChoices::apply_to`]）。zz は設定ファイルを書き換えないので、手で
//! 書いた値をアプリで選んだ値が上書きしないよう、設定ファイルの側を勝たせる

use toml::{Table, Value};

use super::parser::{choice, non_blank};
use super::{AppConfig, KeyStyle, NonBlank};
use crate::i18n::UiLanguage;

/// 言語（`ui.language`）・キー（`keymap`）・テーマ（`theme.preset`）のうち、書いてあるもの（`None` は書いていない）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingChoices {
    pub language: Option<UiLanguage>,
    pub keymap: Option<KeyStyle>,
    pub theme: Option<NonBlank>,
}

impl SettingChoices {
    /// TOML の表から読む。ない値と、読めない値（知らない名前・空の名前・文字列でない）は `None`（total function。
    /// 読めない値の知らせは、設定ファイルなら [`super::parse`] の警告が出す）
    #[must_use]
    pub fn read(root: &Table) -> Self {
        let section = |name: &str| root.get(name).and_then(Value::as_table);
        Self {
            language: section("ui")
                .and_then(|ui| ui.get("language"))
                .and_then(|value| choice(value).ok()),
            keymap: root.get("keymap").and_then(|value| choice(value).ok()),
            theme: section("theme")
                .and_then(|theme| theme.get("preset"))
                .and_then(|value| non_blank(value).ok()),
        }
    }

    /// 書いていないものを `fallback` の値で埋める（`self` に書いてあるものが勝つ）
    #[must_use]
    pub fn or(self, fallback: &Self) -> Self {
        Self {
            language: self.language.or(fallback.language),
            keymap: self.keymap.or(fallback.keymap),
            theme: self.theme.or_else(|| fallback.theme.clone()),
        }
    }

    /// 書いてあるものを `config` に入れる（書いていないものは `config` の値のまま）
    pub fn apply_to(&self, config: &mut AppConfig) {
        if let Some(language) = self.language {
            config.ui.language = language;
        }
        if let Some(keymap) = self.keymap {
            config.keymap = keymap;
        }
        if let Some(theme) = &self.theme {
            config.theme.preset = theme.clone();
        }
    }

    /// 3 つとも書いてあるか
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.language.is_some() && self.keymap.is_some() && self.theme.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> SettingChoices {
        SettingChoices::read(&text.parse::<Table>().unwrap())
    }

    fn theme(name: &str) -> Option<NonBlank> {
        NonBlank::parse(name)
    }

    #[test]
    fn reads_the_three_keys_where_they_are_written() {
        assert_eq!(
            read("keymap = \"plain\"\n[ui]\nlanguage = \"ja\"\n[theme]\npreset = \"Ayu Dark\"\n"),
            SettingChoices {
                language: Some(UiLanguage::Ja),
                keymap: Some(KeyStyle::Plain),
                theme: theme("Ayu Dark"),
            }
        );
        assert_eq!(read(""), SettingChoices::default());
        // ドット付きのキーも同じキー
        assert_eq!(
            read("ui.language = \"en\"\ntheme.preset = \"zz\"\n"),
            SettingChoices {
                language: Some(UiLanguage::En),
                keymap: None,
                theme: theme("zz"),
            }
        );
    }

    /// 読めない値は、書いていないのと同じ（ほかの節の同じ名前のキーも見ない）
    #[test]
    fn values_that_cannot_be_read_count_as_not_written() {
        for text in [
            "keymap = \"emacs\"\n",
            "keymap = 1\n",
            "[ui]\nlanguage = \"fr\"\n",
            "ui = \"ja\"\n",
            "[theme]\npreset = \"  \"\n",
            "[theme]\npreset = 3\n",
            "language = \"ja\"\npreset = \"zz\"\n[editor]\nkeymap = \"plain\"\n",
        ] {
            assert_eq!(read(text), SettingChoices::default(), "{text:?}");
        }
    }

    /// 設定ファイルの値（`self`）が勝ち、書いていないものだけ状態ファイルの値（`fallback`）になる。どちらにも
    /// なければ既定の値のまま
    #[test]
    fn the_settings_file_wins_over_the_saved_choices() {
        let saved = SettingChoices {
            language: Some(UiLanguage::Ja),
            keymap: Some(KeyStyle::Plain),
            theme: theme("Ayu Dark"),
        };
        let table = [
            // (設定ファイル, 言語, キー, テーマ)
            (
                SettingChoices::default(),
                UiLanguage::Ja,
                KeyStyle::Plain,
                "Ayu Dark",
            ),
            (
                SettingChoices {
                    keymap: Some(KeyStyle::Vim),
                    ..SettingChoices::default()
                },
                UiLanguage::Ja,
                KeyStyle::Vim,
                "Ayu Dark",
            ),
            (
                SettingChoices {
                    language: Some(UiLanguage::En),
                    theme: theme("One Light"),
                    ..SettingChoices::default()
                },
                UiLanguage::En,
                KeyStyle::Plain,
                "One Light",
            ),
        ];
        for (written, language, keymap, preset) in table {
            let mut config = AppConfig::default();
            written.clone().or(&saved).apply_to(&mut config);
            assert_eq!(config.ui.language, language, "{written:?}");
            assert_eq!(config.keymap, keymap, "{written:?}");
            assert_eq!(config.theme.preset.as_str(), preset, "{written:?}");
        }
        // どちらにも書いていなければ、既定の値（キーは Vim）
        let mut config = AppConfig::default();
        SettingChoices::default()
            .or(&SettingChoices::default())
            .apply_to(&mut config);
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn complete_only_when_all_three_are_written() {
        let all = SettingChoices {
            language: Some(UiLanguage::En),
            keymap: Some(KeyStyle::Vim),
            theme: theme("zz"),
        };
        assert!(all.is_complete());
        for missing in [
            SettingChoices {
                language: None,
                ..all.clone()
            },
            SettingChoices {
                keymap: None,
                ..all.clone()
            },
            SettingChoices {
                theme: None,
                ..all.clone()
            },
        ] {
            assert!(!missing.is_complete(), "{missing:?}");
        }
    }
}
