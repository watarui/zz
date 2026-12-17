//! 貼り付け・レジスタ・短い編集（`r` `~` `J` `Ctrl-A` `]<Space>`）

use crate::next::harness::Harness;
use crate::next::machine::Taken;

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`。期待値は Neovim（`nvim --clean --headless`）で確かめた
const REGISTER_CASES: &[(&str, &str, &str)] = &[
    // 名前のレジスタに書いたものは、名前のないレジスタにも入る（`p` で貼れる）
    ("|foo\nbar\nbaz", "\"ayyjp", "foo\nbar\n|foo\nbaz"),
    // ほかで消しても、名前のレジスタは変わらない
    ("|foo\nbar\nbaz", "\"ayyjdd\"ap", "foo\nbaz\n|foo"),
    // `"0` は名前を付けずにヤンクしたもの（消しても変わらない）
    ("|foo\nbar\nbaz", "yyjdd\"0p", "foo\nbaz\n|foo"),
    (
        "|foo bar\nbaz qux\nend",
        "yyj\"add\"0p",
        "foo bar\nend\n|foo bar",
    ),
    // 名前を付けたヤンクは `"0` を変えない
    (
        "|foo bar\nbaz qux\nend",
        "\"addyy\"ap",
        "baz qux\n|foo bar\nend",
    ),
    // 大文字は後ろに足す。どちらかが行単位なら行単位
    (
        "|foo\nbar\nbaz",
        "\"ayyj\"Ayy\"ap",
        "foo\nbar\n|foo\nbar\nbaz",
    ),
    // `"_` は何も覚えない（名前のないレジスタもそのまま）
    ("|foo bar\nbaz", "\"ayy\"_ddp", "baz\n|foo bar"),
    ("|foo bar\nbaz qux\nend", "\"_yyp", "|foo bar\nbaz qux\nend"),
    ("|foo bar\nbaz", "\"_p", "|foo bar\nbaz"),
    // 回数は `"a` の前でも後ろでもよい
    ("|foo\nbar\nbaz", "2\"ayyG\"Ap", "foo\nbar\nbaz\n|foo\nbar"),
    ("|foo\nbar\nbaz", "\"a2yyG\"\"p", "foo\nbar\nbaz\n|foo\nbar"),
    // オペレータ・`x` `D` も選んだレジスタへ
    (
        "|foo bar\nbaz qux\nend",
        "\"a3xj\"ap",
        " bar\nbfo|oaz qux\nend",
    ),
    (
        "|foo bar\nbaz qux\nend",
        "l\"aDj\"ap",
        "f\nboo ba|raz qux\nend",
    ),
    ("|foo bar\nbaz qux\nend", "\"adwP", "foo| bar\nbaz qux\nend"),
    // Visual でも選べる。Visual の `p` で置き換えた文字列は名前のないレジスタへ
    (
        "|foo bar\nbaz qux\nend",
        "v\"ayj\"aP",
        "foo bar\n|fbaz qux\nend",
    ),
    ("|foo bar\nbaz qux\nend", "V\"adp", "baz qux\n|foo bar\nend"),
    // Esc で選んだレジスタを捨てる
    (
        "|foo bar\nbaz qux\nend",
        "\"a<Esc>yyjp",
        "foo bar\nbaz qux\n|foo bar\nend",
    ),
];

#[test]
fn registers_behave_like_neovim() {
    for (before, keys, after) in REGISTER_CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

#[test]
fn x_and_p() {
    let mut vim = Harness::new("|abc");
    vim.keys("x");
    vim.keys("p");
    assert_eq!(vim.marked(), "b|ac");
}

#[test]
fn dd_and_p() {
    let mut vim = Harness::new("one\nt|wo\nthree");
    vim.keys("dd");
    vim.keys("p");
    assert_eq!(vim.marked(), "one\nthree\n|two");
    vim.keys("ggP");
    assert_eq!(vim.marked(), "|two\none\nthree\ntwo");
}

#[test]
fn yy_and_upper_p() {
    let mut vim = Harness::new("a|b\ncd");
    vim.keys("yyjP");
    assert_eq!(vim.marked(), "ab\n|ab\ncd");
}

#[test]
fn paste_with_count() {
    let mut vim = Harness::new("|a\nb");
    vim.keys("yy2p");
    assert_eq!(vim.text(), "a\na\na\nb");
}

#[test]
fn paste_line_below_last_line() {
    let mut vim = Harness::new("|a\nb");
    vim.keys("yyGp");
    assert_eq!(vim.marked(), "a\nb\n|a");
}

/// 改行で終わるテキストの最後の行の下に貼っても、終わりの改行は 1 つ
#[test]
fn paste_line_below_the_last_line_of_a_text_ending_with_a_newline() {
    let mut vim = Harness::new("|a\nb\n");
    vim.keys("yyGp");
    assert_eq!(vim.marked(), "a\nb\n|a\n");
}

/// `gp` `gP` のカーソルは貼ったものの後ろ
#[test]
fn gp_puts_the_cursor_after_the_text() {
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("ylgp");
    assert_eq!(vim.marked(), "aa|b\ncd");
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("yygp");
    assert_eq!(vim.marked(), "ab\nab\n|cd");
}

/// 複数行の文字単位の貼り付けは、貼った頭の文字へ
#[test]
fn multiline_charwise_put_lands_on_the_first_character() {
    let mut vim = Harness::new("a|b\ncd");
    vim.keys("vjy");
    vim.keys("$p");
    assert_eq!(vim.marked(), "ab|b\ncd\ncd");
}

/// 空のレジスタは E353 を知らせて失敗する
#[test]
fn putting_an_empty_register_fails() {
    let mut vim = Harness::new("|a");
    vim.keys("\"bp");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.messages, ["E353: Nothing in register b"]);
}

/// 空の文字列を写したレジスタ（`yT ` で動かなかったとき）を貼っても、カーソルは動かない。選択に貼れば、選択を
/// 消したところに残る（Neovim で確かめた）
#[test]
fn putting_an_empty_string_keeps_the_cursor() {
    for keys in ["yT P", "yT gp", "yT 3P"] {
        let mut vim = Harness::new("a |bc");
        vim.keys(keys);
        assert_eq!(vim.marked(), "a |bc", "{keys}");
    }
    let mut vim = Harness::new("a |bc");
    vim.keys("yT vP");
    assert_eq!(vim.marked(), "a |c");
    let mut vim = Harness::new("!?\n|\n");
    vim.keys("Y<C-v>P");
    assert_eq!(vim.marked(), "!?\n|\n");
}

/// Visual の `p` は選択と入れ替え、消したものを名前のないレジスタへ。`P` はレジスタを変えない
#[test]
fn visual_put_swaps_and_visual_upper_p_keeps_the_register() {
    let mut vim = Harness::new("|foo bar");
    vim.keys("yewvep");
    assert_eq!(vim.marked(), "foo fo|o");
    assert_eq!(vim.register('"').as_deref(), Some("bar"));
    let mut vim = Harness::new("|foo bar");
    vim.keys("yewveP");
    assert_eq!(vim.register('"').as_deref(), Some("foo"));
}

/// 行を文字の選択に貼ると、行として貼る
#[test]
fn putting_lines_over_characters_puts_them_on_their_own_lines() {
    let mut vim = Harness::new("|x\nabcd");
    vim.keys("yyjlvlp");
    assert_eq!(vim.marked(), "x\na\n|x\nd");
}

/// 文字を行の選択に貼ると、行にする
#[test]
fn putting_characters_over_lines_makes_a_line() {
    let mut vim = Harness::new("|x\nab\ncd");
    vim.keys("yljVp");
    assert_eq!(vim.marked(), "x\n|x\ncd");
}

/// 矩形をヤンクして貼ると、同じ列に行ごとに入る
#[test]
fn block_yank_and_put() {
    let mut vim = Harness::new("|abc\ndef\nghi");
    vim.keys("<C-v>jly");
    assert_eq!(vim.register('"').as_deref(), Some("ab\nde"));
    vim.keys("$p");
    assert_eq!(vim.marked(), "abc|ab\ndefde\nghi");
}

/// 矩形を消す
#[test]
fn block_delete() {
    let mut vim = Harness::new("a|bcd\nefgh\nij");
    vim.keys("<C-v>jjld");
    assert_eq!(vim.marked(), "a|d\neh\ni");
}

#[test]
fn replace_chars() {
    let mut vim = Harness::new("|abcd");
    vim.keys("rx");
    assert_eq!(vim.marked(), "|xbcd");
    vim.keys("3ry");
    assert_eq!(vim.marked(), "yy|yd");
    vim.keys("5rz");
    assert_eq!(vim.marked(), "yy|yd", "行末を越えるなら何もしない");
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn replace_with_a_line_break() {
    let mut vim = Harness::new("ab|cd");
    vim.keys("r<CR>");
    assert_eq!(vim.marked(), "ab\n|d");
}

/// `r<CR>` は打つモードの Enter と同じく、カーソルの前までの字下げを新しい行に入れ、カーソルの後ろの空白を消す。
/// カーソルは、打つモードを抜けたときと同じく字下げの最後の文字（Neovim で確かめた）
#[test]
fn replace_with_a_line_break_keeps_the_indent_before_the_cursor() {
    let mut vim = Harness::new("  a|b c");
    vim.keys("r<CR>");
    assert_eq!(vim.marked(), "  a\n | c");
    let mut vim = Harness::new("    |  ab");
    vim.keys("r<CR>");
    assert_eq!(vim.marked(), "    \n   | ab");
    let mut vim = Harness::new("  a|bcd");
    vim.keys("2r<CR>");
    assert_eq!(vim.marked(), "  a\n | d");
}

/// 後ろに何も残らない `r<CR>` は、新しい行に字下げを入れない（打つモードを何も打たずに抜けたときと同じ）
#[test]
fn replace_with_a_line_break_at_the_end_leaves_an_empty_line() {
    let mut vim = Harness::new("  a|b  \n");
    vim.keys("r<CR>");
    assert_eq!(vim.marked(), "  a\n|\n");
}

/// 字下げを入れなかった `r<CR>` のあと、`j` `k` で保つ列は、入れるはずだった字下げの後ろ（打つモードで字下げを
/// 消して抜けたときと同じ。Neovim で確かめた）
#[test]
fn replace_with_a_line_break_at_the_end_keeps_the_column_after_the_indent() {
    let mut vim = Harness::new("abcdef\n  x|y\n");
    vim.keys("r<CR>2k");
    assert_eq!(vim.marked(), "ab|cdef\n  x\n\n");
}

/// `r<CR>` は打つモードを抜けたときと同じく、打ち終わった所（新しい行の字下げの後ろ）を `gi` の位置として覚える
/// （Neovim で確かめた）
#[test]
fn replace_with_a_line_break_remembers_where_typing_ended() {
    let mut vim = Harness::new("  |'s'");
    vim.keys("r<CR>gix<Esc>");
    assert_eq!(vim.marked(), "  \n  |xs'");
}

/// 字下げを入れなかった `r<CR>` は、新しい行の頭を `gi` の位置として覚える（Neovim で確かめた）
#[test]
fn replace_with_a_line_break_at_the_end_remembers_the_line_start() {
    let mut vim = Harness::new("  a|b\n");
    vim.keys("r<CR>kgix<Esc>");
    assert_eq!(vim.marked(), "  a\n|x\n");
}

#[test]
fn visual_replace_keeps_line_breaks() {
    let mut vim = Harness::new("a|bc\nde");
    vim.keys("vjrx");
    assert_eq!(vim.marked(), "a|xx\nxx");
}

#[test]
fn tilde_toggles_case_and_moves_right() {
    let mut vim = Harness::new("|aBc");
    vim.keys("~");
    assert_eq!(vim.marked(), "A|Bc");
    vim.keys("5~");
    assert_eq!(vim.marked(), "Ab|C");
}

/// 空の行の `~` は失敗する（Neovim と同じ。マクロはそこで止まる）
#[test]
fn tilde_on_an_empty_line_fails() {
    let mut vim = Harness::new("a\n|\nb\n");
    vim.keys("~");
    assert_eq!(vim.marked(), "a\n|\nb\n");
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn join_lines() {
    let mut vim = Harness::new("|a\n  b\nc");
    vim.keys("J");
    assert_eq!(vim.marked(), "a| b\nc");
    vim.keys("u3J");
    assert_eq!(vim.text(), "a b c");
    let mut vim = Harness::new("|a\n  b");
    vim.keys("gJ");
    assert_eq!(vim.marked(), "a|  b");
}

/// つないだ所が書記素の途中なら（行頭が結合文字の行をつないだ）、カーソルはその書記素の頭
#[test]
fn joining_a_line_that_starts_with_a_combining_mark_keeps_the_cursor_on_a_character() {
    let mut vim = Harness::new("|a\n\u{301}b");
    vim.keys("gJ");
    assert_eq!(vim.marked(), "|a\u{301}b");
}

#[test]
fn join_on_the_last_line_fails() {
    let mut vim = Harness::new("a\n|b");
    vim.keys("J");
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn visual_join_joins_the_selected_lines() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("VjjJ");
    assert_eq!(vim.text(), "a b c\nd");
    let mut vim = Harness::new("|a\nb\nc");
    vim.keys("vJ");
    assert_eq!(vim.text(), "a b\nc", "1 行だけなら次の行と");
}

#[test]
fn increment_and_decrement() {
    let mut vim = Harness::new("x |9 y");
    vim.keys("<C-a>");
    assert_eq!(vim.marked(), "x 1|0 y");
    vim.keys("15<C-x>");
    assert_eq!(vim.marked(), "x -|5 y");
    let mut vim = Harness::new("|none");
    vim.keys("<C-a>");
    assert_eq!(vim.last, Taken::Failed);
}

/// 数のない行の `Ctrl-A` は、`j` `k` で保つ列も変えない（Neovim で確かめた）
#[test]
fn increment_without_a_number_keeps_the_column() {
    let mut vim = Harness::new("abc\n\n|bc");
    vim.keys("$k<C-a>j");
    assert_eq!(vim.marked(), "abc\n\nb|c");
}

#[test]
fn visual_increment_makes_a_sequence() {
    let mut vim = Harness::new("|0\n0\n0");
    vim.keys("VGg<C-a>");
    assert_eq!(vim.marked(), "|1\n2\n3");
    vim.keys("VG<C-a>");
    assert_eq!(vim.text(), "2\n3\n4");
}

#[test]
fn blank_lines_above_and_below() {
    let mut vim = Harness::new("a\n|b\nc");
    vim.keys("]<Space>");
    assert_eq!(vim.marked(), "a\n|b\n\nc");
    vim.keys("2[<Space>");
    assert_eq!(vim.marked(), "a\n\n\n|b\n\nc");
}

/// 空の行の下に足しても、その行の印は動かない（足した行は下の行。Neovim で確かめた）
#[test]
fn blank_lines_below_an_empty_line_keep_its_marks() {
    let mut vim = Harness::new("x\n|\ny\n");
    vim.keys("ma]<Space>gg'a");
    assert_eq!(vim.marked(), "x\n|\n\ny\n");
}

/// 改行で終わらない最後の行の下に足すときは、その行を改行で終えてから足す（終わりの空の行は行に数えないので、
/// 改行を 1 つ足すだけでは行が増えない。Neovim で確かめた）
#[test]
fn blank_lines_below_the_last_line_without_a_newline_are_whole_lines() {
    let mut vim = Harness::new("a|b");
    vim.keys("]<Space>");
    assert_eq!(vim.marked(), "a|b\n\n");
    let mut vim = Harness::new("|");
    vim.keys("2]<Space>");
    assert_eq!(vim.marked(), "|\n\n\n");
    let mut vim = Harness::new("|");
    vim.keys("[<Space>");
    assert_eq!(vim.marked(), "\n|\n");
}
