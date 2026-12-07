//! 改行で終わるテキストの後ろの空の行（終わりの空の行）を、行として数えるか。
//!
//! ファイルを開いただけなら数えない（Neovim がファイルを読んだときと同じく、最後の改行は最後の行の終わりの印）。
//! カーソルが 1 度でも乗ったら、利用者が足した行として覚えて数える。テキストが改行で終わらなくなったとき・
//! ファイルを読み直したときに忘れる。
//!
//! 期待値は `nvim --clean --headless` で確かめた（改行で終わらないテキストは、空のファイルか、同じ行の
//! ファイルから打ち始めて同じバッファにした）

use super::Harness;
use crate::vim::Event;

/// 新しいタブで打って足した終わりの空の行は、カーソルが離れても行のまま（`k` で上がって `j` で戻れる。
/// Neovim は空のファイルから同じキーで同じ行とカーソル）
#[test]
fn an_empty_last_line_the_cursor_has_been_on_stays_a_line() {
    for (keys, expected) in [
        ("iabcdefghij<CR><Esc>kj", "abcdefghij\n|"),
        ("iabc<CR><Esc>kG", "abc\n|"),
        ("iabc<CR><Esc>kw", "abc\n|"),
        ("iabc<CR><Esc>k}", "abc\n|"),
        ("iabc<CR><Esc>kxj", "bc\n|"),
        ("iabc<CR><Esc>kJ", "ab|c"),
        ("iabc<CR><Esc>kdd", "|"),
        ("iabc<CR><Esc>kjdd", "|abc"),
        ("iabc<CR><Esc>kyyGp", "abc\n\n|abc"),
        ("iabc<CR><Esc>kGo<Esc>", "abc\n\n|"),
        // `:g` の範囲（`%`）にも入る
        ("iabc<CR><Esc>k:g/^$/d<CR>", "|abc"),
    ] {
        let mut vim = Harness::new("|");
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{keys}");
    }
}

/// `.` とマクロの再生も、覚えた行を行として数える（Neovim は `abc` のファイルから同じキーで同じ行とカーソル）
#[test]
fn repeating_and_replaying_count_the_remembered_line() {
    for (keys, expected) in [
        ("o<Esc>kJ", "ab|c"),
        ("o<Esc>k.G", "abc\n\n|"),
        ("qqo<Esc>kq@qG", "abc\n\n|"),
    ] {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{keys}");
    }
}

/// Insert モードで、Vim の外（矢印・マウス）でカーソルが終わりの空の行から離れても、その行を覚える
/// （Neovim は `iabc<CR><Up><Esc>j` で 2 行目）。マウスで終わりの空の行を押して乗ったときも覚える
#[test]
fn moving_off_the_empty_last_line_outside_vim_in_insert_mode_remembers_it() {
    // 上の矢印は Vim が受け取らずエディタが動かす（Vim はキーを受けたとき、まだ空の行にいるカーソルを見る）
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR><Up>");
    vim.selection = 0..0;
    vim.handle(Event::InsertCursorMoved { from: 4 });
    vim.keys("<Esc>j");
    assert_eq!(vim.marked(), "abc\n|");
    // マウスで上の行を押した（キーは届かず、動いたことだけを知らせる）
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR>");
    vim.selection = 1..1;
    vim.handle(Event::InsertCursorMoved { from: 4 });
    vim.keys("<Esc>j");
    assert_eq!(vim.marked(), "abc\n|");
    // ファイルから開いたテキストでも、Insert モードでマウスで押して乗れば覚える
    let mut vim = Harness::new("|abc\n");
    vim.keys("A");
    vim.selection = 4..4;
    vim.handle(Event::InsertCursorMoved { from: 3 });
    vim.keys("<Esc>kj");
    assert_eq!(vim.marked(), "abc\n|");
}

/// テキストが改行で終わらなくなったら忘れる。あとで改行で終わっても、カーソルが乗るまでは行として数えない
/// （`d` を打つ前は終わりの空の行にいた。`gg<C-v>j$d` で 2 行とも空にしても、`j` は動かない。Neovim は 2 行目へ
/// 動く。台帳の `Skip::EmptyLastLine`）
#[test]
fn the_empty_last_line_is_forgotten_once_the_text_stops_ending_with_a_newline() {
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR>d<Esc>gg<C-v>j$dj");
    assert_eq!(vim.marked(), "|\n");
}

/// ファイルを読み直したら忘れる（ファイルから開いただけのテキストと同じく、`j` `G` は最後の空の行へ行かない）
#[test]
fn reloading_forgets_the_empty_last_line() {
    let mut vim = Harness::new("ab|c");
    vim.keys("o<Esc>k");
    vim.vim.text_reloaded();
    vim.keys("jG");
    assert_eq!(vim.marked(), "|abc\n");
}

/// Normal モードでマウスが終わりの空の行を押したとき、覚えていればそこに置く。覚えていなければ（ファイルから
/// 開いただけ）最後の行の頭へ置き直す（Shell が置き直してから Vim に知らせる）
#[test]
fn a_click_on_a_remembered_empty_last_line_stays_there() {
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR><Esc>k");
    assert_eq!(vim.vim.off_trailing_line(&vim.text, 4), 4);
    let opened = Harness::new("|abc\n");
    assert_eq!(opened.vim.off_trailing_line(&opened.text, 4), 0);
}
