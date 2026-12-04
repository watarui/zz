//! 日本語の対訳表（英語の文 → 日本語の文）。
//!
//! 英語の文はコードに書いたものと 1 字も違わないこと（`catalog_tests` が確かめる）。
//! 並びは英語の文の順（`catalog_tests` が確かめる）にしておくと、探しやすく、差分も読みやすい。

use std::collections::HashMap;
use std::sync::OnceLock;

/// 対訳表。`{}` の数（`{0}` のような番号でもよい）は英語と合わせる
pub(super) const TABLE: &[(&str, &str)] = &[
    (
        "Cannot read the built-in theme {}: {}",
        "同梱のテーマ {} を読めません: {}",
    ),
    ("Cannot read theme {}: {}", "テーマ {} を読めません: {}"),
    ("Cannot write {}: {}", "{} に書けません: {}"),
    ("Logging is not available", "ログを書けない環境です"),
    ("Settings reloaded", "設定を読み込みました"),
];

/// 英語の文に当たる日本語の文。
///
/// 画面を描くたびに何度も引くので、最初に引いたときに表を作っておく（中身は定数なので、結果は変わらない）
pub(super) fn lookup(english: &str) -> Option<&'static str> {
    static INDEX: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    INDEX
        .get_or_init(|| TABLE.iter().copied().collect())
        .get(english)
        .copied()
}
