//! 前に Neovim と黙って違うことをしていた 4 つ: `:s` の置換文字列の `~`、大文字・小文字のオペレータの対応、
//! 空の行から始まる矩形の `C`、空の行の矩形の `d`。期待値はすべて Neovim（`nvim --clean --headless`。
//! `ignorecase smartcase`）で確かめた。パターンは zz の書き方（`regex` crate）
//!
//! `marked` の `|` はカーソル。

use proptest::prelude::*;

use super::Harness;
use crate::vim::ex::expand_previous_replacement;

/// `(テキスト, キー, 結果)` を順に確かめる
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}

// MARK: `:s` の置換文字列の `~`

/// `~` は前の置換文字列。前がなければ空。`\~` は `~` そのもの
#[test]
fn tilde_is_the_previous_replacement_string() {
    check(&[
        ("|a b", ":s/a/x/<CR>:s/b/~y/<CR>", "|x xy"),
        ("|a b", ":s/b/~y/<CR>", "|a y"),
        ("|a b", ":s/a/~~/<CR>", " |b"),
        ("|a b", r":s/a/Q/<CR>:s/b/\~~/<CR>", "|Q ~Q"),
        // `\\` は 1 つの `\`。そのあとの `~` は前の置換文字列
        ("|a b", r":s/a/x/<CR>:s/b/\\~/<CR>", r"|x \x"),
    ]);
}

/// 前の置換文字列は、書いたまま（`&` `\u` などを読む前の形で）差し込んでから読む。
/// `&` は新しい一致、`\u` はあとに続く文字に効き、末尾の `\` は次の文字とつながる
#[test]
fn the_previous_replacement_is_inserted_as_written_and_then_read() {
    check(&[
        ("|a b", ":s/a/<&>/<CR>:s/b/~/<CR>", "|<a> <b>"),
        ("|a b", r":s/a/\u/<CR>:s/b/~xy/<CR>", " |Xy"),
        ("|a b", ":s/a/x\\<CR>:s/b/~y/<CR>", r"|x\ xy"),
        ("|a b", r":s/a/x\\/<CR>:s/b/~/<CR>", r"|x\ x\"),
        // 2 回目の `~` が 1 回目の `~` を広げた文字列になる
        ("|a b\nb", ":s/a/x/<CR>:s/b/~/<CR>j:s//~~/<CR>", "x x\n|xx"),
    ]);
}

/// パターンが正しければ、見つからなくても前の置換文字列を覚え直す。パターンが正しくなければ覚えない
#[test]
fn the_previous_replacement_changes_when_the_pattern_is_valid() {
    check(&[
        ("|a b", ":s/zz/x/<CR>:s/b/~/<CR>", "|a x"),
        ("|a b", ":s/(/x/<CR>:s/b/~/<CR>", "|a "),
        // 1 回の `:%s` では 1 回だけ広げる
        (
            "|b b\nb b\nb b",
            ":s/a/x/<CR>:%s/b/~y/<CR>",
            "xy b\nxy b\n|xy b",
        ),
    ]);
}

/// `:&` `&` `@:`・マクロ・`:g` の中の `:s` は、書いた置換文字列の `~` を、そのときの前の置換文字列で広げ直す
#[test]
fn repeating_expands_the_tilde_again() {
    check(&[
        (
            "|a b\na b\na b",
            ":s/a/x/<CR>:s/b/~y/<CR>j:&<CR>j:&<CR>",
            "x xy\na xyy\n|a xyyy",
        ),
        (
            "|a b\na b\na b",
            ":s/a/Q/<CR>:s/b/~P/<CR>j&",
            "Q QP\n|a QPP\na b",
        ),
        (
            "|a b\na b\na b",
            ":s/a/x/<CR>:s/b/~y/<CR>j@:",
            "x xy\n|a xyy\na b",
        ),
        ("|a b\na b\na b", "qq:s/b/~y/<CR>jq@q", "a y\na yy\n|a b"),
        (
            "|ab\nab\nab",
            ":s/a/x/<CR>:g/b/s/b/~y/<CR>",
            "xxy\naxyy\n|axyyy",
        ),
    ]);
}

/// 区切りの文字の前の `\` は置換文字列に残す（`:s&a&\&&` の `\&` は `&` そのもの、`:s~a~\~~` の `\~` は `~` そのもの）
#[test]
fn an_escaped_delimiter_keeps_its_backslash_in_the_replacement() {
    check(&[
        ("|a b", r":s&a&\&&<CR>", "|& b"),
        ("|a b", r":s~a~\~~<CR>", "|~ b"),
        ("|a b", r":s/a/Q/<CR>:s~b~\~~<CR>", "|Q ~"),
        ("|a b", ":s~a~x~<CR>:s/b/~~/<CR>", "|x xx"),
    ]);
}

#[test]
fn expanding_the_previous_replacement() {
    assert_eq!(expand_previous_replacement("~y~", "x"), "xyx");
    assert_eq!(expand_previous_replacement(r"\~~", "x"), r"\~x");
    assert_eq!(expand_previous_replacement(r"\\~", "x"), r"\\x");
    assert_eq!(expand_previous_replacement("~", ""), "");
    // 差し込んだ文字列の中の `~` は広げ直さない
    assert_eq!(expand_previous_replacement("~~", "~"), "~~");
    assert_eq!(expand_previous_replacement("a\\", "x"), "a\\");
}

proptest! {
    /// `~` を含まない置換文字列は変わらない
    #[test]
    fn a_replacement_without_tilde_is_unchanged(
        replacement in r"[^~]{0,12}",
        previous in r"[a\\&~]{0,4}",
    ) {
        prop_assert_eq!(expand_previous_replacement(&replacement, &previous), replacement);
    }

    /// `~` を含む置換文字列で置換と `:&` `&` を繰り返しても落ちず、カーソルはテキストの中
    #[test]
    fn substitutions_with_tilde_work(
        first in r"[\\&~xu]{0,6}",
        second in r"[\\&~yU]{0,6}",
    ) {
        let mut vim = Harness::new("|ab ab\nab");
        vim.keys(&format!(":s/a/{first}/<CR>:%s/b/{second}/g<CR>:&&<CR>&"));
        prop_assert!(vim.selection.end <= vim.text.as_str().len());
        prop_assert!(vim.text.as_str().is_char_boundary(vim.selection.end));
    }
}
