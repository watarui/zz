//! 設定ファイルのうち、既定と違う所だけを残す（純粋関数）。
//!
//! 入力の記録が、記録した場面の `config` に利用者の設定を写すときに使う。既定と同じ値まで写すと、場面を読む人に
//! 何を変えた設定で記録したかが見えず、あとで既定を変えたときに場面だけが古い既定のまま残る。
//!
//! 既定は [`TEMPLATE`]（ひな形を読むと既定の設定になることは、ひな形のテストで確かめている）と、ひな形がコメントに
//! している、アプリの中でも選べる 3 つ（`keymap`・`ui.language`・`theme.preset`）の既定の値。ひな形にコメントで
//! しか書いていないほかのキー（`theme.selection` など）・知らないキー・読めない値は、既定と違うものとして残す。
//! 設定は既定に重ねて読むので、残したものを読むと、元の文字列を読んだのと同じ設定と警告になる。
//! コメントと空白の並びは残らない（キーは表ごとに名前の順に並べ直す）。

use toml::{Table, Value};

use super::parser::{ConfigError, table};
use super::{AppConfig, ConfigEnum, TEMPLATE};

/// 設定ファイルの文字列から、ひな形の既定の値と同じキーを落とした TOML の文字列を作る（全部が既定なら空）。
///
/// `overrides` は、落とす前にキー（`keymap`・`theme.preset` のように、節はドットでつなぐ）を文字列の値で置き換える
/// もの（実行中に切り替えた値と、状態ファイルの値を写すため）。置き換えた値も既定と同じなら落ちる
///
/// # Errors
///
/// TOML として壊れている場合は [`ConfigError::Syntax`]（[`super::parse`] と同じ）
pub fn non_default(text: &str, overrides: &[(&str, &str)]) -> Result<String, ConfigError> {
    let mut written = table(text)?;
    for (key, value) in overrides {
        insert(&mut written, key, Value::String((*value).to_string()));
    }
    drop_defaults(&mut written, &defaults());
    // TOML から読んだ表は書き直せる。書けなければ元の文字列のまま（既定と同じキーも残るが、読んだ設定は同じ）
    Ok(toml::to_string(&written).unwrap_or_else(|_| text.to_string()))
}

/// 既定の値の表: ひな形と、ひな形がコメントにしている 3 つのキーの既定の値
fn defaults() -> Table {
    // ひな形は読める（テストで確かめている）。読めなければ既定を空として、全部を残す
    let mut defaults = table(TEMPLATE).unwrap_or_default();
    let config = AppConfig::default();
    for (key, value) in [
        ("keymap", config_name(config.keymap)),
        ("ui.language", config_name(config.ui.language)),
        ("theme.preset", config.theme.preset.as_str()),
    ] {
        insert(&mut defaults, key, Value::String(value.to_string()));
    }
    defaults
}

/// `key`（節はドットでつなぐ。節は 1 段まで）に `value` を入れる（節がなければ作り、表でなければ表で置き換える）
fn insert(root: &mut Table, key: &str, value: Value) {
    let Some((section, leaf)) = key.split_once('.') else {
        root.insert(key.to_string(), value);
        return;
    };
    let entry = root
        .entry(section.to_string())
        .or_insert_with(|| Value::Table(Table::new()));
    if !entry.is_table() {
        *entry = Value::Table(Table::new());
    }
    if let Value::Table(table) = entry {
        table.insert(leaf.to_string(), value);
    }
}

/// 設定ファイルに書く名前（表にない値はない。あっても空の名前を返すだけにする）
fn config_name<E: ConfigEnum + PartialEq>(value: E) -> &'static str {
    E::CHOICES
        .iter()
        .find(|(_, choice)| *choice == value)
        .map_or("", |(name, _)| name)
}

/// `written` から、`defaults` の同じ場所にある同じ値のキーを落とす（表は中へ進み、空になった表も落とす）
fn drop_defaults(written: &mut Table, defaults: &Table) {
    written.retain(|key, value| match (value, defaults.get(key)) {
        (Value::Table(inner), Some(Value::Table(inner_defaults))) => {
            drop_defaults(inner, inner_defaults);
            !inner.is_empty()
        }
        (value, Some(default)) => value != default,
        (_, None) => true,
    });
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::config::parse;

    /// ひな形の 1 行（`old` を含む行）を `new` にする
    fn template_with(old: &str, new: &str) -> String {
        assert_eq!(TEMPLATE.matches(old).count(), 1, "{old}");
        TEMPLATE.replace(old, new)
    }

    #[test]
    fn the_template_has_nothing_but_defaults() {
        assert_eq!(non_default(TEMPLATE, &[]).unwrap(), "");
        assert_eq!(non_default("", &[]).unwrap(), "");
    }

    #[test]
    fn one_changed_key_is_all_that_is_left() {
        let text = template_with("font_size = 14.0 ", "font_size = 16.0 ");
        assert_eq!(
            non_default(&text, &[]).unwrap(),
            "[editor]\nfont_size = 16.0\n"
        );
        // ひな形がコメントにしているキーも、既定と違えば残る
        let text = template_with("# keymap = \"vim\"", "keymap = \"plain\"");
        assert_eq!(non_default(&text, &[]).unwrap(), "keymap = \"plain\"\n");
        let text = template_with("# preset = \"zz\"", "preset = \"zz\"");
        assert_eq!(non_default(&text, &[]).unwrap(), "");
    }

    /// 表の中も既定と比べる（`[keys.leader]` の既定と同じ行は落ち、空の表は残らない）
    #[test]
    fn tables_keep_only_what_differs() {
        let text = "[editor]\nfont_size = 14.0\n\n\
                    [keys.shortcuts]\n\"file.save\" = \"ctrl-s\"\n\n\
                    [keys.leader]\nf = \"palette.go_to_file\"\nk = \"palette.commands\"\n\n\
                    [usage]\nenabled = true\n";
        assert_eq!(
            non_default(text, &[]).unwrap(),
            "[keys.leader]\nk = \"palette.commands\"\n\n[keys.shortcuts]\n\"file.save\" = \"ctrl-s\"\n"
        );
    }

    /// ひな形にコメントでしかないキー・知らないキー・読めない値は残す
    #[test]
    fn keys_without_a_written_default_are_kept() {
        let text = "unknown = 1\n\n[theme]\nselection = \"#3b82f6\"\npreset = \"zz\"\n\n\
                    [editor]\ntab_width = 99\nfont_size = 14\n";
        assert_eq!(
            non_default(text, &[]).unwrap(),
            "unknown = 1\n\n[editor]\nfont_size = 14\ntab_width = 99\n\n[theme]\nselection = \"#3b82f6\"\n"
        );
    }

    /// 置き換えた値は既定と比べてから残す（既定と同じなら、元のファイルに違う値があっても落ちる）
    #[test]
    fn overrides_replace_top_level_keys() {
        let text = "keymap = \"plain\"\n\n[editor]\nfont_size = 16.0\n";
        assert_eq!(
            non_default(text, &[("keymap", "vim")]).unwrap(),
            "[editor]\nfont_size = 16.0\n"
        );
        assert_eq!(
            non_default("", &[("keymap", "plain")]).unwrap(),
            "keymap = \"plain\"\n"
        );
        // 節の中のキーも置き換える（節がなければ作る）
        assert_eq!(
            non_default(
                "[theme]\npreset = \"zz\"\n",
                &[("theme.preset", "Ayu Dark"), ("ui.language", "en")]
            )
            .unwrap(),
            "[theme]\npreset = \"Ayu Dark\"\n"
        );
        assert_eq!(
            non_default("ui = 1\n", &[("ui.language", "ja")]).unwrap(),
            "[ui]\nlanguage = \"ja\"\n"
        );
    }

    #[test]
    fn broken_toml_is_the_same_error_as_reading_it() {
        let text = "[editor]\nfont_size = = 3\n";
        let error = non_default(text, &[]).unwrap_err();
        assert!(
            matches!(error, ConfigError::Syntax { line: 2, .. }),
            "{error}"
        );
        assert_eq!(Err(error), parse(text).map(|_| ()));
    }

    /// ひな形の値を入れ替える（同じ値・別の値・読めない値・型の違う値）
    fn edited_template() -> impl Strategy<Value = String> {
        let assignments: Vec<usize> = TEMPLATE
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.starts_with('#') && line.contains(" = "))
            .map(|(index, _)| index)
            .collect();
        let value = prop::sample::select(vec![
            "true",
            "false",
            "0",
            "4",
            "14.0",
            "99",
            "\"vim\"",
            "\"plain\"",
            "\"\"",
            "\"none\"",
            "\"zz.show_keys\"",
            "[\"jk\", \"kj\"]",
            "[]",
            "{ a = 1 }",
        ]);
        proptest::collection::vec((any::<prop::sample::Index>(), value, any::<bool>()), 0..8)
            .prop_map(move |edits| {
                let mut lines: Vec<String> = TEMPLATE.lines().map(str::to_string).collect();
                for (pick, value, remove) in edits {
                    let index = assignments[pick.index(assignments.len())];
                    lines[index] = match lines[index].split_once(" = ") {
                        Some(_) if remove => String::new(),
                        Some((key, _)) => format!("{key} = {value}"),
                        None => lines[index].clone(),
                    };
                }
                lines.join("\n")
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// 残したものを読むと、元の文字列を読んだのと同じ設定と警告になる
        #[test]
        fn what_is_left_reads_as_the_same_config(text in edited_template()) {
            let left = non_default(&text, &[]).unwrap();
            prop_assert_eq!(parse(&left), parse(&text));
            // 残したものは既定と違うキーだけなので、もう 1 度通しても変わらない
            prop_assert_eq!(non_default(&left, &[]).unwrap(), left);
        }
    }
}
