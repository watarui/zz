//! 印へ飛ぶ（`'a` `` `a `` `''` バッククォート 2 つ）ときの、飛ぶ前の位置の印 `''`。
//!
//! 飛ぶ前の位置を `''` に覚えるが、コマンドのあとのカーソルがその位置と同じ（動かなかった）なら、前の `''` のまま
//! にする（Neovim の `setpcmark` と `checkpcmark`）。オペレータを付けても同じ。
//! 期待値は Neovim（`nvim --clean --headless`）で確かめた。

use super::Harness;

const TEXT: &str = "|abcd\n  efgh\nijkl\nmnop";

/// （キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str)] = &[
    // `''` が今の行の最初の空白でない文字（カーソルの位置）へ戻ったら、`''` は前のまま（行末の位置へ戻れる）
    ("2G$ggj^''``", "abcd\n  efg|h\nijkl\nmnop"),
    ("2G$ggj^''''", "abcd\n  |efgh\nijkl\nmnop"),
    ("2G$ggj^''''``", "abcd\n  efg|h\nijkl\nmnop"),
    // 名前の付いた印でも同じ（印の位置にいて飛ぶと、`''` は前のまま）
    ("jmaGggj`a``", "abcd\n  efgh\nijkl\n|mnop"),
    ("jmaGggj^'a''", "abcd\n  efgh\nijkl\n|mnop"),
    // 動いたなら、動く前の位置を覚える
    ("jmaGggj'a``", "abcd\n|  efgh\nijkl\nmnop"),
    ("G''``", "abcd\n  efgh\nijkl\n|mnop"),
    // オペレータを付けても覚える（コマンドのあとのカーソルが動く前の位置なら、前のまま）
    ("Gky''``", "abcd\n  efgh\n|ijkl\nmnop"),
    ("3Gggjy''``", "abcd\n  efgh\n|ijkl\nmnop"),
    ("jmaGggjy'a``", "abcd\n  efgh\nijkl\n|mnop"),
    ("jmaGggd'a``", "ijkl\n|mnop"),
    ("jmaGggc'aX<Esc>``", "X\nijkl\n|mnop"),
    // Visual では、動かした端が動く前の位置と違えば覚える
    ("3Gggjv''<Esc>``", "abcd\n|  efgh\nijkl\nmnop"),
];

#[test]
fn jumping_to_a_mark_keeps_the_previous_context_mark_when_the_cursor_stays() {
    for (keys, after) in CASES {
        let mut vim = Harness::new(TEXT);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?}");
    }
}
