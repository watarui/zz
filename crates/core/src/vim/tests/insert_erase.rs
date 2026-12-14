//! Insert モードの `Ctrl-W`（単語を消す）と `Ctrl-U`（行頭まで消す）。期待値は Neovim
//! （`nvim --clean --headless`。'autoindent'）で確かめた。

use crate::text::TextSource as _;
use proptest::prelude::*;

use super::Harness;
use crate::vim::ModeKind;

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str, &str)] = &[
    // 語を消す。入力を始めた位置で 1 度止まり、もう 1 度押すとその先も消す
    ("    foo ba|r", "A<C-w><Esc>", "    foo| "),
    ("    foo ba|r", "A baz<C-w><Esc>", "    foo bar| "),
    ("    foo ba|r", "A baz<C-w><C-w><Esc>", "    foo ba|r"),
    ("    foo ba|r", "A baz<C-w><C-w><C-w><Esc>", "    foo| "),
    // 空白だけ・記号だけを打ったときも、入力の始まりで止まる
    ("    foo ba|r", "A  <C-w><Esc>", "    foo ba|r"),
    ("    foo ba|r", "A.,<C-w><Esc>", "    foo ba|r"),
    // 文字の種類が変わる所で止まる（ひらがなと漢字は別の語）
    (
        "    foo ba|r\nbaz",
        "A日本語<C-w><Esc>",
        "    foo ba|r\nbaz",
    ),
    (
        "    foo ba|r\nbaz",
        "Aかな漢字<C-w><Esc>",
        "    foo barか|な\nbaz",
    ),
    // 行頭まで消す。字下げの後ろにいれば字下げは残し、字下げの後ろからならそれも消す
    ("    foo ba|r", "A<C-u><Esc>", "   | "),
    ("    foo ba|r", "A xy<C-u><Esc>", "    foo ba|r"),
    ("    foo ba|r", "A xy<C-u><C-u><Esc>", "   | "),
    ("    foo ba|r\nbaz", "I<C-w><Esc>", "|foo bar\nbaz"),
    ("    foo ba|r\nbaz", "I<C-u><Esc>", "|foo bar\nbaz"),
    // 行頭では前の行とつなぐ
    ("    foo ba|r\nbaz", "jI<C-w><Esc>", "    foo ba|rbaz"),
    ("    foo ba|r\nbaz", "ji<C-w><Esc>", "    foo bar\n|z"),
    // 自動で入れた字下げも消せる
    (
        "    foo ba|r\nbaz",
        "oab<C-u><C-u>x<Esc>",
        "    foo bar\n|x\nbaz",
    ),
    ("    foo ba|r\nbaz", "o<C-w>x<Esc>", "    foo bar\n|x\nbaz"),
];

#[test]
fn behaves_like_neovim() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// テキストの先頭では何も消さず、Insert モードのまま（キーは受け取る。Linux の Ctrl-W でタブを閉じない）
#[test]
fn nothing_to_erase_at_the_start_of_the_text() {
    let mut vim = Harness::new("|foo");
    vim.keys("i<C-w>");
    assert_eq!(vim.marked(), "|foo");
    assert_eq!(vim.mode(), ModeKind::Insert);
    assert!(vim.last_handled);
}

/// 矢印で動いたら、入力の始まりは次に打った所（Neovim と同じ）
#[test]
fn arrows_move_the_start_of_the_insert() {
    // `A` で `bar` の後ろから入り、左へ 1 つ動いてから `xy` と打つ。`Ctrl-W` は打った `xy` を消して止まり、
    // もう 1 度押すと `ba` を消す（入力を始めた `bar` の後ろでは止まらない）
    let mut vim = Harness::new("foo ba|r");
    vim.keys("A<Left>xy<C-w>");
    assert_eq!(vim.marked(), "foo ba|r");
    vim.keys("<C-w><Esc>");
    assert_eq!(vim.marked(), "foo| r");
}

/// `Ctrl-W` `Ctrl-U` で入力の始まりより前を消したら、`.` とマクロはそのキーも打ち直す（Neovim と同じ。Backspace と
/// 同じ形: [`backspace_before_the_insert_is_repeated`]）。期待値は Neovim 0.13 で確かめた（差分テストの
/// `word_erase_before_typing_is_repeated` も比べる）
#[test]
fn erasing_before_the_insert_is_repeated() {
    for (before, keys, after) in [
        ("foo ba|r\nbaz qux", "A<C-w>X<Esc>j.", "foo X\nbaz |X"),
        ("foo ba|r\nbaz qux", "A<C-u>X<Esc>j.", "X\n|X"),
        (
            "    foo ba|r\n    baz qux",
            "A<C-u>X<Esc>j.",
            "    X\n    |X",
        ),
        ("foo ba|r\nbaz qux", "i<C-w>X<Esc>j.", "foo Xr\n|Xqux"),
        // 打った文字列を消して入力の始まりで止まり、もう 1 度押してその前も消す
        (
            "foo ba|r\nbaz qux",
            "A baz<C-w><C-w><C-w>X<Esc>j.",
            "foo X\nbaz |X",
        ),
        // `o` の自動の字下げを消す・行頭で前の行とつなぐ
        ("    a|b\n    c", "o<C-w>x<Esc>j.", "    ab\nx\n    c\n|x"),
        ("ab\nc|d\nef\ngh", "I<C-w>X<Esc>j.", "abXcd|Xef\ngh"),
        ("foo ba|r\nbaz qux", "qqA<C-w>X<Esc>jq@q", "foo X\nbaz |X"),
        ("foo ba|r\nbaz qux", "A<C-w>X<Esc>\".p", "foo |X\nbaz qux"),
        // 元に戻すは 1 回で入る前に戻る
        ("foo ba|r\nbaz qux", "A<C-w>X<Esc>u", "foo ba|r\nbaz qux"),
        ("foo ba|r\nbaz qux", "A<C-w>X<Esc>j.u", "foo X\nbaz |qux"),
        // 回数付きの入力は、消したあとに打った文字列だけを繰り返す（Neovim は `Ctrl-W` も繰り返して
        // `foo x`）
        ("foo ba|r\nbaz qux", "3A<C-w>x<Esc>", "foo xx|x\nbaz qux"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}

proptest! {
    /// どこで押しても落ちず、消すのはカーソルの前の、同じ行（行頭ならその直前の改行）だけ。
    /// カーソルの後ろは変わらない
    #[test]
    fn erasing_only_touches_text_before_the_cursor(
        text in "[a-c .あ漢\\n]{0,24}",
        at in 0usize..25,
        keys in prop::collection::vec(prop::sample::select(vec!["<C-w>", "<C-u>", "x", " ", "<Left>"]), 1..8),
    ) {
        let at = text.char_indices().map(|(offset, _)| offset).nth(at).unwrap_or(text.len());
        let mut vim = Harness::new(&format!("{}|{}", &text[..at], &text[at..]));
        vim.keys("i");
        for key in keys {
            let before = vim.text().whole().to_string();
            let cursor = vim.selection().start;
            vim.keys(key);
            prop_assert_eq!(vim.mode(), ModeKind::Insert);
            let after = vim.text().whole();
            if key.starts_with("<C-") {
                let end = vim.selection().start;
                prop_assert!(end <= cursor);
                // 後ろはそのまま、前は消した所まで
                prop_assert_eq!(&after[end..], &before[cursor..]);
                prop_assert_eq!(&after[..end], &before[..end]);
                // 行頭からでなければ、改行は消さない
                let line_start = before[..cursor].rfind('\n').map_or(0, |newline| newline + 1);
                if cursor > line_start {
                    prop_assert!(end >= line_start);
                }
            }
        }
    }
}

/// Insert モードの Delete（`<Del>`）はカーソルの後ろの 1 文字を消し、行末なら次の行をつなぐ（最後の行の行末では
/// 何もしない）。`.` とマクロは、Delete も繰り返す。期待値は Neovim 0.13 で確かめた
#[test]
fn delete_in_insert_mode_is_repeated() {
    for (before, keys, after) in [
        ("|abcdef", "ix<Del>y<Esc>l.", "xyx|ycdef"),
        ("|abcdef", "i<Del><Del><Esc>.", "|ef"),
        ("a|b\ncd", "a<Del><Esc>", "a|bcd"),
        ("ab\nc|d", "a<Del>Z<Esc>", "ab\ncd|Z"),
        // 回数付きの入力は、打った文字列だけを繰り返す（Neovim は Delete も繰り返して `xxxdef`）
        ("|abcdef", "3ix<Del><Esc>", "xx|xbcdef"),
        ("|abcdef", "qqix<Del><Esc>q0@q", "|xbcdef"),
        ("|abcdef", "ix<Del><Esc>u", "|abcdef"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}

/// Insert モードの Backspace で入力の始まりより前を消したら、`.` とマクロは Backspace も打ち直す（Neovim と同じ。
/// `Ctrl-W` `Ctrl-U` も同じ: [`erasing_before_the_insert_is_repeated`]）。
/// 期待値は Neovim 0.13 で確かめた（差分テストの `backspace_before_typing_is_repeated` も比べる）
#[test]
fn backspace_before_the_insert_is_repeated() {
    for (before, keys, after) in [
        ("abc|d\nefgh", "A<BS><BS>x<Esc>j.", "abx\nef|x"),
        ("a|b\nc", "o<BS>x<Esc>j.", "abx\nc|x"),
        ("abc|d\nefgh", "qqA<BS><BS>x<Esc>jq@q", "abx\nef|x"),
        // 打った文字を消して、さらに前を消す
        ("abc|d\nefgh", "Ay<BS><BS><BS>x<Esc>j.", "abx\nef|x"),
        // 元に戻すは 1 回で入る前に戻る
        ("abc|d", "A<BS><BS>x<Esc>u", "abc|d"),
        // 回数付きの入力は、打った文字列だけを繰り返す（Neovim は Backspace も繰り返して `x`）
        ("abc|d", "3A<BS><BS>x<Esc>", "abxx|x"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}
