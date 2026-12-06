//! キーの台帳で「要望が出たら」「入れない」に置いていたオペレータ・貼り付け・レジスタを入れたもの。
//! 新しいキーを差分テストに足して見つけた、ほかのキーの食い違いを直したものも（ファイルの終わり）。
//! 期待値は Neovim 0.12（`nvim --clean` に `autoindent` `shiftwidth=4` `expandtab` などを足したもの。
//! 差分テストの `ZZ_DEFAULTS`）で確かめた。差分テストと同じく、無名のレジスタに `R` を入れて始める。

use super::Harness;
use crate::vim::state::{Register, RegisterKind};

/// 例を順に確かめる（（前のテキスト, キー, あとのテキスト）。カーソルは `|`）。無名のレジスタと `"0` に `R` を
/// 入れて始める（Neovim で確かめるときの `setreg('"', 'R')` と同じ）
fn check(cases: &[(&str, &str, &str)]) {
    for (before, keys, after) in cases {
        let mut vim = Harness::new(before);
        let register = Register {
            text: "R".to_string(),
            kind: RegisterKind::Charwise,
        };
        vim.vim.memory.registers.unnamed = Some(register.clone());
        vim.vim.memory.registers.yanked = Some(register);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// `gp` `gP`: `p` `P` と同じに貼り、カーソルを貼ったものの後ろへ
#[test]
fn gp_puts_and_leaves_the_cursor_after_the_text() {
    check(&[
        // 文字単位: 貼ったものの次の文字へ（行末なら最後の文字）
        ("foo b|ar baz", "yiwgp", "foo bbar|ar baz"),
        ("foo b|ar baz", "yiwgP", "foo bar|bar baz"),
        ("foo b|ar", "yiw$gp", "foo barba|r"),
        ("a|bc\ndef", "vjy3gp", "abbc\ndebc\ndebc\nde|c\ndef"),
        ("|abc def\nghi", "\"ayiw\"agp", "aabc|bc def\nghi"),
        // 行単位: 貼った最後の行の次の行の頭（空白があっても頭）。なければ最後の行
        ("a|b\ncd\nef", "yyjgp", "ab\ncd\nab\n|ef"),
        ("a|b\n  cd\nef", "yyjgP", "ab\nab\n|  cd\nef"),
        ("a|b\ncd\nef", "yyGgp", "ab\ncd\nef\n|ab"),
        ("a|b\ncd\nef", "yy3gp", "ab\nab\nab\nab\n|cd\nef"),
        ("a|b\ncd\nef", "2yyGgp", "ab\ncd\nef\nab\n|cd"),
        ("|abc\n\nghi", "yyj2gp", "abc\n\nabc\nabc\n|ghi"),
        ("|abc\ndef", "yyj\"_ddgp", "abc\n|abc"),
        // 矩形: 最後の行の、貼ったものの後ろ（右に文字があれば、詰めた空白も越える）
        ("|abc\ndef\nghi", "<C-v>jly$gp", "abcab\ndefd|e\nghi"),
        ("|abc\ndef\nghi", "<C-v>jlyjgp", "abc\ndabef\ngde|hi"),
        ("|abc\ndef\nghi", "<C-v>jlyGgp", "abc\ndef\ngabhi\n d|e"),
        ("|abc\ndef\nghi", "<C-v>jly$gP", "ababc\ndede|f\nghi"),
        // `.` で繰り返しても後ろへ
        ("a|bc de fg", "yiwwgp.", "abc dabceabc| fg"),
        ("a|bc de fg", "yiwwgP.", "abc abcabc|de fg"),
    ]);
}

/// 選択に貼ったあとの `.` は、選択を消すところだけを繰り返す（`P` はレジスタを変えずに消す）
#[test]
fn repeating_a_put_over_the_selection_deletes() {
    check(&[
        ("a|bc\ndef\nghi\njkl", "Vp.", "|def\nghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "Vgp.", "R\n|ghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "VP.", "|def\nghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "VgP.", "R\n|ghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "VP.p", "d|Ref\nghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "Vp.p", "def\n|R\nghi\njkl"),
        ("a|bc def ghi", "yiwwviwp.", "abc ab|hi"),
        ("a|bc def ghi", "yiwwviwgp.", "abc abc|i"),
        ("a|bc def ghi", "yiwwviwP.p", "abc abhab|ci"),
        ("|abc\ndef\nghi", "<C-v>jlyl<C-v>jgp.", "aabc\ndd|e\nghi"),
    ]);
}

/// Visual の `gp` `gP`: 選択に貼り、カーソルを貼ったものの後ろへ
#[test]
fn visual_gp_puts_over_the_selection_and_moves_past_it() {
    check(&[
        ("a|bc de fg", "yiwwvegp", "abc abc| fg"),
        // Visual の `gP` も、`P` と違って選択をレジスタに入れる（Neovim と同じ）
        ("a|bc de fg", "yiwwvegP$p", "abc abc fgd|e"),
        ("a|bc de fg", "yiwwveP$p", "abc abc fgab|c"),
        ("a|bc\nde\nfg", "yyjVgp", "abc\nabc\n|fg"),
        ("a|bc\nde\nfg", "yyjVjgp", "abc\n|abc"),
        ("a|bc\nde\nfg", "yyjVjgP", "abc\n|abc"),
        ("a|bc\nde\nfg", "yiwjVgp", "abc\nabc\n|fg"),
        ("a|bc\nde\nfg", "yiwGVgp", "abc\nde\n|abc"),
        ("a|bc\nde\nfg", "yyjvlgp", "abc\nd\nabc\n|fg"),
        // すべての行を選んでいたら、最後の行の行末へ
        ("abc\nd|ef", "yyggVGgp", "de|f"),
        ("abc\nd|ef", "yyggVGgP", "de|f"),
        ("abc\nd|ef", "yiwggVGgp", "de|f"),
        ("abc\nd|ef", "ggyjVGgp", "abc\nde|f"),
        ("abc\nd|ef", "yyggVGp", "|def"),
        ("00|9", "V2asgp3.", "|"),
        // 矩形の選択に貼る: 1 行の文字列なら最初の行の、貼ったものの後ろ
        ("a|bcd\ndefg\nghi", "yl<C-v>jlgp", "ab|d\ndbg\nghi"),
        ("a|bcd\ndefg\nghi", "yl<C-v>jlgP", "ab|d\ndbg\nghi"),
        // 行なら、貼った行の次の行の頭
        ("|abc\ndef\nghi", "yy<C-v>jlgp", "c\nf\nabc\n|ghi"),
        ("|abc\ndef\nghi", "yy<C-v>jlgP", "abc\n|c\nf\nghi"),
        // 文字の選択に矩形を貼る
        ("|abc\ndef\nghi", "<C-v>jly$vgp", "abab\ndede|f\nghi"),
    ]);
}

/// `g?`: 英字を 13 文字ずらす（`gu` `gU` `g~` と同じオペレータ。カーソルも同じ）
#[test]
fn rot13_operator_shifts_ascii_letters() {
    check(&[
        ("a|bc Hello zZ", "g?w", "a|op Hello zZ"),
        ("a|bc Hello zZ", "g?e", "a|op Hello zZ"),
        ("a|bc Hello zZ", "g?$", "a|op Uryyb mM"),
        ("a|bc 日本語 éx", "g?$", "a|op 日本語 ék"),
        ("ab|c", "g?l", "ab|p"),
        // 行に当てる（`g??` `g?g?`）。カーソルは行の最初の空白でない文字
        ("  a|bc Hello", "g??", "  |nop Uryyb"),
        ("  abc He|llo\nfoo", "g?g?", "  |nop Uryyb\nfoo"),
        ("  abc He|llo\nfoo", "2g??", "  nop Ur|yyb\nsbb"),
        ("  abc He|llo", "2g??", "  abc He|llo"),
        ("|abc\ndef", "3g??", "|nop\nqrs"),
        ("  abc He|llo\nfoo", "g?j", "  nop Ur|yyb\nsbb"),
        ("  abc He|llo\nfoo", "g?ip", "|  nop Uryyb\nsbb"),
        // `.` で繰り返す（2 回で元に戻る）
        ("a|bc Hello zZ", "g?iw.", "|abc Hello zZ"),
        ("a|bc Hello zZ", "g?iww.", "nop |Uryyb zZ"),
        // Visual
        ("a|bc Hello zZ", "veg?", "a|op Hello zZ"),
        ("a|bc Hello zZ", "Vg?", "|nop Uryyb mM"),
        ("|abc\ndef\nghi", "<C-v>jlg?", "|noc\nqrf\nghi"),
    ]);
}

/// `i(` などは、カーソルを囲む組がなければ同じ行の後ろの組を選ぶが、その前に閉じていない閉じ括弧があれば
/// 選ばない（Neovim の `findmatchlimit`。カーソルの上の閉じ括弧は数えない）
#[test]
fn bracket_objects_do_not_jump_over_an_unmatched_closing_bracket() {
    check(&[
        ("|x (b c)", "yi(P", "x (b |cb c)"),
        (" | ok!) (b c)", "yi(P", " |R ok!) (b c)"),
        ("|) (b c)", "yi(P", ") (b |cb c)"),
        ("a|b) (b c)", "yi(P", "a|Rb) (b c)"),
        ("a|b) (b) (c)", "ci(Z", "a|b) (b) (c)"),
    ]);
}

/// `J` は、空白だけの行をはさむと、その前の行が空白で終わっていても空白を入れてつなぐ（Neovim の `do_join` は
/// 直前の行の終わりだけを見る）
#[test]
fn joining_past_a_blank_line_looks_only_at_the_line_just_before() {
    check(&[
        (" \n \n|,", "ggVGJ", " | ,"),
        ("a\n  \nb", "3J", "a| b"),
        ("a\n\nb", "3J", "a| b"),
        ("a \n\nb", "3J", "a | b"),
        ("a\n\n\nb", "4J", "a| b"),
        ("a\n \n)b", "3J", "a|)b"),
    ]);
}
