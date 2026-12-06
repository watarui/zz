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

/// [`check`] を、整形する幅を `:set tw={width}` で決めてから
fn check_with_width(width: usize, cases: &[(&str, &str, &str)]) {
    let keys: Vec<String> = cases
        .iter()
        .map(|(_, keys, _)| format!(":set tw={width}<CR>{keys}"))
        .collect();
    let cases: Vec<(&str, &str, &str)> = cases
        .iter()
        .zip(&keys)
        .map(|((before, _, after), keys)| (*before, keys.as_str(), *after))
        .collect();
    check(&cases);
}

/// `gq`: 段落を 1 行につないで幅で折り返し、カーソルを整形した最後の行の頭へ
#[test]
fn gq_joins_paragraphs_and_breaks_them_at_the_width() {
    check_with_width(
        10,
        &[
            ("a|aa bbb ccc ddd eee", "gqq", "aaa bbb\nccc ddd\n|eee"),
            (
                "a|aa bbb ccc ddd eee   ",
                "gqq",
                "aaa bbb\nccc ddd\n|eee   ",
            ),
            ("a|aaaaaaaaaaaaa bbb ccc", "gqq", "aaaaaaaaaaaaaa\n|bbb ccc"),
            (
                "aaa bbbbbbbbbbbbbb| ccc",
                "gqq",
                "aaa\nbbbbbbbbbbbbbb\n|ccc",
            ),
            ("  a|aa  bbb   ccc", "gqq", "  aaa  bbb\n  |ccc"),
            (
                "a|aa\n    bbb\n  ccc ddd eee fff",
                "gqip",
                "aaa bbb\nccc ddd\n|eee fff",
            ),
            ("a|aa\n\tbbb ccc ddd eee", "gqip", "aaa bbb\nccc ddd\n|eee"),
            // 字下げのタブはそのまま（Neovim は `expandtab` なら空白に直す。`noexpandtab` と同じ）
            (
                "\ta|aa bbb ccc ddd eee",
                "gqq",
                "\taaa\n\tbbb\n\tccc\n\tddd\n\t|eee",
            ),
            // 空白のない所では折らない
            (
                "日本語 テキ|スト 日本語 テキスト",
                "gqq",
                "日本語\nテキスト\n日本語\n|テキスト",
            ),
            ("日本語の|テキスト\nです", "gqip", "日本語のテキスト\n|です"),
            // nroff のマクロの行は段落を区切る
            ("a|aa bbb\n.PP\nccc ddd", "gqG", "aaa bbb\n.PP\n|ccc ddd"),
            ("a|aa bbb\n.P\nccc ddd", "gqG", "aaa bbb\n.P\n|ccc ddd"),
            ("a|aa bbb\n.Px\nccc ddd", "gqG", "aaa bbb\n.Px ccc\n|ddd"),
            (
                "a|aa bbb\n.SH x\nccc ddd",
                "gqG",
                "aaa bbb\n.SH x\n|ccc ddd",
            ),
        ],
    );
    check_with_width(
        30,
        &[
            ("a|aa (bbb\n) ccc", "gqip", "|aaa (bbb) ccc"),
            ("a|aa.\nbbb", "gqip", "|aaa. bbb"),
        ],
    );
    // 幅が 0（既定）なら 79
    check_with_width(
        0,
        &[
            ("a|aa bbb", "gqq", "|aaa bbb"),
            ("\n|\naaa", "gqq", "\n|\naaa"),
            ("a|aa\n\nbbb", "gqG", "aaa\n\n|bbb"),
            ("|  \naaa", "gqj", "  \n|aaa"),
        ],
    );
    let long = "aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn ooo ppp qqq rrr sss ttt";
    check(&[(
        &format!("{long} u|uu vvv"),
        "gqq",
        &format!("{long}\n|uuu vvv"),
    )]);
}

/// `gq` のモーション・回数・`.`・Visual
#[test]
fn gq_takes_motions_counts_repeat_and_visual() {
    check_with_width(
        10,
        &[
            (
                "aaa bbb ccc d|dd eee\n\nfff ggg hhh iii",
                "gqG",
                "aaa bbb\nccc ddd\neee\n\nfff ggg\n|hhh iii",
            ),
            (
                "a|aa bbb ccc ddd eee\n\nfff",
                "gq}",
                "aaa bbb\nccc ddd\neee\n|\nfff",
            ),
            (
                "a|aa bbb ccc ddd eee\n\nfff",
                "gqap",
                "aaa bbb\nccc ddd\neee\n|\nfff",
            ),
            (
                "a|aa bbb ccc ddd eee\n\n\nfff ggg",
                "gq2}",
                "aaa bbb\nccc ddd\neee\n\n\n|fff ggg",
            ),
            (
                "a|aa bbb ccc ddd eee\nfff",
                "2gqq",
                "aaa bbb\nccc ddd\n|eee fff",
            ),
            (
                "a|aa bbb ccc ddd eee\nfff",
                "gqj",
                "aaa bbb\nccc ddd\n|eee fff",
            ),
            (
                "a|aa bbb ccc ddd eee\nfff",
                "gqgq",
                "aaa bbb\nccc ddd\n|eee\nfff",
            ),
            (
                "a|aa bbb ccc ddd eee\nfff",
                "gqq.",
                "aaa bbb\nccc ddd\n|eee\nfff",
            ),
            (
                "a|aa bbb ccc ddd eee\nfff",
                "gqqj.",
                "aaa bbb\nccc ddd\neee\n|fff",
            ),
            (
                "aaa bbb\nccc ddd eee f|ff",
                "gqk",
                "aaa bbb\nccc ddd\n|eee fff",
            ),
            (
                "aaa bbb\nccc ddd eee f|ff",
                "gqgg",
                "aaa bbb\nccc ddd\n|eee fff",
            ),
            ("aaa bbb c|cc ddd eee", "gql", "aaa bbb\nccc ddd\n|eee"),
            ("aaa bbb c|cc ddd eee", "gqiw", "aaa bbb\nccc ddd\n|eee"),
            // Visual
            ("aaa bbb ccc d|dd eee", "vgq", "aaa bbb\nccc ddd\n|eee"),
            (
                "aaa bbb ccc d|dd eee\nfff",
                "Vjgq",
                "aaa bbb\nccc ddd\n|eee fff",
            ),
        ],
    );
}

/// `gq`: コメントの記号（Neovim の既定の `comments`）を折り返した行に付け直す
#[test]
fn gq_repeats_comment_leaders() {
    check_with_width(
        10,
        &[
            (
                "// a|aa bbb ccc ddd eee",
                "gqq",
                "// aaa bbb\n// ccc ddd\n|// eee",
            ),
            (
                "  // a|aa bbb ccc ddd eee",
                "gqq",
                "  // aaa\n  // bbb\n  // ccc\n  // ddd\n  |// eee",
            ),
            (
                "# aaa bbb ccc d|dd\n# eee",
                "gqip",
                "# aaa bbb\n# ccc ddd\n|# eee",
            ),
            ("#a|aa bbb ccc ddd eee", "gqq", "#aaa bbb\nccc ddd\n|eee"),
            (
                "> > a|aa bbb ccc ddd",
                "gqq",
                "> > aaa\n> > bbb\n> > ccc\n|> > ddd",
            ),
            (
                "> > a|aa\n> > bbb ccc ddd\n> eee",
                "gqip",
                "> > aaa\n> > bbb\n> > ccc\n> > ddd\n|> eee",
            ),
            // 3 部分のコメント（`/*` `*` `*/`）
            (
                "/* a|aa bbb ccc ddd eee */",
                "gqq",
                "/* aaa bbb\n * ccc ddd\n |* eee */",
            ),
            (
                "/* a|aa bbb ccc ddd eee",
                "gqq",
                "/* aaa bbb\n * ccc ddd\n |* eee",
            ),
            (
                "/* aaa\n * b|bb ccc ddd eee fff\n */",
                "gqip",
                "/* aaa bbb\n * ccc ddd\n * eee fff\n |*/",
            ),
            (
                " * b|bb ccc ddd eee fff",
                "gqq",
                " * bbb ccc\n * ddd eee\n |* fff",
            ),
            // 最初の行だけの記号（`-` `•`）は、次の行から同じ幅の空白に
            (
                "  - a|aa bbb ccc ddd eee",
                "gqq",
                "  - aaa\n    bbb\n    ccc\n    ddd\n    |eee",
            ),
            (
                "• a|aa bbb ccc ddd eee",
                "gqq",
                "• aaa bbb\n  ccc ddd\n  |eee",
            ),
            ("- aaa\n  b|bb\n- ccc", "gqip", "- aaa bbb\n|- ccc"),
            // 文の後ろの `//` のコメントは、次の行の `//` とつなぐ
            (
                "x = 1; // a|aa\n// bbb ccc ddd eee",
                "gqip",
                "x = 1; //\naaa bbb\nccc ddd\n|eee",
            ),
            (
                "x = 1; // a|aa\n# bbb ccc ddd eee",
                "gqip",
                "x = 1; //\naaa\n# bbb ccc\n|# ddd eee",
            ),
        ],
    );
    check_with_width(20, &[("# aaa\n# # b|bb", "gqip", "|# aaa # bbb")]);
}

/// `gw`: `gq` と同じに整形し、カーソルはもとの文字の所（つないだり折り返したりして動いた先）に置く
#[test]
fn gw_formats_and_keeps_the_cursor_on_its_character() {
    check_with_width(
        10,
        &[
            ("aaa bbb c|cc ddd eee", "gww", "aaa bbb\nc|cc ddd\neee"),
            ("aaa bbb ccc ddd e|ee", "gww", "aaa bbb\nccc ddd\ne|ee"),
            // 折り返しで消えた空白の上なら、前の行の最後の文字
            ("aaa bbb| ccc ddd eee", "gww", "aaa bb|b\nccc ddd\neee"),
            ("aaa bbb ccc| ddd eee", "gww", "aaa bbb\nccc| ddd\neee"),
            ("aaa bbb ccc ddd eee", "gwip", "|aaa bbb\nccc ddd\neee"),
            (
                "a|aa bbb ccc ddd eee\n\nfff",
                "gw}",
                "a|aa bbb\nccc ddd\neee\n\nfff",
            ),
            (
                "a|aa bbb ccc ddd eee\nfff",
                "gwgw",
                "a|aa bbb\nccc ddd\neee\nfff",
            ),
            (
                "aaa bbb\nccc ddd eee f|ff",
                "gwgg",
                "aaa bbb\nccc ddd\neee f|ff",
            ),
            ("aaa bbb c|cc ddd eee", "gw$", "aaa bbb\nc|cc ddd\neee"),
            ("aaa bbb c|cc ddd eee", "gwiw", "aaa bbb\nc|cc ddd\neee"),
            (
                "  # aaa bbb ccc d|dd\n# eee",
                "gwip",
                "  # aaa\n  # bbb\n  # ccc\n  # d|dd\n  # eee",
            ),
            // Visual
            ("aaa bbb ccc d|dd eee", "Vgw", "aaa bbb\nccc d|dd\neee"),
            (
                "aaa bbb ccc d|dd eee\nfff",
                "vjgw",
                "aaa bbb\nccc ddd\neee ff|f",
            ),
        ],
    );
    // つないだ行の頭の空白・記号の上なら、つないだ所のあたり
    check_with_width(
        30,
        &[
            ("aaa\n  bb|b ccc\nddd", "gwip", "aaa bb|b ccc ddd"),
            ("aaa\n | bbb ccc\nddd", "gwip", "aaa| bbb ccc ddd"),
            ("a\n    | b", "gwip", "a| b"),
            ("a\n  |   b", "gwip", "|a b"),
            ("# aaa\n# b|bb\nccc", "gwip", "# aaa b|bb\nccc"),
            ("# aaa\n|# bbb\nccc", "gwip", "# aaa |bbb\nccc"),
            ("# aaa\n#| bbb\nccc", "gwip", "# aaa |bbb\nccc"),
        ],
    );
}

/// `gww` は `gw` と `w`（次の語まで）。行に当てる `gwgw` と違い、最後の行で回数を付けても失敗しない
#[test]
fn gww_is_gw_with_the_word_motion() {
    check_with_width(
        5,
        &[
            ("aaa| bbb ccc", "2gww", "aa|a\nbbb\nccc"),
            ("aaa| bbb ccc", "2gqq", "aaa| bbb ccc"),
            ("aaa| bbb ccc\nddd", "3gww", "aa|a\nbbb\nccc\nddd"),
            // 空の行からの `w` は次の行の頭で止まり、空の行だけに当たる（`gq` のカーソルは次の行へ）
            ("aaa bbb\n|\n  ccc ddd", "gqw", "aaa bbb\n\n  |ccc ddd"),
            ("aaa bbb\n|\n  ccc ddd", "gww", "aaa bbb\n|\n  ccc ddd"),
        ],
    );
}

/// 整形の細かい決まり: 3 部分のコメントが前の行に残す所で終わる、長くなった段落を先に折り返す、Visual の `gw` の
/// `.` のカーソル、折り返せなかった行の最後の文字に戻ったカーソルの上下に動く列
#[test]
fn formatting_follows_the_details_of_neovim() {
    check_with_width(8, &[("/*| */ bb )", "gw{", "/*| */ bb\n)")]);
    check_with_width(
        1,
        &[(
            "bb // dddddddd (e) %\ndddddddd\n|*",
            "vipgq",
            "bb\n//\ndddddddd\n(e)\n%\ndddddddd\n|*",
        )],
    );
    // `.` は今のカーソルから選び直し、カーソルはそこに残す
    check_with_width(
        3,
        &[
            (
                "aaa bbb| ccc\nddd eee fff",
                "vlgwj.",
                "aaa\nbbb\nccc\n|ddd\neee\nfff",
            ),
            (
                "aaa bbb| ccc\nddd eee fff",
                "Vgw0j.",
                "aaa\nbbb\n|ccc\nddd eee fff",
            ),
        ],
    );
    // 折り返せなかった最後の行の最後の文字なら、上下に動く列は幅（Neovim が古いまま残す列）
    check_with_width(
        5,
        &[
            (
                "aaa bbbbbb|b\nxxxxxxxxxxxxxxxxxxxx",
                "gwgwG",
                "aaa\nbbbbbbb\nxxxxx|xxxxxxxxxxxxxxx",
            ),
            (
                "aaa bbbbbb|b\nxxxxxxxxxxxxxxxxxxxx",
                "gwgwk",
                "aa|a\nbbbbbbb\nxxxxxxxxxxxxxxxxxxxx",
            ),
            // 幅の列が全角の文字の 2 桁目なら、古い列は残らない
            (
                "aaa テスト|。\nxxxxxxxxxxxxxxxxxxxx",
                "gwgwj",
                "aaa\nテスト。\nxxxxxx|xxxxxxxxxxxxxx",
            ),
            (
                "aaa aテスト|。\nxxxxxxxxxxxxxxxxxxxx",
                "gwgwj",
                "aaa\naテスト。\nxxxxx|xxxxxxxxxxxxxxx",
            ),
            (
                "    x1 日本語 テスト|。",
                "gwaW<ge",
                "    x1\n    日本語\nテスト|。",
            ),
        ],
    );
    check_with_width(
        1,
        &[(
            "aaaa bbbb cccccc|cc\nxxxxxxxxxxxxxxxxxxxx",
            "gwwG",
            "aaaa\nbbbb\ncccccccc\nxxxxxx|xxxxxxxxxxxxxx",
        )],
    );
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

/// オペレータのあとの `w` は、空の行からなら次の行の頭で止まる（Neovim の `fwd_word`。次の行が字下げして
/// あっても、空の行だけに当たる）
#[test]
fn word_motion_after_an_operator_stops_at_the_next_line_from_an_empty_line() {
    check(&[
        ("|\n    c %\nx", "dw", "    |c %\nx"),
        ("|\n    c %\nx", ">w", "|\n    c %\nx"),
        ("|\n    c %\nx", "cwZ<Esc>", "|Z\n    c %\nx"),
        ("|\n    c %\nx", "2dw", "|%\nx"),
        ("|\n   \n  foo", "dw", "  | \n  foo"),
        ("abc| \n  def", "dw", "ab|c\n  def"),
        ("|\n    c %\nx", "yw$p", "\n|\n    c %\nx"),
    ]);
}
