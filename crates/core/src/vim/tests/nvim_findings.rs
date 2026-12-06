//! Neovim との差分テスト（`against_nvim`。2026-12-06 に seed 1〜4 の 1500 件ずつ）で見つけて直したもの。
//! 期待値はすべて Neovim 0.12.6（`nvim --clean --headless`。差分テストと同じ設定）で確かめた。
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

/// 行をまたぐ `d$`（`2D` `d2$` `d2g_`）は、始まりが字下げの中で、終わりの後ろが空白だけなら行単位になる
/// （`:help d`）。そのあとのカーソルは、ほかの行単位の `d` と同じく `$` を打つ前に保っていた列（Neovim の
/// `nostartofline`。`$` が決める行末の列ではない）。`>` `<` は行単位にならず、行末の列のまま
#[test]
fn counted_line_end_delete_that_becomes_linewise_keeps_the_column_from_before_the_motion() {
    check(&[
        ("|abc\ndef\nghi", "2D", "|ghi"),
        ("|abc\ndef\n  ghi", "2D", "|  ghi"),
        ("  |abc\ndef\n  ghi", "2D", "  |ghi"),
        ("  |abc\ndef  \n  ghi", "2D", "  |ghi"),
        ("|\n\n  ", "2D", "|  "),
        ("  |abc\ndef\n  ghi", "d2$", "  |ghi"),
        ("  |abc\ndef\n  ghi", "d2g_", "  |ghi"),
        (
            ", bar| テスト。\nwhy?'\nテスト。\nテスト。",
            "{\"a3D",
            "|テスト。",
        ),
        // そのあとの上下の移動も、その列から
        ("  |abc\ndef\n  ghi\njklmnop", "2Dj", "  ghi\njk|lmnop"),
        ("    |abc\ndef\nx\nlonglong", "2Dj", "x\n|longlong"),
        // 行単位にならないものは変わらない
        ("ab|c\ndef\n  ghi", "2D", "a|b\n  ghi"),
        ("  |abc\ndef\n  ghi", "c2$Z<Esc>", "  |Z\n  ghi"),
        ("  |abc\ndef", ">2$", "      ab|c\n    def"),
        ("  |abc\ndef", ">2$j", "      abc\n    de|f"),
    ]);
}

/// Visual の `d` `y` `c` `>` `<`（矩形も）は、選択に当てたら打ちかけの回数とレジスタを捨てる（次のキーに
/// 残さない）。`"_` で当てたあとの `p` は、名前のないレジスタを貼る
#[test]
fn visual_operators_drop_the_pending_count_and_register() {
    check(&[
        ("|abcd\nefgh", "<C-v>j2dx", "|cd\nfgh"),
        ("|abcd\nefgh", "<C-v>j2yx", "|bcd\nefgh"),
        ("|abcd\nefgh", "<C-v>j2cZ<Esc>x", "|bcd\nZfgh"),
        ("|abcd\nefgh", "yl<C-v>j\"_dp", "b|acd\nfgh"),
        ("|abcd\nefgh", "yl<C-v>j\"_yp", "a|abcd\nefgh"),
        ("|abcd\nefgh", "yl<C-v>j\"_cZ<Esc>p", "Z|abcd\nZfgh"),
        ("|abcd\nefgh", "yl<C-v>j\"_>p", " |a   abcd\n    efgh"),
        ("|abcd\nefgh", "yl<C-v>j\"_<p", "a|abcd\nefgh"),
        ("|abcd\nefgh", "ylVj\"_>p", " |a   abcd\n    efgh"),
        ("|    abcd\nefgh", "ylvj\"_<p", "a| bcd\nefgh"),
        // 前から捨てていたもの
        ("|abcd\nefgh", "<C-v>j2xx", "|cd\nfgh"),
        ("|abcd\nefgh", "vj2dx", "|gh"),
        ("|abcd\nefgh", "yl<C-v>j\"_~p", "A|abcd\nEfgh"),
    ]);
}
