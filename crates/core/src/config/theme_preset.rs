//! テーマのパレットで決めたテーマを、設定ファイルの中身に書き込む。
//!
//! 書き換えるのは `[theme]` の `preset` の値だけで、ほかの行・コメント・並び・空行は変えない。書くのは Shell
//! （シンボリックリンクなら指す先に書く）。

use toml_edit::{DocumentMut, Item, Table, TomlError, Value};

use super::NonBlank;
use super::parser::{ConfigError, line_and_column};
use crate::i18n::Message;

/// 設定ファイルにテーマを書き込めなかったわけ
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetNotWritten {
    /// TOML として壊れている
    Syntax(ConfigError),
    /// `theme` が表でない（`theme = "dark"` など）
    ThemeNotATable,
}

impl PresetNotWritten {
    /// 利用者に見せる文
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::Syntax(error) => error.message(),
            Self::ThemeNotATable => Message::new("config.toml: theme is not a table"),
        }
    }
}

/// 設定ファイルの中身 `text` の、`[theme]` の `preset` を `name` にした中身。`preset` があれば値だけを替え
/// （右のコメントも残す）、なければ `theme` の表の最後に足し、`theme` の表がなければ末尾に `[theme]` を足す
///
/// # Errors
///
/// TOML として壊れているときと、`theme` が表でないときは、書き換えずにわけを返す。
pub fn with_theme_preset(text: &str, name: &NonBlank) -> Result<String, PresetNotWritten> {
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: TomlError| PresetNotWritten::Syntax(syntax(text, &error)))?;
    let theme = document
        .entry("theme")
        .or_insert_with(|| Item::Table(Table::new()));
    let Some(theme) = theme.as_table_like_mut() else {
        return Err(PresetNotWritten::ThemeNotATable);
    };
    match theme.get_mut("preset") {
        Some(Item::Value(value)) => {
            let decor = value.decor().clone();
            *value = Value::from(name.as_str());
            *value.decor_mut() = decor;
        }
        _ => {
            theme.insert("preset", toml_edit::value(name.as_str()));
        }
    }
    Ok(document.to_string())
}

/// 構文の誤り（設定を読むときの [`ConfigError::Syntax`] と同じ形）
fn syntax(text: &str, error: &TomlError) -> ConfigError {
    let (line, column) = error
        .span()
        .map_or((0, 0), |span| line_and_column(text, span.start));
    ConfigError::Syntax {
        message: error.message().to_string(),
        line,
        column,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::config::{TEMPLATE, parse};

    fn name(text: &str) -> NonBlank {
        NonBlank::parse(text).unwrap()
    }

    /// ひな形（`preset` はコメントだけ）には `preset` の行が 1 行増え、ほかの行はそのまま並ぶ
    #[test]
    fn the_template_gets_one_preset_line_and_keeps_every_other_line() {
        let written = with_theme_preset(TEMPLATE, &name("Ayu Dark")).unwrap();
        let added = "preset = \"Ayu Dark\"";
        assert_eq!(written.lines().filter(|line| *line == added).count(), 1);
        let others: Vec<&str> = written.lines().filter(|line| *line != added).collect();
        assert_eq!(others, TEMPLATE.lines().collect::<Vec<_>>());
        assert_eq!(
            parse(&written).unwrap().config.theme.preset.as_str(),
            "Ayu Dark"
        );
    }

    /// `preset` があれば値だけを替え、右のコメントもほかの行も残す
    #[test]
    fn an_existing_preset_keeps_its_comment() {
        let text = "# my settings\n[theme]\nappearance = \"dark\"\npreset = \"zz\"  # mine\n\n[editor]\nfont_size = 15.0\n";
        assert_eq!(
            with_theme_preset(text, &name("One Light")).unwrap(),
            "# my settings\n[theme]\nappearance = \"dark\"\npreset = \"One Light\"  # mine\n\n[editor]\nfont_size = 15.0\n"
        );
    }

    /// `theme` の表がなければ、末尾に `[theme]` を足す
    #[test]
    fn a_file_without_a_theme_table_gets_one_at_the_end() {
        assert_eq!(
            with_theme_preset("keymap = \"plain\"\n", &name("zz")).unwrap(),
            "keymap = \"plain\"\n\n[theme]\npreset = \"zz\"\n"
        );
        assert_eq!(
            with_theme_preset("", &name("zz")).unwrap(),
            "[theme]\npreset = \"zz\"\n"
        );
    }

    /// 1 行の表（`theme = { … }`）と、点でつないだキー（`theme.preset`）は、その形のまま書き換える
    #[test]
    fn inline_and_dotted_themes_keep_their_form() {
        assert_eq!(
            with_theme_preset("theme = { appearance = \"dark\" }\n", &name("zz")).unwrap(),
            // 前の値の右の空白は、その値の飾りとして残る
            "theme = { appearance = \"dark\" , preset = \"zz\" }\n"
        );
        assert_eq!(
            with_theme_preset("theme.preset = \"a\"\n", &name("b")).unwrap(),
            "theme.preset = \"b\"\n"
        );
    }

    /// `theme` が表でないときと、TOML として壊れているときは書き換えない
    #[test]
    fn a_theme_that_is_not_a_table_or_a_broken_file_is_not_written() {
        assert_eq!(
            with_theme_preset("theme = \"dark\"\n", &name("zz")),
            Err(PresetNotWritten::ThemeNotATable)
        );
        let position = match with_theme_preset("[theme]\npreset = \n", &name("zz")) {
            Err(PresetNotWritten::Syntax(ConfigError::Syntax { line, column, .. })) => {
                Some((line, column))
            }
            _ => None,
        };
        assert_eq!(position, Some((2, 10)));
    }

    /// 書き換えた設定を読むと、元の設定のテーマだけを替えたものになる（ほかの設定と警告は変わらない）
    fn reads_as_the_original_with_the_theme(text: &str, chosen: &NonBlank) {
        let before = parse(text).unwrap();
        let after = parse(&with_theme_preset(text, chosen).unwrap()).unwrap();
        let mut expected = before.config.clone();
        expected.theme.preset = chosen.clone();
        assert_eq!(after.config, expected);
        let keys = |outcome: &crate::config::ParseOutcome| {
            outcome
                .warnings
                .iter()
                .filter(|warning| warning.key != "theme.preset")
                .map(|warning| warning.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&after), keys(&before));
    }

    proptest! {
        /// どんな名前（引用符・`\`・日本語を含む）でも、読み直すと同じ名前で、ほかの設定は変わらない
        #[test]
        fn any_name_reads_back_and_other_settings_stay(
            text in "[ -~あ-ん]{0,16}".prop_filter("空白だけでない", |text| !text.trim().is_empty()),
            base in proptest::sample::select(vec![
                TEMPLATE,
                "",
                "[theme]\npreset = \"zz\"  # mine\nappearance = \"light\"\n[editor]\nfont_size = 15.0\n",
                "keymap = \"plain\"\ntheme = { appearance = \"dark\" }\n",
                "[theme]\npreset = 3\n",
            ]),
        ) {
            reads_as_the_original_with_the_theme(base, &name(&text));
        }
    }
}
