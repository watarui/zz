//! 前に Neovim と黙って違うことをしていた 4 つ: `:s` の置換文字列の `~`、大文字・小文字のオペレータの対応、
//! 最後の行が空になる矩形の `C`、空の行の矩形の `d`。期待値はすべて Neovim（`nvim --clean --headless`。
//! `ignorecase smartcase`）で確かめた（空の行の矩形の `c` だけは zz の決めごとで、Neovim と違える）。
//! パターンは zz の書き方（`regex` crate）
//!
//! `marked` の `|` はカーソル。

use crate::text::TextSource as _;
use proptest::prelude::*;

use super::Harness;
use crate::vim::ex::expand_previous_replacement;
use crate::vim::state::{Operator, Register, RegisterKind};

/// `(テキスト, キー, 結果)` を順に確かめる
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}

/// 名前のないレジスタに `R` を入れてから（Neovim の差分テストと同じ）
fn check_with_register(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        let register = Register {
            text: "R".to_string(),
            kind: RegisterKind::Charwise,
        };
        vim.vim.memory.registers.unnamed = Some(register.clone());
        vim.vim.memory.registers.yanked = Some(register);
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
        prop_assert!(vim.selection().end <= vim.text().whole().len());
        prop_assert!(vim.text().whole().is_char_boundary(vim.selection().end));
    }
}

// MARK: 大文字・小文字のオペレータ

/// `gU` `gu` `g~` `~` と Visual の `U` `u` `~` も、`:s` の `\U` `\L` と同じ 1 文字どうしの対応
/// （`ß` は `ẞ`。2 文字になる対応は使わない）
#[test]
fn case_operators_map_one_character_to_one_character() {
    check(&[
        ("|ßtraße", "gUiw", "|ẞTRAẞE"),
        ("|ẞX", "guiw", "|ßx"),
        ("|ßx", "~", "ẞ|x"),
        ("|ßx", "vlU", "|ẞX"),
        ("|ẞX", "vlu", "|ßx"),
        ("|ßx", "vl~", "|ẞX"),
        ("|İa", "g~~", "|iA"),
        ("|ß\nß", "<C-v>jU", "|ẞ\nẞ"),
        ("|ß\nß", "<C-v>j~", "|ẞ\nẞ"),
        ("|ŉ ﬀ ᾳ ᾀ", "gU$", "|ŉ ﬀ ᾼ ᾈ"),
        ("|ᾈ", "gul", "|ᾀ"),
        ("|ᾈ", "~", "|ᾀ"),
    ]);
}

/// 大文字にも小文字にもなる文字（`ǅ` などの titlecase）: 大文字にできるものは小文字として扱い、`gu` は変えない
/// （Neovim の `swapchar`）
#[test]
fn titlecase_letters_count_as_lowercase() {
    check(&[
        ("|ǅa ǈB", "gu$", "|ǅa ǈb"),
        ("|ǅa ǈB", "gU$", "|ǄA ǇB"),
        ("|ǅa ǈB", "g~$", "|ǄA Ǉb"),
    ]);
}

/// 書記素の最初の文字だけを変え、結合文字はそのまま。`~` の回数は書記素で数える
#[test]
fn case_operators_change_only_the_first_character_of_each_grapheme() {
    check(&[
        (
            "|\u{3b1}\u{345}b E\u{301}x",
            "gUiW",
            "|\u{391}\u{345}B E\u{301}x",
        ),
        (
            "|\u{3b1}\u{345}b E\u{301}x",
            "3~",
            "\u{391}\u{345}B |E\u{301}x",
        ),
        (
            "|\u{3b1}\u{345}b E\u{301}x",
            "g~2W",
            "|\u{391}\u{345}B e\u{301}X",
        ),
    ]);
}

proptest! {
    /// 大文字・小文字のオペレータは文字を 1 つずつ置き換えるだけで、文字の数も書記素の区切りも変えない
    /// （行の長さとカーソルの列がずれない）
    #[test]
    fn case_operators_keep_the_number_of_characters(
        text in "[a-zA-ZßẞİǅǈᾳᾈŉﬀΣσ\u{345}\u{301} ]{0,12}",
    ) {
        use unicode_segmentation::UnicodeSegmentation;
        for operator in [Operator::Uppercase, Operator::Lowercase, Operator::ToggleCase] {
            let converted = operator.convert_case(&text);
            prop_assert_eq!(converted.chars().count(), text.chars().count());
            prop_assert_eq!(converted.graphemes(true).count(), text.graphemes(true).count());
        }
    }
}

// MARK: 矩形の `C`

/// 矩形の `C` `c` `s` で最後の行が空になっても、そこへ入れる（改行で終わらないテキストの最後の空の行も行）
#[test]
fn block_change_inserts_into_a_last_line_that_became_empty() {
    check(&[
        ("|\na", "<C-v>jCZ Z<Esc>", "Z |Z\nZ Z"),
        ("|\nab\ncd", "<C-v>jjCZ<Esc>", "|Z\nZ\nZ"),
        ("|ab\ncd", "<C-v>jCZ<Esc>", "|Z\nZ"),
        ("|\na", "<C-v>jcZ<Esc>", "|Z\nZ"),
        ("|\na", "<C-v>jsZ<Esc>", "|Z\nZ"),
        ("x\n|\na", "<C-v>jCZ<Esc>", "x\n|Z\nZ"),
        // 改行で終わるテキストでは、最後の改行の後ろには入れない
        ("|\na\n", "<C-v>jCZ<Esc>", "|Z\nZ\n"),
    ]);
}

// MARK: 空の行の矩形の `d`

/// 1 行だけの空の行の矩形の `d` `D` `x` `X` は、レジスタを変えない
#[test]
fn deleting_an_empty_one_line_block_keeps_the_register() {
    check(&[
        ("|ab\n\ncd", "ylj<C-v>dp", "ab\n|a\ncd"),
        ("|ab\n\ncd", "ylj<C-v>Dp", "ab\n|a\ncd"),
        ("|ab\n\ncd", "ylj<C-v>xp", "ab\n|a\ncd"),
        ("|ab\n\ncd", "ylj<C-v>Xp", "ab\n|a\ncd"),
        ("|ab\n\ncd", "\"aylj<C-v>\"ad\"ap", "ab\n|a\ncd"),
        ("|ab\n\ncd", "ylj<C-v>d.p", "ab\n|a\ncd"),
    ]);
    check_with_register(&[
        ("|", "<C-v>Dp", "|R"),
        ("|", "<C-v>d2P", "R|R"),
        ("|", "<C-v>xp", "|R"),
        ("a\n|\nb", "<C-v>Dp", "a\n|R\nb"),
    ]);
}

/// 消すものがないときにレジスタを変えないのは、1 行の中の `d` だけ（文字単位の `D` `x` `d0` と同じ）。
/// 行単位の `dd` と、2 行以上の矩形の `d` `c` は、空でもレジスタに入れる。`y` は 1 行だけの空の矩形でも入れる
/// （Neovim と同じ。1 行の中の `c` は下の [`changing_an_empty_one_line_block_keeps_the_register`]）
#[test]
fn other_empty_deletes_follow_neovim() {
    check(&[
        ("|ab\n\ncd", "yljDp", "ab\n|a\ncd"),
        ("|ab\n\ncd", "yljxp", "ab\n|a\ncd"),
        ("|ab\n\ncd", "yljd0p", "ab\n|a\ncd"),
        ("|ab\n\ncd", "yljddP", "ab\n|\ncd"),
        ("|ab\n\n\ncd", "ylj<C-v>jdp", "ab\n|\n\ncd"),
        ("|ab\n\n\ncd", "ylj<C-v>jcZ<Esc>p", "ab\n|Z\nZ\ncd"),
        ("|ab\n\n\ncd", "ylj<C-v>yp", "ab\n|\n\ncd"),
    ]);
}

// MARK: 空の行の矩形の `c`（zz の決めごと）

/// 1 行だけの空の矩形（空の行）の `c` `s` `C` も、`d` と同じくレジスタを変えない。
/// **Neovim と違える**（Neovim は空の矩形を入れる）。「1 行の中で消すものがなければ、`d` でも `c` でも
/// レジスタを変えない」の 1 つの規則にする（文字単位の空の範囲の `c` と同じ。差分テストの先頭に書いた）
#[test]
fn changing_an_empty_one_line_block_keeps_the_register() {
    check(&[
        ("|ab\n\ncd", "ylj<C-v>cZ<Esc>p", "ab\nZ|a\ncd"),
        ("|ab\n\ncd", "ylj<C-v>sZ<Esc>p", "ab\nZ|a\ncd"),
        ("|ab\n\ncd", "ylj<C-v>CZ<Esc>p", "ab\nZ|a\ncd"),
        ("|ab\n\ncd", "\"aylj<C-v>\"acZ<Esc>\"ap", "ab\nZ|a\ncd"),
        // `.` で繰り返しても同じ
        ("|ab\n\n\ncd", "ylj<C-v>cZ<Esc>j.p", "ab\nZ\nZ|a\ncd"),
        // 文字単位の空の範囲の `c` と同じ
        ("|ab\n\ncd", "yljCZ<Esc>p", "ab\nZ|a\ncd"),
    ]);
    check_with_register(&[
        ("|", "<C-v>cZ<Esc>p", "Z|R"),
        ("|", "<C-v>CZ<Esc>p", "Z|R"),
        ("a\n|\nb", "<C-v>sZ<Esc>p", "a\nZ|R\nb"),
    ]);
}
