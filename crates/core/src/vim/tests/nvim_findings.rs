//! Neovim との差分テスト（`against_nvim`。2026-12-06 に seed 1〜4 の 1500 件ずつ）で見つけて直したもの。
//! 期待値はすべて Neovim 0.13.0（`nvim --clean --headless`。差分テストと同じ設定）で確かめた。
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

/// Visual モードのテキストオブジェクトは、選べても選べなくても、上下に動くときに保つ列を忘れる（そのあとの
/// `j` `k` や行単位の `d` `>` は、カーソルの列から。`$` のあとでも行末へ行かない）
#[test]
fn visual_text_objects_forget_the_column_kept_for_vertical_moves() {
    check(&[
        (
            "|ab. cd.\nxxxxxxxxxxxx",
            "$visj<Esc>",
            "ab. cd.\nxxxxxx|xxxxxx",
        ),
        (
            "|ab. cd. \nxxxxxxxxxxxx",
            "$visj<Esc>",
            "ab. cd. \nxxxxxxx|xxxxx",
        ),
        (
            "|ab. cd. \nxxxxxxxxxxxx",
            "$Visj<Esc>",
            "ab. cd. \nxxxxxxx|xxxxx",
        ),
        (
            "|ab. cd. \nxxxxxxxxxxxx",
            "$viwj<Esc>",
            "ab. cd. \nxxxxxxx|xxxxx",
        ),
        (
            "|ab. cd. \nxxxxxxxxxxxx",
            "$Viwj<Esc>",
            "ab. cd. \nxxxxxxx|xxxxx",
        ),
        ("a|b (c)\nxxxxxxxxxx", "$vi(j<Esc>", "ab (c)\nxxxx|xxxxxx"),
        (
            "a|b \"c\"\nxxxxxxxxxx",
            "$vi\"j<Esc>",
            "ab \"c\"\nxxxx|xxxxxx",
        ),
        ("a b\n|xxxxxxxxxx", "$vipk<Esc>", "|a b\nxxxxxxxxxx"),
        // 選べなかったときも
        ("ab|c\nxxxxxx", "$vi(j<Esc>", "abc\nxx|xxxx"),
        ("a|b\nxxxxxxxxxx", "$vitj<Esc>", "ab\nx|xxxxxxxxx"),
        // 行単位の `d` `>` の着地も
        ("|\nend.", "$Visd", "|end."),
        ("x\n|\nend.\ny", "$Visd", "x\n|end.\ny"),
        (" | 009", "<C-v>jas>", "    |  009"),
        (" | 009", "<C-v>kas>", "    |  009"),
        // 選んだ行の列を変えないもの（`V` `j`）は前のまま
        ("|ab\nxxxxxx", "$Vj<Esc>", "ab\nxxxxx|x"),
    ]);
}

/// 空の行の `x` `X` は `dl` `dh` と同じ（`:help x`）: 消すものはないが、上下に動くときに保つ列を忘れ、`.` で
/// 繰り返せる（レジスタは変えない）
#[test]
fn deleting_a_char_on_an_empty_line_is_the_same_as_dl() {
    check(&[
        ("|\nab", "$xj", "\n|ab"),
        ("|\nab", "$Xj", "\n|ab"),
        ("|\nab", "$2xj", "\n|ab"),
        ("|\nab", "$\"axj", "\n|ab"),
        ("|\nab\ncd", "xj.", "\n|b\ncd"),
        ("|\nab\ncd", "Xj$.", "\n|b\ncd"),
        (
            "日本語\n(b\n  {d} e|nd.\n ",
            "S<Esc>X:2<CR>",
            "日本語\n|(b\n\n ",
        ),
        // 回数・レジスタは残さない
        ("|\nb\nc\nd", "3xj", "\n|b\nc\nd"),
        ("|\nab", "jylk\"axp", "|a\nab"),
        // 前から同じだったもの
        ("|\nab", "$dlj", "\n|ab"),
        ("|a\nbcdef", "$Xj", "a\n|bcdef"),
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

/// Visual の `Ctrl-A` `Ctrl-X`（`g` を前に付けても）のあとは選択の頭へ動くが、頭が行末より後ろ（矩形の上の行が
/// 短い・`$` で改行まで選んだ）なら、Normal モードで置ける行の最後の文字へ（2026-12-06 に seed 8 で見つけた）
#[test]
fn visual_increment_does_not_leave_the_cursor_past_the_line_end() {
    check(&[
        (" \nwhy|?", "<C-v>kg<C-a>", "| \nwhy?"),
        (" \nwhy|?", "<C-v>k<C-a>", "| \nwhy?"),
        ("ab\nxyz|1", "<C-v>k<C-a>", "a|b\nxyz2"),
        ("ab\nxyz|1", "<C-v>kg<C-x>", "a|b\nxyz0"),
        ("x\nab|c", "vk$<C-a>", "|x\nabc"),
        // 前から同じだったもの
        ("\n|3", "<C-v>k$<C-a>", "|\n4"),
    ]);
}

/// 文字の Visual の `p` `P` で矩形のレジスタを貼ると、選択を消してから、消した所の列から下の行へ矩形として
/// 貼る（短い行・足りない行は空白で埋める）。カーソルは貼った矩形の左上（2026-12-06 に seed 5 で見つけた）
#[test]
fn putting_a_block_over_characters_puts_it_as_a_block() {
    check(&[
        ("foo bar |-", "<C-v>0\"Ad0vp", "|foo bar -"),
        ("|ab\ncd\nxyz", "<C-v>jlyGlvp", "ab\ncd\nx|abz\n cd"),
        (
            "|ab\ncd\nwxyz\nqrst",
            "<C-v>jly2jlvjp",
            "ab\ncd\nw|abst\n cd",
        ),
        (
            "|ab\ncd\nwxyz\nqrst",
            "<C-v>jly2j$vp",
            "ab\ncd\nwxy|ab\nqrscdt",
        ),
        (
            "|ab\ncd\nwxyz\nqrst",
            "<C-v>jly2jlvP",
            "ab\ncd\nw|abyz\nqcdrst",
        ),
        // `p` は消した文字列を名前のないレジスタに入れ、1 回の `u` で戻る
        (
            "|ab\ncd\nwxyz\nqrst",
            "<C-v>jly2jlvp2jP",
            "ab\ncd\nwabyz\nq|xcdrst",
        ),
        (
            "|ab\ncd\nwxyz\nqrst",
            "<C-v>jly2jlvpu",
            "ab\ncd\nw|xyz\nqrst",
        ),
        // 前から同じだったもの（行の選択には行として貼る）
        (
            "|ab\ncd\nwxyz\nqrst",
            "<C-v>jly2jVp",
            "ab\ncd\n|ab\ncd\nqrst",
        ),
    ]);
}

/// 空の行の Visual の `iw` は、その行（の改行）を選び、行単位の選択も文字単位にする（2026-12-07 の seed 7 で
/// 見つけた。オペレータのあとの `diw` は何もしない）
#[test]
fn inner_word_on_an_empty_line_selects_the_line_break() {
    check(&[
        ("|\n    x.] 0x1f", "ViwWWx", "|x1f"),
        ("|\n    x.] 0x1f", "viwd", "|    x.] 0x1f"),
        ("|\n    x.] 0x1f", "Viwd", "|    x.] 0x1f"),
        ("|\n    x.] 0x1f", "Viw<Esc>", "|\n    x.] 0x1f"),
        ("|\n    x.] 0x1f", "diw", "|\n    x.] 0x1f"),
    ]);
}

/// 文字の Visual で消す・変える・ヤンクする・貼るときは、改行で終わるテキストの最後の改行を含めない（最後の改行は
/// 最後の行の終わりの印で、Neovim の最後の行には含める改行がない）。2026-12-09 に、改行で終わるファイルとして
/// 比べる差分テスト（`ZZ_VIM_EOL=1`）の seed 2・5 で見つけた
#[test]
fn charwise_visual_operators_leave_the_final_newline() {
    check(&[
        ("a|bc\n", "v$d", "|a\n"),
        ("a|bc\n", "v$cZ<Esc>", "a|Z\n"),
        ("a|bc\n", "ylv$p", "a|b\n"),
        ("a|bc\n", "v$yP", "ab|cbc\n"),
        ("a|b\ncd\n", "vj$d", "|a\n"),
        ("a|bc\ndef\n", "vj$y$p", "abc|bc\ndef\ndef\n"),
        // 空の最後の行では何も消さない
        ("abc\n|\n", "vd", "abc\n|\n"),
        // 前から同じだったもの（改行で終わらないテキスト・Vim の編集で足した終わりの空の行の前の改行）
        ("a|bc", "v$d", "|a"),
        ("|abc", "] v$d", "|"),
    ]);
}

/// 空の最後の行の文字の Visual で貼るときは、消すものがないのでレジスタを変えない（`vd` と同じ。続けて `p` で同じ
/// ものを貼れる）。2026-12-09 の差分テストの seed 1・8・9 で見つけた
#[test]
fn putting_over_nothing_on_the_empty_last_line_keeps_the_register() {
    check(&[
        ("|abc", "ylo<Esc>vpp", "abc\na|a"),
        ("|abc", "ylo<Esc>vgpp", "abc\na|a"),
        ("|abc\n", "ylo<Esc>vpp", "abc\na|a\n"),
    ]);
}

/// 行末を越える回数の `r` は何もせずに失敗する（鳴らす。マクロはそこで止まる）。2026-12-07 の seed 7 で、Neovim が
/// 失敗のすぐあとの `gc`（割り当て）を捨てる癖を見分けるときに見つけた
#[test]
fn replacing_past_the_line_end_fails() {
    let mut vim = Harness::new("x|1\nab");
    vim.keys("2rQ");
    assert!(vim.vim.failed);
    assert_eq!(vim.marked(), "x|1\nab");
    check(&[("x|1\nab", "qa2rQjq@a", "x1\na|b")]);
}
