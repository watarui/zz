//! 本物の Vim と比べる差分テストで見つけた食い違いを直したもの。
//! 期待値は当時 Vim 9.1（`autoindent` `shiftwidth=4` `expandtab`）で確かめた。今の基準は Neovim で、
//! Neovim との差分テスト（`against_nvim`）が見張っている。

use super::Harness;
use crate::vim::effect::{Overwrite, VimEffect};

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str, &str)] = &[
    // `:g/pattern/コマンド`（`d` のほか）。印を付けた行ごとに、その行で動かす（行を動かしても見失わない）
    ("|a,x\nb,y\na,z", ":g/a/s/,/;/<CR>", "a;x\nb,y\n|a;z"),
    ("|a,x\nb,y\na,z", ":v/a/s/,/;/<CR>", "a,x\n|b;y\na,z"),
    (
        "|a,x,1\nb,y\na,z,2",
        ":g/a/s/,/;/g<CR>",
        "a;x;1\nb,y\n|a;z;2",
    ),
    (
        "|foo bar\nbaz\nfoo qux",
        ":g/foo/s/o/0/<CR>",
        "f0o bar\nbaz\n|f0o qux",
    ),
    ("|a\nb\nc\nd", ":g/^/m0<CR>", "|d\nc\nb\na"),
    ("|a\nxb\nc\nxd", ":g/x/m0<CR>", "|xd\nxb\na\nc"),
    ("|a\nxb\nc\nxd", ":g/x/m$<CR>", "a\nc\nxb\n|xd"),
    ("|a\nxb\nc\nxd", ":g/x/t$<CR>", "a\nxb\nc\nxd\nxb\n|xd"),
    ("|a\nxb\nc\nxd", ":g/x/t.<CR>", "a\nxb\nxb\nc\nxd\n|xd"),
    ("|a\nxb\nc\nxd", ":g/x/t0<CR>", "|xd\nxb\na\nxb\nc\nxd"),
    ("|a\nxb\nc\nxd", ":g/x/><CR>", "a\n    xb\nc\n    |xd"),
    ("|a\nxb\nc\nxd", ":g/x/j<CR>", "a\nxb c\n|xd"),
    ("|x1\nx2\nx3\na", ":g/x/j<CR>", "x1 x2\n|x3 a"),
    ("|x1\nx2\nx3\na", ":g/x/.,+1j<CR>", "x1 x2\n|x3 a"),
    ("|a\nxb\nc\nxd", ":g/x/-1d<CR>", "xb\n|xd"),
    ("|a\nxb\nc\nxd", ":g/x/+1d<CR>", "a\nxb\n|xd"),
    ("|a\nxb\nc\nxd", ":g/x/s/$/;/<CR>", "a\nxb;\nc\n|xd;"),
    ("|a\nxb\nc\nxd", ":2,3g/x/s/x/Y/<CR>", "a\n|Yb\nc\nxd"),
    ("|a\nxb\nc\nxd", ":g/x/y<CR>P", "a\nxb\nc\n|xd\nxd"),
    ("|a\nxb\nc\nxd", ":g/zzz/s/x/Y/<CR>", "|a\nxb\nc\nxd"),
    ("|a\nxb\nc\nxd", ":g/x/s/zzz/Y/<CR>", "a\nxb\nc\n|xd"),
    ("|a\nxb\nc\nxd", "/x<CR>:g//s//Y/<CR>", "a\nYb\nc\n|Yd"),
    ("|a\nxb\nc\nxd", ":g/x/s//Y/<CR>n", "a\nYb\nc\n|Yd"),
    ("|a\nxb\nc\nxd", ":g/x/s/x/Y/<CR>@:", "a\nYb\nc\n|Yd"),
    ("|a\nb\nc\nd", ":g/[bc]/d<CR>", "a\n|d"),
    // 中のコマンドの範囲と行き先は、印の行ごとにその行から読む（`:g` を打った行は関係ない）。中のコマンドが
    // エラーになったら、その行で止める（`:s` の見つからないはエラーにしない）。期待値は Neovim 0.13.0 で確かめた
    ("a\nxb\nc\nxd\n|e", ":g/x/m+1<CR>", "a\nc\nxb\ne\n|xd"),
    ("xa\nxb\nc\n|xd", ":g/x/m+2<CR>", "c\nxa\nxb\n|xd"),
    ("xa\nb\nxc\nd\n|xe", ":g/x/.,+1d<CR>", "|xe"),
    ("|xa\nb\nxc\nd\nxe", ":g/x/m+1<CR>", "b\nxa\nd\nxc\n|xe"),
    ("xa\nb\n|xc\nd", ":g/x/m-2<CR>", "|xa\nb\nxc\nd"),
    (
        "  xa\n  b\n  |xc\n  d",
        ":g/x/m-2<CR>",
        "|  xa\n  b\n  xc\n  d",
    ),
    (
        "|b\nxa\nc\nxd\ne\nxf",
        ":g/x/s/a/Q/<CR>",
        "b\nxQ\nc\nxd\ne\n|xf",
    ),
    // マクロ（`q` で記録、`@` で再生、`@@` `@:`、`q{A-Z}` で足す）。キーが失敗したら再生を止める（`100@a`）
    ("|a,b\nc,d\ne,f", "qa0f,r;jq@a", "a;b\nc;d\ne|,f"),
    ("|a,b\nc,d\ne,f", "qa0f,r;jq100@a", "a;b\nc;d\ne|;f"),
    ("|a,b\nc,d\ne,f\ng,h", "qa0f,r;jq2@a", "a;b\nc;d\ne;f\ng|,h"),
    (
        "|a,b\nc,d\ne,f\ng,h",
        "qa0f,r;jq@a@@",
        "a;b\nc;d\ne;f\ng|,h",
    ),
    ("|foo\nbar\nbaz", "qaI- <Esc>jq@a@a", "- foo\n- bar\n-| baz"),
    ("|foo\nbar\nbaz", "qaA;<Esc>jq9@a", "foo;\nbar;\nbaz|;"),
    ("|foo\nbar\nbaz", "qaciwX<Esc>jq@a", "X\nX\n|baz"),
    ("|foo\nbar\nbaz", "qaddq@a", "|baz"),
    ("|foo\nbar\nbaz", "qayypq@a", "foo\nfoo\n|foo\nbar\nbaz"),
    ("|foo\nbar\nbaz", "qaoX<Esc>q@a", "foo\nX\n|X\nbar\nbaz"),
    ("|1\n\n", "qayyp<C-a>q3@a", "1\n2\n3\n4\n|5\n\n"),
    ("|x 1", "qa<C-a>q5@a", "x |7"),
    ("|foo bar\nfoo baz", "qa/foo<CR>xq@a", "|oo bar\noo baz"),
    (
        "|foo bar\nfoo baz",
        "qa:s/o/0/<CR>jq@a",
        "f0o bar\n|f0o baz",
    ),
    ("|foo bar\nfoo baz", ":s/o/0/<CR>j@:", "f0o bar\n|f0o baz"),
    ("|foo\nbar\nbaz", "qaxjq@aqAxq@a", "oo\nar\n|z"),
    ("|foo\nbar\nbaz", "qaxq.", "|o\nbar\nbaz"),
    ("|foo\nbar\nbaz", "qaxq@a.", "|\nbar\nbaz"),
    ("|foo\nbar\nbaz", "qaxjqu@a", "oo\n|bar\nbaz"),
    ("|foo\nbar\nbaz", "qa~q2@a", "FO|O\nbar\nbaz"),
    ("|foo\nbar\nbaz", "qaq@a", "|foo\nbar\nbaz"),
    ("|foo\nbar\nbaz", "@a", "|foo\nbar\nbaz"),
    ("|foo\nbar\nbaz", "@@", "|foo\nbar\nbaz"),
    ("|foo\nbar\nbaz", "qaVjdq@a", "|baz"),
    ("|foo bar\nbaz qux", "qaveUwq@a", "FOO BAR\n|baz qux"),
    ("|foo bar\nbaz qux", "qacwX<Esc>wq@a", "X X\n|baz qux"),
    ("|ab\nab\nab", "qa<C-v>jIX<Esc>q", "|Xab\nXab\nab"),
    ("|a\nb\nc\nd", "qajq3@a", "a\nb\nc\n|d"),
    ("|a\nb\nc\nd", "qajddq@a", "a\n|c"),
    ("|x\nfoo\nx", "qa/zzz<CR>xq@a", "|\nfoo\nx"),
    (
        "|foo(a, b)\nfoo(c, d)",
        "qaf(ci(X<Esc>jq@a",
        "foo(X)\nfoo(|c, d)",
    ),
    // `gJ` `:j!`（空白を足しも消しもせずにつなぐ）、`gI`（行頭の 1 列目から入力）、`gi`（最後に入力を終えた所から入力）
    ("|a\n  b\nc", "gJ", "a|  b\nc"),
    ("|a \n  b\nc", "gJ", "a |  b\nc"),
    ("|a\n  b\nc", "3gJ", "a  b|c"),
    ("|a\n  b\nc", "gJgJ", "a  b|c"),
    ("a\n|  b", "gJ", "a\n|  b"),
    ("|a\n\nc", "gJ", "|a\nc"),
    ("|a\n)\nc", "gJ", "a|)\nc"),
    ("|a\n  b\nc", "VjgJ", "a|  b\nc"),
    ("|a\n  b\nc", "vgJ", "a|  b\nc"),
    ("|a\n  b\nc", "gJu", "|a\n  b\nc"),
    ("|a\n  b\nc", "gJj.", "a  b\n|c"),
    ("|a\n  b\nc", ":j!<CR>", "|a  b\nc"),
    ("|a\n  b\nc", ":%j!<CR>", "|a  bc"),
    ("|a\n  b\nc", ":1,2j!<CR>", "|a  b\nc"),
    ("|a\n  b\nc", ":%j<CR>", "|a b c"),
    ("  a|bc", "gIX<Esc>", "|X  abc"),
    ("  a|bc", "3gIX<Esc>", "XX|X  abc"),
    ("  a|bc", "gIX<Esc>j.", "|XX  abc"),
    ("  a|bc\ndef", "gIX<Esc>j.", "X  abc\n|Xdef"),
    // オペレータのあと・Visual モードの `gI` は入力に入らず、0 桁目へ動くだけ（オペレータは捨て、選択は残る）
    ("  a|bc", "dgI", "|  abc"),
    ("  a|bc", "d2gIx", "| abc"),
    ("  a|bc", "cgIx", "| abc"),
    ("  a|bc d", "vgIx", "|c d"),
    ("  a|bc d", "vlgId", "|c d"),
    ("  a|bc\n  de", "VgId", "|  de"),
    ("  a|bc\n  de", "dgIj", "  abc\n|  de"),
    ("ab|c\ndef", "iX<Esc>jgiY<Esc>", "abX|Yc\ndef"),
    ("ab|c\ndef", "aX<Esc>jgiY<Esc>", "abcX|Y\ndef"),
    ("ab|c\ndef", "AX<Esc>jgiY<Esc>", "abcX|Y\ndef"),
    ("ab|c\ndef", "oX<Esc>gggiY<Esc>", "abc\nX|Y\ndef"),
    ("ab|c\ndef", "giY<Esc>", "ab|Yc\ndef"),
    ("ab|c\ndef", "iXY<Esc>0giZ<Esc>", "abXY|Zc\ndef"),
    ("ab|c\ndef", "ciwXY<Esc>0giZ<Esc>", "XY|Z\ndef"),
    ("ab|c\ndef", "iX<Esc>j2giY<Esc>", "abXY|Yc\ndef"),
    // 改行で終わらないテキストで足した後ろの空の行は、カーソルが乗ったので行として数える
    // （`o<Esc>` のあとの `dd` で上の行を消さない）。Ex の 0 行目（`:m0` `:m-2` `:-` を先頭の行で）
    ("  -|7", "o<Esc>j", "  -7\n|"),
    ("  -|7", "o<Esc>G", "  -7\n|"),
    ("  -|7", "o<Esc>dd", "  |-7"),
    ("  -|7", "o<Esc>J", "  -7\n|"),
    ("  -|7", "o<Esc>w", "  -7\n|"),
    ("'|s'", ":-<CR>", "'|s'"),
    ("{d}\n|\nfoo", ":m-2<CR>", "|\n{d}\nfoo"),
    ("{d}\n|\nfoo", ":m0<CR>", "|\n{d}\nfoo"),
    ("{d}\n|\nfoo", ":t-2<CR>", "|\n{d}\n\nfoo"),
    ("{d}\n|\nfoo", ":0,.d<CR>", "|foo"),
    ("a\nb\n|c", ":-2,.m0<CR>", "a\nb\n|c"),
    ("a\nb\n|c", ":m-3<CR>", "|c\na\nb"),
    ("\n    {d}| 0x1f", "Vk+S<Esc>3D", "\n|"),
    // `Ctrl-A` `Ctrl-X`: カーソルの上か後ろの最初の数。0 で始まる数は 8 進数にせず桁数を保つ（`nrformats=bin,hex`）。
    // Visual では行ごとに、`g Ctrl-A` は連番に
    ("|a 12 b 3", "<C-a>", "a 1|3 b 3"),
    ("|1\nab 5", "vj<C-a>", "|2\nab 5"),
    ("|-0x1f", "<C-a>", "-0x2|0"),
    ("    |x1", "A<Esc>:m+1<CR>", "    x|1"),
    ("|a\nb", ":t+2<CR>", "|a\nb"),
    ("|xa\nb\nxc", ":g/x/d<CR>p", "b\n|xc"),
    ("|a\nxb\nc", ":v/x/d<CR>P", "|c\nxb"),
    ("ba|r {d}", "di{", "bar {|}"),
    ("f|oo(a, (b)) x", "ca(Z<Esc>", "foo|Z x"),
    ("|x (a) (b)", "di(.", "x (|) (b)"),
    ("    bar| foo , (b c)", "<i(", "bar foo| , (b c)"),
    ("a|b [", "di[", "a|b ["),
    ("|abcd\nx", "$jlk", "abc|d\nx"),
    ("ab|cd\nx", "jhk", "ab|cd\nx"),
    ("|abcd\nxy", "lljlk", "ab|cd\nxy"),
    ("a|b", "qalxq@a", "|a"),
    ("|foo", "3>h", "|    foo"),
    (" | ", "2dge", "|"),
    ("ab c|d", "d3ge", "|"),
    ("|Foo x foo", "*", "Foo x |foo"),
    ("|Foo x foo Foo", "*n", "Foo x foo |Foo"),
    ("|Foo x foo", "*:s//Z/g<CR>", "|Z x Z"),
    ("|Foo\nfoo\nx", "*:v//d<CR>", "Foo\n|foo"),
    ("|Foo x foo Foo", "/Foo<CR>n", "|Foo x foo Foo"),
    ("|abcdef", "qaxqqb@aq@b", "|def"),
    (
        "    |foo\n    bar\n    baz",
        "qao<CR>x<Esc>qjj@a",
        "    foo\n\n    x\n    bar\n    baz\n\n    |x",
    ),
    ("|xa\nxb", ":g/x/s/x/Y/<CR>qaxq@a", "Ya\n|"),
    ("a|bcd\nwxyz", "<C-v>jX", "a|cd\nwyz"),
    ("a|bcd\nwxyz", "<C-v>jYP", "a|bbcd\nwxxyz"),
    ("a|bcd\nwxyz", "<C-v>jSQ<Esc>", "|Q"),
    ("  x1| (b", "<C-v>^GYp", "  x|x1 1 (b"),
    (
        "|a\nb\nc\nd\ne\nf\ng",
        "jjVj>jj.",
        "a\nb\n    c\n    d\n|    e\n    f\ng",
    ),
    ("ab|cdefgh", "vld.", "ab|gh"),
    (
        "ab|cdef\nabcdef\nabcdef\nabcdef",
        "<C-v>jldjj.",
        "abef\nabef\nab|ef\nabef",
    ),
    ("|a\nb\nc\nd\ne\nf", "vjdj.", "\n|\ne\nf"),
    ("|xa\nxb\nc", ":g/x/+1s/$/!/<CR>", "xa\nxb!\n|c!"),
    ("|xa\nxb", ":g/x/s/x/-\\r/<CR>", "-\na\n-\n|b"),
    ("|ab cd\nab cd", "qawviwyPjq@a", "ab cdcd\nab c|d"),
    ("|a b\nc", "qawxq5@a", "a \n|"),
    ("|ab\ncd", "qawq3@aiZ<Esc>", "ab\nc|Zd"),
    ("|ab cd ef", "qaexq5@a", "a c |e"),
    ("|ab  ", "qaeq@aiZ<Esc>", "ab |Z "),
    ("a 1|2 b 3", "<C-a>", "a 1|3 b 3"),
    ("|a 12 b", "5<C-a>", "a 1|7 b"),
    ("|a 12 b", "20<C-x>", "a -|8 b"),
    ("|x -1", "<C-a>", "x |0"),
    ("|x 0", "<C-x>", "x -|1"),
    ("|x -5", "10<C-a>", "x |5"),
    ("|- 1", "<C-a>", "- |2"),
    ("|a-1", "<C-a>", "a|0"),
    ("1-|2", "<C-a>", "1-|1"),
    ("|007", "<C-a>", "00|8"),
    ("|009", "<C-a>", "01|0"),
    ("|099", "<C-a>", "10|0"),
    ("|0x0f", "<C-a>", "0x1|0"),
    ("|0x10", "<C-x>", "0x0|f"),
    ("|0xFe", "<C-a>", "0xf|f"),
    ("|0XAB", "<C-a>", "0XA|C"),
    ("|0x0", "<C-x>", "0xfffffffffffffff|f"),
    ("|0b011", "<C-a>", "0b10|0"),
    ("|0b10", "<C-x>", "0b0|1"),
    ("0x1|f", "<C-a>", "0x2|0"),
    ("|abc", "<C-a>", "|abc"),
    // 数がなければ失敗する（マクロは止まる）が、`.` はその `Ctrl-A` を繰り返す
    ("1 a|bcd", "x<C-a>.", "1 a|cd"),
    ("1 a|bcd", "qq<C-a>xq@q", "1 a|cd"),
    ("x1 foo.b|ar", "CZ Z<Esc><C-a>.", "x1 foo.bZ |Z"),
    ("|a 12 b", "<C-a>.", "a 1|4 b"),
    ("|a 12 b", "3<C-a>..", "a 2|1 b"),
    ("|1\n1\n1", "VG<C-a>", "|2\n2\n2"),
    ("|1\n1\n1", "VGg<C-a>", "|2\n3\n4"),
    ("|1\n1\n1", "VG3g<C-a>", "|4\n7\n10"),
    ("|x 1\nfoo\nx 1", "VGg<C-a>", "|x 2\nfoo\nx 3"),
    ("1 |1\n1 1\n1 1", "<C-v>jj<C-a>", "1 |2\n1 2\n1 2"),
    ("1 |1\n1 1\n1 1", "<C-v>jjg<C-x>", "1 |0\n1 -1\n1 -2"),
    ("a1 |b2\nc3 d4", "vj<C-a>", "a1 |b3\nc4 d4"),
    ("a1 |b2\nc3 d4", "vjh<C-a>", "a1 |b3\nc4 d4"),
    ("|1\n1\n1", "VG<C-a>j.", "2\n|3\n3"),
    ("-|1 -1", "v<C-a>", "-|2 -1"),
    ("|1\n\n1", "VGg<C-a>", "|2\n\n3"),
    // 端の行から外へ出るモーションは失敗し、オペレータごと取り消す
    ("|a\nb", "dk", "|a\nb"),
    ("a\n|b", "dj", "a\n|b"),
    ("a\n|b", "2dd", "a\n|b"),
    ("a\n|bcd", "3$", "a\n|bcd"),
    ("a\nb|cd", "2D", "a\nb|cd"),
    // 段落の移動は、回数を使い切る前にテキストの端に着いたら失敗する
    ("|a\n\nb\n\nc\n\nd", "2}", "a\n\nb\n|\nc\n\nd"),
    ("a\n\nb\n\nc\n\n|d", "3{", "a\n|\nb\n\nc\n\nd"),
    ("a\n\nb\n\n|c", "3}", "a\n\nb\n\n|c"),
    // 大文字・小文字のオペレータは、元の位置とモーションの先の前の方に残る
    ("|aBc\nd", "guu", "|abc\nd"),
    ("a\n|bc", "gUk", "|A\nBC"),
    ("|ab\ncd\nef", "2gUU", "|AB\nCD\nef"),
    // 行単位の Visual のあとは、起点の行の行頭とカーソルの前の方
    ("a|bc\nde", "Vjy", "|abc\nde"),
    ("a|bc", "Vy", "|abc"),
    ("ab\nc|de", "Vky", "a|b\ncde"),
    // 行単位のヤンクも、元の位置とモーションの先の前の方
    ("ab\ncd\ne|f", "ygg", "a|b\ncd\nef"),
    ("a\nb|cd", "yk", "|a\nbcd"),
    ("a|b\ncd", "yj", "a|b\ncd"),
    // 文字単位の Visual で短い行へ上下に動くと、改行の上に止まる（その行の最後の文字は選ばない）
    ("ab\ncde|f", "vkd", "a|b"),
    ("ab\ncde|f", "vkld", "a|b"),
    ("ab\ncde|f", "vkhd", "|a"),
    ("ab\ncde|f", "vkcZ<Esc>", "ab|Z"),
    ("ab\ncde|f", "vkU", "a|b\nCDEF"),
    ("ab\ncde|f", "vkJ", "ab| cdef"),
    ("ab|cd\nx\nyz", "vjjd", "a|b"),
    // テキストの先頭の `b` `ge` は失敗する。排他的なモーションが行頭で終わったら、その行は字下げしない
    ("|ab", ">b", "|ab"),
    ("| ", ">B", "| "),
    ("|ab", ">ge", "|ab"),
    ("a\n|b", ">b", "|    a\nb"),
    ("x a\n|b", ">2b", "|    x a\nb"),
    // Visual の選択に当てた変更の `.` は、カーソルから同じ大きさを選び直して当てる
    ("a|bc def ghi", "vd.", "a| def ghi"),
    ("a|bc\ndef\nghi", "Vd.", "g|hi"),
    ("a|bc\ndef\nghi", "Vj>.", " |       abc\n        def\nghi"),
    (
        "a|bc\ndef\nghi",
        "V3>j.",
        "            abc\n |           def\nghi",
    ),
    ("a|bc\ndef\nghi\njkl", "Vjc1<Esc>j.", "1\n|1"),
    ("a|bc\ndef\nghi\njkl", "vjlc1<Esc>j.", "a1\ng|1"),
    ("a|bc\ndef\nghi\njkl", "<C-v>jlx.", "|\n\nghi\njkl"),
    ("a|bc\ndef\nghi\njkl", "vjy.", "a|bc\ndef\nghi\njkl"),
    // 排他的なモーションが行頭で終わったら前の行の行末で終え、始まりより前が空白だけなら行単位。
    // `d` は始まりより前と終わりより後ろが空白だけなら行単位
    ("a|bc\ndef\n\nx", "d}", "|a\n\nx"),
    ("a|bc\ndef\n\nx", "c}z<Esc>", "a|z\n\nx"),
    ("|abc\ndef\n\nx", "d}", "|\nx"),
    ("  |abc\ndef\n\nx", "c}z<Esc>", "  |z\n\nx"),
    ("|abc\ndef\n\nx", "y}P", "|abc\ndef\nabc\ndef\n\nx"),
    ("a\n\nb|c\nd", "d{", "a\n|c\nd"),
    ("a\n|\n\nb", "d}", "|a"),
    ("|  \n  abc", "dw", "|\n  abc"),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "d/}<CR>",
        "fn f() {\n    let x =| \n}",
    ),
    (
        "fn f() {\n    |let x = foo(a, b);\n}",
        "d/}<CR>",
        "fn f() {\n|}",
    ),
    ("x\n  a\n  b  \nc", "jfadfb", "x\n  |a\n  b  \nc"),
    // 検索もオペレータのモーションになる
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "d/b<CR>",
        "fn f() {\n    let x = |b);\n}",
    ),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "c/b<CR>z<Esc>",
        "fn f() {\n    let x = |zb);\n}",
    ),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "d?l<CR>",
        "fn f() {\n    |foo(a, b);\n}",
    ),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "d/zzz<CR>",
        "fn f() {\n    let x = |foo(a, b);\n}",
    ),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "/a<CR>0dn",
        "fn f() {\n|a, b);\n}",
    ),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        "/b<CR>0cnz<Esc>",
        "fn f() {\n|zb);\n}",
    ),
    ("fn f() {\n    let x = |foo(a, b);\n}", "/}<CR>ggdn", "|}"),
    // `:g` のあとは最後に消した行の位置、`:j` のあとはつないだ行の最初の空白でない文字
    (
        "fn main() {\n    let x = |foo(a, b);\n}",
        ":v/a/d<CR>",
        "fn main() {\n    |let x = foo(a, b);",
    ),
    ("|a\nb\na\nb\nc", ":g/b/d<CR>", "a\na\n|c"),
    ("|a\nb\na\nb\nc", ":2,4g/a/d<CR>", "a\nb\n|b\nc"),
    (
        "fn f() {\n    let x = |foo(a, b);\n}",
        ":j<CR>",
        "fn f() {\n    |let x = foo(a, b); }",
    ),
    ("|  \nx\ny", ":1j<CR>", "  |x\ny"),
    // つなぐ行がなくても、その行へ動く
    ("a\n|b\nc", ":$j<CR>", "a\nb\n|c"),
    ("| ", ":j<CR>", "| "),
    ("bar |\"q", ":j<CR>", "bar |\"q"),
    ("ab|cd\nx\nyyyy", ":$j<CR>", "abcd\nx\nyy|yy"),
    // `_` にオペレータを当てると、同じオペレータを重ねたのと同じ（`y_` はカーソルを動かさない）
    ("bar {d} b|ar", "y_", "bar {d} b|ar"),
    ("bar {d} b|ar\nx\ny", "d2_", "|y"),
    ("  a|b\n  x", ">2_", "   |   ab\n      x"),
    ("ab|c\nx", "2y_P", "|abc\nx\nabc\nx"),
    // 空の行の `iw` は空の範囲
    ("a\n|\nb", "ciwX<Esc>", "a\n|X\nb"),
    ("a\n|\nb", "yiwP", "a\n|\nb"),
    // `*` `#` は、カーソルの上か後ろの最初の単語。なければ記号の並び
    ("\"q| r\"", "*", "\"q |r\""),
    ("-| -", "#", "|- -"),
    ("  !? |{d}", "#", "  !? {|d}"),
    ("|!? - 日本語", "*", "!? - |日本語"),
    ("  (b c) 's' a| テスト。", "*", "  (b c) 's' a |テスト。"),
    ("foo.b|ar foo", "*", "foo.|bar foo"),
    ("a |!? b\n!? c", "*", "a !? |b\n!? c"),
    (" |   !?", "*", "    |!?"),
    // 1 行の文字列を矩形に貼るとき、矩形の左端に届かない短い行には貼らない（矩形のレジスタなら空白で埋める）
    ("|R\n  ab\n\n  cd", "ylG^<C-v>kkp", "R\n  |Rb\n\n  Rd"),
    ("|R\nab\nx\ncd", "ylGl<C-v>kk$p", "R\na|R\nxR\ncR"),
    (
        "PQ\nRS\nTU\n  abc\nx\n  c|de",
        "gg0<C-v>jly4G^<C-v>jjp",
        "PQ\nRS\nTU\n  |PQbc\nx RS\n  de",
    ),
    // 回数付きの矩形の `p` は、矩形を横に並べる（短い行は矩形の幅まで空白で埋める）
    ("    (b c) x1 ba|r", "<C-v>T d3p", "    (b c) x1 |barbarbar"),
    (
        "|ab\nc\nxyz\nxyz",
        "<C-v>j$y2j2p",
        "ab\nc\nx|ababyz\nxc c yz",
    ),
    ("|ab\nc\nxyz", "<C-v>j$y2j3p", "ab\nc\nx|abababyz\n c c c"),
    // `:s` `:g` のパターンは直前の検索になる（`n` で探せる）。空のパターンは直前の検索のパターン
    ("a o\n|o b o", ":s/o/Z/<CR>n", "a o\nZ b |o"),
    ("a o\n|o b o", ":s/o/Z/g<CR>N", "a |o\nZ b Z"),
    ("foo\nbar\n|o", ":%s/o/Z/<CR>n", "fZ|o\nbar\nZ"),
    ("a\n|b\nc", "?a<CR>:s/c/Z/<CR>n", "a\nb\n|c"),
    ("|foo bar\nfoo", "*:%s//X/g<CR>", "X bar\n|X"),
    ("|foo bar\nfoo", "/bar<CR>:%s//X<CR>", "|foo X\nfoo"),
    ("|a\nb\na", "/a<CR>:g//d<CR>", "|b"),
    // 飛ぶ移動（`G` 検索 `%` 印へ）の前の位置へ `''` `` `` `` で戻る（戻るたびに入れ替わる）。`:4` は飛ぶ移動
    // ではない（`gg` の前へ戻る。Neovim で確かめた）
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "G''",
        "fn main() {\n    |let x = foo(a, b);\n    let y = foo(b);\n}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "G''''",
        "fn main() {\n    let x = foo(a, b);\n    let y = foo(b);\n|}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "/y<CR>``",
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "*``",
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "gg:4<CR>``",
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "%``",
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "maG'a``",
        "fn main() {\n    let x = foo(a, b);\n    let y = foo(b);\n|}",
    ),
    (
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
        "m`G``",
        "fn main() {\n    let x = foo(a, |b);\n    let y = foo(b);\n}",
    ),
    // `&` は直前の置換をこの行に（Neovim と同じく `:&&` でフラグも引き継ぐ。`.` では繰り返さない）
    ("|foo foo\nfoo foo", ":s/foo/X/g<CR>j&", "X X\n|X X"),
    (
        "|foo foo\nfoo foo\nfoo",
        ":s/foo/X/<CR>j&j.",
        "X foo\nX foo\n|foo",
    ),
    // 置換で行が増えたら、カーソルは最後に置き換えた行の、増えた最後の行
    ("|a,b,c", ":s/,/\\r/g<CR>", "a\nb\n|c"),
    ("|a,b\nc,d\ne", ":%s/,/\\r/g<CR>", "a\nb\nc\n|d\ne"),
    // Visual の大文字の `X` `D` `Y` `C` `S` `R` は行全体に。矩形の `X` `D` `Y` `C` は行末まで
    // `.` は今のカーソルで `vjD` を打ち直す（Neovim 0.13 の Visual の `.`）
    ("ab|cd\nefgh\nij", "vjD.", "i|j"),
    ("ab|cd\nefgh\nij", "vjYGp", "abcd\nefgh\nij\n|abcd\nefgh"),
    ("  ab|cd\n  efgh\nij", "vjC_<Esc>", "  |_\nij"),
    ("  ab|cd\n  efgh\nij", "vjS<Esc>", "|\nij"),
    ("ab|cd\nefgh\nij", "vjR_<Esc>", "|_\nij"),
    ("ab|cd\nefgh\nij", "<C-v>jlX", "a|b\nef\nij"),
    ("ab|cd\nefgh\nij", "<C-v>j$hD", "a|b\nef\nij"),
    ("ab|cd\nefgh\nij", "<C-v>jlY$p", "abcd|cd\nefghgh\nij"),
    ("ab|cd\nefgh\nij", "<C-v>jlS_<Esc>", "|_\nij"),
    (
        "fn main() {\n    let |x = foo(a, b);\n    bar(x);\n}",
        "<C-v>jlC_<Esc>",
        "fn main() {\n    let |_\n    bar(_\n}",
    ),
    // 相対の行番号（`+1` `-` `$-1` `'a+1`）
    (
        "fn main() {\n    let |x = 1;\n    let y = 2;\n    let z = 3;\n}",
        ":.,+1d<CR>",
        "fn main() {\n    |let z = 3;\n}",
    ),
    (
        "fn main() {\n    let |x = 1;\n    let y = 2;\n    let z = 3;\n}",
        ":m+1<CR>",
        "fn main() {\n    let y = 2;\n    let |x = 1;\n    let z = 3;\n}",
    ),
    (
        "fn main() {\n    let x = 1;\n    let y = 2;\n    let |z = 3;\n}",
        ":m-2<CR>",
        "fn main() {\n    let x = 1;\n    let |z = 3;\n    let y = 2;\n}",
    ),
    (
        "fn main() {\n    let x = 1;\n    let y = 2;\n    let |z = 3;\n}",
        ":-<CR>",
        "fn main() {\n    let x = 1;\n    let |y = 2;\n    let z = 3;\n}",
    ),
    (
        "fn main() {\n    let |x = 1;\n    let y = 2;\n    let z = 3;\n}",
        ":$-1d<CR>",
        "fn main() {\n    let x = 1;\n    let y = 2;\n|}",
    ),
    (
        "fn main() {\n    let |x = 1;\n    let y = 2;\n    let z = 3;\n}",
        ":.,++s/\\d/N/<CR>",
        "fn main() {\n    let x = N;\n    let y = N;\n    |let z = N;\n}",
    ),
    (
        "fn main() {\n    let |x = 1;\n    let y = 2;\n    let z = 3;\n}",
        "ma:'a+1d<CR>",
        "fn main() {\n    let x = 1;\n    |let z = 3;\n}",
    ),
    ("a\n|b", ":-5,.d<CR>", "a\n|b"),
    // 最後の行を越える範囲は何もしない（行番号だけなら最後の行へ動く）
    ("a\n|b\nc", ":2,5d<CR>", "a\n|b\nc"),
    ("a\n|b\nc", ":4d<CR>", "a\n|b\nc"),
    ("a\n|b\nc", ":2,9s/b/X/<CR>", "a\n|b\nc"),
    // `:>` `:<` のあとは範囲の最後の行
    ("a\n|b\nc", ":2,3><CR>", "a\n    b\n    |c"),
    ("a\n|b\nc", ":1,2><CR>", "    a\n    |b\nc"),
    ("a\n|b\nc", ":2,3<<CR>", "a\nb\n|c"),
    // 何も変えなかったオペレータも `.` で繰り返す
    ("!? \"|q", "AZ Z<Esc><<.", "!? \"qZ |Z"),
    ("|a", "guu.", "|a"),
    ("|ab", "d0ix<Esc>.", "|xxab"),
    // 後ろに空白のない `aw` は前の空白を含めるが、字下げは含めない
    ("  |foo", "daw", " | "),
    ("  |foo", "yaw", "  |foo"),
    ("  foo |bar", "daw", "  fo|o"),
    // `a"` は後ろに空白がなければ前の空白を含める（字下げも）
    ("x = |'abc'", "da'", "x |="),
    ("x = \"|abc\"", "ya\"", "x =| \"abc\""),
    ("  \"|abc\"", "da\"", "|"),
    ("f(\"a\", \"|b\")", "da\"", "f(\"a\",|)"),
    // テキストを変えたり Visual を抜けたりしたら、上下に動くときの列は今の列から
    ("abcd|ef\nabc\nabcdef", "jrQj", "abcdef\nabQ\nab|cdef"),
    ("abcd|ef\nab\nabcdef", "jylPj", "abcdef\nabb\na|bcdef"),
    ("abcd|ef\nab\nabcdef", "jv<Esc>j", "abcdef\nab\na|bcdef"),
    ("ab\nc|def\nxyz", "vkJj", "ab cdef\nxy|z"),
    // 矩形の `>` は空行に空白を足さない
    ("|a\n\nb", "<C-v>jj>", "|    a\n\n    b"),
    // 矩形で短い行へ上下に動くと、矩形の列はその行の行末（改行の位置）から
    ("ab\ncde|f", "<C-v>kd", "a|b\ncd"),
    ("ab\ncde|f", "<C-v>kIX<Esc>", "ab|X\ncdXef"),
    ("ab|cd\nx\nefgh", "<C-v>jjd", "ab|d\nx\nefh"),
    (
        "fn f() {\n    let x = foo(a, |b);\n}",
        "<C-v>kI// <Esc>",
        "fn f() {|// \n    let // x = foo(a, b);\n}",
    ),
    // 中身が行全体の `i{` は行単位（`{` が行末、`}` の前が字下げだけ）。Visual では改行まで選ぶ
    ("f() {\n    a;\n    |b;\n}", "di{", "f() {\n|}"),
    ("f() {\n    a;\n    |b;\n}", "ci{x<Esc>", "f() {\n    |x\n}"),
    (
        "f() {\n    a;\n    |b;\n}",
        "yi{P",
        "f() {\n    |a;\n    b;\n    a;\n    b;\n}",
    ),
    ("f() {\n    a;\n    |b;\n}", "vi{d", "f() {\n|}"),
    ("{\n  |a\n  }", "di{", "{\n  |}"),
    ("{\n\n|}", "di{", "{\n|}"),
    ("{ a\n  |b\n}", "di{", "|{\n}"),
    // 印はオペレータのモーションにもなる（`'a` は行単位、`` `a `` は文字単位）
    ("a\nb|cd\ne", "majd'a", "|a"),
    ("a\nb|cd\ne", "ma0d`a", "a\n|cd\ne"),
    // `+` `-` `Enter` `_` `g_` `|`
    ("|a\n  b\nc", "<CR>", "a\n  |b\nc"),
    ("a\n  b\n|c", "-", "a\n  |b\nc"),
    ("|a\n  b\nc", "-", "|a\n  b\nc"),
    ("a\n  |b\nc", "d_", "a\n|c"),
    ("a b  \nc|", "kg_", "a |b  \nc"),
    ("  abc|d", "3|", "  |abcd"),
    ("  abc|d", "d3|", "  |d"),
    // 行単位の Visual の `r` のあとは、最初の行の行頭
    ("ab\nc|d", "Vkr-", "|--\n--"),
    ("  \n | ", "VggrQ", "|QQ\nQQ"),
    // 最後の空行での `e` `E` は戻らない
    ("a\n|", "e", "a\n|"),
    ("-\n|", "2E", "-\n|"),
    // `yy` `Y` はカーソルを動かさない
    ("  a|b", "yy", "  a|b"),
    ("  a|b\ncd", "2yy", "  a|b\ncd"),
    ("  a|b", "Y", "  a|b"),
    // オペレータの回数は `G` `gg` の行番号になる。`{count}%` は全体のその割合の行
    ("|a\nb\nc\nd", "2dG", "|c\nd"),
    ("|A\nB\nC\nD", "2guG", "|a\nb\nC\nD"),
    ("|a\nb\nc\nd", "50%", "a\n|b\nc\nd"),
    ("|a\nb\nc\nd", "101%", "|a\nb\nc\nd"),
    // 矩形の `>` `<` は矩形の左の列からずらす。左の列に届かない行は飛ばす
    ("a|bcd\nx\nefgh", "<C-v>jj>", "a|    bcd\nx    \ne    fgh"),
    ("a|      b\nc      d\ne", "<C-v>jj<", "a|  b\nc  d\ne"),
    ("a|  b\nc      d", "<C-v>j2<", "a|b\ncd"),
    // 矩形の `I` `A` のあとは矩形の左上。何も打たなければ動かない
    ("a|bc\ndef", "<C-v>jIX<Esc>", "a|Xbc\ndXef"),
    ("a|bc\ndef", "<C-v>jAX<Esc>", "a|bXc\ndeXf"),
    ("a|bc\ndef", "<C-v>jA<Esc>", "a|bc\ndef"),
    // 自動の字下げを消して抜けても、上下に動くときの列は字下げの後ろ
    ("  |a\n  b", "O<Esc>j", "\n  |a\n  b"),
    // 回数付きの挿入は、抜けるときに入力をその回数にする
    ("a|b", "3ix<Esc>", "axx|xb"),
    ("a|b", "3ax<Esc>", "abxx|x"),
    ("a|b", "2Ax<Esc>", "abx|x"),
    ("  |a\nb", "3ox<Esc>", "  a\n  x\n  x\n  |x\nb"),
    ("  |a\nb", "3Ox<Esc>", "  x\n  x\n  |x\n  a\nb"),
    ("  |a\nb", "3o<Esc>", "  a\n\n\n|\nb"),
    // 行を移る `G` `gg` `{N}%` `:{N}` は列を保ち、短い行で丸めても次の移動で元の列へ戻る（Neovim の既定
    // `nostartofline`。`$` のあとは行末）
    ("abcdefgh\nab\nabcd", "llllGkk", "abcd|efgh\nab\nabcd"),
    ("abcdefgh\nab\nabcd", "$Gkk", "abcdefg|h\nab\nabcd"),
    ("abcdefgh\nab\nabcd", "llll:3<CR>kk", "abcd|efgh\nab\nabcd"),
    ("abcdefgh\nab\nabcd", "llll50%kk", "abcd|efgh\nab\nabcd"),
    // 保つ列は見た目の列（全角は 2 列、タブは字下げの幅の倍数まで）。全角の途中にかかれば、その文字の頭へ
    (
        "ab|cdef\n日本語です\nabcdef",
        "j",
        "abcdef\n日|本語です\nabcdef",
    ),
    (
        "ab|cdef\n日本語です\nabcdef",
        "jj",
        "abcdef\n日本語です\nab|cdef",
    ),
    (
        "ab|cdef\n日本語です\nabcdef",
        "jjk",
        "abcdef\n日|本語です\nabcdef",
    ),
    (
        "ab|cdef\n日本語です\nabcdef",
        "Gk",
        "abcdef\n日|本語です\nabcdef",
    ),
    ("ab|cdef\n日本語です\nabcdef", "jdd", "abcdef\nab|cdef"),
    (
        "ab|cdef\n日本語です\nabcdef",
        "j$k",
        "abcde|f\n日本語です\nabcdef",
    ),
    (
        "日本|語です\nabcdefgh\nあいう",
        "j",
        "日本語です\nabcd|efgh\nあいう",
    ),
    (
        "日本|語です\nabcdefgh\nあいう",
        "jjk",
        "日本語です\nabcd|efgh\nあいう",
    ),
    (
        "日本|語です\nabcdefgh\nあいう",
        "G",
        "日本語です\nabcdefgh\nあい|う",
    ),
    (
        "日本|語です\nabcdefgh\nあいう",
        ":3<CR>",
        "日本語です\nabcdefgh\nあい|う",
    ),
    ("日本|語です\nabcdefgh\nあいう", "dd", "abcd|efgh\nあいう"),
    (
        "abc 日本|語\nabcdefghijk\nx\nあいうえおか",
        "jjj",
        "abc 日本語\nabcdefghijk\nx\nあいうえ|おか",
    ),
    (
        "abc 日本|語\nabcdefghijk\nx\nあいうえおか",
        "jddk",
        "|abc 日本語\nx\nあいうえおか",
    ),
    (
        "a\tb|cd\n日本語です\nabcdefghij",
        "j",
        "a\tbcd\n日本|語です\nabcdefghij",
    ),
    (
        "abcdef|ghij\n\tx\nab\tcdefgh",
        "j",
        "abcdefghij\n\t|x\nab\tcdefgh",
    ),
    (
        "abcdef|ghij\n\tx\nab\tcdefgh",
        "jj",
        "abcdefghij\n\tx\nab\tcd|efgh",
    ),
    // 行単位の `d` `>` `<`（Visual も）のあとは元の列。そのあとの移動は着いた列から
    (
        "    abc def\n  gh|ij kl\n        mnop",
        "dd",
        "    abc def\n    |    mnop",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        "$dd",
        "    abc def\n        mno|p",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        "kJdd",
        "        mno|p",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        "Vjd",
        "    |abc def",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        "V<",
        "    abc def\nghij| kl\n        mnop",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        "$>>",
        "    abc def\n      ghij k|l\n        mnop",
    ),
    ("abcdef\nabc|def\nab", "ddk", "a|bcdef\nab"),
    ("ab\nabcdefghij", "$>>j", "    ab\nabcde|fghij"),
    // `>` `<` にモーションを付けたときの着地: `$` `g_` は行末、`{N}|` はその列、ほかのモーション（探すのも）は動く前の列
    ("    foo|bar baz", ">$", "        foobar ba|z"),
    ("    foo|bar baz", "<$", "foobar ba|z"),
    ("    foo|bar baz", ">g_", "        foobar ba|z"),
    ("foo|.bar  ", ">g_", "    foo.bar | "),
    ("  bar bar |ｆｏｏ", "<$", "bar bar ｆｏ|ｏ"),
    ("ab|c  \nabcdefgh", ">$j", "    abc  \nabcdefg|h"),
    ("ab|c  \nabcdefgh", ">5|", "    |abc  \nabcdefgh"),
    ("ab|c  \nabcdefgh", ">5|j", "    abc  \nabcd|efgh"),
    ("ab|c  \nabcdefgh", "<5|", "abc | \nabcdefgh"),
    ("ab|c\n  abcdefgh\nx", ">2$j", "    abc\n      |abcdefgh\nx"),
    ("    foo|bar baz", ">w", "       | foobar baz"),
    ("    foo|bar baz", ">/z<CR>", "       | foobar baz"),
    ("    foo|bar baz", ">?f<CR>", "       | foobar baz"),
    (
        "ab|c\n  abcdefgh\nx",
        ">/x<CR>",
        "  |  abc\n      abcdefgh\nx",
    ),
    // `y$` `d$` のあとは行末を保たない
    ("ab|c  \nabcdefgh", "y$j", "abc  \nab|cdefgh"),
    ("ab|c  \nabcdefgh", "d$j", "ab\na|bcdefgh"),
    // `:<` `:>` は字下げが変わった行があれば最初の空白でない文字へ。どの行も変わらなければ列を保つ
    ("fo|o", ":<<CR>", "fo|o"),
    ("(b c) 日|本語", ":<<CR>", "(b c) 日|本語"),
    ("日本|語\nabcdefgh", ":<<CR>j", "日本語\nabcd|efgh"),
    ("fo|o", ":><CR>", "    |foo"),
    ("a|b\ncd", ":1,2<<CR>", "ab\nc|d"),
    ("    a|b\ncd", ":1,2<<CR>", "ab\n|cd"),
    ("a|b\n\ncd", ":1,2<<CR>", "ab\n|\ncd"),
    // Ex の `:d` `:>` は最初の空白でない文字へ
    (
        "    abc def\n  gh|ij kl\n        mnop",
        ":d<CR>",
        "    abc def\n        |mnop",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        ":><CR>",
        "    abc def\n      |ghij kl\n        mnop",
    ),
    // `:t` `:m` は列を保つ
    (
        "    abc def\n  gh|ij kl\n        mnop",
        ":t.<CR>",
        "    abc def\n  ghij kl\n  gh|ij kl\n        mnop",
    ),
    (
        "    abc def\n  gh|ij kl\n        mnop",
        ":m0<CR>",
        "  gh|ij kl\n    abc def\n        mnop",
    ),
    // `J` は、前の行がコメントの中で終わるなら次の行の先頭のコメントの記号を消す（Neovim の既定の
    // `formatoptions` の `j`。記号は filetype なしの既定の `comments`）
    ("|// a\n// b\n// c", "3J", "// a b| c"),
    ("|  // a\n  //  b", "J", "  // a| b"),
    ("|// a\n//   b", "gJ", "// a|   b"),
    ("|// a\n// b", "Vj:j<CR>", "|// a b"),
    ("|x = 1; // a\n// b", "J", "x = 1; // a| b"),
    ("|x = 1;\n// b", "J", "x = 1;| // b"),
    ("|/* a\n * b\n */", "3J", "/* a b| */"),
    ("|/* a */\n// b", "J", "/* a */| // b"),
    ("|> a\n> > b", "J", "> a| b"),
    ("|# a\n#b", "J", "# a| #b"),
    ("|// a\n\n// b", "3J", "// a| // b"),
    // 最初の行だけの記号（`-` `•`）は、`J` ではコメントの記号として扱わない（Neovim は 0.13 でそう変わった。
    // 次の行に付いていれば別の項目の始まりなので消さない。前の行の最後にあれば飛ばして、その前の記号を見る）
    ("|- a\n- b", "J", "- a| - b"),
    ("|- a\n- b\n- c", "3J", "- a - b| - c"),
    ("|• a\n• b", "J", "• a| • b"),
    ("|- a\n// b", "J", "- a| // b"),
    ("|// a\n- b", "J", "// a| - b"),
    ("|a -\n-", "J", "a -| -"),
    ("|- a // b\n// c", "J", "- a // b| c"),
    ("|// a -\n// b", "J", "// a -| b"),
    ("|// a - b\n// c", "J", "// a - b| c"),
    ("|//-\n// b", "J", "//-| b"),
    ("|- a // b -\n// c", "J", "- a // b -| c"),
    ("|// a -\n- b", "J", "// a -| - b"),
    ("|a -\n// b", "J", "a -| // b"),
    // Insert モードの Tab は次の字下げの幅の倍数の列まで空白を入れ、字下げの中の Backspace は 1 つ前の倍数の列まで
    // 消す（Neovim の既定の `smarttab`。全角は 2 列）
    ("|ab", "A<Tab>x<Esc>", "ab  |x"),
    ("|ab", "a<Tab><BS><Esc>", "a | b"),
    ("|日本", "a<Tab><Esc>", "日 | 本"),
    ("      |ab", "i<BS><Esc>", "   | ab"),
    ("      |ab", "i<BS><BS><Esc>", "|ab"),
    ("    a", "o<Tab><BS>x<Esc>", "    a\n    |x"),
    ("  a |b", "i<BS><Esc>", "  |ab"),
    // `.` の回数は元の回数の代わり
    ("|abcdef", "cwX<Esc>w2.", "|X"),
    ("|abc def", "s<Esc>2.", "| def"),
    ("|a", "ix<Esc>3.", "xx|xxa"),
];

#[test]
fn behaves_like_vim() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// Visual モードの選択に当てた変更の `.` は、選択を作ったキーを今のカーソルで打ち直す（Neovim 0.13。同じ大きさでなく、
/// 同じ選び方）。打ち直すキーが失敗したら、残りは打たずに Visual モードを抜ける。`gv` で作った選択は、回数付きの
/// `v` で同じ大きさを選び直す（`1v`）。`.` の回数は頭に足す（`3vld` を `2.` で `23vld`）
#[test]
fn repeating_a_visual_change_retypes_the_selection_keys() {
    let cases: &[(&str, &str, &str)] = &[
        ("|aa bbbb cc", "viwdw.", " | cc"),
        ("a\nb\nc\nd\ne\n|f", "Vkdk.", "a\n|d"),
        ("|ab cd efgh cd", "v/c<CR>dw.", "d |d"),
        ("|ab cd ef gh ij", "vfcdw.", "d |ef gh ij"),
        ("a|bc\ndef\nghi\njkl\nmno", "vjjjjdk.x", "|a"),
        ("|aa bb cc dd", "yiwwviwpw.w.", "aa aa bb c|c"),
        // 番号のレジスタは進めない（記録は選択のキーから始まる）
        (
            "|aa\nbb\nxy\nxy\nxy\nxy",
            "dddd0v\"1pG0.",
            "\nbb\ny\nxy\nxy\n\n|bb\ny",
        ),
        // 打ち直せない選択（`gv`）は、同じ大きさを選び直す
        ("|ab cd ef gh ij kl mn", "vl<Esc>gvdw2.", "| "),
        (
            "|abc\ndef\nghi\njkl",
            "vjy<C-v>j<Esc>gvdj.",
            "bc\n|f\nhi\njkl",
        ),
        // 回数付きの `.`
        ("|ab cd ef gh ij kl mn", "3vldw2.", "d ef gh ij kl m|n"),
        (
            "a|bcdef\nghijkl\nmnopqr\nstuvwx",
            "vjdj3.",
            "aijkl\nmnopqr\ns|tuvwx",
        ),
    ];
    for (before, keys, after) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// 回数付きの `v` `V` `Ctrl-V`: 前に Visual モードのオペレータ（ヤンクも）を当てていれば、その大きさの回数倍を
/// 選ぶ（モードも前のもの）。なければ、回数の文字（`V` は行）を選ぶ
#[test]
fn a_counted_visual_key_selects_a_multiple_of_the_last_selection() {
    let cases: &[(&str, &str, &str)] = &[
        ("|ab cd ef gh ij kl mn", "vlyw3vd", "ab |gh ij kl mn"),
        ("|abc\ndef\nghi\njkl\nmno\npqr", "Vjyj2Vd", "abc\n|pqr"),
        (
            "|abcd\nefgh\nijkl\nmnop\nqrst",
            "<C-v>jlyjj2vd",
            "abcd\nefgh\n|\n\n",
        ),
        (
            "|abcd\nefgh\nijkl\nmnop\nqrst",
            "vj$yjj2vd",
            "abcd\nefgh\n|",
        ),
        ("|abcd efgh", "3vd", "|d efgh"),
        ("|ab\ncd\nef\ngh", "3Vd", "|gh"),
    ];
    for (before, keys, after) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// `ZZ` は `:x` と同じ頼み（書くのは保存していない変更があるときだけ。決めるのは Shell）、`ZQ` は `:q!` と同じ
/// 頼み（尋ねずに捨てて閉じる）
#[test]
fn zz_closes_writing_only_changes_and_zq_closes_without_writing() {
    let mut vim = Harness::new("|a");
    vim.keys("ZZ");
    assert_eq!(vim.others, vec![VimEffect::Exit(Overwrite::Unforced)]);
    let mut vim = Harness::new("|a");
    vim.keys("ZQ");
    assert_eq!(vim.others, vec![VimEffect::Discard]);
    // ほかのキーは `Z` ごと捨てる
    let mut vim = Harness::new("|ab");
    vim.keys("Zx");
    assert_eq!(vim.marked(), "|ab");
    assert_eq!(vim.others, Vec::new());
}
