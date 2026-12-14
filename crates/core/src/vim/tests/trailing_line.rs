//! 改行で終わるテキストの後ろの空の行（終わりの空の行）を、行として数えるか。
//!
//! ファイルを開いただけなら数えない（Neovim がファイルを読んだときと同じく、最後の改行は最後の行の終わりの印）。
//! カーソルが 1 度でも乗ったら、利用者が足した行として覚えて数える。改行で終わらなかったテキストが Vim の編集で
//! 改行で終わったときも覚える。テキストが改行で終わらなくなったとき・ファイルを読み直したときに忘れる。
//!
//! 期待値は `nvim --clean --headless` で確かめた（改行で終わらないテキストは、空のファイルか、同じ行の
//! ファイルから打ち始めて同じバッファにした）

use super::Harness;
use crate::text::StringText;
use crate::vim::state::{Register, RegisterKind};
use crate::vim::{Event, SelectionHead};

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

/// 改行で終わらなかったテキストが Vim の編集で改行で終わったら、カーソルが乗っていなくても、その後ろの空の行を
/// 覚える（Neovim はどれも同じキーで同じ行とカーソル。`]<Space>` は空の行を下に足し、カーソルは動かない）
#[test]
fn an_empty_last_line_made_by_a_vim_edit_stays_a_line() {
    for (marked, keys, expected) in [
        ("|abc", "] j", "abc\n|"),
        // 空のテキストの上に行を開く・行単位のレジスタを上に貼る
        ("|", "Ofoo<Esc>j", "foo\n|"),
        ("|", "ifoo<Esc>yyddPj", "foo\n|"),
        // 矩形で 2 行とも空にする
        ("|ab\ncd", "<C-v>j$dj", "\n|"),
        // 改行で終わるようになったあとで乗っていない行も、`G` で行ける
        ("|abc", "] G", "abc\n|"),
        // `.` とマクロの再生でも同じ（Neovim は `]<Space>u.j` と `qq]<Space>qu@qj` で 2 行目）
        ("|abc", "] u.j", "abc\n|"),
        ("|abc", "qq] qu@qj", "abc\n|"),
    ] {
        let mut vim = Harness::new(marked);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{marked:?} {keys}");
    }
}

/// 行単位の Visual で行として数えている終わりの空の行まで選んで貼ると、その行も貼ったもので置き換わる（その行には
/// 改行がないので、貼ったものの後ろに空の行が残らない。Neovim はどれも同じキーで同じ行とカーソル）
#[test]
fn putting_over_lines_through_the_empty_last_line_replaces_it() {
    for (marked, keys, expected) in [
        ("|abc", "yl] VGgp", "|a"),
        ("|abc", "yl] VGp", "|a"),
        ("|abc", "yl] jVp", "abc\n|a"),
        ("|abc", "yl] jVgp", "abc\n|a"),
        ("|abc", "yyp] VGp", "abc\n|abc"),
        // 終わりの空の行を選ばなければ、その行は残る
        ("|abc", "yl] Vp", "|a\n"),
    ] {
        let mut vim = Harness::new(marked);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{marked:?} {keys}");
    }
}

/// 先に単語のない `e` `E` は、最後の行が空ならその行に着いて失敗する（Neovim はどれも同じキーで同じ行とカーソル。
/// オペレータはその行まで当て、マクロの再生は止まる）
#[test]
fn a_word_end_without_a_word_ahead_reaches_the_empty_last_line() {
    for (marked, keys, expected) in [
        ("ab|c", "] e", "abc\n|"),
        ("ab|c", "2] e", "abc\n\n|"),
        (" | ", "] 2E", "  \n|"),
        ("ab|c\n", "] e", "abc\n|\n"),
        ("a|bc", "] d2e", "|a"),
        ("|\n", "] dvE", "|\n"),
        ("|abc", "] qqea.<Esc>q@q", "abc.\n|"),
    ] {
        let mut vim = Harness::new(marked);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{marked:?} {keys}");
    }
}

/// 編集の前から改行で終わっていたテキスト（ファイルから開いたもの）は、編集で改行で終わったままでも、後ろの空の
/// 行を行として数えない（Neovim は `abc` と改行のファイルで `yyp` のあと、`j` `G` とも 2 行目のまま）
#[test]
fn an_edit_of_a_text_ending_with_a_newline_adds_no_empty_line() {
    for keys in ["yypj", "yypkG"] {
        let mut vim = Harness::new("|abc\n");
        vim.keys(keys);
        assert_eq!(vim.marked(), "abc\n|abc\n", "{keys}");
    }
}

/// Visual Line の `@` で、マクロが行を消して選んだ行の番号がテキストより後ろになったら、Vim が数える最後の行で
/// 再生する（数えていない終わりの空の行では再生しない。Neovim は改行で終わるファイルの `qqddqVG@q` で全部消す）
#[test]
fn a_macro_over_lines_does_not_play_on_the_uncounted_empty_last_line() {
    for (before, keys, expected) in [
        ("|a\nb\nc\n", "qqddqVG@q", "|"),
        ("  |//\n\n(b\n", "qqddqVj@q", "|"),
        ("|a\nb\nc\nd\n", "qqddqVG@q", "|"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{keys} on {before:?}");
    }
}

/// Vim が数える行が空の 1 行だけなら、行単位の `d` はテキストを変えず、元に戻す段も作らない。レジスタには
/// 空の行が入る（Neovim の `del_lines` は空のバッファでは何もしない。改行で終わるファイルの `\n` に `dd` を
/// しても `\n` のまま書き出し、`changenr()` は 0 のまま）
#[test]
fn dd_on_the_only_empty_line_leaves_it() {
    let mut vim = Harness::new("|\n");
    vim.keys("dd");
    assert_eq!(vim.marked(), "|\n");
    vim.keys("p");
    assert_eq!(vim.marked(), "\n|\n");
    vim.keys("uu");
    assert_eq!(vim.marked(), "|\n");
}

/// `:d` も、Vim が数える行が空の 1 行だけなら何もしない（Neovim の `:d` は `dd` と同じ `del_lines`）
#[test]
fn ex_delete_on_the_only_empty_line_leaves_it() {
    let mut vim = Harness::new("|\n");
    vim.keys(":d<CR>");
    assert_eq!(vim.marked(), "|\n");
}

/// `:g/…/d` で Vim が数える行を全部消すとき、最後の行が空なら、その行は残す（Neovim は行ごとに `:d` を当て、
/// 空の 1 行だけになったバッファの `:d` は何もしない。改行で終わるファイルの `a\n\n` に `:g/^/d` で `\n`、
/// `\na\n` なら空のファイル）
#[test]
fn global_delete_of_every_line_keeps_an_empty_last_line() {
    for (before, expected) in [("|\n", "|\n"), ("|a\n\n", "|\n"), ("|\na\n", "|")] {
        let mut vim = Harness::new(before);
        vim.keys(":g/^/d<CR>");
        assert_eq!(vim.marked(), expected, "{before:?}");
    }
}

/// マクロで行を消していって空の 1 行だけになったら、残りの行の `dd` は何もしない（Neovim は改行で終わる
/// ファイルの `"\n\nx"` に `qqddqVgg@q` で `\n` を書き出す）
#[test]
fn a_macro_over_lines_leaves_the_only_empty_line() {
    let mut vim = Harness::new("\n\n|x\n");
    vim.keys("qqddqVgg@q");
    assert_eq!(vim.marked(), "|\n");
}

/// 元に戻す・やり直すは Vim の編集に数えない。やり直して改行で終わっても、カーソルが乗るまでは後ろの空の行を
/// 行として数えない（Neovim は `]<Space>u<C-r>j` で 2 行目へ動く。Neovim と違えている）
#[test]
fn redoing_does_not_bring_back_the_empty_last_line() {
    let mut vim = Harness::new("|abc");
    vim.keys("] u<C-r>j");
    assert_eq!(vim.marked(), "|abc\n");
}

/// テキストが改行で終わらなくなったら忘れる。あとで Vim の外の編集（表表示・AI バーなど）で改行で終わっても、
/// カーソルが乗るまでは行として数えない
#[test]
fn the_empty_last_line_is_forgotten_once_the_text_stops_ending_with_a_newline() {
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR><Esc>kJ0");
    assert_eq!(vim.marked(), "|abc");
    vim.text = StringText::new("abc\n".to_string());
    vim.keys("j");
    assert_eq!(vim.marked(), "|abc\n");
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
/// 開いただけ）最後の行の頭へ置き直す（Shell が置き直してから Vim に知らせる）。Vim の編集で足した行は、
/// 次のキーを打つ前に押してもそこに置く
#[test]
fn a_click_on_a_remembered_empty_last_line_stays_there() {
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR><Esc>k");
    assert_eq!(vim.vim.off_trailing_line(&vim.text, 4), 4);
    let opened = Harness::new("|abc\n");
    assert_eq!(opened.vim.off_trailing_line(&opened.text, 4), 0);
    let mut added = Harness::new("|abc");
    added.keys("] ");
    assert_eq!(added.vim.off_trailing_line(&added.text, 4), 4);
}

/// Vim の外で最後の改行まで選んだ（すべてを選択・終わりまでのドラッグ）なら、選択はエディタの描く終わりの空の行まで
/// 届いているので、その Visual モードの間は `d` で最後の改行まで消す（`o` で端を入れ替えても。`gv` で選び直しても、
/// 選び直した選択は終わりの空の行まで届くので同じ）。終わりの空の行は覚えない: Visual モードを抜けたら `G` `Go` も、
/// Vim のキーで選んだ選択も前のまま（最後の行の改行は消さない。Neovim と同じ）
#[test]
fn a_selection_outside_vim_through_the_final_newline_does_not_remember_the_empty_last_line() {
    let select = |range: std::ops::Range<usize>| {
        let mut vim = Harness::new("|abc\ndef\n");
        vim.selection = range;
        vim.handle(Event::SelectionChanged);
        vim
    };
    let mut vim = select(0..8);
    vim.keys("d");
    assert_eq!(vim.marked(), "|");
    let mut vim = select(0..8);
    vim.keys("od");
    assert_eq!(vim.marked(), "|");
    let mut vim = select(4..8);
    vim.keys("<Esc>G");
    assert_eq!(vim.marked(), "abc\nde|f\n");
    let mut vim = select(0..8);
    vim.keys("<Esc>Go");
    assert_eq!(vim.marked(), "abc\ndef\n|\n");
    let mut vim = select(0..8);
    vim.keys("<Esc>gg0vG$d");
    assert_eq!(vim.marked(), "|\n");
    let mut vim = select(0..8);
    vim.keys("<Esc>gvd");
    assert_eq!(vim.marked(), "|");
    let mut vim = select(0..7);
    vim.keys("d");
    assert_eq!(vim.marked(), "|\n");
    let mut vim = select(0..7);
    vim.keys("<Esc>G");
    assert_eq!(vim.marked(), "abc\nde|f\n");
    let mut vim = Harness::new("|abc\ndef\n");
    vim.keys("vG$d");
    assert_eq!(vim.marked(), "|\n");
}

/// Visual モードの途中で Vim の外から最後の改行まで選んでも同じ: Vim のキーで選んだ範囲と同じ（`ggvG$` のあとの
/// すべてを選択）でも、下から上へ引っ張った後ろ向きの選択でも、`d` は最後の改行まで消す
#[test]
fn a_selection_outside_vim_during_visual_mode_reaches_the_final_newline() {
    let reselect = |before: &str, range: std::ops::Range<usize>, head: SelectionHead| {
        let mut vim = Harness::new("|abc\ndef\n");
        vim.keys(before);
        vim.selection = range;
        vim.head = head;
        vim.handle(Event::SelectionChanged);
        vim.keys("d");
        vim.marked()
    };
    for before in ["ggvG$", "v", "Vj", "Gvgg0"] {
        for head in [SelectionHead::End, SelectionHead::Start] {
            assert_eq!(reselect(before, 0..8, head), "|", "{before} {head:?}");
        }
    }
    // 後ろ向きでも、最後の改行まで届かなければ最後の行の改行は消さない
    assert_eq!(reselect("v", 0..7, SelectionHead::Start), "|\n");
    // Normal から後ろ向きに選んでも同じ
    let mut vim = Harness::new("|abc\ndef\n");
    vim.selection = 4..8;
    vim.head = SelectionHead::Start;
    vim.handle(Event::SelectionChanged);
    vim.keys("d");
    assert_eq!(vim.marked(), "abc\n|");
}

/// 行として数えている終わりの空の行まで行単位で取ったら、レジスタにもその行を入れる（Neovim は `abc` で
/// `]<Space>yG` `]<Space>VGy` `]<Space>dG` のどれも `"abc\n\n"`。`yl]<Space>VGp` で置き換えたものも同じで、
/// そのあとの `p` は空の行まで貼る）
#[test]
fn taking_lines_through_a_counted_empty_last_line_keeps_it_in_the_register() {
    for (keys, expected) in [
        ("] yG", "|abc\n"),
        ("] VGy", "|abc\n"),
        ("] dG", "|"),
        ("yl] VGp", "|a"),
        ("yl] VGpp", "a\n|abc\n"),
    ] {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{keys}");
        assert_eq!(
            vim.vim.memory.registers.unnamed,
            Some(Register {
                text: "abc\n\n".to_string(),
                kind: RegisterKind::Linewise,
            }),
            "{keys}"
        );
    }
}

/// Insert モードの下の矢印は、改行で終わるテキストの最後の行から、その後ろの空の行（行として数えていない）へ動かない
/// （Neovim にはその行がない）。Enter で足して覚えている空の行へは動く
#[test]
fn down_in_insert_mode_does_not_move_onto_the_uncounted_empty_last_line() {
    for (before, keys, after) in [
        ("abc\n|def\n", "A<Down>Z<Esc>", "abc\ndef|Z\n"),
        ("|abc\n", "i<Down>Z<Esc>", "|Zabc\n"),
        // 上の行からは動く
        ("a|bc\ndef\n", "i<Down>Z<Esc>", "abc\nd|Zef\n"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
    // Enter で足した空の行は覚えているので、戻れる
    let mut vim = Harness::new("|");
    vim.keys("iabc<CR><Up>");
    vim.selection = 0..0;
    vim.handle(Event::InsertCursorMoved { from: 4 });
    vim.keys("<Down>Z<Esc>");
    assert_eq!(vim.marked(), "abc\n|Z");
}
