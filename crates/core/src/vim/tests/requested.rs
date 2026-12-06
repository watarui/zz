//! 台帳の「要望が出たら」「入れない」から入れたキー。
//! 期待値はすべて Neovim 0.12（`nvim --clean --headless`。差分テストと同じ設定）で確かめた。
//!
//! `marked` の `|` はカーソル。

use super::Harness;
use crate::vim::ModeKind;

/// `(テキスト, キー, 結果)` を順に確かめる
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}

/// `g*` `g#` は単語の境目を付けずに探す（長い単語の一部にも当たる）。`n` `N` も同じパターンで続け、
/// オペレータのあとにも、Visual にも効き、`.` で繰り返せる
#[test]
fn g_star_finds_the_word_inside_longer_words() {
    check(&[
        ("foo bar\nfoobar |foo", "g*", "|foo bar\nfoobar foo"),
        ("foo bar\nfoobar |foo", "g#", "foo bar\n|foobar foo"),
        ("foo bar\nfoobar |foo", "2g#", "|foo bar\nfoobar foo"),
        ("foo bar\nfoobar |foo", "g*n", "foo bar\n|foobar foo"),
        ("foo bar\nfoobar |foo", "g#N", "foo bar\nfoobar |foo"),
        ("foo bar\nfoobar |foo", "g*``", "foo bar\nfoobar |foo"),
        ("ab |abc xabcd abc", "g*g*", "ab abc |xabcd abc"),
        ("ab foo a|bc xabcd abc", "dg*", "ab foo a|abcd abc"),
        ("ab foo a|bc xabcd abc", "dg*.", "ab foo |abcd abc"),
        ("ab foo a|bc xabcd abc", "yg*P", "ab foo abc |xbc xabcd abc"),
        ("xabc foo a|bc", "dg#", "x|bc"),
        ("ab foo a|bc xabcd abc", "d*.", "ab foo |abc"),
        ("ab foo a|bc xabcd", "d*", "ab foo |bc xabcd"),
        ("ab |abc xabcd abc", "vg*<Esc>", "ab abc x|abcd abc"),
        ("ab |abc xabcd abc", "vlg#d", "ab |bc"),
        ("ab foo |abc xabcd", "vlg*d", "ab foo |bcd"),
        ("|  \nfoo", "g*", "|  \nfoo"),
    ]);
}

/// Visual の `*` `#` は選んだ文字列をそのまま探す（Neovim だけの既定の割り当て）。`#` は、動かしていた端が
/// 選択の始まりにないとき、選択そのものを数えない。行をまたぐ選択は改行も含めて探す
#[test]
fn visual_star_searches_for_the_selected_text() {
    check(&[
        ("ab foo |abc ab ab", "vl*", "ab foo abc |ab ab"),
        ("ab foo |abc ab ab", "vl#", "|ab foo abc ab ab"),
        ("ab foo ab|c ab ab", "vh#", "ab foo a|bc ab ab"),
        ("ab foo |abc ab ab", "vl2*", "ab foo abc ab |ab"),
        ("ab foo |abc ab ab", "vl2#", "ab foo abc ab |ab"),
        ("ab foo |abc ab ab", "vl#n", "ab foo abc ab |ab"),
        ("ab foo |abc ab ab", "vl*N", "ab foo |abc ab ab"),
        ("ab foo |abc ab ab", "vl*``", "ab foo a|bc ab ab"),
        ("ab foo a|bc ab ab", "vh#``", "ab foo |abc ab ab"),
        ("foo |a.c abc a.c", "vll*", "foo a.c abc |a.c"),
        ("ab |abc xabcd abc", "vee*", "ab |abc xabcd abc"),
        ("ab |Ab Ab", "viw*", "ab Ab |Ab"),
        ("|  \nfoo", "vl*", "|  \nfoo"),
        // 行末まで選んでも、最後の改行は探さない。行末（改行の上）の端からそのまま探す
        ("|abc\nabc\nabc", "v$*", "abc\n|abc\nabc"),
        ("abc\nab|c\nabc", "vk$*", "abc\nab|c\nabc"),
        ("abc\nab|c\nabc", "vk$*``", "ab|c\nabc\nabc"),
        ("ab|c\nabc\nabc", "vj#", "abc\nab|c\nabc"),
        ("ab\n|ab", "v)#", "|ab\nab"),
        ("ab\n|ab", "v)*", "|ab\nab"),
        ("-\n|-", "<C-v>)#", "-\n|-"),
        ("b\n|b", "<C-v>)#", "b\n|b"),
        // 行単位は行全体を、矩形は行ごとの部分を改行でつないで探す
        (
            "|ab x\nab y\nab z\nab x\nab y",
            "Vj*",
            "ab x\nab y\nab z\n|ab x\nab y",
        ),
        (
            "|ab x\nab y\nab z\nab x\nab y",
            "Vj#",
            "ab x\nab y\nab z\n|ab x\nab y",
        ),
        (
            "|ab x\nab y\nab z\nab x\nab y",
            "jVk#",
            "ab x\nab y\nab z\n|ab x\nab y",
        ),
        ("|ab x\nab y\nab z", "Vj*", "|ab x\nab y\nab z"),
        (
            "|ab x\nab y\nab z\nab x\nab y",
            "<C-v>jl*",
            "ab x\na|b y\nab z\nab x\nab y",
        ),
        (
            "a|b x\nab y\nab z\nab x\nab y",
            "<C-v>jh#",
            "ab x\n|ab y\nab z\nab x\nab y",
        ),
    ]);
}

/// 空の行だけを選んだら、探すものがない（E348）。選択は抜ける
#[test]
fn visual_star_on_an_empty_line_reports_no_string() {
    let mut vim = Harness::new("x\n|\nabc\n\nd");
    vim.keys("v*");
    assert_eq!(vim.marked(), "x\n|\nabc\n\nd");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.messages, ["E348: No string under cursor"]);
}

/// 行をまたぐ一致のあとは、次の行の行頭から探し直す（重なる一致も当たる）。行末の文字の上から探すと、
/// その行の改行の一致は飛ばす（Visual の `*` で行をまたいで選ぶと、よく出会う）
#[test]
fn a_search_across_lines_restarts_at_the_next_line() {
    check(&[
        ("ab|c\nabc\nabc", "/c\\nabc<CR>", "abc\nab|c\nabc"),
        ("abc\nabc\nab|c", "?c\\nabc<CR>", "abc\nab|c\nabc"),
        ("abc\nabc\nab|c", "?c\\nabc<CR>n", "ab|c\nabc\nabc"),
        ("ab|c\nabc\nabc", "/\\n<CR>", "abc\nab|c\nabc"),
        ("|xab\nab", "/b\\na<CR>", "xa|b\nab"),
        ("xab\na|b", "?b\\na<CR>", "xa|b\nab"),
        // 最後の行も改行で終わるとみなす（Vim と同じ）
        ("ab|c\nabc\nabc", "/\\n<CR>n", "abc\nabc\nab|c"),
        ("x\n|\nab", "/\\n<CR>", "x\n\na|b"),
        ("|\n\nok!)", "v2is*", "\n\nok!|)"),
        ("|aaaa\naa", "/aa<CR>", "aa|aa\naa"),
        ("aa|aa\naa", "?aa<CR>", "|aaaa\naa"),
    ]);
}

/// `[(` `[{` `])` `]}` はカーソルを囲む閉じていない括弧へ（カーソルの文字は数えない）。回数分を探し切れなければ
/// 最後に見つけた括弧へ。排他的なモーションで、飛ぶ移動（`` ` `` で戻れる。`d` のあとも）
#[test]
fn bracket_motions_go_to_the_unclosed_bracket() {
    check(&[
        ("f(a, (b|), c)", "[(", "f(a, |(b), c)"),
        ("f(a, (b|), c)", "2[(", "f|(a, (b), c)"),
        ("f(a, (b|), c)", "3[(", "f|(a, (b), c)"),
        ("f(a, |(b), c)", "[(", "f|(a, (b), c)"),
        ("f(a, (b)|, c)", "[(", "f|(a, (b), c)"),
        ("f(a, (b|), c)", "])", "f(a, (b), c|)"),
        ("f(a, (b|), c)", "2])", "f(a, (b), c|)"),
        ("f(a, (b)|, c)", "])", "f(a, (b), c|)"),
        ("((a|) b) c)", "3])", "((a) b) c|)"),
        ("x |y", "[(", "x |y"),
        ("x |y", "])", "x |y"),
        ("if {\n  a(|b)\n}", "[{", "if |{\n  a(b)\n}"),
        ("if {\n  a(|b)\n}", "]}", "if {\n  a(b)\n|}"),
        ("if {\n  a|b\n}", "[{j", "if {\n  a|b\n}"),
        ("(a\n  b|\n)", "2])", "(a\n  b\n|)"),
        ("f(a, (b|), c)", "[(``", "f(a, (b|), c)"),
        // オペレータ・Visual・`.`
        ("f(a, (b|), c)", "d[(", "f(a, |), c)"),
        ("f(a, (b|), c)", "d2[(", "f|), c)"),
        ("f(a, (b|), c)", "d[(.", "f|), c)"),
        ("f(a, (b|), c)", "d[(``", "f(a, ),| c)"),
        ("f(a, (b|), c)", "d[(''", "|f(a, ), c)"),
        ("{ a |b }", "d2[{", "|b }"),
        ("f(a, (b|), c)", "d])", "f(a, (b|)"),
        ("f(a, (b|), c)", "c])Z<Esc>", "f(a, (b|Z)"),
        ("if {\n  a(|b)\n}", "d]}", "if {\n  a|(\n}"),
        ("if {\n  a|b\n}", "d]}", "if {\n  |a\n}"),
        // 行頭の閉じ括弧までの排他的な `d` は、行単位になる
        ("if {\n  |ab\n}", "d]}", "if {\n|}"),
        ("if {\n|  ab\n}", "d]}", "if {\n|}"),
        ("f(a, (b|), c)", "v[(d", "f(a, |, c)"),
        ("f(a, (b|), c)", "v])d", "f(a, (|b"),
        ("x) (|a", "vl[(d", "x)| "),
    ]);
}

/// 引用符の中の括弧は数えない（`"` が偶数個の行だけ。カーソルが引用符の中なら、外の括弧を中だとみなす）。
/// `\` の後ろの括弧と `'('` の括弧も数えない（Neovim と同じ）
#[test]
fn bracket_motions_skip_brackets_in_quotes() {
    check(&[
        ("x( \"(a\" |b )", "[(", "x|( \"(a\" b )"),
        ("x( \"a)\" |b )", "])", "x( \"a)\" b |)"),
        ("x( \"a |b\" )", "[(", "x( \"a |b\" )"),
        ("x( \"a |b\" )", "])", "x( \"a |b\" )"),
        ("x( \"a |b\" \")\"", "])", "x( \"a b\" \"|)\""),
        ("f( \"a ( |x)", "[(", "f( \"a |( x)"),
        ("f(\n \"(\" |x)", "[(", "f|(\n \"(\" x)"),
        ("f(\n \"(\" |x\n)", "])", "f(\n \"(\" x\n|)"),
        ("a\n\"(\" (\n|x", "[(", "a\n\"(\" |(\nx"),
        ("f(\\\", |x)", "[(", "f|(\\\", x)"),
        ("f('\"', |x)", "[(", "f|('\"', x)"),
        ("f( \"'\", |x)", "[(", "f|( \"'\", x)"),
        ("f( '(' |x ')' )", "])", "f( '(' x ')' |)"),
        ("f( '\\(' |x)", "[(", "f|( '\\(' x)"),
        ("f( jon's |x)", "[(", "f|( jon's x)"),
        ("f( \\(|x)", "[(", "f|( \\(x)"),
        ("f( \\\\(|x)", "[(", "f( \\\\|(x)"),
        ("f( \"\\\\\"(\" |x)", "[(", "f( \"\\\\\"|(\" x)"),
        ("f( \"a\\\\\\\\\" ( |x)", "[(", "f( \"a\\\\\\\\\" |( x)"),
    ]);
}
