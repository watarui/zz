//! 台帳の「要望が出たら」「入れない」から入れたキー。
//! 期待値はすべて Neovim 0.13（`nvim --clean --headless`。差分テストと同じ設定）で確かめた（zz だけの決めごとは、
//! そのテストの説明に書く）。
//!
//! `marked` の `|` はカーソル。

use super::Harness;
use crate::config::TabWidth;
use crate::vim::harness::FixedWidth;
use crate::vim::{ModeKind, VimEffect};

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

/// [`check`] を、`columns` 列で折り返して（`None` なら折り返さずに。Neovim の `nowrap`）
fn check_wrapped(columns: Option<usize>, cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        if let Some(columns) = columns {
            vim.wrap = Some(Box::new(FixedWidth(columns)));
        }
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{columns:?} {text:?} {keys:?}");
    }
}

/// 46 文字・5 文字・36 文字の行。20 列で折り返すと 3 段・1 段・2 段。カーソルは 1 行目の 2 段目
const ROWS: &str =
    "abcdefghijklmnopqrstuvwx|yz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789";

/// [`ROWS`] の（行, 列）（1 始まり。Neovim の `line('.')` `col('.')`）にカーソルを置いたもの
fn rows_at(line: usize, column: usize) -> String {
    let text = ROWS.replace('|', "");
    let offset = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum::<usize>()
        + column
        - 1;
    format!("{}|{}", &text[..offset], &text[offset..])
}

/// `g0` `g^` `g$` はカーソルのある段の頭・最初の空白でない文字・最後の文字へ。回数付きの `g$` は回数 - 1 段下の
/// 段の終わりへ（段の終わりを保つ。動き切れなければ動けるだけ動き、オペレータは当てない）
#[test]
fn screen_line_motions_use_the_wrapped_rows() {
    let moves = [
        ("g0", (1, 21)),
        ("g^", (1, 21)),
        ("g$", (1, 40)),
        ("2g$", (1, 46)),
        ("3g$", (2, 5)),
        ("4g$", (3, 20)),
        ("5g$", (3, 36)),
        ("6g$", (3, 36)),
        ("d6g$", (3, 36)),
        // 回数のない `g$` は着いた列を、回数付きは段の終わりを保つ
        ("g$j", (2, 5)),
        ("2g$j", (2, 5)),
        ("g$jk", (1, 40)),
        ("2g$jk", (1, 46)),
    ];
    for (keys, (line, column)) in moves {
        check_wrapped(Some(20), &[(ROWS, keys, &rows_at(line, column))]);
    }
    check_wrapped(
        Some(20),
        &[
            // `g^` は空白だけの段なら次の段へ進む（行の最後の文字で止まる）
            (
                "aaaaaaaaaaaaaaaaaaaa    b|bbb",
                "g^",
                "aaaaaaaaaaaaaaaaaaaa    |bbbb",
            ),
            (
                "aaaaaaaaaaaaaaaaaaaa      |      ",
                "g^",
                "aaaaaaaaaaaaaaaaaaaa           | ",
            ),
            ("aaaaaaaaaaaaaaaaaaa|a\nx", "g$", "aaaaaaaaaaaaaaaaaaa|a\nx"),
            ("|\nab", "g$", "|\nab"),
        ],
    );
}

/// 段のモーションはオペレータ・Visual にも効き、`.` で繰り返せる。Visual で行の最後の段の終わりなら、改行まで選ぶ
#[test]
fn screen_line_motions_work_with_operators_and_visual() {
    let rest = "\nshort\nabcdefghijklmnopqrstuvwxyz0123456789";
    let edits = [
        (
            "9g$x",
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz01234567|8",
        ),
        ("dg0", "abcdefghijklmnopqrst|yz0123456789ABCDEFGHIJ"),
        ("dg0.", "abcdefghijklmnopqrst|yz0123456789ABCDEFGHIJ"),
        ("dg$", "abcdefghijklmnopqrstuvwx|EFGHIJ"),
        ("dg$.", "abcdefghijklmnopqrstuvw|x"),
        ("d2g$", "abcdefghijklmnopqrstuvw|x"),
        ("vg0d", "abcdefghijklmnopqrst|z0123456789ABCDEFGHIJ"),
        ("vg$d", "abcdefghijklmnopqrstuvwx|EFGHIJ"),
    ];
    for (keys, expected) in edits {
        let expected = if expected.contains('\n') {
            expected.to_string()
        } else {
            format!("{expected}{rest}")
        };
        check_wrapped(Some(20), &[(ROWS, keys, &expected)]);
    }
    check_wrapped(
        Some(20),
        &[
            (
                ROWS,
                "d3g$",
                "abcdefghijklmnopqrstuvw|x\nabcdefghijklmnopqrstuvwxyz0123456789",
            ),
            (ROWS, "d5g$", "abcdefghijklmnopqrstuvw|x"),
            (
                ROWS,
                "v2g$d",
                "abcdefghijklmnopqrstuvwx|short\nabcdefghijklmnopqrstuvwxyz0123456789",
            ),
            (ROWS, "v6g$d", "abcdefghijklmnopqrstuvw|x"),
            ("a|b cd\nx", "vg$d", "a|x"),
            (
                "aaaaaaaaaaaaaaaaaaaa      |      ",
                "dg^",
                "aaaaaaaaaaaaaaaaaaaa      | ",
            ),
            ("|\nab", "vg$d", "|ab"),
        ],
    );
    // 最後の段で回数付きの `g$` は、今の段の終わりへ動いて失敗する（オペレータは当てない）。`>` `<` は `g$` で
    // 着いた列に着地する（`g0` `gM` は動く前の列）
    check_wrapped(
        Some(80),
        &[
            ("<i>t</|i>", "2g$", "<i>t</i|>"),
            ("<i>t</|i>", "d2g$", "<i>t</i|>"),
            ("|  {d}", "2g~g$", "  {d|}"),
            ("ab\n|cd", "v3g$d", "ab\n|"),
            ("    <i|>t</i>", ">g$", "        <i>|t</i>"),
            (
                "    <i|>t</i>\nabcdefghijkl",
                ">2g$",
                "        <i>t</i|>\n    abcdefghijkl",
            ),
            (
                "    <i|>t</i>\nabcdefghijkl",
                ">g0",
                "      |  <i>t</i>\nabcdefghijkl",
            ),
            ("    <i|>t</i>", ">gM", "      |  <i>t</i>"),
        ],
    );
}

/// 折り返さないなら、行全体を 1 段とみなす（Neovim は画面に見えている列の端。行が画面より短ければ同じ）。
/// 回数付きの `g$` は回数 - 1 行下（動けるだけ）の行末へ。保つ列は着いた列
#[test]
fn screen_line_motions_without_wrapping_use_the_whole_line() {
    check_wrapped(
        None,
        &[
            ("  ab c|d\nxyz w", "g0", "|  ab cd\nxyz w"),
            ("  ab c|d\nxyz w", "g^", "  |ab cd\nxyz w"),
            ("  a|b cd\nxyz w", "g$", "  ab c|d\nxyz w"),
            ("ab|c d", "g$", "abc |d"),
            ("|  \nab", "g^", " | \nab"),
            ("  a|b cd\nxyzwvutsr", "g$j", "  ab cd\nxyzwvu|tsr"),
            ("  a|b cd\nx\nxyzwvu", "2g$", "  ab cd\n|x\nxyzwvu"),
            ("  a|b cd\nx\nxyzwvu", "2g$j", "  ab cd\nx\n|xyzwvu"),
            ("a|b\n\ncd", "2g$", "ab\n|\ncd"),
            ("a|b\ncd", "3g$", "ab\nc|d"),
            ("ab\nc|d", "2g$", "ab\nc|d"),
            ("a|b\ncd", "2g$x", "ab\n|c"),
            // オペレータ・Visual
            ("  a|b cd", "dg0", "|b cd"),
            ("  a|b cd", "dg^", "  |b cd"),
            ("  a|b cd", "dg$", "  |a"),
            ("  a|b cd", "vg0d", "| cd"),
            ("a|b\ncd", "d3g$", "|a"),
            ("a|b\n\ncd", "d2g$", "|a\ncd"),
            ("ab\nc|d", "d2g$", "ab\n|c"),
            ("a|b\ncd", "v2g$d", "|a"),
            ("|\nab", "dg$", "|\nab"),
        ],
    );
}

/// `gM` は行の見た目の幅の真ん中へ。回数（1〜100）があれば、その割合の列へ。折り返しとは関係ない
#[test]
fn g_capital_m_goes_to_the_middle_of_the_line() {
    for columns in [None, Some(4)] {
        check_wrapped(
            columns,
            &[
                (
                    ROWS,
                    "gM",
                    "abcdefghijklmnopqrstuvw|xyz0123456789ABCDEFGHIJ\nshort\nabcdefghijklmnopqrstuvwxyz0123456789",
                ),
                ("  ab|cdef", "gM", "  ab|cdef"),
                ("|a\tbcd", "gM", "a|\tbcd"),
                ("|日本語です", "gM", "日本|語です"),
                ("|\nab", "gM", "|\nab"),
                ("|abcdefghij", "50gM", "abcde|fghij"),
                ("|abcdefghij", "100gM", "abcdefghi|j"),
                ("|abcdefghij", "101gM", "abcde|fghij"),
                ("|abcdefghij", "3gMx", "|bcdefghij"),
                ("|abcdefghij", "gMgM", "abcde|fghij"),
                // オペレータ・Visual
                ("|abcdefghij", "dgM", "|fghij"),
                ("|abcdefghij", "d100gM", "|j"),
                ("|abc\nx", "v100gMd", "|x"),
                ("|ab", "vgMd", "|"),
                ("|\nab", "dgM", "|\nab"),
            ],
        );
    }
}

/// 検索のテストに使うテキスト（`foo` が 4 つ。カーソルは先頭）
const FOOS: &str = "|x foo ab foo\nfoo bar\n\nend foo";

/// [`FOOS`] でキーを打った結果を確かめる
fn check_foos(cases: &[(&str, &str)]) {
    for &(keys, expected) in cases {
        check(&[(FOOS, keys, expected)]);
    }
}

/// `/foo/e` などのオフセット: `e` は一致の終わりから、`s` `b` は始まりから文字数を数える（行末の改行は数えない）。
/// `+N` `-N`（数だけも）は行のオフセット。読めない文字から先は捨てる
#[test]
fn search_offsets_move_from_the_match() {
    check_foos(&[
        ("/foo/e<CR>", "x fo|o ab foo\nfoo bar\n\nend foo"),
        ("/foo/e+1<CR>", "x foo| ab foo\nfoo bar\n\nend foo"),
        ("/foo/e-1<CR>", "x f|oo ab foo\nfoo bar\n\nend foo"),
        ("/foo/e2<CR>", "x foo |ab foo\nfoo bar\n\nend foo"),
        ("/foo/s+2<CR>", "x fo|o ab foo\nfoo bar\n\nend foo"),
        ("/foo/b+2<CR>", "x fo|o ab foo\nfoo bar\n\nend foo"),
        ("/foo/s-1<CR>", "x| foo ab foo\nfoo bar\n\nend foo"),
        // 前へのオフセットは、その分だけ進んだ所から探す（`n` でまた同じ一致に当たらないように）
        ("/foo/s-3<CR>", "x foo |ab foo\nfoo bar\n\nend foo"),
        ("/foo/+1<CR>", "x foo ab foo\n|foo bar\n\nend foo"),
        ("/foo/-1<CR>", "|x foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/1<CR>", "x foo ab foo\n|foo bar\n\nend foo"),
        ("/foo/+<CR>", "x foo ab foo\n|foo bar\n\nend foo"),
        ("/foo/-<CR>", "|x foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/x<CR>", "x |foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/ e<CR>", "x |foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/e <CR>", "x fo|o ab foo\nfoo bar\n\nend foo"),
        // 行をまたいで数える（空の行には止まる）。テキストの終わりで止まる
        ("/bar/e+2<CR>", "x foo ab foo\nfoo bar\n\n|end foo"),
        ("/bar/e+3<CR>", "x foo ab foo\nfoo bar\n\ne|nd foo"),
        ("/end foo/e+5<CR>", "x foo ab foo\nfoo bar\n\nend fo|o"),
        ("/end foo/e+5<CR>x", "x foo ab foo\nfoo bar\n\nend f|o"),
        ("G$?x foo?s-3<CR>", "|x foo ab foo\nfoo bar\n\nend foo"),
        ("?foo?e<CR>", "x foo ab foo\nfoo bar\n\nend fo|o"),
        ("?foo?s+1<CR>", "x foo ab foo\nfoo bar\n\nend f|oo"),
        ("?foo?+1<CR>", "x foo ab foo\nfoo bar\n\n|end foo"),
    ]);
}

/// `n` `N` も同じオフセットを使う。パターンを打ち直すと付け直し（`//` は外す）、何も打たない `/<CR>` は前のまま。
/// `*` `#` と Visual の `*` `#` は外す
#[test]
fn search_offsets_are_kept_for_n() {
    check_foos(&[
        ("/foo/e<CR>n", "x foo ab fo|o\nfoo bar\n\nend foo"),
        ("/foo/e<CR>nn", "x foo ab foo\nfo|o bar\n\nend foo"),
        ("/foo/e<CR>N", "x foo ab foo\nfoo bar\n\nend fo|o"),
        ("/foo/e<CR>2n", "x foo ab foo\nfo|o bar\n\nend foo"),
        ("/foo/s+2<CR>n", "x foo ab fo|o\nfoo bar\n\nend foo"),
        ("/foo/s+2<CR>N", "x foo ab foo\nfoo bar\n\nend fo|o"),
        ("/foo/e+1<CR>n", "x foo ab foo\n|foo bar\n\nend foo"),
        ("/foo/e+1<CR>nn", "x foo ab foo\nfoo| bar\n\nend foo"),
        ("/foo/s-1<CR>n", "x foo ab| foo\nfoo bar\n\nend foo"),
        ("/foo/+1<CR>n", "x foo ab foo\nfoo bar\n\n|end foo"),
        ("/foo/+1<CR>nn", "x foo ab foo\nfoo bar\n\n|end foo"),
        ("?foo?e<CR>n", "x foo ab foo\nfo|o bar\n\nend foo"),
        ("?foo?e<CR>N", "x fo|o ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>?<CR>", "x foo ab foo\nfoo bar\n\nend |foo"),
        ("/foo/e<CR>?<CR>", "x foo ab foo\nfoo bar\n\nend fo|o"),
        ("/foo/e<CR>??<CR>", "x |foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/e<CR>??s<CR>", "x |foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/e<CR>//<CR>", "x foo ab |foo\nfoo bar\n\nend foo"),
        ("/foo/e<CR>/<CR>", "x foo ab fo|o\nfoo bar\n\nend foo"),
        ("/foo/e<CR>//s+1<CR>", "x foo ab f|oo\nfoo bar\n\nend foo"),
        ("/foo/e<CR>*", "x foo ab |foo\nfoo bar\n\nend foo"),
        ("/foo/e<CR>*n", "x foo ab foo\n|foo bar\n\nend foo"),
        ("/foo/e<CR>wvll*", "x foo |ab foo\nfoo bar\n\nend foo"),
        ("/foo/+1<CR>ggwvll#", "x foo ab foo\nfoo bar\n\nend |foo"),
    ]);
}

/// オペレータのあとでは、`e` のオフセットは包含的、行のオフセットは行単位（`n` `N` も）。Visual でも動く
#[test]
fn search_offsets_work_with_operators_and_visual() {
    check_foos(&[
        ("d/foo/e<CR>", "| ab foo\nfoo bar\n\nend foo"),
        ("d/foo/e+1<CR>", "|ab foo\nfoo bar\n\nend foo"),
        ("d/foo/s+1<CR>", "|oo ab foo\nfoo bar\n\nend foo"),
        ("d/foo/s-1<CR>", "| foo ab foo\nfoo bar\n\nend foo"),
        ("d/foo/+1<CR>", "|\nend foo"),
        ("d/foo/-1<CR>", "|foo bar\n\nend foo"),
        ("c/foo/e<CR>Z<Esc>", "|Z ab foo\nfoo bar\n\nend foo"),
        ("y/foo/e<CR>P", "x fo|ox foo ab foo\nfoo bar\n\nend foo"),
        ("/foo/e<CR>d/<CR>", "x f|o\nfoo bar\n\nend foo"),
        ("/foo/e<CR>dn", "x f|o\nfoo bar\n\nend foo"),
        ("/foo/e<CR>dN", "x f|o"),
        ("/foo/+1<CR>dn", "|x foo ab foo"),
        ("v/foo/e<CR>d", "| ab foo\nfoo bar\n\nend foo"),
        ("v/foo/+1<CR>d", "|oo bar\n\nend foo"),
        ("V/foo/e<CR>d", "foo |bar\n\nend foo"),
    ]);
    // 行末を越えて止まったら、Visual モードでなければ最後の文字へ（オペレータのあとも）
    check(&[
        ("   | ok!) foo.bar", "/a/s+3<CR>", "    ok!) foo.ba|r"),
        ("   | ok!) foo.bar", "d/a/s+3<CR>", "   |r"),
        ("   | ok!) foo.bar", "v/a/s+3<CR>d", "  | "),
        ("    日本語 |日本語", "d?語?b+2<CR>", "    日本語 |語"),
        ("|\n0x1f", "c/x1/s+3<CR><Esc>", "|f"),
    ]);
}

/// `3/foo` は 3 つ目の一致へ（オペレータの前後の回数は掛ける）。オペレータのあとの検索は `.` で繰り返せて、
/// 打ったパターンとオフセットで探し直す（そのあと別のパターンで探していても）
#[test]
fn counted_searches_and_repeated_search_operators() {
    check_foos(&[
        ("2/foo<CR>", "x foo ab |foo\nfoo bar\n\nend foo"),
        ("3/foo<CR>", "x foo ab foo\n|foo bar\n\nend foo"),
        ("5/foo<CR>", "x |foo ab foo\nfoo bar\n\nend foo"),
        ("9/foo<CR>", "x |foo ab foo\nfoo bar\n\nend foo"),
        ("3/foo/e<CR>", "x foo ab foo\nfo|o bar\n\nend foo"),
        ("2d/foo<CR>", "|foo\nfoo bar\n\nend foo"),
        ("d2/foo<CR>", "|foo\nfoo bar\n\nend foo"),
        ("2d2/foo<CR>", "|foo"),
        ("d9/foo<CR>", "|foo ab foo\nfoo bar\n\nend foo"),
        ("v2/foo<CR>d", "|oo\nfoo bar\n\nend foo"),
        ("d/ab<CR>.", "|ab foo\nfoo bar\n\nend foo"),
        ("d/foo/e<CR>.", "|\nfoo bar\n\nend foo"),
        ("d/foo<CR>/bar<CR>gg0.", "|foo\nfoo bar\n\nend foo"),
        ("d/foo<CR>/bar<CR>gg0n", "foo ab foo\nfoo |bar\n\nend foo"),
        ("d/foo/e<CR>/bar<CR>gg0.", "|\nfoo bar\n\nend foo"),
        ("d/foo/e<CR>/bar<CR>gg0n", " ab foo\nfoo |bar\n\nend foo"),
        ("d/foo<CR>2.", "|foo bar\n\nend foo"),
        ("d/foo<CR>3.", "|foo"),
        ("wd/foo<CR>2.", "x |foo"),
        ("c/foo/e<CR>Z<Esc>.", "|Z\nfoo bar\n\nend foo"),
    ]);
}

/// `gn` はカーソルの上か後ろの一致を、`gN` は上か前の一致を選ぶ（回数分先まで。端で回り込む）。オペレータの
/// あとならその一致に当て、`cgn` は `.` で次の一致を変える。オフセットは使わない
#[test]
fn gn_selects_the_match_under_or_after_the_cursor() {
    check_foos(&[
        ("/foo<CR>ggdgn", "x | ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>gggn<Esc>", "x fo|o ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>ggcgnZ<Esc>", "x |Z ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>ggcgnZ<Esc>.", "x Z ab |Z\nfoo bar\n\nend foo"),
        ("/foo<CR>ggcgnZ<Esc>..", "x Z ab Z\n|Z bar\n\nend foo"),
        ("/foo<CR>ggcgnZ<Esc>...", "x Z ab Z\nZ bar\n\nend |Z"),
        ("/foo<CR>ggcgnZ<Esc>....", "x Z ab Z\nZ bar\n\nend |Z"),
        ("/foo<CR>gg2dgn", "x foo ab| \nfoo bar\n\nend foo"),
        ("/foo<CR>ggd2gn", "x foo ab| \nfoo bar\n\nend foo"),
        ("/foo<CR>gg3gnd", "x foo ab foo\n| bar\n\nend foo"),
        ("/foo<CR>gggNd", "x | ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>ggdgN", "x | ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>GdgN", "x foo ab foo\n| bar\n\nend foo"),
        ("/foo<CR>G$dgn", "x foo ab foo\nfoo bar\n\nend| "),
        ("/foo<CR>G$gnd", "x foo ab foo\nfoo bar\n\nend| "),
        ("/foo/e<CR>ggdgn", "x | ab foo\nfoo bar\n\nend foo"),
        ("/o\\nf<CR>ggdgn", "x foo ab fo|oo bar\n\nend foo"),
        ("/zzz<CR>ggdgn", FOOS),
        ("ggdgn", FOOS),
    ]);
    check(&[
        ("x f|oo ab foo", "/foo<CR>``dgn", "x | ab foo"),
        ("x f|oo ab foo", "/foo<CR>``gNd", "x | ab foo"),
        ("x foo| ab foo", "/foo<CR>``dgn", "x foo ab| "),
        ("x foo |ab foo", "/foo<CR>``dgN", "x | ab foo"),
        ("a|aaa", "/aa<CR>``dgn", "|aa"),
        ("aa|aa", "/aa<CR>``dgn", "a|a"),
        ("aa|aa", "/aa<CR>``dgN", "a|a"),
        ("a|aaa", "/aa<CR>``dgN", "|aa"),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``gn<Esc>",
            "x foo ab foo\nfo|o bar",
        ),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``gN<Esc>",
            "x foo ab foo\n|foo bar",
        ),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``gnd",
            "x foo ab foo\n| bar",
        ),
    ]);
}

/// Visual モードの `gn` `gN` は、選択をその一致の端まで広げる（動かす端が選択の始まりより前なら、`gn` は次の
/// 一致の始まりまで）
#[test]
fn gn_extends_the_selection_in_visual_mode() {
    check_foos(&[
        ("/foo<CR>ggvgnd", "x | ab foo\nfoo bar\n\nend foo"),
        ("/foo<CR>gggngnd", "x| \nfoo bar\n\nend foo"),
        ("/foo<CR>ggwvgnd", "x foo| \nfoo bar\n\nend foo"),
        ("/foo<CR>ggwwwvgNd", "x foo ab |oo bar\n\nend foo"),
        ("/foo<CR>gg$vgNd", "x foo ab| \nfoo bar\n\nend foo"),
        ("/foo<CR>gg$vgnd", "x foo ab fo| bar\n\nend foo"),
    ]);
    check(&[
        (
            "x foo ab fo|o\nfoo bar",
            "/foo<CR>``vhhhgnd",
            "x foo ab fo|oo bar",
        ),
        (
            "x foo ab fo|o\nfoo bar",
            "/foo<CR>``vhhhgn<Esc>",
            "x foo ab foo\n|foo bar",
        ),
        (
            "x foo ab f|oo\nfoo bar",
            "/foo<CR>``vhgnd",
            "x foo ab f|oo bar",
        ),
        (
            "x foo a|b foo\nfoo bar",
            "/foo<CR>``vhgnd",
            "x foo a|oo\nfoo bar",
        ),
        (
            "x foo a|b foo\nfoo bar",
            "/foo<CR>``vlgNd",
            "x | foo\nfoo bar",
        ),
        (
            "x f|oo ab foo\nfoo bar",
            "/foo<CR>``vgnd",
            "x f| ab foo\nfoo bar",
        ),
        (
            "x f|oo ab foo\nfoo bar",
            "/foo<CR>``vgNd",
            "x |o ab foo\nfoo bar",
        ),
        (
            "x f|oo ab foo\nfoo bar",
            "/foo<CR>``vlgNd",
            "x |o ab foo\nfoo bar",
        ),
        ("x foo ab foo\nf|oo bar", "/foo<CR>``vhgnd", "x |o bar"),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``vhgn<Esc>",
            "x |foo ab foo\nfoo bar",
        ),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``vgN<Esc>",
            "x foo ab foo\n|foo bar",
        ),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``vgn<Esc>",
            "x foo ab foo\nfo|o bar",
        ),
        (
            "x foo ab foo\nf|oo bar",
            "/foo<CR>``vgngn<Esc>",
            "x |foo ab foo\nfoo bar",
        ),
    ]);
}

/// `'<` `'>` は直前の Visual モードの選択の始まり・終わり（行単位なら行頭・行末。Visual モードの中では前の選択）。
/// 行末にあれば、Visual モードでなければ最後の文字へ（オペレータのあとも）
#[test]
fn visual_marks_are_the_last_selection() {
    let text = "a|bc def\n  ghi jkl\nmno";
    check(&[
        (text, "vjl<Esc>gg`<", "a|bc def\n  ghi jkl\nmno"),
        (text, "vjl<Esc>gg`>", "abc def\n  |ghi jkl\nmno"),
        (text, "vjl<Esc>G'>", "abc def\n  |ghi jkl\nmno"),
        (text, "vjh<Esc>gg`>", "abc def\n|  ghi jkl\nmno"),
        (text, "vjlo<Esc>gg`<", "a|bc def\n  ghi jkl\nmno"),
        (text, "Vj<Esc>gg`>", "abc def\n  ghi jk|l\nmno"),
        (text, "Vj<Esc>G`<", "|abc def\n  ghi jkl\nmno"),
        (text, "<C-v>jl<Esc>gg`>", "abc def\n  |ghi jkl\nmno"),
        (text, "v$<Esc>gg`>", "abc de|f\n  ghi jkl\nmno"),
        (text, "gg`<", text),
        (text, "vjl<Esc>G`<``", "abc def\n  ghi jkl\nmn|o"),
        (text, "vl<Esc>vj`<d", "a| def\n  ghi jkl\nmno"),
    ]);
    check(&[
        (text, "vjl<Esc>Gd`<", "a|o"),
        (text, "Vj<Esc>ggd`>", "a|l\nmno"),
        (text, "v$<Esc>ggd`>", "abc de|f\n  ghi jkl\nmno"),
        (
            text,
            "vjl<Esc>Gy`<P",
            "a|bc def\n  ghi jkl\nmnbc def\n  ghi jkl\nmno",
        ),
        (text, "vjl<Esc>ggc`>Z<Esc>", "ab|Zghi jkl\nmno"),
    ]);
}

/// `'^` は最後に Insert モードを抜けた位置（行末にあれば、Visual モードでなければ最後の文字へ）
#[test]
fn insert_mark_is_where_insert_mode_ended() {
    let text = "a|bc def\n  ghi jkl\nmno";
    check(&[
        (text, "wiXY<Esc>gg`^", "abc XY|def\n  ghi jkl\nmno"),
        (text, "wiXY<Esc>G'^", "|abc XYdef\n  ghi jkl\nmno"),
        (text, "jAXY<Esc>gg`^", "abc def\n  ghi jklX|Y\nmno"),
        (text, "jA<Esc>gg`^", "abc def\n  ghi jk|l\nmno"),
        (text, "wcwZ<Esc>G`^", "abc |Z\n  ghi jkl\nmno"),
        (text, "jAXY<Esc>ggd`^", "abc de|Y\nmno"),
        (text, "jAXY<Esc>ggd'^", "mn|o"),
        (text, "jAXY<Esc>ggv`^d", "abc de|mno"),
    ]);
}

/// 全角の `。` `！` `？` は、後ろに空白がなくても文の終わり（閉じの `」` `』` `）` が続いてもよい。続く記号は
/// まとめる）。zz だけの決めごとなので、期待値は Neovim で `。` を `.` と空白に置き換えたときの動きから決めた
#[test]
fn wide_sentence_ends_need_no_space() {
    let text = "|これは文。次の文！最後？";
    check(&[
        (text, ")", "これは文。|次の文！最後？"),
        (text, "2)", "これは文。次の文！|最後？"),
        (text, "3)", "これは文。次の文！最後|？"),
        (
            "これは文。次の文！最後|？",
            "(",
            "これは文。次の文！|最後？",
        ),
        (
            "これは文。次の文！最|後？",
            "2(",
            "これは文。|次の文！最後？",
        ),
        ("これは文。次|の文！最後？", "dis", "これは文。|最後？"),
        ("これは文。次|の文！最後？", "das", "これは文。|最後？"),
        ("これは文。次|の文！最後？", "dis.", "これは文|。"),
        (
            "これは文。次|の文！最後？",
            "yisP",
            "これは文。次の文|！次の文！最後？",
        ),
        ("これは文。次|の文！最後？", "visd", "これは文。|最後？"),
        ("|これは文。次の文！最後？", "d)", "|次の文！最後？"),
        ("|これは文。次の文！最後？", "c2)Z<Esc>", "|Z最後？"),
        ("|本当？！次", ")", "本当？！|次"),
        ("|「はい。」次の文。", ")", "「はい。」|次の文。"),
        ("|前。 次", ")", "前。 |次"),
        ("|Hello. 今日は。明日", "2)", "Hello. 今日は。|明日"),
        ("|全角（注）の中。次", ")", "全角（注）の中。|次"),
    ]);
}

/// `gn` は保ちたい列を変えない（Visual のままの `j` や、Visual の `>` のあとのカーソルは前の列。`<Esc>` で抜ければ
/// カーソルの列）
#[test]
fn gn_keeps_the_remembered_column() {
    let text = "|x foo\nabcdefgh\nfoo";
    check(&[
        (text, "/foo<CR>0gn<Esc>j", "x foo\nabcd|efgh\nfoo"),
        (text, "/foo<CR>0vgn<Esc>j", "x foo\nabcd|efgh\nfoo"),
        (text, "/foo<CR>0gnjd", "x |bcdefgh\nfoo"),
        (text, "/foo<CR>0dgnj", "x \na|bcdefgh\nfoo"),
        (text, "/foo<CR>0vgn>", "|    x foo\nabcdefgh\nfoo"),
        (text, "/foo<CR>$Vgn>", "    x fo|o\n    abcdefgh\n    foo"),
    ]);
}

/// `:set sw=2` `:set shiftwidth=2` は `>>` `<<` の幅を変える（zz の字下げの幅はタブの幅と同じ 1 つなので、
/// `:set ts` と同じくタブの幅も変える）
#[test]
fn set_shiftwidth_changes_the_one_width() {
    for (command, width, expected) in [
        (":set sw=2<CR>", 2, "  x"),
        (":set shiftwidth=8<CR>", 8, "        x"),
    ] {
        let mut vim = Harness::new("|x");
        vim.keys(command);
        let width = VimEffect::SetTabWidth(TabWidth::new(width).unwrap());
        assert!(vim.others.contains(&width), "{command}");
        vim.keys(">>");
        assert_eq!(vim.text.as_str(), expected, "{command}");
    }
}
