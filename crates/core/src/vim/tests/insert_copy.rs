//! Insert モードの `Ctrl-Y`（上の行の、カーソルと同じ見た目の列の文字を写す）。期待値は Neovim
//! （`nvim --clean --headless`。'autoindent' `tabstop=4` `expandtab`）で確かめた。

use super::Harness;
use crate::text::TextSource as _;
use crate::vim::ModeKind;

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str, &str)] = &[
    // 同じ列の文字。続けて打てば右へ進む
    ("abc\n|x", "i<C-y><Esc>", "abc\n|ax"),
    ("abcd\n|x", "A<C-y><C-y><Esc>", "abcd\nxb|c"),
    // 上の行が短い・上の行がない: 何も入れない
    ("a\nxy|z", "A<C-y><Esc>", "a\nxy|z"),
    ("|ab\nxyz", "i<C-y><Esc>", "|ab\nxyz"),
    ("ab\n|", "i<C-y><C-y><C-y><Esc>", "ab\na|b"),
    // 列がタブや全角の文字の途中なら、その文字。タブは `expandtab` でもタブのまま
    ("\tz\na|b", "i<C-y><Esc>", "\tz\na|\tb"),
    ("あい\na|b", "A<C-y><Esc>", "あい\nab|い"),
    ("あい\n|x", "a<C-y><Esc>", "あい\nx|あ"),
    // 自動で入れた字下げのあとでも、同じ列の文字（字下げは残る）
    ("    abc|", "o<C-y>x<Esc>", "    abc\n    a|x"),
    // `.` と回数付きの入力は、入れた文字を繰り返す（写し直さない）
    ("abcd\nx|y\nzzzz", "A<C-y><Esc>j.", "abcd\nxyc\nzzzz|c"),
    ("abcd\nx|y", "3A<C-y><Esc>", "abcd\nxycc|c"),
    // マクロはキーを打ち直す（再生するときの上の行を読む。`xyc` の 4 列目には何もない）
    ("abcd\nx|y\nzzz", "qaA<C-y><Esc>jq@a", "abcd\nxyc\nzz|z"),
    // 矩形の挿入では、ほかの行にも同じ文字を入れる
    ("abc\n|xy\nzw", "<C-v>jI<C-y><Esc>", "abc\n|axy\nazw"),
];

#[test]
fn behaves_like_neovim() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys:?} on {before:?}");
    }
}

/// 写すものがなくてもキーは受け取る（Linux の Ctrl-Y を、エディタコンポーネントのやり直すに渡さない）。
/// 選択があるときも何もしない
#[test]
fn the_key_is_taken_even_with_nothing_to_copy() {
    let mut vim = Harness::new("|ab\nxyz");
    vim.keys("i<C-y>");
    assert!(vim.last_handled);
    assert_eq!(vim.marked(), "|ab\nxyz");
    assert_eq!(vim.mode(), ModeKind::Insert);
    let mut vim = Harness::new("abc\nx|yz");
    vim.keys("i");
    vim.set_selection(4..6);
    vim.keys("<C-y>");
    assert!(vim.last_handled);
    assert_eq!(vim.text().whole(), "abc\nxyz");
}
