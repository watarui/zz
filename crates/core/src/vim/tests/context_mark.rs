//! 飛ぶ移動（印へ飛ぶ `'a` `` `a `` `''` バッククォート 2 つ、`G` `gg` `{` `}` など）の、飛ぶ前の位置の印 `''`。
//!
//! 飛ぶ前の位置を `''` に覚えるが、コマンドのあとのカーソルがその位置と同じ（動かなかった）なら、前の `''` のまま
//! にする（Neovim の `setpcmark` と `checkpcmark`）。消さないオペレータ（`y` `>` など）を付けても同じ。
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

/// `G` `gg` `{` でも同じ: 動かなかったら前の `''` のまま。`y` `>` を付けても覚える（カーソルが戻れば前のまま）。
/// 行単位で消す `d` は、動く前の行ごと消えるので覚えない
#[test]
fn other_jumps_keep_the_previous_context_mark_when_the_cursor_stays() {
    const TEXT: &str = "|abcd\n  efgh\n\nijkl (x) y\nmnop";
    for (keys, after) in [
        ("jGG``", "abcd\n|  efgh\n\nijkl (x) y\nmnop"),
        ("jGgggg``", "abcd\n  efgh\n\nijkl (x) y\n|mnop"),
        ("Gkk{{``", "abcd\n  efgh\n|\nijkl (x) y\nmnop"),
        ("jGkyG``", "abcd\n|  efgh\n\nijkl (x) y\nmnop"),
        ("jGggyG``", "abcd\n  efgh\n\nijkl (x) y\n|mnop"),
        ("jGky{``", "abcd\n  efgh\n\n|ijkl (x) y\nmnop"),
        ("jGggjygg``", "abcd\n|  efgh\n\nijkl (x) y\nmnop"),
        ("jGk>gg``", "    abcd\n      efgh\n\n|    ijkl (x) y\nmnop"),
        ("jGggjdgg``", "\nijkl (x) y\n|mnop"),
        ("G3Gjd``", "abcd\n  efgh\n\n|mnop"),
    ] {
        let mut vim = Harness::new(TEXT);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?}");
    }
}
