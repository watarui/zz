//! Neovim と違っていた小さな動き。期待値はすべて Neovim（`nvim --clean --headless`）で確かめた。
//!
//! `marked` の `|` はカーソル。

use super::Harness;

/// `(テキスト, キー, 結果)` を順に確かめる
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}

// MARK: オペレータのあとの `z`

/// オペレータのあとの `z` は次のキーまで読んで、打ちかけごと捨てる（スクロールもしない）
#[test]
fn z_after_an_operator_takes_the_next_key_and_cancels() {
    check(&[
        ("a|bcb", "dztbx", "|bcb"),
        ("a|bcb", "dzzx", "a|cb"),
        ("a|bcb", "dzlx", "a|cb"),
        ("a|bcb", "dzx", "a|bcb"),
        ("a|bcb\ncd", "dzjx", "a|cb\ncd"),
        ("a|bcb", "2dzlx", "a|cb"),
        ("a|bcb", "dzl.", "a|bcb"),
    ]);
    let mut vim = Harness::new("a|bcb");
    vim.keys("dzt");
    assert_eq!(vim.others, Vec::new());
}
