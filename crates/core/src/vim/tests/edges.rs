//! 境目での振る舞い（空の行・最後の段落・回数付きの `t`・オペレータの重ね打ち・空の範囲など）。
//! ミューテーションテストで、テストのなかった分岐から見つけたもの

use super::Harness;
use crate::text::TextSource as _;
use crate::vim::{ModeKind, VimEffect};

/// 空の行で `dw` を打つと、その行の改行を消す（次の行の頭まで）
#[test]
fn dw_on_an_empty_line_removes_the_line_break() {
    let mut vim = Harness::new("|\nabc");
    vim.keys("dw");
    assert_eq!(vim.marked(), "|abc");
}

/// `2tx` は、2 つ目の `x` の手前で止まる（1 つ目の手前で止まり続けない）
#[test]
fn counted_till_skips_to_the_later_target() {
    let mut vim = Harness::new("|abxcdxe");
    vim.keys("2tx");
    assert_eq!(vim.marked(), "abxc|dxe");
    let mut vim = Harness::new("abxcdx|e");
    vim.keys("2Tx");
    assert_eq!(vim.marked(), "abx|cdxe");
}

/// 回数付きの `t` は、並んだ目当ての文字も 1 つずつ数える。隣を飛ばすのは回数なしの `;` `,` だけ（Vim と同じ）
#[test]
fn counted_till_counts_adjacent_targets() {
    let mut vim = Harness::new("|axxb");
    vim.keys("2tx");
    assert_eq!(vim.marked(), "a|xxb");
    let mut vim = Harness::new("|abxcxd");
    vim.keys("tx");
    assert_eq!(vim.marked(), "a|bxcxd");
    vim.keys("2;");
    assert_eq!(vim.marked(), "abx|cxd");
}

/// `}` は最後の段落なら末尾の文字まで、`d}` は末尾まで消す
#[test]
fn paragraph_forward_in_the_last_paragraph_goes_to_the_end() {
    let mut vim = Harness::new("|one\ntwo");
    vim.keys("}");
    assert_eq!(vim.marked(), "one\ntw|o");
    let mut vim = Harness::new("|one\ntwo");
    vim.keys("d}");
    assert_eq!(vim.marked(), "|");
}

/// `{` は最初の段落なら先頭の行の頭へ（`}` と違い、行の末尾へは行かない）
#[test]
fn paragraph_backward_in_the_first_paragraph_goes_to_the_start() {
    let mut vim = Harness::new("one\nt|wo");
    vim.keys("{");
    assert_eq!(vim.marked(), "|one\ntwo");
}

/// `}` は次の空の行の頭で止まる（最後の段落でなければ）
#[test]
fn paragraph_forward_stops_at_the_next_blank_line() {
    let mut vim = Harness::new("|one\n\ntwo");
    vim.keys("}");
    assert_eq!(vim.marked(), "one\n|\ntwo");
}

/// テキストが改行で終わる（最後の行が空）なら、`}` はその空の行の頭へ
#[test]
fn paragraph_forward_to_a_trailing_empty_line() {
    let mut vim = Harness::new("|one\ntwo\n");
    vim.keys("d}");
    assert_eq!(vim.text().whole(), "");
}

/// `Ctrl-U` は上へ、`Ctrl-D` は下へ、半画面ぶん表示を動かすよう頼む
#[test]
fn half_page_scrolls_in_the_direction_of_the_key() {
    let text = "line\n".repeat(40);
    let mut vim = Harness::new(&format!("{}|{}", "line\n".repeat(20), &text[100..]));
    vim.viewport.page_lines = 10;
    vim.control('u');
    vim.control('d');
    let scrolls: Vec<isize> = vim
        .others
        .iter()
        .filter_map(|effect| match effect {
            VimEffect::ScrollLines(lines) => Some(*lines),
            _ => None,
        })
        .collect();
    assert_eq!(scrolls, [-5, 5]);
}

/// 違うオペレータを続けて打つ（`yd` `dy`）と、打ちかけを取り消す（あとのオペレータを行に当てない）
#[test]
fn different_operators_in_a_row_cancel_the_pending_one() {
    for keys in ["yd", "dy"] {
        let mut vim = Harness::new("|abc\ndef");
        vim.keys(keys);
        assert_eq!(vim.marked(), "|abc\ndef", "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
        // 取り消したあとは、ふつうにキーが効く
        vim.keys("j");
        assert_eq!(vim.marked(), "abc\n|def", "{keys}");
    }
}

/// 何も消さないオペレータ（行頭での `d0`）は、レジスタを上書きしない
#[test]
fn deleting_nothing_keeps_the_register() {
    let mut vim = Harness::new("|abc def");
    vim.keys("yiw");
    vim.keys("0d0");
    vim.keys("$p");
    assert_eq!(vim.text().whole(), "abc defabc");
}

/// `yk` は上の行から 2 行をヤンクし、カーソルを上の行の同じ列へ動かす
#[test]
fn yank_upward_moves_the_cursor_to_the_first_line() {
    let mut vim = Harness::new("abc\nd|ef");
    vim.keys("yk");
    assert_eq!(vim.marked(), "a|bc\ndef");
}

/// `di<` は山かっこの中を消す
#[test]
fn angle_bracket_text_object() {
    let mut vim = Harness::new("x <a|bc> y");
    vim.keys("di<");
    assert_eq!(vim.marked(), "x <|> y");
    let mut vim = Harness::new("x <a|bc> y");
    vim.keys("da>");
    assert_eq!(vim.marked(), "x | y");
}

/// オペレータのあとの `r` `m` `Z` `gv` はオペレータごと取り消す（次のキーは新しいコマンド）。`Ctrl-V` は範囲を
/// 矩形にしてオペレータを待ったまま（続く `x` がオペレータごと取り消す。Neovim と同じ）
#[test]
fn keys_that_cannot_follow_an_operator_cancel_it() {
    for keys in ["drx", "dmx"] {
        let mut vim = Harness::new("|abc");
        vim.keys(keys);
        assert_eq!(vim.marked(), "|bc", "{keys}");
    }
    let mut vim = Harness::new("|abc");
    vim.keys("dZZ");
    assert_eq!(vim.others, Vec::new(), "書いて閉じない");
    let mut vim = Harness::new("|abc");
    vim.keys("d<C-v>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    vim.keys("x");
    assert_eq!(vim.marked(), "|abc");
    vim.keys("x");
    assert_eq!(vim.marked(), "|bc");
    let mut vim = Harness::new("a|bc");
    vim.keys("vl<Esc>dgv");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// Visual モードで `f` のあとの Esc は `f` だけを取り消し、選択は続ける
#[test]
fn escape_while_waiting_for_a_character_keeps_visual_mode() {
    let mut vim = Harness::new("a|bc");
    vim.keys("vf<Esc>");
    assert_eq!(vim.mode(), ModeKind::Visual);
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// Visual モードでは `Ctrl-R`（やり直す）は効かない
#[test]
fn redo_only_in_normal_mode() {
    let mut vim = Harness::new("|ab");
    vim.keys("xu");
    vim.keys("v<C-r>");
    assert_eq!(vim.text().whole(), "ab");
}

/// 前置き・1 文字を待つキー・オペレータ（とテキストオブジェクトの `i`）のあとの Ctrl のキーは、それだけを
/// 打ったのと同じに効き、打ちかけは残らない。Neovim 0.13.0 はどれも何もしないが、追わないと決めた違い
/// （表の `Ctrl-R` のオペレータのあとの行）
#[test]
fn a_control_key_after_a_pending_key_works_as_if_typed_alone() {
    for keys in ["g<C-r>", "]<C-r>", "f<C-r>", "q<C-r>", "d<C-r>", "di<C-r>"] {
        let mut vim = Harness::new("|ab");
        vim.keys("xu");
        vim.keys(keys);
        assert_eq!(vim.text().whole(), "b", "{keys}");
        assert_eq!(vim.vim.pending_keys(), "", "{keys}");
    }
    let mut vim = Harness::new("x |5 y");
    vim.keys("g<C-a>");
    assert_eq!(vim.text().whole(), "x 6 y");
}

/// `g Ctrl-O` も `Ctrl-O` だけを打ったのと同じく、ジャンプリストを戻る（Neovim 0.13.0 は何もしない。上と同じく
/// 追わないと決めた違い）
#[test]
fn g_and_ctrl_o_jumps_back_as_ctrl_o_alone() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("3Gg<C-o>");
    assert_eq!(vim.marked(), "|a\nb\nc\nd");
    assert_eq!(vim.vim.pending_keys(), "");
}

/// 空の行の `a` は行頭に入る（次の行へ進まない）。何も打たずに抜けたら 1 文字左（回数があっても）
#[test]
fn append_on_an_empty_line_and_without_typing() {
    let mut vim = Harness::new("|\nb");
    vim.keys("ax<Esc>");
    assert_eq!(vim.marked(), "|x\nb");
    let mut vim = Harness::new("a|bc");
    vim.keys("3a<Esc>");
    assert_eq!(vim.marked(), "a|bc");
}

/// `jk` で抜けても、回数付きの `o` は同じ行を足す
#[test]
fn counted_open_line_left_with_jk() {
    let mut vim = Harness::new("a|b\ncd");
    vim.keys("3oxjk");
    assert_eq!(vim.marked(), "ab\nx\nx\n|x\ncd");
    let mut vim = Harness::new("a|b");
    vim.keys("3ixjk");
    assert_eq!(vim.marked(), "axx|xb");
    // テキストの先頭の `O` も同じ（`3Ox<Esc>` `3O<Esc>` と同じ。Neovim で確かめた）
    let mut vim = Harness::new("|ab");
    vim.keys("3Oxjk");
    assert_eq!(vim.marked(), "x\nx\n|x\nab");
    let mut vim = Harness::new("|ab");
    vim.keys("3Ojk");
    assert_eq!(vim.marked(), "\n\n|\nab");
}

/// `ge` は単語の、`gE` は空白で区切った語の終わりへ戻る
#[test]
fn ge_and_upper_ge() {
    let mut vim = Harness::new("x a-|b");
    vim.keys("ge");
    assert_eq!(vim.marked(), "x a|-b");
    let mut vim = Harness::new("x a-|b");
    vim.keys("gE");
    assert_eq!(vim.marked(), "|x a-b");
}

/// `Y` はカーソルから行末までをヤンクする（Neovim と同じく `y$`。Vim の `yy` ではない）
#[test]
fn upper_y_yanks_to_the_end_of_the_line() {
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("Yjp");
    assert_eq!(vim.marked(), "ab\nca|bd");
}

/// `.` は記録した位置の動き（`A` で行末へ）も繰り返す
#[test]
fn repeat_moves_like_the_recorded_keys() {
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("Ax<Esc>j0.");
    assert_eq!(vim.marked(), "abx\ncd|x");
    let mut vim = Harness::new("|ab cd\nef gh");
    vim.keys("cwX<Esc>j0.");
    assert_eq!(vim.marked(), "X cd\n|X gh");
}

/// Visual モードの `s`（消して入力）・`J`（選んだ行をつなぐ）・`n` `N`（選択を次の一致まで広げる）
#[test]
fn visual_commands() {
    let mut vim = Harness::new("a|bcd");
    vim.keys("vls<Esc>");
    assert_eq!(vim.marked(), "|ad");
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("VjjJ");
    assert_eq!(vim.marked(), "a b| c\nd");
    let mut vim = Harness::new("a\n|b\nc\nd\ne");
    vim.keys("VjJ");
    assert_eq!(vim.marked(), "a\nb| c\nd\ne");
    let mut vim = Harness::new("|a b b");
    vim.keys("/");
    vim.command_line("b");
    vim.keys("0vnd");
    assert_eq!(vim.marked(), "| b");
    let mut vim = Harness::new("|a b b");
    vim.keys("/");
    vim.command_line("b");
    vim.keys("$vNd");
    assert_eq!(vim.marked(), "a| ");
}

/// 入力途中のキーがあるときの Shift + 矢印はエディタに任せる（Visual にしない）
#[test]
fn shift_arrow_with_a_pending_key_is_left_to_the_editor() {
    let mut vim = Harness::new("|abc");
    vim.keys("d<S-Right>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert!(!vim.last_handled);
}

/// 矩形の `<` は、タブを 1 段として消す
#[test]
fn block_outdent_removes_a_tab_as_one_step() {
    let mut vim = Harness::new("a|\t\tb\nc\t\td");
    vim.keys("<C-v>j<");
    assert_eq!(vim.marked(), "a|\tb\nc\td");
}

/// Normal の Space と Backspace は、`l` と `h` と同じく行の端で止まる（Neovim は 'whichwrap' の既定で次の行・
/// 前の行へ移る。Neovim と違えている）
#[test]
fn space_and_backspace_stop_at_the_line_ends() {
    for (text, keys, expected) in [
        ("ab|c\ndef", " ", "ab|c\ndef"),
        ("abc\n|def", "<BS>", "abc\n|def"),
        ("a|bc\ndef", "  ", "ab|c\ndef"),
    ] {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}
