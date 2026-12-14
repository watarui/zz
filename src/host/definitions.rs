//! テーマと言語の定義のファイル（設定フォルダの `themes/`・`syntax/`）を読む。
//!
//! I/O ワーカーの仕事として、画面のスレッドの外で読む。言語の定義は、ここで解析して一覧（組み込みの言語に足したもの）
//! まで作る。テーマは、gpui-component の登録が文字列を受け取るので、ここではファイルの中身を読むだけにし、登録は
//! 画面のスレッドで行う（`crate::theme::register_read`）。

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: テーマと言語の定義のフォルダを読む・同梱のテーマを書き出す"
)]

use std::path::{Path, PathBuf};

use zz_core::i18n::Message;
use zz_core::message;
use zz_core::syntax::{LanguageDefinition, Languages};

use crate::i18n::render;
use crate::theme::ThemeText;

/// 読んだテーマと言語の定義
#[derive(Debug)]
pub struct Definitions {
    /// 利用者のテーマファイル（名前順）
    pub themes: Vec<ThemeText>,
    /// 組み込みの言語に、利用者の言語の定義を足した一覧
    pub languages: Languages,
    /// 読めなかった言語の定義（知らせる文）
    pub problems: Vec<Message>,
}

/// 設定フォルダのテーマと言語の定義を読む（言語の定義は組み込みの言語に足す）
pub fn read() -> Definitions {
    let _span = crate::instrument::span("definitions.read");
    let themes = crate::paths::themes_dir().map_or_else(Vec::new, |dir| read_themes(&dir));
    let mut languages = Languages::builtin();
    let problems =
        crate::paths::syntax_dir().map_or_else(Vec::new, |dir| add_languages(&mut languages, &dir));
    Definitions {
        themes,
        languages,
        problems,
    }
}

/// `dir` のテーマファイル（拡張子が `json`・`jsonc`）を名前順に読む。フォルダがなければ空。読んだファイルのパスは
/// 解いて表に覚える（画面のスレッドが登録できなかったテーマのファイルの名前をログに書くとき、表で伏せるかを決める）
fn read_themes(dir: &Path) -> Vec<ThemeText> {
    files_in(dir, is_theme_file)
        .into_iter()
        .map(|path| {
            super::file::resolve(&path);
            ThemeText {
                text: std::fs::read_to_string(&path),
                path,
            }
        })
        .collect()
}

/// `dir` の言語の定義（`*.toml`）を名前順に読んで足す。読めなかったファイルは知らせる文にして返す。
/// フォルダがなければ何もしない
fn add_languages(languages: &mut Languages, dir: &Path) -> Vec<Message> {
    let mut problems = Vec::new();
    for path in files_in(dir, is_definition_file) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                log::warn!(
                    "syntax.load_failed name={} reason=io error={}",
                    crate::logger::file_value(&path),
                    crate::logger::value(&error)
                );
                problems.push(message!("Cannot read syntax {}: {}", path.display(), error));
                continue;
            }
        };
        match LanguageDefinition::parse(&text) {
            Ok(syntax) => languages.add(syntax),
            Err(error) => {
                // 誤りの文は、書いたキーの名前や TOML の誤った所を引くので trace の行にだけ
                let name = crate::logger::file_value(&path);
                let message = render(&error.message());
                log::warn!("syntax.load_failed name={name} reason={}", error.kind());
                log::trace!(
                    "syntax.load_failed name={name} error={}",
                    crate::logger::value(&message)
                );
                problems.push(message!(
                    "Cannot read syntax {}: {}",
                    path.display(),
                    message
                ));
            }
        }
    }
    problems
}

/// `dir` の中で `wanted` に当たるファイル（名前順）。フォルダがなければ空
fn files_in(dir: &Path, wanted: fn(&Path) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| wanted(path))
        .collect();
    paths.sort();
    paths
}

/// テーマファイルとして読む拡張子か
fn is_theme_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("json") || extension.eq_ignore_ascii_case("jsonc")
        })
}

/// 言語の定義のファイルか
fn is_definition_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))
}

/// 同梱のテーマを、設定フォルダにないものだけ書き出す（利用者が書き換えたものは上書きしない）。
/// 起動のときに 1 度呼ぶ。書けなかったものは知らせる文にして返す
pub fn write_bundled_themes() -> Vec<Message> {
    crate::paths::themes_dir().map_or_else(Vec::new, |dir| export_bundled(&dir))
}

fn export_bundled(dir: &Path) -> Vec<Message> {
    let mut problems = Vec::new();
    for (name, text) in crate::theme::BUNDLED {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, text));
        if let Err(error) = written {
            problems.push(message!("Cannot write {}: {}", path.display(), error));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 空の一時フォルダ（テストごとに別の名前）
    fn temporary_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("zz-definitions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const LOG: &str = r#"
name = "Log"
extensions = ["log"]

[[rules]]
match = "ERROR"
scope = "keyword"
"#;

    #[test]
    fn readable_definitions_are_added_and_broken_ones_are_reported() {
        let dir = temporary_dir("mixed");
        std::fs::write(dir.join("log.toml"), LOG).unwrap();
        std::fs::write(dir.join("broken.toml"), "name = ").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a definition").unwrap();
        let mut languages = Languages::builtin();
        let before = languages.all().len();
        let (problems, lines) = {
            let mut problems = Vec::new();
            let lines = crate::test_support::capture_log(|| {
                problems = add_languages(&mut languages, &dir);
            });
            (problems, lines)
        };
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].to_string().contains("broken.toml"));
        // ログの warn の行は種類だけ。誤りの文（TOML の誤った所）は trace の行にだけ
        let failed: Vec<_> = lines
            .iter()
            .filter(|line| line.text.starts_with("syntax.load_failed"))
            .map(|line| (line.level, line.text.as_str()))
            .collect();
        assert_eq!(
            failed[0],
            (
                log::Level::Warn,
                "syntax.load_failed name=broken.toml reason=toml"
            )
        );
        assert_eq!(failed[1].0, log::Level::Trace);
        assert_eq!(failed.len(), 2);
        assert_eq!(languages.all().len(), before + 1);
        let log = languages.by_name("Log").unwrap();
        assert!(log.rules().is_some());
        assert_eq!(languages.detect_path("/var/log/app.log"), log);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn user_definition_replaces_builtin_of_same_name() {
        let dir = temporary_dir("override");
        std::fs::write(
            dir.join("json.toml"),
            "name = \"JSON\"\nextensions = [\"json\"]\n\n[[rules]]\nmatch = \"true\"\nscope = \"keyword\"\n",
        )
        .unwrap();
        let mut languages = Languages::builtin();
        let before = languages.all().len();
        assert_eq!(add_languages(&mut languages, &dir), Vec::<Message>::new());
        assert_eq!(languages.all().len(), before);
        let json = languages.detect_path("/tmp/a.json");
        assert_eq!(json.name(), "JSON");
        assert!(json.rules().is_some(), "利用者の定義（ルール）に置き換わる");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_folder_is_not_a_problem() {
        let dir = temporary_dir("missing").join("nowhere");
        let mut languages = Languages::builtin();
        assert_eq!(add_languages(&mut languages, &dir), Vec::<Message>::new());
        assert!(read_themes(&dir).is_empty());
    }

    #[test]
    fn exports_missing_bundled_themes_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("zz-theme-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(export_bundled(&dir), Vec::<Message>::new());
        for (name, text) in crate::theme::BUNDLED {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), text);
        }
        let path = dir.join("zz.jsonc");
        // 書き換えたものはそのまま残す
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(export_bundled(&dir), Vec::<Message>::new());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn theme_files_are_json_or_jsonc() {
        assert!(is_theme_file(Path::new("/t/zz.jsonc")));
        assert!(is_theme_file(Path::new("/t/One.JSON")));
        assert!(!is_theme_file(Path::new("/t/notes.txt")));
        assert!(!is_theme_file(Path::new("/t/json")));
    }

    /// テーマファイルは名前順に読み、テーマの拡張子でないファイルは読まない
    #[test]
    fn theme_files_are_read_in_name_order() {
        let dir = temporary_dir("themes");
        std::fs::write(dir.join("b.jsonc"), "b").unwrap();
        std::fs::write(dir.join("a.json"), "a").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a theme").unwrap();
        let read: Vec<(String, String)> = read_themes(&dir)
            .into_iter()
            .map(|file| {
                (
                    file.path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    file.text.unwrap(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("a.json".to_string(), "a".to_string()),
                ("b.jsonc".to_string(), "b".to_string())
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
