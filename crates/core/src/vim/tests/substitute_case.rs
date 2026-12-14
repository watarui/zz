//! `:s` の置換文字列の大文字・小文字の指定（`\u` `\l` `\U` `\L` `\e` `\E`）。期待値は Neovim
//! （`nvim --clean --headless`。`ignorecase smartcase`）で確かめた。パターンは zz の書き方（`regex` crate）で、
//! Neovim では同じ意味の `\(…\)` `\+` で確かめている

use crate::text::TextSource as _;
use proptest::prelude::*;

use super::Harness;
use crate::pattern::Pattern;

/// `(テキスト, :s のあとに打つもの, 結果)`。カーソルは `|`
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, command, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(&format!(":{command}<CR>"));
        assert_eq!(vim.marked(), expected, "{text:?} :{command}");
    }
}

#[test]
fn next_character_and_following_characters() {
    check(&[
        // `:help sub-replace-special` の例
        ("|bla bla", r"s/\w+/\u\0/g", "|Bla Bla"),
        ("|BLA bla", r"s/\w+/\L\u\0/g", "|Bla Bla"),
        ("|FOO", r"s/FOO/\l&/", "|fOO"),
        ("|foo bar", r"s/foo/\U&x/", "|FOOX bar"),
        ("|FOO BAR", r"s/FOO BAR/\L&/", "|foo bar"),
    ]);
}

/// 1 文字だけの指定は、続く指定より先に効く（書く順によらない）。あとから書いた指定が前の同じ種類の指定に勝つ
#[test]
fn the_one_character_change_wins_over_the_following_change() {
    check(&[
        ("|BLA bla", r"s/\w+/\u\L\0/g", "|Bla Bla"),
        ("|abc Abc", r"s/\w+/\U\l&/g", "|aBC aBC"),
        ("|ab", r"s/(a)(b)/\U\u\2\L\1X\eY/", "|BaxY"),
        ("|ab", r"s/(a)(b)/\l\U\2\1/", "|bA"),
        ("|ab", r"s/(a)(b)/\u\l\1\2/", "|ab"),
        ("|ab", r"s/(a)(b)/\L\U\1\2/", "|AB"),
    ]);
}

/// `\e` と `\E` は、続く指定も 1 文字だけの指定も終える
#[test]
fn e_ends_every_change() {
    check(&[
        ("|foo bar", r"s/(foo) (bar)/\U\1\E-\2/", "|FOO-bar"),
        ("|foo bar", r"s/(foo) (bar)/\U\1\e-\2/", "|FOO-bar"),
        ("|abc", r"s/abc/\u\Ex&/", "|xabc"),
    ]);
}

/// 指定は次に入る文字に効く: 空のグループでは消えず、`\t` `\r` などで入る文字には使われる。
/// 一致ごとに始めからやり直す（`g` の 2 つ目の一致に前の指定を持ち越さない）
#[test]
fn a_change_applies_to_the_next_inserted_character() {
    check(&[
        ("|ab cd", r"s/(x*)a/\u\1b/", "|Bb cd"),
        ("|ab", r"s/a/\u\tz/", "\t|zb"),
        ("|ab cd", r"s/a/\u\rz/", "\n|zb cd"),
        ("|a b a", r"s/a/&\U/g", "|a b a"),
    ]);
}

/// 大文字・小文字の対応は Neovim と同じく 1 文字どうし（`ß` は `ẞ`、`İ` の小文字は `i`。2 文字になる対応は使わない）
#[test]
fn case_mapping_is_one_character_to_one_character() {
    check(&[
        ("|ßtraße ǆ İx", r"s/\S+/\U&/g", "|ẞTRAẞE Ǆ İX"),
        ("|ßtraße ǆ İX", r"s/\S+/\L&/g", "|ßtraße ǆ ix"),
        ("|ŉ ﬀ ᾳ ᾀ", r"s/\S+/\U&/g", "|ŉ ﬀ ᾼ ᾈ"),
        ("|ｆｏｏ", r"s/ｆｏｏ/\u&/", "|Ｆｏｏ"),
    ]);
}

/// `:&` `&` `:&&` も、覚えた置換文字列の指定のまま繰り返す
#[test]
fn repeating_keeps_the_case_changes() {
    let mut vim = Harness::new("|a\nb\na");
    vim.keys(r":s/a/\u&x/<CR>jj&");
    assert_eq!(vim.marked(), "Ax\nb\n|Ax");
    let mut vim = Harness::new("|a a\na a");
    vim.keys(r":s/a/\U&y/g<CR>j:&&<CR>");
    assert_eq!(vim.marked(), "AY AY\n|AY AY");
}

/// 検索バーの置換の書き方では、`\u` などは指定にならない（`\` は次の 1 文字をそのまま出す）
#[test]
fn the_find_bar_template_does_not_change_case() {
    let query = Pattern::new(
        "a",
        crate::pattern::PatternKind::Regex,
        crate::pattern::CaseSensitivity::Sensitive,
    )
    .unwrap();
    let replacement = query.replacement(r"\u$0\U$0");
    assert_eq!(
        query
            .replace_all("a", &replacement, crate::pattern::EmptyMatches::Skipped)
            .text,
        "uaUa"
    );
}

proptest! {
    /// Vim の置換文字列はどんな文字列でも読め、置換しても落ちず、カーソルはテキストの中
    #[test]
    fn any_vim_replacement_string_works(replacement in r"[\\&a-zA-Zß0-9uUlLeE$ ]{0,12}") {
        let mut vim = Harness::new("|ab ab\nab");
        vim.keys(&format!(":%s/(a)(b)/{replacement}/g<CR>"));
        prop_assert!(vim.selection().end <= vim.text().whole().len());
        prop_assert!(vim.text().whole().is_char_boundary(vim.selection().end));
    }
}
