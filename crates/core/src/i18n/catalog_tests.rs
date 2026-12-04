//! 対訳表と、コードに書かれた文が食い違っていないかを確かめる。
//!
//! ソース（`crates/core/src` と Shell の `src`）を読み、画面に出す文として書かれた文字列リテラル
//! （`t("…")` `tf!("…", …)` `message!("…", …)` `text!("…")` `Message::new("…")`）を集めて、対訳表と比べる。
//! テストのコード（`tests.rs` `*_tests.rs` `tests/`、ファイルの中の `mod tests` より後ろ）は見ない。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use regex::Regex;

use super::ja::TABLE;
use super::placeholders;

/// 画面に出す文を書く場所（この形で書いた文字列リテラルが対訳表のキーになる）
const MARKERS: &str = r#"\b(?:t|tf!|message!|text!|Message::new)\(\s*"((?:[^"\\]|\\.)*)""#;

fn source_roots() -> [PathBuf; 2] {
    let core = Path::new(env!("CARGO_MANIFEST_DIR"));
    [core.join("src"), core.join("../../src")]
}

fn is_test_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    name == "tests.rs"
        || name.ends_with("_tests.rs")
        || path.components().any(|part| part.as_os_str() == "tests")
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") && !is_test_file(&path) {
            files.push(path);
        }
    }
}

/// 文字列リテラルの中身を、実行時の文字列にする（使っているエスケープだけ）
fn unescape(literal: &str) -> String {
    let mut text = String::new();
    let mut chars = literal.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            text.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('u') => {
                let hex: String = chars.by_ref().skip(1).take_while(|&c| c != '}').collect();
                let code = u32::from_str_radix(&hex, 16).unwrap();
                text.push(char::from_u32(code).unwrap());
            }
            Some(other) => text.push(other),
            None => {}
        }
    }
    text
}

/// コードに書かれた、画面に出す文
fn messages_in_source() -> BTreeSet<String> {
    let markers = Regex::new(MARKERS).unwrap();
    let mut files = Vec::new();
    for root in source_roots() {
        rust_files(&root, &mut files);
    }
    let mut messages = BTreeSet::new();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        // ファイルの中のテストは見ない
        let code = source
            .split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or(&source);
        // コメント（書き方の例が入っている）も見ない
        let code: String = code
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for found in markers.captures_iter(&code) {
            messages.insert(unescape(&found[1]));
        }
    }
    messages
}

#[test]
fn every_message_in_source_has_a_japanese_translation() {
    let translated: BTreeSet<&str> = TABLE.iter().map(|(english, _)| *english).collect();
    let missing: Vec<String> = messages_in_source()
        .into_iter()
        .filter(|message| !translated.contains(message.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "対訳表（i18n/ja.rs）にない文:\n{}",
        missing
            .iter()
            .map(|message| format!("    ({message:?}, \"\"),"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn every_translation_is_used_in_source() {
    let used = messages_in_source();
    let stale: Vec<&str> = TABLE
        .iter()
        .map(|(english, _)| *english)
        .filter(|english| !used.contains(*english))
        .collect();
    assert!(stale.is_empty(), "使われていない訳: {stale:#?}");
}

#[test]
fn translations_use_the_same_placeholders_as_english() {
    for (english, japanese) in TABLE {
        assert_eq!(
            placeholders(english),
            placeholders(japanese),
            "差し込む値が合わない: {english:?} / {japanese:?}"
        );
    }
}

#[test]
fn table_is_sorted_without_duplicates_or_empty_translations() {
    for pair in TABLE.windows(2) {
        assert!(
            pair[0].0 < pair[1].0,
            "並びが英語の文の順でない（か重複している）: {:?} / {:?}",
            pair[0].0,
            pair[1].0
        );
    }
    for (english, japanese) in TABLE {
        assert!(!japanese.is_empty(), "訳が空: {english:?}");
    }
}

#[test]
fn unescape_reads_rust_string_escapes() {
    assert_eq!(unescape(r#"a\"b\\c\n\u{2026}"#), "a\"b\\c\n\u{2026}");
}
