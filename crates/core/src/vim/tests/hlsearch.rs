//! 検索の強調表示（'hlsearch'）をいつ出していつ消すか。期待値は Neovim の `v:hlsearch` と `@/` で確かめた
//! （`ignorecase smartcase`。テキストは `a b a\nb a b\nfoo`）
#![expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]

use super::Harness;

const TEXT: &str = "|a b a\nb a b\nfoo";

/// キーを打ったあとに強調表示するパターン（なければ `None`）
fn shown(keys: &str) -> Option<String> {
    let mut vim = Harness::new(TEXT);
    vim.keys(keys);
    vim.vim
        .search_highlight()
        .map(|highlight| highlight.pattern().to_string())
}

#[test]
fn searching_shows_the_pattern_and_nohlsearch_hides_it() {
    assert_eq!(shown(""), None, "まだ探していない");
    assert_eq!(shown("/b<CR>").as_deref(), Some("b"));
    assert_eq!(
        shown("/zzz<CR>").as_deref(),
        Some("zzz"),
        "見つからなくても"
    );
    assert_eq!(
        shown("/(<CR>").as_deref(),
        Some("("),
        "読めないパターンでも"
    );
    for noh in [":noh<CR>", ":nohl<CR>", ":nohls<CR>", ":nohlsearch<CR>"] {
        assert_eq!(shown(&format!("/b<CR>{noh}")), None, "{noh}");
    }
}

/// `:noh` で消したあと、探し直すものはまた出す（見つからなくても）
#[test]
fn searching_again_shows_it_again() {
    let cases = [
        ("n", "b"),
        ("N", "b"),
        ("*", r"(?-u:\b)b(?-u:\b)"),
        ("#", r"(?-u:\b)b(?-u:\b)"),
        ("/<CR>", "b"),
        ("/zzz<CR>", "zzz"),
        (":s//x/<CR>", "b"),
        (":s/zzz/x/<CR>", "zzz"),
        (":g/a/d<CR>", "a"),
        (":v/a/d<CR>", "a"),
        ("d/a<CR>", "a"),
        ("dn", "b"),
    ];
    for (keys, pattern) in cases {
        assert_eq!(
            shown(&format!("/b<CR>:noh<CR>{keys}")).as_deref(),
            Some(pattern),
            "{keys}"
        );
    }
}

/// 探さないものは、消したままにする
#[test]
fn other_commands_keep_it_hidden() {
    for keys in [
        "u",
        "ix<Esc>",
        "v",
        ":<CR>",
        ":sort<CR>",
        ":noh<CR>",
        "/<Esc>",
        "/a<Esc>",
        ":s/b/x/g<CR>:noh<CR>:&<CR>",
        ":s/b/x/g<CR>:noh<CR>:&&<CR>",
        ":s/b/x/g<CR>:noh<CR>&",
    ] {
        assert_eq!(shown(&format!("/b<CR>:noh<CR>{keys}")), None, "{keys}");
    }
}

/// `.` とマクロで探し直しても出す
#[test]
fn repeating_a_search_shows_it_again() {
    assert_eq!(shown("/b<CR>dn:noh<CR>.").as_deref(), Some("b"));
    assert_eq!(shown("qan<Esc>q/b<CR>:noh<CR>@a").as_deref(), Some("b"));
}

/// `/` `?` を打っている間: 開いた直後は直前の検索のまま、打ち始めたら入力中のパターン、空にしたら何も出さない。
/// 取り消したら元に戻す
#[test]
fn the_typed_pattern_is_shown_while_typing() {
    assert_eq!(shown("/b<CR>/").as_deref(), Some("b"));
    assert_eq!(shown("/b<CR>/fo").as_deref(), Some("fo"));
    assert_eq!(shown("/b<CR>?fo").as_deref(), Some("fo"));
    assert_eq!(shown("/b<CR>/f<BS>"), None);
    assert_eq!(shown("/b<CR>/fo<Esc>").as_deref(), Some("b"));
    assert_eq!(shown("/b<CR>:noh<CR>/").as_deref(), None);
    assert_eq!(shown("/b<CR>:noh<CR>/a").as_deref(), Some("a"));
    // `:` の入力は検索でないので、直前の検索のまま
    assert_eq!(shown("/b<CR>:s/a").as_deref(), Some("b"));
}

/// smartcase は強調表示にも効く。`*` から探したものは使わない（Vim と同じ）
#[test]
fn highlight_follows_the_case_options() {
    let mut vim = Harness::new("|Foo foo FOO");
    vim.keys("/foo<CR>");
    let ranges = |vim: &Harness| {
        vim.vim
            .search_highlight()
            .map(|highlight| highlight.ranges(&vim.text, 0..1, 100))
    };
    assert_eq!(ranges(&vim), Some(vec![0..3, 4..7, 8..11]));
    vim.keys("/Foo<CR>");
    assert_eq!(ranges(&vim), Some(vec![0..3]));
    vim.keys("0*");
    assert_eq!(ranges(&vim), Some(vec![0..3, 4..7, 8..11]));
    vim.keys(":set noic<CR>/foo<CR>");
    assert_eq!(ranges(&vim), Some(vec![4..7]));
}
