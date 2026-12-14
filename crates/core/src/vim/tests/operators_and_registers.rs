//! 前は「要望が出たら」「入れない」としていたオペレータ・貼り付け・レジスタを入れたもの。
//! 新しいキーを差分テストに足して見つけた、ほかのキーの食い違いを直したものも（ファイルの終わり）。
//! 期待値は Neovim 0.13（`nvim --clean` に `autoindent` `shiftwidth=4` `expandtab` などを足したもの。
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

/// 選択に貼ったあとの `.` は、選択を作り直して同じレジスタをまた貼る（Neovim 0.13。`p` で入れ替えたなら、
/// 次は無名レジスタに入った選択を貼る。`P` はレジスタを変えない）
#[test]
fn repeating_a_put_over_the_selection_puts_again() {
    check(&[
        ("a|bc\ndef\nghi\njkl", "Vp.", "|abc\ndef\nghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "Vgp.", "R\nabc\n|ghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "VP.", "|R\ndef\nghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "VgP.", "R\nabc\n|ghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "VP.p", "R|R\ndef\nghi\njkl"),
        ("a|bc\ndef\nghi\njkl", "Vp.p", "abc\n|R\ndef\nghi\njkl"),
        ("a|bc def ghi", "yiwwviwp.", "abc de|f ghi"),
        ("a|bc def ghi", "yiwwviwgp.", "abc abcdef|ghi"),
        ("a|bc def ghi", "yiwwviwP.p", "abc abcab|c ghi"),
        ("|abc\ndef\nghi", "<C-v>jlyl<C-v>jgp.", "aabc\nddeb\nghi|e"),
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
        // `3.` は `3V2asgp`（回数付きの `V` は、前に選んだ大きさの 3 倍を選ぶ）
        ("00|9", "V2asgp3.", "00|9"),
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
    // `.` は今のカーソルで選択のキーを打ち直し、カーソルは選び直した選択の動く側の端に残す
    check_with_width(
        3,
        &[
            (
                "aaa bbb| ccc\nddd eee fff",
                "vlgwj.",
                "aaa\nbbb\nccc\nd|dd\neee\nfff",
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

/// `U`: 最後に変えた 1 行を、最初に変える前に戻す。もう 1 度 `U` で戻り、`u` でも戻せる。`.` で繰り返す
/// 変更ではなく、回数は使わない。カーソルは覚えたときの列（ほかの行からでも、その行へ動く）
#[test]
fn capital_u_undoes_the_changes_on_the_last_changed_line() {
    check(&[
        ("a|bc", "xU", "a|bc"),
        ("abc d|ef", "xxU", "abc d|ef"),
        ("abc d|ef", "x0U", "abc d|ef"),
        ("a|bc", "xUU", "a|c"),
        ("a|bc", "xUu", "a|c"),
        ("a|bc", "xU.", "a|c"),
        ("a|bc", "xx2U", "a|bc"),
        ("a|bc", "xuU", "a|bc"),
        ("a|bc", "U", "a|bc"),
        ("abc\nd|ef", "xkU", "abc\nd|ef"),
        ("abc\nd|ef", "xggU", "abc\nd|ef"),
        ("abc\nd|ef", "xgg$U", "abc\nd|ef"),
        ("abc\nd|ef", "xG$U", "abc\nd|ef"),
        ("a|bc\ndef", "xjU", "a|bc\ndef"),
        // ほかの行を変えたら、その行を覚え直す
        ("abc\nd|ef", "xkxU", "a|bc\ndf"),
        // `U` を打った行にカーソルがあったなら、次の `U` のカーソルはその列
        ("a|bc", "x$UU", "a|c"),
        ("a|bcdef", "x$UhU", "acde|f"),
        ("a|bc\ndef", "jxkUjU", "abc\nd|f"),
    ]);
}

/// `U` で戻す行を覚えるのは 1 行だけを変えたとき。`J` や行をまたぐ `d` `>` は覚えも忘れもしない（覚えた番号の
/// 行を戻すので、つないだ行ごと戻る。Neovim と同じ）。行単位の `d`、`2cc`、`o` `O`、`r<CR>`、折り返した `gq`、
/// `:m` `:t` `:d` のあとは何もしない。空の行で何もしなかった `D` `~` `r` は覚えないが、幅のない `x` `X` は覚える
#[test]
fn capital_u_remembers_one_line_changes_and_forgets_after_adding_or_deleting_lines() {
    check(&[
        ("a|bc\ndef", "xJU", "a|bc"),
        ("a|bc\ndef\nghi", "x3JU", "a|bc"),
        ("a|bc\ndef", "xgJU", "a|bc"),
        ("a|bc\ndef", "vjdU", "a|f"),
        ("a|bc\ndef", "x>jU", "a|bc\n    def"),
        // 上に行を足しても、覚えた行番号は動かない
        ("abc\nd|ef", "xggyyPU", "abc\nd|ef\ndf"),
        ("a|bc\ndef", "yyjpU", "abc\ndef\n|abc"),
        ("a|bc\ndef", "xddU", "d|ef"),
        ("  a|bc def\nxyz", "VdU", "xy|z"),
        ("a|bc\ndef", "r<CR>U", "a\n|c\ndef"),
        ("a|bc\ndef", "x:m+<CR>U", "def\na|c"),
        ("a|bc\ndef", "x:t.<CR>U", "ac\na|c\ndef"),
        ("a|bc\ndef", "x:2d<CR>U", "|ac"),
        ("a|bc\ndef", "xo<Esc>U", "ac\n|\ndef"),
        ("a|bc\ndef", "x3oxy<Esc>ggU", "a|c\nxy\nxy\nxy\ndef"),
        ("a|bc\ndef", "x3Oxy<Esc>GU", "xy\nxy\nxy\nac\nd|ef"),
        // 矩形の貼り付けは、最後の行に貼るときだけ（Neovim が覚える範囲が 1 行になるとき）
        ("a|bc\ndef", "<C-v>jyGpU", "abc\nd|ef\n  e"),
        ("a|bc\ndef", "<C-v>jyggpU", "ab|bc\ndeef"),
        ("  a|bc def\nxyz", "<C-v>jdU", "  a|c def\nxyz"),
        ("  a|bc def\nxyz", "vjUU", "  a|BC DEF\nXYZ"),
        // 空の行
        ("a|bc\n\ndef", "xjxU", "ac\n|\ndef"),
        ("a|bc\n\ndef", "xjXU", "ac\n|\ndef"),
        ("a|bc\n\ndef", "xjdhU", "ac\n|\ndef"),
        ("a|bc\n\ndef", "xjd0U", "ac\n|\ndef"),
        ("a|bc\n\ndef", "xjCZ<Esc>kU", "ac\n|\ndef"),
        ("a|bc\n\ndef", "xjDU", "a|bc\n\ndef"),
        ("a|bc\n\ndef", "xjd$U", "a|bc\n\ndef"),
        ("a|bc\n\ndef", "xj~U", "a|bc\n\ndef"),
        ("a|bc\n\ndef", "xjrxU", "a|bc\n\ndef"),
        ("a|bc\n\ndef", "xjylU", "a|bc\n\ndef"),
        ("a|bc\n\ndef", "xjvdU", "a|bc\ndef"),
        ("a|bc\n\ndef", "xjvcZ<Esc>kU", "ac\n|def"),
        // `:s` は最初に置き換える行だけを覚える（カーソルは行頭）
        ("a|bc", ":s/b/X/<CR>U", "|abc"),
        ("a|bc", "x:s/c/X/<CR>U", "a|bc"),
        ("ab|c\ndef", ":%s/./X/<CR>U", "|abc\nXef"),
        ("a|bc\ndef", "x:1,2s/$/!/<CR>U", "a|bc\ndef!"),
        ("a|bc\ndef", "x:><CR>U", "a|bc\ndef"),
        ("a|bc\ndef", ":2><CR>U", "abc\nd|ef"),
        ("a|bc\ndef", ":><CR>jU", "a|bc\ndef"),
        // Visual の `p` は、選択を消してから貼る（行の選択なら忘れる。行をまたぐ文字の選択なら、消したあとの行）
        ("a|bc\ndef", "xjvpU", "ac\nd|ef"),
        ("a|bc\ndef", "xjVpU", "ac\n|b"),
        ("a|bc\ndef", "ylvjpU", "a|f"),
        ("a|bc\ndef", "yyjvpU", "abc\nd|ef\nabc\nf"),
        ("a|bc\ndef\nghi", "jxggvjpU", "|a\nghi"),
    ]);
    check_with_width(
        5,
        &[
            ("aaa bbb| ccc", "gqqU", "aaa\nbbb\n|ccc"),
            ("aaa| b", "gqqU", "aaa| b"),
            ("aaa| b\nccc", "gqjU", "aaa b\n|ccc"),
        ],
    );
}

/// Insert・置換モードは、入ってから（矢印で動いてから）最初にテキストを変えるときに、その行を覚える。Enter の
/// あとに打っても覚えない。行頭の Backspace で前の行とつないだら、覚えた行はもうない
#[test]
fn capital_u_remembers_the_line_typed_on_first() {
    check(&[
        ("a|bc", "ixyz<Esc>U", "a|bc"),
        ("a|bc", "Axyz<Esc>U", "ab|c"),
        ("a|bc", "RXY<Esc>U", "a|bc"),
        ("a|bc\ndef", "i<Esc>U", "|abc\ndef"),
        ("a|bc\ndef", "xjA<Esc>U", "a|bc\ndef"),
        ("a|bc\ndef", "xjR<Esc>U", "a|bc\ndef"),
        ("a|bc\ndef", "xjR<BS><Esc>U", "ac\nd|ef"),
        ("a|bc\ndef", "xji<C-w><Esc>U", "ac\nd|ef"),
        ("abc\n|def", "xi<C-w><Esc>U", "ab|cef"),
        ("abc\nd|ef", "i<C-u><Esc>kU", "abc\nd|ef"),
        ("|abc\ndef", "xj0i<BS><Esc>U", "b|cdef"),
        ("abc\nd|ef", "i<BS><BS>x<Esc>U", "abc|xef"),
        ("a|bc", "ix<CR>y<Esc>U", "ax\n|ybc"),
        ("a|bc", "RX<CR>Y<Esc>U", "aX\n|Y"),
        ("a|bc", "RX<Left>Y<Esc>U", "a|bc"),
        ("a|bc", "iX<Right>Y<Esc>U", "a|bc"),
        // `o` `O` のあとに打てば、足した行を覚える。`2cc` は消したあとに打った行を覚える
        ("a|bc\ndef", "xoxyz<Esc>U", "ac\n|\ndef"),
        ("abc\nd|ef", "xggOnew<Esc>U", "|\nabc\ndf"),
        ("  a|bc\n  def", "2ccxyz<Esc>U", " | "),
    ]);
}

/// `U` のあとのカーソルは、覚えたときのカーソル: オペレータなら範囲の始まり（行単位の `cc` `gUU` は最初の空白で
/// ない文字、`>>` は元の列、Visual の行単位なら行頭）、Insert モードなら打ち始めた所、整形ならオペレータを打った所
#[test]
fn capital_u_puts_the_cursor_where_the_line_was_remembered() {
    check(&[
        ("abc d|ef", "dbU", "abc |def"),
        ("a|bc\ndef", "jd0kU", "abc\n|def"),
        ("a|bc def", "dwU", "a|bc def"),
        ("a|bc def", "cwX<Esc>U", "a|bc def"),
        ("a|bc def", "DU", "a|bc def"),
        ("a|bc def", "CX<Esc>U", "a|bc def"),
        ("a|bc def", "sX<Esc>U", "a|bc def"),
        ("  a|bc", "ccxyz<Esc>U", "  |abc"),
        ("  a|bc def", "SX<Esc>U", "  |abc def"),
        ("a|bc def", "guiwU", "|abc def"),
        ("a|bc", "gUUU", "|abc"),
        ("a|bc\ndef", "xjgUUkU", "ac\n|def"),
        ("a|bc", ">>U", "a|bc"),
        ("a|bc\ndef", "xj>>U", "ac\nd|ef"),
        ("a|bc", "rxU", "a|bc"),
        ("a|bc", "~U", "a|bc"),
        ("a|bc", "3~U", "a|bc"),
        ("a|bc", "ylpU", "a|bc"),
        ("a|bc", "x.U", "a|bc"),
        ("x 1|2", "<C-a>U", "x 1|2"),
        ("a|bc", "<C-a>U", "a|bc"),
        ("|", "xU", "|"),
        // Visual
        ("  a|bc def", "VuU", "|  abc def"),
        ("  a|bc def", "vluU", "  a|bc def"),
        ("  a|bc def", "V>U", "|  abc def"),
        ("  a|bc def", "VcX<Esc>U", "|  abc def"),
        ("  ab|c def", "v$dU", "  ab|c def"),
        ("  a|bc def", "<C-v>ldU", "  a|bc def"),
        ("  a|bc def", "<C-v>lUU", "  a|bc def"),
        ("  a|bc def", "VrxU", "|  abc def"),
        ("  a|bc def", "vlrxU", "  a|bc def"),
        ("  a|bc def", "<C-v>lrxU", "  a|bc def"),
        ("  x 1|2", "V<C-a>U", "|  x 12"),
        ("  x 1|2", "v<C-a>U", "  x 1|2"),
        ("a|bc def", "vlldU", "a|bc def"),
    ]);
}

/// Insert モードの `Ctrl-R`: レジスタを打ったように入れる。`Ctrl-R Ctrl-R` も同じ。1 行なら `Ctrl-R Ctrl-O`
/// `Ctrl-R Ctrl-P` も同じ。空のレジスタ・名前でないキー（Esc も）は何もせず、Insert モードのまま
#[test]
fn insert_ctrl_r_types_a_register() {
    check(&[
        ("a|b x", "yiwwi<C-r>\"<Esc>", "ab a|bx"),
        ("a|b x", "yiwA<C-r>\"<Esc>", "ab xa|b"),
        ("a|b x", "yiwwiZ<C-r>\"Y<Esc>", "ab Zab|Yx"),
        ("a|b x", "\"ayiwwi<C-r>a<Esc>", "ab a|bx"),
        ("a|b x", "\"ayiwwi<C-r>A<Esc>", "ab a|bx"),
        ("a|b x", "\"+yiwwi<C-r>+<Esc>", "ab a|bx"),
        ("a|b x", "yiwwi<C-r><C-r>\"<Esc>", "ab a|bx"),
        ("a|b x", "yiwwi<C-r><C-o>\"<Esc>", "ab a|bx"),
        ("a|b x", "yiwwi<C-r><C-p>\"<Esc>", "ab a|bx"),
        ("a|b x", "yiwwi<C-r>q<Esc>", "ab| x"),
        ("a|b x", "yiwwi<C-r>_<Esc>", "ab| x"),
        ("a|b x", "yiwwi<C-r><Esc><Esc>", "ab| x"),
        ("a|b x", "yiwwi<C-r><Esc>x<Esc>", "ab |xx"),
        ("a|b x", "yiwwi<C-r><C-r><C-r>\"<Esc>", "ab |\"x"),
        // Tab は次の字下げの位置までの空白（`smarttab`）。`Ctrl-R Ctrl-O` はそのまま貼る
        ("a|\tb", "ylA<C-r>\"<Esc>", "a\tb  | "),
        ("a|\tb", "\"aylA<C-r>a<Esc>", "a\tb  | "),
        ("a|\tb", "\"aylA<C-r><C-o>a<Esc>", "a\tb|\t"),
        // 打ったものなので、`Ctrl-W` は入力の始まりで 1 度止まる
        ("ab x|y", "yiwA<C-r>\"<C-w><Esc>", "ab x|y"),
        ("ab x|y", "yiwA<C-r>\"<C-w><C-w><Esc>", "ab| "),
    ]);
}

/// 打ったように入れる改行は Enter と同じ: 改行の前の字下げを次の行にも入れ（Tab は空白にする）、改行の後ろに
/// 続く文字の前の空白は消す。自動で入れた字下げに何も打っていなければ、改行で消し、抜けるときにも消す。
/// 名前のないレジスタは何行あっても打ち、名前付き・`"0` も 1 行なら打つ（行単位なら最後に改行を打つ）
#[test]
fn insert_ctrl_r_breaks_lines_like_enter() {
    check(&[
        ("a|b\n  cd", "yyji<C-r>\"<Esc>", "ab\n ab\n| cd"),
        ("a|b\n  cd", "yjji<C-r>\"<Esc>", "ab\n ab\n   cd\n  | cd"),
        (
            "  a|b\n  cd\nx",
            "yjGi<C-r>\"<Esc>",
            "  ab\n  cd\n  ab\n    cd\n   | x",
        ),
        (
            "  a|b\n  cd\nx",
            "yjGA<C-r>\"<Esc>",
            "  ab\n  cd\nx  ab\n  cd\n|",
        ),
        (
            "  a|b\n  cd\nx",
            "yjGA<C-r>\"Z<Esc>",
            "  ab\n  cd\nx  ab\n  cd\n  |Z",
        ),
        (
            "  a|b\n  cd\nx",
            "vjyGA<C-r>\"<Esc>",
            "  ab\n  cd\nxb\n  c|d",
        ),
        ("  x|y\nab", "jyykA<C-r>\"Z<Esc>", "  xyab\n  |Z\nab"),
        ("  x|y\n\nab", "yjkA<C-r>\"Z<Esc>", "  xy  xy\n\n  |Z\n\nab"),
        (
            "  x|y\n  \nab",
            "yjkA<C-r>\"Z<Esc>",
            "  xy  xy\n    \n    |Z\n  \nab",
        ),
        ("  x|y\nab", "jyyko<C-r>\"<Esc>", "  xy\n  ab\n|\nab"),
        ("  x|y\nab", "jyyko<C-r>\"Z<Esc>", "  xy\n  ab\n  |Z\nab"),
        ("    a|b\nx", "yyjo<C-r>\"<Esc>", "    ab\nx\n    ab\n|"),
        ("\tx|y\nq", "vjy$a<C-r>\"<Esc>", "\txyy\n    |q\nq"),
        ("a|b\ncd\nef", "<C-v>jlyGi<C-r>\"<Esc>", "ab\ncd\neb\n|df"),
        ("a|b\ncd\nef", "yyGi<C-r>0<Esc>", "ab\ncd\neab\n|f"),
        ("  x|y\nab", "jyyko<C-r>0<Esc>", "  xy\n  ab\n|\nab"),
        ("ab\nx|y", "vkyjA<C-r>\"<C-w><C-w><Esc>", "ab\nxy|b"),
    ]);
}

/// 名前付き・`"0`・`"+` のレジスタで何行かにわたるものと、`Ctrl-R Ctrl-O` は打たずに貼る（`gP` と同じ。行単位なら
/// 今の行の上に貼り、カーソルは今の行の頭）。`o` の直後に行を貼って抜けたら、残った字下げは消す。
/// `Ctrl-R Ctrl-P` は貼った行（文字単位なら 2 行目から）の字下げを今の行に合わせる
#[test]
fn insert_ctrl_r_puts_registers_of_several_lines() {
    check(&[
        ("\tx|y\nq", "vj\"ay$a<C-r>a<Esc>", "\txyy\n|q\nq"),
        ("a|b\ncd\nef", "vj\"ayGi<C-r>a<Esc>", "ab\ncd\neb\nc|df"),
        ("a|b\ncd\nef", "vj\"ayGiZ<C-r>aY<Esc>", "ab\ncd\neZb\ncd|Yf"),
        ("a|b\ncd\nef", "vj\"ayGA<C-r>a<Esc>", "ab\ncd\nefb\nc|d"),
        ("a|b\ncd\nef", "\"ayjGi<C-r>a<Esc>", "ab\ncd\nab\ncd\n|ef"),
        ("a|b\ncd\nef", "\"ayjGA<C-r>aZ<Esc>", "ab\ncd\nab\ncd\n|Zef"),
        ("a|b\ncd\nef", "yjGi<C-r>0<Esc>", "ab\ncd\nab\ncd\n|ef"),
        (
            "  x|y\nab\ncd",
            "jyjko<C-r>0<Esc>",
            "  xy\nab\ncd\n|\nab\ncd",
        ),
        // 矩形はカーソルの列から下の行へ。カーソルは最後の行の貼ったものの後ろ
        ("a|b\ncd\nef", "<C-v>j\"ayGi<C-r>a<Esc>", "ab\ncd\nebf\n |d"),
        (
            "a|b\ncd\nef",
            "<C-v>j\"ayGA<C-r>a<Esc>",
            "ab\ncd\nefb\n  |d",
        ),
        (
            "a|b\ncd\nef",
            "<C-v>j\"ayGiZ<C-r>aY<Esc>",
            "ab\ncd\neZbf\n  d|Y",
        ),
        ("a|b\ncd\nef", "<C-v>j\"ayggi<C-r>a<Esc>", "abb\nc|dd\nef"),
        (
            "a|bc\ncd\nef",
            "<C-v>j\"ayggA<C-r>a<Esc>",
            "abcb\ncd |d\nef",
        ),
        ("a|b\ncd\nef", "<C-v>jyGi<C-r>0<Esc>", "ab\ncd\nebf\n |d"),
        ("a|b\ncd\nef", "vjyGi<C-r><C-o>\"<Esc>", "ab\ncd\neb\nc|df"),
        (
            "a|b\ncd\nef",
            "yjGi<C-r><C-o>\"<Esc>",
            "ab\ncd\nab\ncd\n|ef",
        ),
        (
            "a|b\ncd\nef",
            "yjGi<C-r><C-o>\"Z<Esc>",
            "ab\ncd\nab\ncd\n|Zef",
        ),
        ("a|b\ncd\nef", "yyGi<C-r><C-o>0<Esc>", "ab\ncd\nab\n|ef"),
        ("\tx|y\nq", "vj\"ay$a<C-r><C-p>a<Esc>", "\txyy\n    |q\nq"),
        (
            "  a|b\n  cd\nx",
            "vjyGA<C-r><C-p>\"<Esc>",
            "  ab\n  cd\nxb\nc|d",
        ),
        (
            "  x|y\n  a\n    b\nq",
            "jyjGA<C-r><C-p>\"<Esc>",
            "  xy\n  a\n    b\na\n  b\n|q",
        ),
        (
            "  x|y\n  a\n    b\nq",
            "jyjkA<C-r><C-p>\"<Esc>",
            "  a\n    b\n|  xy\n  a\n    b\nq",
        ),
        (
            "  x|y\n  a\n    b\nq",
            "jyjkA<C-r><C-p>\"Z<Esc>",
            "  a\n    b\n|Z  xy\n  a\n    b\nq",
        ),
        (
            "  x|y\na\n    b\nq",
            "jvjykA<C-r><C-p>\"<Esc>",
            "  xya\n | \na\n    b\nq",
        ),
        (
            "  x|y\na\n    b\nq",
            "jvjykA<C-r><C-p>\"Z<Esc>",
            "  xya\n  |Z\na\n    b\nq",
        ),
    ]);
}

/// `.` は、打ったように入れたものを打った文字列として繰り返し、貼ったものは貼り直す（そのときのレジスタを読む）。
/// マクロはどちらもキーを打ち直す。`U` は最初に変えた行を覚える（行単位で貼ったときは覚え直さない）
#[test]
fn insert_ctrl_r_repeats_with_dot_macros_and_counts() {
    check(&[
        ("a|b x", "yiwwi<C-r>\"<Esc>.", "ab aa|bbx"),
        ("a|b x", "yiwwi<C-r>\"<Esc>yl$.", "ab aba|bx"),
        ("a|b x", "yiw3i<C-r>\"<Esc>", "ababa|bab x"),
        ("a|b x", "yiw3i<C-r>\"Z<Esc>", "abZabZab|Zab x"),
        ("a|b x", "yiwwi<C-r>\"<Esc>3.", "ab aababa|bbx"),
        (
            "a|b\ncd\nef",
            "vj\"ayGi<C-r>a<Esc>.",
            "ab\ncd\neb\ncb\nc|ddf",
        ),
        (
            "a|b\ncd\nef",
            "vj\"ayGi<C-r>a<Esc>\"ayl.",
            "ab\ncd\neb\nc|ddf",
        ),
        (
            "a|b\ncd\nef",
            "vj\"ayGi<C-r>aZ<Esc>\"ayl.",
            "ab\ncd\neb\ncdZ|ZZf",
        ),
        (
            "a|b\ncd\nef",
            "vj\"ayGi<C-r>a<Esc>2.",
            "ab\ncd\neb\ncb\ncdb\nc|ddf",
        ),
        (
            "a|b\ncd\nef",
            "\"ayjGi<C-r>a<Esc>.",
            "ab\ncd\nab\ncd\nab\ncd\n|ef",
        ),
        (
            "a|b\ncd\nef",
            "\"ayjGiZ<C-r>aY<Esc>.",
            "ab\ncd\nab\ncd\nab\ncd\n|YZYeZf",
        ),
        (
            "a|b\ncd\nef",
            "yjGi<C-r><C-o>\"<Esc>.",
            "ab\ncd\nab\ncd\nab\ncd\n|ef",
        ),
        ("a|b\ncd\nef", "yyGi<C-r>0<Esc>.", "ab\ncd\neab\nab\n|f"),
        (
            "a|b\ncd\nef",
            "<C-v>jyGi<C-r>0<Esc>.",
            "ab\ncd\nebf\n bd\n |d",
        ),
        ("a|b x", "qqyiwwi<C-r>\"<Esc>q0@q", "ab a|babx"),
        // 空のレジスタ・名前でないキーではマクロを止めない。貼る `Ctrl-R Ctrl-O` は E353 で止める
        ("  foo.b|ar", "qaA<C-r>-Z<Esc>q0@a", "  foo.barZ|Z"),
        ("  foo.b|ar", "qaA<C-r>(Z<Esc>q0@a", "  foo.barZ|Z"),
        ("  foo.b|ar", "qaA<C-r><Esc>Z<Esc>q0@a", "  foo.barZ|Z"),
        ("  foo.b|ar", "qaA<C-r><C-o>-Z<Esc>q0@a<Esc>", "  foo.bar|Z"),
        ("  foo.b|ar", "qaA<C-o>h<C-r>-Z<Esc>q0@a", "  foo.bZ|Zar"),
        // `Ctrl-O` から戻ってすぐの `Ctrl-R` は、入れたときだけ入力を始める（空のレジスタの名前は打った文字でない）
        (
            "ab|c",
            "ylA<C-r>\"<C-o>h<C-r>1<Esc>o<C-r>.<Esc>",
            "abcc\n|c",
        ),
        ("ab|c", "ylA<C-r>\"<C-o>h<C-r>1<Esc>0.", "abcc|c"),
        ("ab|c", "ylA<C-r>\"<C-o>h<C-r>\"<Esc>0.", "|cabccc"),
        ("ab x", "qqwi<C-r>\"<Esc>q0yiw0@q", "ab a|bRx"),
        ("ab x", "qqwi<C-r>a<Esc>q0\"ayiw0@q", "ab a|bx"),
        ("a|b x", "yiwwi<C-r>\"<Esc>U", "ab |x"),
        ("a|b x", "yiwwiZ<C-r>\"<Esc>U", "ab |x"),
        ("a|b x", "yiwwi<C-r>\"<Esc>bU", "ab |x"),
        ("a|b\ncd\nef", "vj\"ayGi<C-r>a<Esc>U", "ab\ncd\ne|f\ncdf"),
        ("a|b\ncd\nef", "\"ayjGi<C-r>a<Esc>U", "ab\ncd\nab\ncd\n|ef"),
        (
            "a|b\ncd\nef",
            "\"ayjGiZ<C-r>a<Esc>U",
            "ab\ncd\ne|f\ncd\neZf",
        ),
        (
            "a|b\ncd\nef",
            "\"ayjGiZ<C-r>aY<Esc>U",
            "ab\ncd\ne|f\ncd\nYeZf",
        ),
    ]);
}

/// Insert モードの `Ctrl-T` `Ctrl-D`: 行の字下げを字下げの幅の倍数へずらし（空白で入れ直す）、カーソルは同じ文字の
/// 上に残る。字下げの中にいたら、最初の空白でない文字までの列の差を保つ
#[test]
fn insert_ctrl_t_and_ctrl_d_shift_the_line() {
    check(&[
        ("|abc", "A<C-t>Z<Esc>", "    abc|Z"),
        ("|abc", "i<C-t>Z<Esc>", "    |Zabc"),
        ("    a|bc", "i<C-d>Z<Esc>", "a|Zbc"),
        ("      abc|", "A<C-t>Z<Esc>", "        abc|Z"),
        ("      abc|", "A<C-d>Z<Esc>", "    abc|Z"),
        ("   abc|", "A<C-t><Esc>", "    ab|c"),
        ("   abc|", "A<C-d><Esc>", "ab|c"),
        ("\tabc|", "A<C-t>Z<Esc>", "        abc|Z"),
        ("\tabc|", "A<C-d>Z<Esc>", "abc|Z"),
        ("|abc", "i<C-d>Z<Esc>", "|Zabc"),
        ("ab|c", "iX<C-t>Y<Esc>", "    abX|Yc"),
        ("  語|", "A<C-t>Z<Esc>", "    語|Z"),
        // 字下げの中
        ("  |  abc", "i<C-t>Z<Esc>", "      |Z  abc"),
        ("|    abc", "i<C-d>Z<Esc>", "|Zabc"),
        ("    |    abc", "i<C-d>Z<Esc>", "|Z    abc"),
        ("    |abc", "gI<C-t>Z<Esc>", "    |Z    abc"),
        ("    |abc", "I<C-t>Z<Esc>", "        |Zabc"),
        // 空白だけの行は、行全体が字下げ
        ("  |  ", "A<C-t>Z<Esc>", "        |Z"),
        ("  |  ", "i<C-t>Z<Esc>", "      |Z  "),
        ("|", "A<C-t><Esc>", "   | "),
        ("|", "A<C-t>Z<Esc>", "    |Z"),
    ]);
}

/// 自動で入れた字下げに何も打っていない行（`o` の直後）は、ずらしても何も打っていないまま（抜けたら字下げを
/// 消す）。改行した次の行は、ずらした字下げを受け継ぐ。`0 Ctrl-D` は打った `0` と字下げをすべて消す
#[test]
fn insert_ctrl_t_and_ctrl_d_keep_the_auto_indent_untouched() {
    check(&[
        ("|abc", "o<C-t><Esc>", "abc\n|"),
        ("|abc", "o<C-t>Z<Esc>", "abc\n    |Z"),
        ("    |abc", "o<C-d><Esc>", "    abc\n|"),
        ("    |abc", "o<C-d>Z<Esc>", "    abc\n|Z"),
        ("|abc", "o<C-t><C-d><Esc>", "abc\n|"),
        ("|abc", "oZ<C-t><C-t><Esc>", "abc\n        |Z"),
        ("|abc", "A<C-t>Z<CR>Y<Esc>", "    abcZ\n    |Y"),
        ("|abc", "A<C-t><CR><Esc>", "    abc\n|"),
        ("    |abc", "A0<C-d>Z<Esc>", "abc|Z"),
        ("    |abc", "A0<C-d>Z<CR>Y<Esc>", "abcZ\n|Y"),
        ("    |ab", "A1<C-d>0<C-d>Z<Esc>", "ab1|Z"),
        ("    |ab", "A0<C-t>Z<Esc>", "        ab0|Z"),
        ("    |ab", "cc<C-d>Z<Esc>", "|Z"),
        ("    |ab", "S<C-t><Esc>", "|"),
        ("    |ab", "cc<C-t>Z<Esc>", "        |Z"),
        ("  ab|c", "A<C-t><C-r>\"<Esc>", "    abc|R"),
        // `0` を打った直後でなければ、ふつうの `Ctrl-D`
        ("    ab|0", "A<C-d>Z<Esc>", "ab0|Z"),
        // `Ctrl-W` は、ずらした行の入力の始まりで止まる
        ("    |abc", "A<C-t><C-w>Z<Esc>", "        |Z"),
        ("    |abc", "AX<C-t><C-w><C-w>Z<Esc>", "        |Z"),
        ("    |abc", "iX<C-d><C-w><C-w>Z<Esc>", "|Zabc"),
    ]);
}

/// `.` とマクロは `Ctrl-T` `Ctrl-D` を打ち直す（そのときの字下げからずらす）。`U` で行を戻せる。Insert モードの
/// `Ctrl-O` から戻ってすぐに打っても、そこからの入力として残す
#[test]
fn insert_ctrl_t_and_ctrl_d_repeat_with_dot_and_macros() {
    check(&[
        ("  foo.b|ar", "A<C-o>l<C-t>Z<Esc>.", "        foo.bar|ZZ"),
        ("  foo.b|ar", "A<C-o>l<C-t><Esc>.", "        foo.b|ar"),
        ("  foo.b|ar", "A<C-o>h<C-d>Z<Esc>.", "foo.b|ZZar"),
        ("  foo.b|ar", "A<C-o>h0<C-d>Z<Esc>.", "foo.b|ZZar"),
        (
            "  foo.b|ar",
            "qaA<C-o>h<C-t>Z<Esc>q0@a",
            "        foo.bZ|Zar",
        ),
        ("  foo.b|ar", "qaA<C-o>h<C-t><Esc>q0@a", "        foo.|bar"),
        ("|abc\ndef", "A<C-t>Z<Esc>j.", "    abcZ\n    def|Z"),
        ("|abc\ndef", "AZ<C-t>Y<Esc>j.", "    abcZY\n    defZ|Y"),
        ("|abc", "o<C-t><C-t><Esc>.", "abc\n\n|"),
        ("    |abc\n    def", "A0<C-d>Z<Esc>j.", "abcZ\ndef|Z"),
        ("    |abc\n    def", "qaA0<C-d>Z<Esc>jq@a", "abcZ\ndef|Z"),
        ("|abc\ndef", "qaA<C-t>Z<Esc>jq@a", "    abcZ\n    def|Z"),
        ("|abc", "A<C-t>Z<Esc>U", "ab|c"),
    ]);
}

/// オペレータのあとの `v`: 行単位のモーションは排他的な文字単位に、文字単位のモーションは包含と排他を入れ替える。
/// 行末で止まる `w` `l` は最後の文字までの包含として入れ替える（Neovim と同じ）
#[test]
fn v_after_an_operator_works_by_characters() {
    check(&[
        ("a|bc\ndef\nghi", "dvj", "a|ef\nghi"),
        ("a|bc\ndef\nghi", "dvk", "a|bc\ndef\nghi"),
        ("ab|c\ndef\nghi", "jdvk", "ab|f\nghi"),
        // 短い行へ動いたら、行き先はその行の最後の文字（行末ではない）
        ("ab| cd\nef", "dvj", "ab|f"),
        ("ab| cd\nefgh", "dvj", "ab|gh"),
        ("ab| cd\ne", "dvj", "a|b\ne"),
        ("abcd|e\nef", "dvj", "abcd|f"),
        ("ab| cd\nef", "yvjP", "ab| cd\ne cd\nef"),
        ("a|bc def", "dvw", "a|ef"),
        ("a|bc def", "dve", "a|c def"),
        ("a|bc def", "dvl", "a| def"),
        ("a|bc def", "dvh", "|c def"),
        ("ab|c def", "dvb", "| def"),
        ("a|bc def", "dv$", "a|f"),
        ("a|bc def", "dvfe", "a|ef"),
        ("a|bc def", "dvtd", "a| def"),
        ("a|bc\ndef\nghi", "dvd", "|bc\ndef\nghi"),
        ("a|bc\ndef\nghi", "dvjp", "ae|bc\ndf\nghi"),
        ("a|bc def", "dvvw", "a|ef"),
        ("a|bc def", "dv<Esc>x", "a|c def"),
        ("a|bc def", "cvwZ<Esc>", "a|Zc def"),
        ("a|bc def", "yvwP", "abc |dbc def"),
        ("a|bc\ndef", ">vj", " |   abc\n    def"),
        ("a|bc\ndef", "gUvj", "a|BC\nDef"),
        ("a|bc def", "2dvw", "a|f"),
        ("a|bc def ghi", "dv2w", "a|hi"),
        ("a|bc\ndef\nghi", "dv/e<CR>", "a|f\nghi"),
        ("a|bc\ndef\nghi", "dvG", "a|hi"),
        ("a|bc\ndef\nghi", "dvgg", "a|bc\ndef\nghi"),
        ("abc\nd|ef\nghi", "dv-", "|ef\nghi"),
        ("abc\nd|ef\nghi", "dv+", "abc\n|d\nghi"),
        // テキストオブジェクトは最後の文字までの包含から入れ替える。段落は行単位から
        ("a|bc\ndef\n\nghi", "dvip", "|def\n\nghi"),
        ("a|bc\ndef\n\nghi", "dvap", "|\nghi"),
        ("a|bc (def) g", "f(dvi(", "abc (|f) g"),
        ("a|bc (def) g", "f(dva(", "abc |) g"),
        ("a|bc def", "dviw", "|c def"),
    ]);
}

/// オペレータのあとの `V` は行単位、`Ctrl-V` は動く前と動いた先を角にした矩形（後に打ったものが効く）
#[test]
fn shift_v_and_ctrl_v_after_an_operator_work_by_lines_and_blocks() {
    check(&[
        ("a|bc\ndef\nghi", "dVw", "d|ef\nghi"),
        ("a|bc def", "dVw", "|"),
        ("a|bc\ndef\nghi", "dVd", "d|ef\nghi"),
        ("a|bc def", "dvVw", "|"),
        ("a|bc\ndef\nghi", "dV/e<CR>", "g|hi"),
        ("a|bc def", "dVi(", "a|bc def"),
        ("a|bc\ndef\nghi", "d<C-v>j", "a|c\ndf\nghi"),
        ("a|bc\ndef\nghi", "d<C-v>2j", "a|c\ndf\ngi"),
        ("a|bc\ndef\nghi", "d<C-v>w", "|a\ndef\nghi"),
        ("abc\nd|ef\nghi", "d<C-v>k", "a|c\ndf\nghi"),
        ("abc\nd|ef\nghi", "d<C-v>gg", "a|c\ndf\nghi"),
        ("a|bc def\nghi jkl", "d<C-v>je", "ac de|f\ngi jkl"),
        ("a|bc\ndef\nghi", "d<C-v>d", "|c\ndef\nghi"),
        ("a|bc def", "dV<C-v>w", "a|ef"),
        ("a|bc\ndef", "gU<C-v>j", "a|Bc\ndEf"),
        ("a|bc\ndef", "c<C-v>jZ<Esc>", "a|Zc\ndZf"),
        ("a|bc\ndef", "y<C-v>jP", "a|bbc\ndeef"),
        ("a|bc\ndef\nghi", "d<C-v>/f<CR>", "|a\nd\nghi"),
        // 整形は矩形でも行に当てる。`gw` のカーソルは動く前の所
        ("a|bc\ndef", "gw<C-v>j", "a|bc def"),
        ("a|bc\ndef", "gq<C-v>j", "|abc def"),
    ]);
}

/// `.` は形を決めたまま繰り返す
#[test]
fn forced_motions_repeat_with_dot() {
    check(&[
        ("a|bc\ndef\nghi", "dvj.", "a|hi"),
        ("a|bc\ndef\nghi", "d<C-v>j.", "|a\nd\nghi"),
        ("a|bc def ghi", "dvw.", "a|hi"),
        ("a|bc\ndef\nghi", "gU<C-v>jj.", "aBc\nd|Ef\ngHi"),
        ("a|bc def\nghi", "g?vej.", "aoc def\ng|ui"),
    ]);
}

/// 形を決めたときの細かい所（差分テストで見つけた。Neovim で確かめた）: 動かない排他的・行単位のモーション
/// （最初の空白でない文字の上の `cc` `_`、同じ所に戻る `/`）を `Ctrl-V` で矩形にすると、どのオペレータもカーソルの
/// 1 文字に当てる。`V` で行単位にした `$` `g_` の `>` `<` は、動く前の列に着く
#[test]
fn forced_motions_follow_the_details_of_neovim() {
    check(&[
        ("  foo.|bar", "c<C-v>/bar<CR>Z<Esc>", "  foo.|Zar"),
        ("  |abc\nx", "c<C-v>cZ<Esc>j.", "  Zbc\n|Z"),
        ("e|nd.\n,", "+c<C-v>ca<C-d><Esc>", "end.\n|a"),
        ("  |abc\nx", "y<C-v>yP", "  |aabc\nx"),
        ("  |abc\nx", "gU<C-v>gU", "  |Abc\nx"),
        // 動いたなら、両端を含む矩形
        ("a|bc\nxyz", "d<C-v>d", "|c\nxyz"),
        ("  foo.|bar", "cv/bar<CR>Z<Esc>", "  foo.|Zar"),
        (
            "x\nab|c def\ndefghijkl\nmnopqrstu",
            ">V$j",
            "x\n    abc def\nde|fghijkl\nmnopqrstu",
        ),
        (
            "x\nab|c def\ndefghijkl\nmnopqrstu",
            "<V$j",
            "x\nabc def\nde|fghijkl\nmnopqrstu",
        ),
        (
            "x\nab|c def\ndefghijkl\nmnopqrstu",
            ">Vg_j",
            "x\n    abc def\nde|fghijkl\nmnopqrstu",
        ),
        (
            "x\nab|c def\ndefghijkl\nmnopqrstu",
            ">v$j",
            "x\n    abc def\ndefghijk|l\nmnopqrstu",
        ),
        ("ab|c def\nde", ">V$", "  |  abc def\nde"),
    ]);
}

/// 回数を付けた `iw` `aw` `iW` `aW`: 単語と空白のかたまりを回数の分だけ選ぶ（`aw` は単語ごとに後ろの空白も。行を
/// またぐ）。後ろの空白を含められなければ前の空白を含める。足りなければ、止まった所へカーソルが動いて何も
/// しない。Visual は選び直すか、動く側の端を回数の分だけ広げる（どれも Neovim と同じ）
#[test]
fn counted_word_objects_take_that_many_words() {
    check(&[
        ("a|b cd ef gh", "d2aw", "|ef gh"),
        ("a|b cd ef gh", "2daw", "|ef gh"),
        ("a|b cd ef gh", "d3aw", "|gh"),
        ("a|b cd ef gh", "d2iw", "|cd ef gh"),
        ("a|b cd ef gh", "d3iw", "| ef gh"),
        ("a|b cd ef gh", "d4iw", "|ef gh"),
        ("ab cd ef g|h", "d2aw", "ab cd ef g|h"),
        ("ab cd e|f gh", "d2aw", "ab c|d"),
        ("ab cd. e|f gh.", "d2aw", "ab cd.|."),
        ("ab cd e|f\ngh ij", "d2aw", "ab cd |ij"),
        ("ab cd e|f\ngh ij", "d3aw", "ab c|d"),
        ("ab cd e|f\ngh ij", "d2iw", "ab cd | ij"),
        ("ab cd e|f\ngh ij", "d3iw", "ab cd |ij"),
        ("ab |  cd ef", "d2aw", "a|b"),
        ("ab |  cd ef", "d2iw", "ab| ef"),
        ("ab |  cd ef", "d3iw", "ab|ef"),
        ("  a|b cd", "d2aw", " | "),
        ("ab c|d", "d2aw", "ab c|d"),
        ("ab c|d", "d2iw", "ab c|d"),
        ("ab c|d\n\nef", "d3aw", "ab cd\n\ne|f"),
        ("ab c|d\n\nef", "d3iw", "ab| "),
        ("ab c|d\n\nef gh", "d3iw", "ab | gh"),
        ("ab c|d\n\nef gh", "d3aw", "a|b"),
        ("ab c|d\n\nef gh", "d4aw", "ab cd\n\nef g|h"),
        ("ab c|d\n  ef gh", "d2aw", "ab| gh"),
        ("ab c|d\n  ef gh", "d3iw", "ab | gh"),
        ("ab c|d\n  ef gh", "v3iwd", "ab | gh"),
        ("a|b.cd ef", "d2iW", "|ef"),
        ("a|b.cd ef", "d2aW", "|"),
        ("a|b.cd ef", "c2iwZ<Esc>", "|Zcd ef"),
        ("a|b cd ef gh", "y2awP", "ab cd| ab cd ef gh"),
        ("a|b cd ef gh", "v2awd", "|ef gh"),
        ("a|b cd ef gh", "v2iwd", "|cd ef gh"),
        ("a|b cd ef gh", "viw2awd", "| gh"),
        ("ab cd ef g|h", "v2awd", "ab cd ef| "),
        ("ab cd e|f gh", "vh2iwd", "ab | gh"),
        ("[e] |0x1f", "V3awg?", "|[r] 0k1s"),
        ("a|b cd ef gh", "gU2aw", "|AB CD ef gh"),
        ("a|b cd ef gh", "2daw.", "|"),
        ("a|b cd ef gh ij kl mn", "daw3.", "|ij kl mn"),
        ("a|b cd ef gh ij kl mn", "2daw3.", "|kl mn"),
    ]);
}

/// 回数を付けた括弧のテキストオブジェクト: カーソルを囲む組から数えて回数番目に外側の組（囲む組がなければ、
/// 同じ行の後ろへ回数の分だけ探した組）。足りなければ何もしない（Neovim と同じ）
#[test]
fn counted_bracket_objects_take_an_outer_pair() {
    check(&[
        ("(a (b |c) d)", "d2i(", "(|)"),
        ("(a (b |c) d)", "d2a(", "|"),
        ("(a (b |c) d)", "d3i(", "(a (b |c) d)"),
        ("(a (b |c) d)", "2di(", "(|)"),
        ("(a (|b c) d)", "d2i(", "(|)"),
        ("(a |(b c) d)", "d2i(", "(|)"),
        ("(a (b c|) d)", "d2i(", "(|)"),
        ("x (a (b |c) d) y", "c2a(Z<Esc>", "x |Z y"),
        ("|x (a) (b)", "d2i(", "|x (a) (b)"),
        ("|x ((a))", "d2i(", "x ((|))"),
        ("|x ((a))", "d2a(", "x (|)"),
        ("{\n  a {\n    |b\n  }\n}", "d2i{", "{\n|}"),
        ("{\n  a {\n    |b\n  }\n}", "d2a{", "|"),
        ("(a [b (|c) d] e)", "d2i(", "(|)"),
        ("(a (b |c) d)", "v2i(d", "(|)"),
        ("(a (b |c) d)", "v2a(d", "|"),
        ("(a (b |c) d)", "vi(2i(d", "(|)"),
        ("(a (b |c) d)", "va(2a(d", "(a | d)"),
        ("(a (b |c) d)", "y2i(P", "(a (b c) |da (b c) d)"),
        ("(a (b (|c) d) e)", "d2i(.", "(|)"),
        ("(a (b (|c) d) e)", "di(2.", "(a (|) e)"),
        ("<a <b |c> d>", "d2i<", "<|>"),
        ("[a [b |c] d]", "d2a[", "|"),
    ]);
}

/// 回数を付けた `ip` `ap`: 段落と空白の行のかたまりを回数の分だけ選ぶ（`ap` は段落ごとに後ろの空白の行も）。
/// 足りなければ何もしない。Visual で広げるときは、端に着いたらそこで止まる（Neovim と同じ）
#[test]
fn counted_paragraph_objects_take_that_many_paragraphs() {
    check(&[
        ("|a\nb\n\nc\n\nd\ne", "d2ip", "|c\n\nd\ne"),
        ("|a\nb\n\nc\n\nd\ne", "d3ip", "|\nd\ne"),
        ("|a\nb\n\nc\n\nd\ne", "d4ip", "|d\ne"),
        ("|a\nb\n\nc\n\nd\ne", "d5ip", "|"),
        ("|a\nb\n\nc\n\nd\ne", "d6ip", "|a\nb\n\nc\n\nd\ne"),
        ("|a\nb\n\nc\n\nd\ne", "d2ap", "|d\ne"),
        ("|a\nb\n\nc\n\nd\ne", "d3ap", "|"),
        ("|a\nb\n\nc\n\nd\ne", "d4ap", "|a\nb\n\nc\n\nd\ne"),
        ("a\nb\n|\nc\n\nd\ne", "d2ip", "a\nb\n|\nd\ne"),
        ("a\nb\n|\nc\n\nd\ne", "d3ip", "a\nb\n|d\ne"),
        ("a\nb\n|\nc\n\nd\ne", "d2ap", "a\n|b"),
        ("a\nb\n|\nc\n\nd\ne", "d3ap", "a\nb\n|\nc\n\nd\ne"),
        ("a\nb\n\nc\n\n|d\ne", "d2ap", "a\nb\n\nc\n\n|d\ne"),
        ("a\nb\n\nc\n\n|d\ne", "d2ip", "a\nb\n\nc\n\n|d\ne"),
        ("|a\nb\n\nc\n\nd\ne", "v2ipd", "|c\n\nd\ne"),
        ("|a\nb\n\nc\n\nd\ne", "v2apd", "|d\ne"),
        ("|a\nb\n\nc\n\nd\ne", "vip2ipd", "|\nd\ne"),
        ("|a\nb\n\nc\n\nd\ne", "vap2apd", "|"),
        ("|a\nb\n\nc\n\nd\ne", "V2ipd", "|c\n\nd\ne"),
        ("|a\nb\n\nc\n\nd\ne", "Vj2ipd", "|\nd\ne"),
        ("a\nb\n\nc\n\nd\n|e", "vk2ipd", "a\nb\n\n|"),
        ("a\nb\n\nc\n\nd\n|e", "vk5ipd", "|"),
        ("|a\nb\n\nc\n\nd\ne", "vj9ipd", "|"),
        (
            "|a\nb\n\nc\n\nd\ne",
            "y2apP",
            "|a\nb\n\nc\n\na\nb\n\nc\n\nd\ne",
        ),
        ("|a\nb\n\nc\n\nd\ne", "2dap", "|d\ne"),
        ("|a\nb\n\nc\n\nd\ne", "dap2.", "|"),
    ]);
}

/// 回数を付けた `it` `at` は回数番目に外側のタグの組、`i"` は引用符も含める（`a"` は回数を使わない。Neovim と同じ）
#[test]
fn counted_tag_and_quote_objects() {
    check(&[
        ("<a>x <b>y |z</b> w</a>", "d2it", "<a>|</a>"),
        ("<a>x <b>y |z</b> w</a>", "d2at", "|"),
        ("<a>x <b>y |z</b> w</a>", "d3it", "<a>x <b>y |z</b> w</a>"),
        ("<a>x <b>y |z</b> w</a>", "v2itd", "<a>|</a>"),
        ("<a>x <b>y |z</b> w</a>", "vit2itd", "<a>|</a>"),
        ("<a>x <b>y |z</b> w</a>", "vat2atd", "<a>x | w</a>"),
        ("<a>x <b>y |z</b> w</a>", "vat2itd", "<a>x | w</a>"),
        ("<a><b><c>|x</c></b></a>", "d2it", "<a><b>|</b></a>"),
        ("<a><b><c>|x</c></b></a>", "d3at", "|"),
        ("<a><b><c>|x</c></b></a>", "vit2itd", "<a>|</a>"),
        ("a \"b |c\" d", "d2i\"", "a | d"),
        ("a \"b |c\" d", "d2a\"", "a |d"),
        ("a \"b |c\" d", "c2i\"Z<Esc>", "a |Z d"),
        ("a \"b |c\"", "d2i\"", "a| "),
        ("a |\"b c\" d", "d2i\"", "a | d"),
        ("a \"b |c\" d", "v2i\"d", "a | d"),
        ("a 'b |c' d", "d3i'", "a | d"),
    ]);
}

/// 番号のレジスタ: 行単位か行をまたいで消したものは `"1` に入り、前の `"1`〜`"8` は 1 つずつ後ろへずれる
/// （名前を付けても。`"A` で足しても）。`%` `(` `)` `{` `}` `` ` `` `/` `?` `n` `N` `*` `#` で消したものは、1 行の
/// 中でも `"1` へ（`d*` `d#` は zz にないので確かめない）。ヤンクはずらさない（`"1yy` は `"1` を書き換えるだけ）。`"3dd` は `"3` に入れてからずらす
#[test]
fn deletes_shift_through_the_numbered_registers() {
    check(&[
        ("|a\nb\nc\nd\ne", "dddddd\"2p", "d\n|b\ne"),
        ("|a\nb\nc\nd\ne", "dddddd2\"1p", "d\n|c\nc\ne"),
        ("|a\nb\nc\nd\ne", "\"addj\"1p", "b\nc\n|a\nd\ne"),
        (
            "|a\nb\nc\nd\ne",
            "\"ayy\"Addj\"ap\"1p",
            "b\nc\na\n|a\na\nd\ne",
        ),
        ("|a\nb\nc\nd\ne", "dd\"1yyj\"2p", "b\n|c\nd\ne"),
        ("|a\nb\nc\nd\ne", "\"3dd\"4p\"1p", "b\na\n|a\nc\nd\ne"),
        ("|a b\nc d", "dwdw\"1p", "|\nc d"),
        ("|a b\nc d", "dddw\"1p", "d\n|a b"),
        ("|a (b) c", "d%\"1p\"-p", " a (b)a (b|)c"),
        ("|a b. c d", "d)\"1p\"-p", "ca b. a b.|  d"),
        ("|a b\nc d", "mbwd`b\"1p", "ba| \nc d"),
        ("|a b c d", "d/c<CR>\"1p\"-p", "ca b a b|  d"),
        ("|a b a b a", "/a<CR>0d2n\"1p\"-p", "aa b a b a b a b| "),
        ("|a b a b a", "/a<CR>$dN\"1p\"-p", "a b aa b a b| "),
        ("|a\nxb\nc\nxd", ":g/x/d<CR>\"1p\"2p", "a\nc\nxd\n|xb"),
        ("|a\nxb\nc\nxd", ":g/x/d<CR>p", "a\nc\n|xd"),
        ("|ab cd\nef", "ywjVp\"1p", "ab cd\nab \n|ef"),
        ("|ab cd\nef", "ywvjp\"1p", "ab |ab cd\nef"),
        ("|ab cd\nef", "l<C-v>jd\"1p", "a |bcd\ne f"),
        ("|ab cd\nef", "yiw<C-v>jp\"1p", "ab|ab cd\nabef"),
    ]);
}

/// `"-`: 名前を付けずに 1 行の中から消したもの（Visual の `p` で置き換えたものも）。名前を付けたら入らない。
/// `""` で消したものは `"0` に入る（Neovim と同じ）
#[test]
fn small_deletes_go_to_the_minus_register() {
    check(&[
        ("|a b\nc d", "dw\"-p", "ba| \nc d"),
        ("|a b\nc d", "dwdd\"-p", "ca|  d"),
        ("|a\nb\nc\nd\ne", "dd\"-dd\"-p\"1p", "c\nb\n|b\nd\ne"),
        ("|a b\nc d", "\"adw\"-p", "|b\nc d"),
        ("|a b c d", "\"\"dw\"0p", "ba|  c d"),
        ("|a b c d", "\"\"dw\"-p", "|b c d"),
        ("|a b c d", "yy\"\"dd\"0p", "\n|a b c d"),
        ("|ab cd\nef", "vep\"-p", "Ra|b cd\nef"),
        ("|ab cd\nef", "yw$vp\"-p", "ab cab |d\nef"),
        ("|ab cd\nef", "ywvep\"-p", "ab a|b cd\nef"),
        ("|ab cd\nef", "ywveP\"-p", "ab|  cd\nef"),
        ("|ab cd\nef", "l<C-v>ld\"-p", "ac|b d\nef"),
        ("|ab cd\nef", "yiwj<C-v>p\"-p", "ab cd\nab|ef"),
    ]);
}

/// `.` で番号のレジスタを貼り直すと、次の番号を貼る（`"9` で止まる）。空のレジスタで貼れなくても、`.` はその
/// `p` を繰り返す（Neovim と同じ）
#[test]
fn repeating_a_numbered_put_takes_the_next_register() {
    check(&[
        ("|a\nb\nc\nd\ne", "dddddd\"1p..", "d\nc\nb\n|a\ne"),
        ("|a\nb\nc\nd\ne", "dddddd\"1pu.u.", "d\n|a\ne"),
        ("|a\nb\nc\nd\ne", "dddddd\"1p2.", "d\nc\n|b\nb\ne"),
        ("|a\nb\nc\nd\ne", "dddd\"1dd..", "|"),
        ("|a b\nc d", "x\"-p.", " a|ab\nc d"),
        ("|ab cd", "x\"7p.", "|b cd"),
        ("|ab cd", "x\"bp.", "|b cd"),
    ]);
}

/// Insert モードの `Ctrl-R`: 番号のレジスタは名前付きと同じ（何行かあれば貼る）。文字単位の `"-` は打たずに
/// 貼り、何行かにわたれば行の数だけ続けて貼る。`.` は貼り直す（どれも Neovim と同じ）
#[test]
fn insert_ctrl_r_reads_numbered_and_small_delete_registers() {
    check(&[
        ("|ab cd\nef", "ddA<C-r>1<Esc>", "efab cd\n|"),
        ("|ab\ncd\nef", "2ddA<C-r>1<Esc>", "ab\ncd\n|ef"),
        ("|ab\ncd\nef", "2dd\"1yyA<C-r>1<Esc>", "efef\n|"),
        ("|ab\ncd\nef", "ddddi<C-r>2<Esc>", "ab\n|ef"),
        ("|ab cd ef", "dwA<C-r>-<Esc>", "cd efab| "),
        ("|ab cd ef", "dwA<C-r>-<Esc>w.", "cd efab ab| "),
        ("|ab cd ef", "dwA<C-r><C-o>-<Esc>", "cd efab| "),
        ("|ab cd ef", "dwA<C-r><C-r>-<Esc>", "cd efab| "),
        ("ab| cd\nef", "\"-dvjo<C-r>-<Esc>", "abf\n cd\ne cd\n|e"),
    ]);
}

/// `".p` `".P` `".gp` `".gP`: 最後に入力したものを貼らずに入力し直す（`a` / `i` で入って回数の分だけ打ち、抜ける。
/// `gp` `gP` はそのあと `l`）。改行は字下げごと入れ直し、消した文字は入れない。`.` は中の入力を繰り返し、`".` も
/// 回数の分になる。マクロには `".p` が残る。`r{char}` はその 1 文字を入力したことになり（回数によらない。Visual の
/// `r` は違う）、オペレータのあとの検索（`c/foo<CR>`）から入った入力も覚える。入力したものがなければ E29 で入力
/// しないが、`gp` `gP` の `l` は打つ（どれも Neovim と同じ）
#[test]
fn dot_register_puts_retype_the_last_insert() {
    check(&[
        ("ab|c d", "ixy<Esc>\".p", "abxyx|yc d"),
        ("ab|c d", "ixy<Esc>\".P", "abxx|yyc d"),
        ("ab|c d", "ixy<Esc>3\".p", "abxyxyxyx|yc d"),
        ("ab|c d", "ixy<Esc>\".gp", "abxyxy|c d"),
        ("ab|c d", "ixy<Esc>$\".gp", "abxyc dx|y"),
        ("ab|c d", "ixy<Esc>2\".gP", "abxxyxy|yc d"),
        ("ab|c d\n\nef", "ixy<Esc>j\".gP", "abxyc d\nx|y\nef"),
        ("ab|c d", "ixy<Esc>3\".p.", "abxyxyxyxyxyxyx|yc d"),
        ("ab|c d", "ixy<Esc>\".p3.", "abxyxyxyxyx|yc d"),
        ("ab|c d", "ixy<Esc>3\".pu\".p", "abxyxyxyx|yc d"),
        ("ab|c d", "ixy<Esc>\".pu", "abx|yc d"),
        ("ab|c d", "ix<CR>y<Esc>\".p", "abx\nyx\n|yc d"),
        ("  ab|c d", "ix<CR>y<Esc>\".p", "  abx\n  yx\n  |yc d"),
        ("ab|c d", "ix<BS>y<Esc>\".p", "aby|yc d"),
        ("ab|c d", "ixy z<C-w>q<Esc>\".p", "abxy qxy |qc d"),
        ("ab|c d", "o<C-t>x<Esc>\".p", "abc d\n        x|x"),
        ("ab|c d", "3ixy<Esc>\".p", "abxyxyxyx|yc d"),
        ("ab|c d", "Rxy<Esc>\".p", "abxyx|yd"),
        ("ab|c d", "cwxy<Esc>\".p", "abxyx|y d"),
        // `Ctrl-R` で入れたものは文字として、`Ctrl-R Ctrl-O` はキーとして入れ直す（今の `""` を貼る）
        ("ab|c d", "ia<C-r>\"b<Esc>yl\".p", "abaRbaR|bc d"),
        ("ab|c d", "ia<C-r><C-o>\"b<Esc>yl\".p", "abaRbab|bc d"),
        ("ab|c d", "ixy<Esc>\".pqa\".pq@a", "abxyxyxyx|yc d"),
        ("ab|c d", "ixy<Esc>qa\".pqu@a", "abxyx|yc d"),
        ("ab|c d", "i<Esc>\".p", "a|bc d"),
        ("ab|c d", "\".p", "ab|c d"),
        ("ab|c\nde", "rX\".p", "abX|X\nde"),
        ("ab|c\nde", "rXa<C-r>.<Esc>", "abX|X\nde"),
        ("ab|cd\nde", "2rX\".P", "abX|XX\nde"),
        ("ab|c d\nde", "vlrX\".p", "ab|XXd\nde"),
        ("ab|c d\nde", "iQ<Esc>lvlrX\".p", "abQX|QXd\nde"),
        (
            "ab foo cd foo ef",
            "c/foo<CR>Z<Esc>w\".p",
            "Zfoo c|Zd foo ef",
        ),
        ("ab|c d\nde", "\".gp", "abc| d\nde"),
        ("ab|c\nde", "$\".gp", "ab|c\nde"),
        ("ab|c\n\nde", "j\".gp", "abc\n|\nde"),
    ]);
}

/// Visual モードの `".p`: 文字単位・矩形の選択は `c` で変えて入力し直す（`".P` も消したものをレジスタに入れ、
/// `.` はその `c`）。行単位の選択は行を消して空の行を置き、そこに入力し直して（回数の分だけ行を分けて）、その行の
/// 頭へ（`".gp` は次の行へ。`.` は中の入力）。入力したものがなければ、文字単位は選んだまま（`".gp` は `l` で選択を
/// 広げる。どれも Neovim と同じ。行単位は Neovim と違えている）
#[test]
fn dot_register_puts_over_a_selection_retype_too() {
    check(&[
        ("ab|c d", "ixy<Esc>0vl\".p", "x|yxyc d"),
        ("ab|c d", "ixy<Esc>0vl2\".p", "xyx|yxyc d"),
        ("ab|c d", "ixy<Esc>0vl\".Pp", "xya|bxyc d"),
        ("ab|c d", "ixy<Esc>0vl\".gp", "xy|xyc d"),
        ("ab|c d", "ixy<Esc>$v\".gp", "abxyc x|y"),
        ("ab|c d", "ixy<Esc>0vl\".gp.", "xyx|yc d"),
        ("ab|c d", "ixy<Esc>0vl\".pu", "|abxyc d"),
        (
            "ab|c d\nefgh",
            "ixy<Esc>0<C-v>j2\".p",
            "xyx|ybxyc d\nxyxyfgh",
        ),
        (
            "ab|c d\nefgh",
            "ixy<Esc>0<C-v>j\".pl.",
            "xyx|yxyc d\nxyxygh",
        ),
        ("ab|c d\nef\ngh", "ixy<Esc>jV\".p", "abxyc d\n|xy\ngh"),
        ("ab|c d\nef\ngh", "ixy<Esc>jV2\".p", "abxyc d\n|xy\nxy\ngh"),
        ("  ab|c d\n  ef", "ixy<Esc>jV2\".p", "  abxyc d\n|xy\nxy"),
        ("ab|c d", "ix<CR>y<Esc>V\".p", "abx\n|x\ny"),
        ("ab|c d\nef\ngh", "ixy<Esc>jV\".gp", "abxyc d\nxy\n|gh"),
        ("ab|c d\nef", "ixy<Esc>Vj\".gp", "x|y"),
        ("ab|c d\nef", "ixy<Esc>jV\".pp", "abxyc d\nxy\n|ef"),
        ("ab|c d\nef", "ixy<Esc>jV\".Pp", "abxyc d\nx|Ry"),
        ("ab|c d\nef\ngh", "ixy<Esc>jV\".p..", "abxyc d\nxx|yyxy\ngh"),
        ("ab|c d\nef\ngh", "ixy<Esc>jV\".pu", "abxyc d\ne|f\ngh"),
        ("ab|c d", "v\".pd", "ab| d"),
        ("-7 |bar", "vf\"\".gp<Esc>", "-7 b|ar"),
        ("  ok|!)", "<C-v>Fofbh\".gp<Esc>", "  |ok!)"),
        ("    , ok!|)", "r-Vis\".P<Esc>", "|-"),
    ]);
}

/// Insert モードの `Ctrl-R .`: 最後に入力したものを打ち直す（`.` は打ち直したものを入れる）
#[test]
fn insert_ctrl_r_dot_retypes_the_last_insert() {
    check(&[
        ("ab|c d", "ixy<Esc>A<C-r>.<Esc>", "abxyc dx|y"),
        ("ab|c d", "ixy<Esc>A<C-r>.<Esc>.", "abxyc dxyx|y"),
        ("ab|c d", "ixy<Esc>i<C-r>.<C-r>.<Esc>.", "abxxyxxyx|yyyc d"),
        ("ab|c d", "ia<C-r>\"b<Esc>A<C-r>.<Esc>", "abaRbc daR|b"),
        ("ab|c d", "ixy<Esc>qaA<C-r>.<Esc>q@a", "abxyc dxyx|y"),
        ("ab|c d", "A<C-r>.<Esc>", "abc |d"),
    ]);
}

/// `":` は最後に実行した Ex コマンド（失敗したものも。`:` だけの Enter と `@:` では変わらない）、`"/` は最後の
/// 検索のパターン（`*` `#` は `\<word\>`。`:s` `:g` で探したものも）。文字単位として貼る。空なら E30・E35
/// （どれも Neovim と同じ）
#[test]
fn colon_and_slash_registers_hold_the_last_command_and_pattern() {
    check(&[
        ("ab|c d", ":s/c/C/<CR>\":p", "as/c/C|/bC d"),
        ("ab|c d", ":s/c/C/<CR>2\":p", "as/c/C/s/c/C|/bC d"),
        ("ab|c d", ":s/c/C/<CR>v\":p", "s/c/C|/bC d"),
        ("ab|c d", ":foo<CR>\":p", "abcfo|o d"),
        ("ab|c d", ":s/c/C/<CR>:<CR>\":p", "as/c/C|/bC d"),
        ("ab|c d", ":s/c/C/<CR>:s/d/D/<CR>@:\":p", "as/d/D|/bC D"),
        ("ab|c d", ":s/c/C/<CR>i<C-r>:<Esc>", "s/c/C|/abC d"),
        ("ab|c d", ":s/c/C/<CR>i<C-r><C-p>:<Esc>", "s/c/C|/abC d"),
        ("ab|c d", "\":p", "ab|c d"),
        ("ab|c d", "/d<CR>\"/p", "abc d|d"),
        ("ab|c d", "/d<CR>A<C-r>/<Esc>", "abc d|d"),
        ("ab|c d", "/c<CR>/<CR>i<C-r>/<Esc>", "ab|cc d"),
        ("ab|c d", "?a<CR>\"/p", "a|abc d"),
        ("ab|c d", "*\"/p", "a\\<abc\\|>bc d"),
        ("ab|c d", "*\"/P", "\\<abc\\|>abc d"),
        ("ab|c d abc", "*/<CR>\"/p", "a\\<abc\\|>bc d abc"),
        ("ab|c d abc", "*n\"/p", "a\\<abc\\|>bc d abc"),
        ("ab|c d abc", "/b<CR>*N\"/p", "abc d a\\<abc\\|>bc"),
        ("日本|語 abc", "*\"/p", "日\\<日本語\\|>本語 abc"),
        ("a.b |a.b", "*\"/p", "a\\<a\\|>.b a.b"),
        ("ab|c d", "*:s//X/<CR>\"/p", "X\\<abc\\|> d"),
        ("ab|c d\nxc", ":g/x/d<CR>\"/p", "a|xbc d"),
        ("ab|c d", "\"/p", "ab|c d"),
    ]);
}

/// Visual モードから開いた `:` はコマンドラインに `'<,'>` を入れるので、実行したコマンドは `'<,'>` の付いたまま
/// `":` に覚える。`@:` と `@@` は、直前の Visual モードの選択の行にもう一度当てる。`:` だけの Enter（`:'<,'>`）は
/// `'>` の行へ動き、`":` を `'<,'>` にする。範囲を打ち足したもの（`'<,'>%s/a/b/`）は読めないコマンドで、テキストは
/// 変えずに打ったまま覚える（どれも Neovim 0.13 と同じ）
#[test]
fn colon_register_after_visual_mode_holds_the_selected_lines() {
    let lines = "|aaa\naaa\naaa\naaa";
    check(&[
        (lines, "Vj:s/a/b/<CR>\":p", "baa\nb'<,'>s/a/b|/aa\naaa\naaa"),
        (
            lines,
            "Vj:s/a/b/<CR>i<C-r>:<Esc>",
            "baa\n'<,'>s/a/b|/baa\naaa\naaa",
        ),
        (lines, "Vj:s/a/b/<CR>j@:", "bba\n|bba\naaa\naaa"),
        (lines, "Vj:s/a/b/<CR>G2@:", "bbb\n|bbb\naaa\naaa"),
        (lines, "Vj:s/a/b/<CR>G@:@@", "bbb\n|bbb\naaa\naaa"),
        (lines, "Vj:s/a/b/<CR>GVk<Esc>@:", "baa\nbaa\nbaa\n|baa"),
        (
            lines,
            "Vj:%s/a/b/<CR>\":p",
            "a'<,'>%s/a/b|/aa\naaa\naaa\naaa",
        ),
        (lines, "Vj:<CR>\":p", "aaa\na'<,'|>aa\naaa\naaa"),
        (lines, "jVk:<CR>\":p", "aaa\na'<,'|>aa\naaa\naaa"),
        (lines, "Vj:<C-u><CR>\":p", "|aaa\naaa\naaa\naaa"),
    ]);
}

/// 読むだけのレジスタには書けない: ヤンク・削除は鳴らして何もせず、カーソルは範囲の始まりへ（行単位の削除は
/// 保っていた列、Visual の行単位のヤンクは行頭）。変更は消さずに範囲の始まりから入力を始める（`cc` `S` は字下げの
/// 後ろ、矩形は各行に入れる）。Visual の行単位の変更（`c` と、行全体に当てる `S` `R` `C`）は、起点の行の行頭と
/// カーソルの前の方から入れる: 下へ選んだら行頭、上へ選んだらカーソルの所（`$` で行末より後ろにあれば行末）。
/// 削除は `.` に残り、`.` は入力を始めたところで止まる。ほかのオペレータはレジスタを使わずに当てる（どれも
/// Neovim の `op_delete` `op_yank` と同じ。期待値は Neovim 0.13 で確かめた）
#[test]
fn read_only_registers_refuse_writes() {
    check(&[
        ("ab|c d", "ixy<Esc>\".dd", "abx|yc d"),
        ("ab|c d", "ixy<Esc>\"/x", "abx|yc d"),
        ("ab|c d", "ixy<Esc>\":yy", "abx|yc d"),
        ("ab|c d", "ixy<Esc>\"/yiw", "|abxyc d"),
        ("ab|c d", "\".yyp", "abc|R d"),
        ("ab\nab|c d", "\".dk", "a|b\nabc d"),
        ("ab|c d", "\".db", "|abc d"),
        ("ab|c d", "\".X", "a|bc d"),
        ("  ab|c d\n\nef", "0\".d}", "|  abc d\n\nef"),
        ("ab|c d\nef", "Vj\".y", "|abc d\nef"),
        ("ab|c d\nef", "jVk\".d", "ab|c d\nef"),
        ("ab|c d\nefgh", "l<C-v>jl\".d", "abc| d\nefgh"),
        ("ab|c d", "\".cwZ<Esc>", "ab|Zc d"),
        ("ab|c d", "\".cbZ<Esc>", "|Zabc d"),
        ("  ab|c d", "\".ccZ<Esc>", "  |Zabc d"),
        ("  ab|c d", "\".SZ<Esc>", "  |Zabc d"),
        ("  ab|c d", "\".CZ<Esc>", "  ab|Zc d"),
        ("ab|c d", "\"/sZ<Esc>", "ab|Zc d"),
        ("ab|c d", "vh\".cZ<Esc>", "a|Zbc d"),
        ("  ab|c d\nef", "V\".cZ<Esc>", "|Z  abc d\nef"),
        ("a|bc\nabc", "Vj\"/cZ<Esc>", "|Zabc\nabc"),
        ("abc\nab|c", "Vk\"/cZ<Esc>", "ab|Zc\nabc"),
        ("ab\nc|d", "Vk$\"/c<Esc>", "a|b\ncd"),
        ("abc\nabc|d", "Vk\"/cZ<Esc>", "abc|Z\nabcd"),
        ("    abc\n  ab|c", "Vk\"/c<Esc>", "   | abc\n  abc"),
        ("abc\nab|c", "vk\"/SZ<Esc>", "ab|Zc\nabc"),
        ("abc\nab|c", "Vk\"/RZ<Esc>", "ab|Zc\nabc"),
        ("abc\nab|c", "vk\"/CZ<Esc>", "ab|Zc\nabc"),
        ("abc\nab|c", "<C-v>k\"/SZ<Esc>", "ab|Zc\nabc"),
        ("abc\nab|c", "<C-v>k$\"/S<Esc>", "ab|c\nabc"),
        ("abc\nab|c", "Vk\".c<Esc>", "a|bc\nabc"),
        ("abc\nabc\nab|c", "Vk\"/cQ<Esc>ll.<Esc>", "ab|c\nabQc\nabc"),
        ("ab|c d\nefgh", "l<C-v>j\".cZ<Esc>", "abc|Z d\nefgZh"),
        ("ab|c d", "ixy<Esc>\".dd.", "abx|yc d"),
        ("ab|c d", "\".cwZ<Esc>.Q<Esc>", "ab|QZc d"),
        ("ab|c d", "ixy<Esc>\".cwZ<Esc>u\".p", "abxy|Zc d"),
        ("ab|c d", "\".>>", "  |  abc d"),
        ("ab|c d", "\".gUiw", "|ABC d"),
    ]);
}

/// `"%` はファイルの名前（zz は絶対パス。Neovim は開いたときの名前）。書けない。名前がなければ E32
#[test]
fn percent_register_holds_the_file_name() {
    let settings = crate::vim::Settings {
        file_name: Some("/w/a.md".to_string()),
        ..crate::vim::Settings::default()
    };
    let mut vim = Harness::with_settings("ab|c d", settings);
    vim.keys("\"%p");
    assert_eq!(vim.marked(), "abc/w/a.m|d d");
    vim.keys("A<C-r>%<Esc>");
    assert_eq!(vim.marked(), "abc/w/a.md d/w/a.m|d");
    vim.keys("\"%dd");
    assert_eq!(vim.marked(), "abc/w/a.md d/w/a.m|d");
    let mut vim = Harness::new("ab|c d");
    vim.keys("\"%p");
    assert_eq!(vim.messages, ["E32: No file name"]);
}

/// 矩形でヤンク・削除すると、矩形の左端に届かない短い行は矩形の幅の空白になる（Neovim の `block_prep`）。
/// 左端でちょうど終わる行は空のまま、`$` の矩形の幅はいちばん長い行より 1 つ多い。main を取り込んだあとの
/// 差分テストで、Insert の `Ctrl-R` で打つ矩形から見つけた
#[test]
fn block_registers_pad_lines_short_of_the_block() {
    check(&[
        (
            "ab|cd\nx\nxyzw",
            "<C-v>jjlyGo<Esc>p",
            "abcd\nx\nxyzw\n|cd\n  \nzw",
        ),
        (
            "ab|cd\nxy\nxyzw",
            "<C-v>jjlyGo<Esc>p",
            "abcd\nxy\nxyzw\n|cd\n\nzw",
        ),
        (
            "a|bc\n\nxyz",
            "<C-v>jj$yGo<Esc>p",
            "abc\n\nxyz\n|bc\n   \nyz",
        ),
        ("a|bc\n\nxyz", "<C-v>jjlxGo<Esc>p", "a\n\nx\n|bc\n  \nyz"),
        (
            "a|bc\n\nxyz",
            "<C-v>jjlcZ<Esc>Go<Esc>p",
            "aZ\n\nxZ\n|bc\n  \nyz",
        ),
        (
            "a|bc\n\nxyz",
            "<C-v>jjly<C-v>jjpGo<Esc>p",
            "abcc\n   \nxyzz\n|b\n \ny",
        ),
        // Insert の `Ctrl-R` は空白も打つ（次の行の字下げになる）
        (
            "a|bcde\n\nxyz",
            "<C-v>jj$yGo<C-r>\"<Esc>",
            "abcde\n\nxyz\nbcde\n     \n     y|z",
        ),
        (
            "0x1f foo\n | x.]",
            "[ c<C-v>?o<CR>Z<Esc>o<C-r>\"<Esc>",
            "0Z\nx1f foo\n       \n        x.|]\n\n Z",
        ),
    ]);
}

/// [`check`] を、行のコメントの記号を `mark` にしてから（Neovim の `commentstring` は `{mark} %s`）
fn check_comments(mark: &str, cases: &[(&str, &str, &str)]) {
    for (before, keys, after) in cases {
        let settings = crate::vim::Settings {
            line_comment: Some(mark.to_string()),
            ..crate::vim::Settings::default()
        };
        let mut vim = Harness::with_settings(before, settings);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?} ({mark})");
    }
}

/// `gc{motion}` `gcc`: 範囲の行がすべてコメントなら外し、そうでなければいちばん短い字下げの後ろに付ける。
/// カーソルは範囲の始まり（`gcc` は行の最初の空白でない文字）
#[test]
fn gc_toggles_line_comments_like_neovim() {
    check_comments(
        "//",
        &[
            ("ab|c d\nef", "gcc", "|// abc d\nef"),
            ("  ab|c d\nef", "gcc", "  |// abc d\nef"),
            ("  ab|c d\n  ef", "gcj", "  //| abc d\n  // ef"),
            ("  ab|c d\n  ef", "jgck", "  //| abc d\n  // ef"),
            (
                "  ab|c d\n    ef\n\n  gh",
                "gcG",
                "  //| abc d\n  //   ef\n  //\n  // gh",
            ),
            // 外す: `// ` を先に、なければ `//`。残りが空白だけなら字下げも消す
            ("  // ab|c d\n  // ef", "gcj", "  abc |d\n  ef"),
            ("  //ab|c d\n  // ef", "gcj", "  abc |d\n  ef"),
            ("  // ab|c d\n  ef", "gcj", "  // //| abc d\n  // ef"),
            ("/|/\nab", "gcj", "/|/ //\n// ab"),
            ("// |\nab", "gcc", "|\nab"),
            ("//   |\nde", "gcc", "|  \nde"),
            ("  //   |\nde", "gcc", " | \nde"),
            ("//ab|c//", "gcc", "|abc//"),
            ("//a日|本語\n//x", "gcj", "a日|本語\nx"),
            // 字下げはいちばん短いものを、タブも空白もそのまま
            ("\tab|c\n    de", "gcj", "\t//| abc\n\t//    de"),
            ("    ab|c\n\tde", "gcj", "\t//   | abc\n\t// de"),
            ("ab|c\n   \nde", "gcG", "//| abc\n//\n// de"),
            ("  ab|c\n  // de\nf", "gcj", "  //| abc\n  // // de\nf"),
            ("  ab|c\n\t// de\nf", "jgcc", "  abc\n\t|de\nf"),
            (
                "  // ab|c\n\n  // de\nf",
                "gcG",
                "//   //| abc\n//\n//   // de\n// f",
            ),
        ],
    );
    check_comments("#", &[("#ab|c\n#de", "gcj", "ab|c\nde")]);
    check_comments(
        "--",
        &[
            ("--ab|c\n-- de", "gcj", "ab|c\nde"),
            ("ab|c\nde\nfg", "gcip", "|-- abc\n-- de\n-- fg"),
        ],
    );
}

/// `gc` のモーション・回数・`.`・マクロ・`U`
#[test]
fn gc_takes_motions_counts_repeat_and_macros() {
    check_comments(
        "//",
        &[
            ("  ab|c d\n  ef\ngh", "2gcc", "  //| abc d\n  // ef\ngh"),
            ("ab|c\nde\nfg", "3gcc", "//| abc\n// de\n// fg"),
            ("ab|c\nde\nfg", "5gcc", "//| abc\n// de\n// fg"),
            ("ab|c\nde\nfg", "gc2j", "//| abc\n// de\n// fg"),
            ("ab|c\nde\nfg", "2gcj", "//| abc\n// de\n// fg"),
            ("  ab|c d\n  ef\ngh", "2gcj", "//  | abc d\n//   ef\n// gh"),
            ("ab\nc|d", "2gcc", "ab\nc|d"),
            ("ab|c\nde\nfg", "gc", "ab|c\nde\nfg"),
            ("ab|c\nde\nfg", "gcx", "ab|c\nde\nfg"),
            ("ab|c\nde\nfg", "$gcc", "|// abc\nde\nfg"),
            ("  ab|c\nde\nfg", "$gcc", "  |// abc\nde\nfg"),
            ("// ab|c\nde\nfg", "$gcc", "|abc\nde\nfg"),
            ("  ab|c d\n  ef\ngh", "gcip", "|//   abc d\n//   ef\n// gh"),
            (
                "  ab|c d\n\n  ef\ngh",
                "gcap",
                "|  // abc d\n  //\n  ef\ngh",
            ),
            ("  ab|c d\n  ef\ngh", "gcw", "  //| abc d\n  ef\ngh"),
            ("ab|c\nde\nfg", "gc/fg<CR>", "//| abc\n// de\nfg"),
            ("ab|c\nde\nfg", "jgcgg", "//| abc\n// de\nfg"),
            ("ab|c\nd", "gcl", "//| abc\nd"),
            ("ab|c\nd", "gciw", "|// abc\nd"),
            // 行頭の `gc0` は空の範囲で何もしない。テキストの先頭でだけ 1 行目に当たる（Neovim と同じ）
            ("ab|c\nd", "gc0", "|// abc\nd"),
            ("|abc\nd", "gc0", "|// abc\nd"),
            ("|abc\nd", "gc0j.", "// abc\n|d"),
            // 当てる行は Neovim の `'[` `']` の行: 字下げの中から前の行へ戻って行単位になった範囲は、始まりが行頭で
            // なければ何もしない（カーソルは始まりへ）。縮めた終わりの行が空なら、その行には当てない
            ("    x.]\n|bar", "gcB", "    |x.]\nbar"),
            ("ab |cd\n\nef", "gc2w", "// |ab cd\n\nef"),
            // 短い行へ `k` で移った範囲の始まりは、行末でなく最後の文字（カーソルもそこ）
            ("//ab\n    w|hy", "gck", "// |//ab\n//     why"),
            ("ab\n    why?' 0|x1f", "gck", "/|/ ab\n//     why?' 0x1f"),
            // オペレータのあとの `v` `V` `Ctrl-V`
            ("ab|c\nd", "gcv0", "|// abc\nd"),
            ("ab|c\nd", "gcVj", "//| abc\n// d"),
            ("ab|c\nde\nfg", "gc<C-v>j", "/|/ abc\n// de\nfg"),
            // 矩形にした `gc` は、矩形のどの行にも当てる（右の端が最後の行の 1 文字目にかかるだけでも、1 行の中の
            // 1 文字だけでも）
            ("|ab\ncd", "gc<C-v>j", "|// ab\n// cd"),
            ("ab\n|c", "$gc<C-v>k", "|// ab\n// c"),
            ("ab|c\nd", "gc<C-v>j", "|// abc\n// d"),
            ("a|bc\n\nx", "$gc<C-v>j", "|// abc\n//\nx"),
            ("あ|い\nう", "gc<C-v>j", "|// あい\n// う"),
            ("  |009", "gc<C-v>G", "  |// 009"),
            ("|009", "gc<C-v>G", "|// 009"),
            ("ab|c", "$gc<C-v>G", "//| abc"),
            ("  |009", "gc<C-v>e", "  |// 009"),
            ("  |009", "gc<C-v>h", " | // 009"),
            // `.` `U` とマクロ
            ("  ab|c d\n  ef\ngh", "gcc.", "  |abc d\n  ef\ngh"),
            ("  ab|c d\n  ef\ngh", "gccj.", "  // abc d\n  |// ef\ngh"),
            ("ab|c\nde\nfg", "gcjG.", "// abc\n// de\nf|g"),
            ("ab|c\nde\nfg", "qagccjq@a", "// abc\n// de\n|fg"),
            ("  ab|c d\nef", "gccU", "  |abc d\nef"),
            ("  ab|c d\nef", "gccxU", "  |abc d\nef"),
            ("  ab|c d\nef", "xgccU", "  ab|c d\nef"),
        ],
    );
}

/// Visual の `gc`: 選んだ行に当てる（矩形でも）。カーソルは選択の始まり
#[test]
fn visual_gc_toggles_the_selected_lines() {
    check_comments(
        "//",
        &[
            ("  ab|c d\n  ef\ngh", "Vjgc", "|  // abc d\n  // ef\ngh"),
            ("  ab|c d\n  ef\ngh", "vjgc", "  //| abc d\n  // ef\ngh"),
            ("  ab|c d\n  ef\ngh", "jVkgc", "  //| abc d\n  // ef\ngh"),
            (
                "x\n  // ab|c d\n  // ef\ngh",
                "vgc",
                "x\n  abc |d\n  // ef\ngh",
            ),
            ("  ab|c d\n  ef\ngh", "<C-v>jgc", "  //| abc d\n  // ef\ngh"),
            (
                "  ab|c d\n  ef\ngh",
                "<C-v>jlgc",
                "  //| abc d\n  // ef\ngh",
            ),
            (
                "  ab|c d\n  efg\ngh",
                "l<C-v>jhhgc",
                "  /|/ abc d\n  // efg\ngh",
            ),
            (
                "  ab|c d\n  ef\ngh",
                "j<C-v>kgc",
                "  /|/ abc d\n  // ef\ngh",
            ),
            // 短い行へ上へ選ぶと、動く側の端は行末の後ろ。付け外ししたあともその列
            ("-\n a| {d}", "Vkgc", "/|/ -\n//  a {d}"),
            ("-\n a| {d}", "vkgc", "/|/ -\n//  a {d}"),
            ("-\n a| {d}", "<C-v>kgc", "/|/ -\n//  a {d}"),
            (
                "  ab|c d\n  ef\ngh\nij",
                "Vjgcjj.",
                "  // abc d\n  // ef\n|// gh\n// ij",
            ),
            (
                "  ab|c d\n  ef\ngh\nij",
                "gcjjj.",
                "  // abc d\n  // ef\n/|/ gh\n// ij",
            ),
            ("  ab|c d\n  ef\ngh", "vjgc.", "  ab|c d\n  ef\ngh"),
        ],
    );
}

/// オペレータのあとの `gc`: カーソルのまわりのコメントの行を行単位で（`gcgc` も）。回数は使わない。コメントの
/// 行でなければ、カーソルの位置の空の範囲
#[test]
fn gc_after_an_operator_is_the_commented_lines_around_the_cursor() {
    check_comments(
        "//",
        &[
            ("  // ab|c d\n  // ef\ngh", "dgc", "g|h"),
            ("  // ab|c d\n  // ef\ngh", "jdgc", "g|h"),
            ("x\n  // ab|c d\n  // ef\ngh", "$dgc", "x\ng|h"),
            ("x\n  // ab|c d\n  // ef\ngh", "d2gc", "x\ng|h"),
            (
                "x\n  // ab|c d\n  // ef\ngh",
                "gcgc",
                "x\n|  abc d\n  ef\ngh",
            ),
            (
                "x\n  // ab|c d\n  // ef\ngh",
                "ygcP",
                "x\n  |// abc d\n  // ef\n  // abc d\n  // ef\ngh",
            ),
            (
                "x\n  // ab|c d\n  // ef\ngh",
                ">gc",
                "x\n      /|/ abc d\n      // ef\ngh",
            ),
            ("x\n  // ab|c d\n  // ef\ngh", "cgcZ<Esc>", "x\n  |Z\ngh"),
            (
                "x\n  // ab|c d\n  // ef\ngh",
                "gugc",
                "x\n|  // abc d\n  // ef\ngh",
            ),
            ("  // ab|c\n\n  // de\nf", "dgc", "|\n  // de\nf"),
            ("  // ab|c\n  \n  // de\nf", "dgc", " | \n  // de\nf"),
            // コメントの行でない
            ("  ab|c d\n  ef\ngh", "dgc", "  ab|c d\n  ef\ngh"),
            ("  ab|c d\n  ef\ngh", "dgcx", "  ab| d\n  ef\ngh"),
            (
                "x\n  ab|c d\n  ef\ngh",
                "cgcZ<Esc>",
                "x\n  ab|Zc d\n  ef\ngh",
            ),
            ("x\n  ab|c d\n  ef\ngh", ">gc", "x\n    |  abc d\n  ef\ngh"),
            ("x\n  ab|c d\n  ef\ngh", "ygcP", "x\n  ab|c d\n  ef\ngh"),
            ("x\n  ab|c d\n  ef\ngh", "dgc.", "x\n  ab|c d\n  ef\ngh"),
            // `gw` はオペレータを打った所へ戻る
            ("ab|c\n// de\n// fg", "jgwgc", "abc\n//| de fg"),
            ("ab|c\n// de\n// fg", "jgwgc.", "abc\n//| de fg"),
            // オペレータのあとの `v` `V` は行単位のまま、`Ctrl-V` は両端を角にした矩形。コメントの行でなければ
            // 空の範囲（`Ctrl-V` なら、カーソルの 1 文字の矩形）
            ("ab|c\n// de\n// fg", "jdvgc", "ab|c"),
            ("ab|c\n// de\n// fg", "jd<C-v>gc", "abc\n//|de\n//fg"),
            ("ab|c\n// de\n// fg", "jgc<C-v>gc", "abc\nd|e\nfg"),
            ("ab|c\n// de\n// fg", "d<C-v>gc", "a|b\n// de\n// fg"),
            ("x\n|009", "$gc<C-v>gc", "x\n//| 009"),
            ("ab|c\n// de\n// fg", "gcvgc", "//| abc\n// de\n// fg"),
            // `gcc` は `gc` と別の割り当てなので、間に `v` `V` `Ctrl-V` をはさむと `c` は別のオペレータ
            ("ab|c\n// de\n// fg", "gcVc", "ab|c\n// de\n// fg"),
            ("ab|c\n// de\n// fg", "3gcvc", "ab|c\n// de\n// fg"),
        ],
    );
}

/// 行のコメントの記号のない言語では、知らせて何もしない（鳴らさない。Visual モードからは抜ける）
#[test]
fn gc_without_a_line_comment_tells_so() {
    for keys in ["gcc", "gcj", "Vgc", "dgc"] {
        let mut vim = Harness::new("ab|c\n// de");
        vim.keys(keys);
        assert_eq!(vim.marked().replace('|', ""), "abc\n// de", "{keys}");
        assert_eq!(
            vim.messages,
            ["This language has no line comment, so gc does nothing"],
            "{keys}"
        );
    }
}
