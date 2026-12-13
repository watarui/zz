//! Neovim と違っていた小さな動き。期待値はすべて Neovim（`nvim --clean --headless`）で確かめた。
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

// MARK: オペレータのあとの `z`

/// オペレータのあとの `z` は次のキーまで読んで、打ちかけごと捨てる（スクロールもしない）
#[test]
fn z_after_an_operator_takes_the_next_key_and_cancels() {
    check(&[
        ("a|bcb", "dztbx", "|bcb"),
        ("a|bcb", "dzzx", "a|cb"),
        ("a|bcb", "dzlx", "a|cb"),
        ("a|bcb", "dzx", "a|bcb"),
        ("a|bcb\ncd", "dzjx", "a|cb\ncd"),
        ("a|bcb", "2dzlx", "a|cb"),
        ("a|bcb", "dzl.", "a|bcb"),
    ]);
    let mut vim = Harness::new("a|bcb");
    vim.keys("dzt");
    assert_eq!(vim.others, Vec::new());
}

// MARK: 行単位の Visual から文字単位へ

/// `V` で短い行へ動いても、頭の桁（保ちたい列）は切り詰めない。`v` で文字単位に替えると、その桁から選ぶ
#[test]
fn linewise_visual_keeps_the_column_for_a_later_charwise_visual() {
    check(&[
        ("ab|c\nd\nxyz", "Vjvd", "ab|xyz"),
        ("ab|c\nd\nxyz", "Vjjvd", "a|b"),
        ("abc|d\nd\nxyz", "Vjvjd", "ab|c"),
        ("ab|c\nd\nxyz", "Vjkvd", "a|b\nd\nxyz"),
        ("ab|c\n\nxyz", "Vjvd", "ab|xyz"),
        ("ab|c\nd\nxyz", "Vjvhd", "a|b\nxyz"),
        ("xyz\nd\nab|c", "Vkvd", "xyz\n|d"),
    ]);
}

// MARK: `gv`

/// `gv` は改行の位置にあった端（`v$` や行末からの `l`）も、保っていた列（`$` のあとの行末）も戻す
#[test]
fn gv_restores_an_end_on_the_line_break_and_the_kept_column() {
    check(&[
        ("ab|c\ndefgh\nij", "v$<Esc>gvd", "ab|defgh\nij"),
        ("ab|c\ndefgh\nij", "v$o<Esc>gvd", "ab|defgh\nij"),
        ("ab|c\ndefgh\nij", "v$<Esc>gvod", "ab|defgh\nij"),
        ("ab|c\ndefgh\nij", "vly$gvd", "ab|defgh\nij"),
        ("ab|c\ndefgh\nij", "V$<Esc>gvvd", "ab|defgh\nij"),
        ("ab|c\ndefgh\nij", "Vlygvd", "def|gh\nij"),
        ("ab|c\ndefgh\nij", "v$<Esc>gvhd", "a|b\ndefgh\nij"),
        ("ab|c\ndefgh\nij", "v$<Esc>gv<Esc>x", "a|b\ndefgh\nij"),
        // 保っていた列: `$` のあとなら次の行でも行末、そうでなければ選んでいたときの列
        ("ab|c\ndefgh\nij", "v$<Esc>gvjd", "ab|ij"),
        ("ab|c\ndefgh\nij", "vj<Esc>gvjd", "a|b"),
        ("ab|c\ndefgh\nij", "j$vk<Esc>jgvjjd", "abc\ndef|g"),
        // Visual の中の `gv` は、今の選択と前の選択を入れ替える
        ("ab|c\ndefgh\nij", "v$<Esc>jvlgvd", "ab|defgh\nij"),
        ("ab|c\ndefgh\nij", "v$<Esc>jvlgvgvd", "abc\nde|h\nij"),
        // 矩形は行末まで
        ("ab|c\ndefgh\nij", "<C-v>j$<Esc>gvd", "a|b\nde\nij"),
    ]);
}

// MARK: タブの上のカーソルの列

/// タブの上のカーソルはタブの最後の桁にある。上下に動くときはその列を保つ（タブの幅は 4）
#[test]
fn the_cursor_on_a_tab_keeps_the_last_column_of_the_tab() {
    check(&[
        ("|\tab\nabcdefghij\n\tab", "jx", "\tab\nabc|efghij\n\tab"),
        ("a|\t\tb\nabcdefghijkl", "jx", "a\t\tb\nabc|efghijkl"),
        ("a\t|\tb\nabcdefghijkl", "jx", "a\t\tb\nabcdefg|ijkl"),
        ("a\t\t|b\nabcdefghijkl", "jx", "a\t\tb\nabcdefgh|jkl"),
        ("全|\t角\nabcdefghij", "jx", "全\t角\nabc|efghij"),
        ("|\tab\nabcdefghij\n\tab", "2Gx", "\tab\nabc|efghij\n\tab"),
        ("|\tab\nabcdefghij\n\tab", "ddx", "abc|efghij\n\tab"),
        ("ab|\t\n\nabcdefghij", "jjx", "ab\t\n\nabc|efghij"),
        // タブへ下りてから戻っても、もとの列
        ("\tab\nab|cdefghij\n\tab", "kjx", "\tab\nab|defghij\n\tab"),
        ("\tab\nabcdefg|hij\n\tab", "kx", "\t|a\nabcdefghij\n\tab"),
        // Visual の動く側の端も同じ（タブで終わる行から次の行へ動いてから、文を選ぶ）
        ("b|\t\n.H x", "vjd", "|b"),
        ("b|\t\n.H x", "vjasd", "|b"),
        ("b|\t\n.H x", "vjisd", "|b"),
        ("b|\t\n.H x", "vjhasd", "|b\n.H x"),
        ("ab|\tc\n\nabcdefghij", "vjjd", "ab|efghij"),
    ]);
}

/// 矩形選択の中だけは、タブの最初の桁を保つ（zz の決めごと。Neovim とは違う）。矩形の列は書記素の数なので、
/// タブの最後の桁の真下へ動くと、タブの行でタブより右の文字まで消してしまう。タブの行ではタブだけを消す
#[test]
fn a_block_from_a_tab_does_not_take_the_text_after_the_tab() {
    check(&[
        ("|\tab\nabcdefghij", "<C-v>jd", "|ab\nbcdefghij"),
        ("|\tab\nabcdefghij", "<C-v>jld", "|b\ncdefghij"),
        ("|\tab\nabcdefghij", "<C-v>j$d", "|\n"),
        ("|\tab\nabcdefghij\n\tab", "<C-v>jjd", "|ab\nbcdefghij\nab"),
        ("abcdefghij\n|\tab", "<C-v>kd", "|bcdefghij\nab"),
        ("|abcdefghij\n\tab", "<C-v>jd", "|bcdefghij\nab"),
    ]);
}

// MARK: 括弧の内側（`i{` `i(`）

/// 閉じ括弧の前が字下げだけで、開き括弧の後ろに文字があるとき: Visual は閉じ括弧の行の前の改行まで選ぶ。
/// オペレータは改行を残す
#[test]
fn inner_block_with_text_after_the_opening_bracket() {
    check(&[
        (" {い|い\n b\n  }", "vi{d", " {|  }"),
        (" {い|い\n b\n}", "vi{d", " {|}"),
        (" {い|い\n b\n\n  }", "vi{d", " {|  }"),
        (" (い|い\n b\n  )", "vi(d", " (|  )"),
        (" (い|い\n b\n  )", "vibd", " (|  )"),
        (" {い|い\n b\n  }", "vi{<Esc>x", " {いい\n| \n  }"),
        (" {い|い\n b\n  }", "di{", " |{\n  }"),
        (" {い|い\n b\n  }", "ci{X<Esc>", " {|X\n  }"),
        (" {い|い\n b\n  }", "gUi{", " {|いい\n B\n  }"),
        ("f{a\n\n|}", "vi{d", "f{|}"),
        ("f{a\n\n|}", "di{", "f|{\n}"),
    ]);
}

/// 中身が行全体のとき、`di{` のあとのカーソルは残った行の最初の空白でない文字（保っていた列ではない）
#[test]
fn deleting_a_whole_line_inner_block_lands_on_the_first_non_blank() {
    check(&[
        ("-|い{\n. \n  }  ab", "di{", "-い{\n  |}  ab"),
        ("-い{\n|. \n  }  ab", "di{", "-い{\n  |}  ab"),
        ("{\n  a|b\n  cd\n  }", "di{", "{\n  |}"),
        ("x{\n  a|b\n  cd\n}", "di{", "x{\n|}"),
        ("  f{\n    a|b\n    cd\n  }", "di{", "  f{\n  |}"),
        ("  f{\n    a|b\n    cd\n  }", "di{.", "  f{\n|  }"),
        ("  f{\n    a|b\n    cd\n  }", "vi{d", "  f{\n|  }"),
        ("  f{\n   a\n  |}", "ci{X<Esc>", "  f{\n   |X\n  }"),
        ("  f{\n   a\n  |}", ">i{", "  f{\n  |     a\n  }"),
        ("  f{\n   a\n  |}", "yi{P", "  f{\n   |a\n   a\n  }"),
    ]);
}

/// 閉じ括弧の前の空白だけの行は中身に入れない（空の行は入れる）
#[test]
fn inner_block_leaves_blank_lines_before_the_closing_bracket() {
    check(&[
        (" {い|い\n b\n   \n  }", "vi{d", " {|   \n  }"),
        ("{\n a|a\n   \n  }", "vi{d", "{\n|   \n  }"),
        ("{\n a|a\n   \n  }", "di{", "{\n  | \n  }"),
        ("f{\n a\n\n  \n|}", "vi{d", "f{\n|  \n}"),
        ("f{\n a\n\n  \n|}", "di{", "f{\n | \n}"),
        ("f{\n a\n\n  \n|}", "ci{X<Esc>", "f{\n |X\n  \n}"),
        ("f{\n a\n  \n\n|}", "vi{d", "f{\n|}"),
        ("f{\n a\n\n|}", "di{", "f{\n|}"),
        // 中身が空白だけの行だけなら、何も消さない（カーソルは中身の始まりへ）
        ("{\n | \n}", "di{", "{\n|  \n}"),
        ("{\n | \n}", "ci{X<Esc>", "{\n|X  \n}"),
        // Visual は開き括弧の行の改行から選ぶ
        ("{\n | \n}", "vi{d", "{| \n}"),
        ("{\n | }", "vi{d", "{| }"),
    ]);
}

/// 中身のない組（`{}`）と、選択がもう中身を覆っていて外側の組もないときの Visual は、選択を変えない
#[test]
fn inner_block_in_visual_keeps_a_selection_that_already_covers_it() {
    check(&[
        ("f{|}x", "vi{d", "f{|x"),
        ("|f{}x", "vi{d", "|{}x"),
        ("f{a|b}", "vhi{d", "f{|}"),
        ("f{ab|}", "vi{d", "f{|}"),
        ("f({a|b})", "vi{i(d", "f(|)"),
        ("|f{ab}x", "vi{d", "f{|}x"),
        // 外側の組があっても、中身のない組は広げない
        ("((|))", "vi(d", "((|)"),
        ("(f|())", "vi(d", "(f|))"),
        ("|{\n}", "vi{d", "|\n}"),
    ]);
}

// MARK: Visual で重ねるテキストオブジェクト

/// 選択が 1 文字より広い Visual で `iw` `aw` を重ねると、動く側の端を単語か空白のかたまり 1 つ分広げる
/// （行をまたぐ。端が前なら前へ）。行単位の選択は文字単位になり、矩形の選択は矩形のまま
#[test]
fn words_in_visual_grow_the_selection() {
    check(&[
        ("a|a bb cc dd", "viwiwd", "|bb cc dd"),
        ("a|a bb cc dd", "viwiwiwd", "| cc dd"),
        ("a|a bb cc dd", "viwiwiwiwd", "|cc dd"),
        ("a|a bb cc dd", "vawawd", "|cc dd"),
        ("a|a bb cc dd", "vawawawd", "|dd"),
        ("aa bb c|c dd", "viwoiwd", "aa bb| dd"),
        ("aa bb c|c dd", "viwoiwiwd", "aa | dd"),
        ("aa bb c|c dd", "vawoawd", "aa |dd"),
        ("aa bb c|c dd", "vhiwd", "aa bb| dd"),
        ("aa bb c|c dd", "vhawd", "aa | dd"),
        ("aa b|b cc", "vliwd", "aa |b"),
        ("aa b|b cc", "vlawd", "aa |b"),
        ("aa b|b cc dd", "vlliwd", "aa b| dd"),
        ("a.b|b.c d", "viWiWd", "|d"),
        ("a.b|b.c d", "vaWaWd", "|"),
        ("a.b|b.c d", "viwiwd", "a.|c d"),
        ("  a|a bb", "vawawd", " | "),
        ("aa  bb|", "viwiwd", "aa | "),
        // 行をまたぐ
        ("a|a bb\ncc dd", "viwiwiwd", "|\ncc dd"),
        ("a|a bb\ncc dd", "vawawd", "|\ncc dd"),
        ("a|a bb\ncc dd", "viwiwiwiwd", "| dd"),
        ("aa b|b\ncc dd", "vawawd", "aa|dd"),
        // 行単位は文字単位に、矩形は矩形のまま
        ("aa b|b cc\ndd", "Vjiwd", "|"),
        ("aa b|b cc", "<C-v>liwd", "aa |b"),
        ("aa b|b\ncc dd", "<C-v>iwjd", "aa| \ncc "),
        ("aa b|b\ncc dd", "<C-v>liwjd", "|a\nc"),
    ]);
}

/// 選択が 1 文字より広い Visual で `i(` `a(` などを重ねると、選択の前の端より前で閉じていない括弧の組を選ぶ。
/// `i(` で中身が今の選択より広くなければ、外側の組の中身にする
#[test]
fn brackets_in_visual_grow_the_selection() {
    check(&[
        ("f(a, (b|b), c)", "vi(i(d", "f(|)"),
        ("f(a, (b|b), c)", "vi(i(i(d", "f(|)"),
        ("f(a, (b|b), c)", "va(a(d", "|f"),
        ("f(a, (b|b), c)", "va(a(a(d", "f(a, |, c)"),
        ("f(a, (b|b), c)", "vi(a(d", "f(a, |, c)"),
        ("f(a, (b|b), c)", "va(i(d", "f(|)"),
        ("f(a, (b|b), c)", "vlli(d", "f(a, (|), c)"),
        ("f(a, (b|b), c)", "vhhi(d", "f(|)"),
        ("f(a, (b|b), c)", "vi(oi(d", "f(|)"),
        ("f(a, (b|b), c)", "va(oa(d", "|f"),
        ("((|a))", "vi(i(d", "((|))"),
        ("((|a))", "va(a(d", "|"),
        ("x (a b|b c) y", "vhhhi(d", "x (|) y"),
        ("{\n  {\n    a|b\n  }\n}", "vi{i{d", "{\n|}"),
        ("{\n  {\n    a|b\n  }\n}", "va{a{d", "|"),
        ("f([a|a])", "vi[i(d", "f(|)"),
        ("f([a|a])", "va[a(d", "|f"),
        // 前で閉じていない組がなければ、同じ行の後ろの組
        ("x (a|b) ()", "vllli(d", "x (|) ()"),
        ("a|b ()", "vli(d", "a|()"),
    ]);
}

/// 選択が 1 文字より広い Visual で `i"` `a"` などを重ねると、`i"` は選択がちょうど引用符の中身なら引用符も含め、
/// `a"` は次の文字列まで広げる。動く側の端が引用符の上なら次の文字列（前へ選んでいれば前の文字列）を選ぶ。
/// 選択が 1 行の中になければ何もしない。行単位の選択は文字単位になり、矩形の選択は矩形のまま
#[test]
fn quotes_in_visual_grow_the_selection() {
    check(&[
        (r#"x "|ab" "cd" y"#, r#"vi"i"d"#, r#"x | "cd" y"#),
        (r#"x "|ab" "cd" y"#, r#"vi"i"i"d"#, r#"x |" y"#),
        (r#"x "|ab" "cd" y"#, r#"va"a"d"#, "x |y"),
        (r#"x "|ab" "cd" y"#, r#"vi"a"d"#, r#"x |"cd" y"#),
        (r#"x "|ab" "cd" y"#, r#"vi"oi"d"#, r#"x | "cd" y"#),
        (r#"x "|ab" "cd" y"#, r#"vi"2i"d"#, r#"x | "cd" y"#),
        // 引用符の上なら次の文字列
        (r#"x "|ab" "cd" y"#, r#"vf"i"d"#, r#"x "|" y"#),
        (r#"x "ab" "c|d" y"#, r#"vF"a"d"#, r#"x |" y"#),
        // 文字列の間から後ろへ選んでいれば、後ろの最初の引用符を含む組
        (r#"x "ab"| "cd" y"#, r#"vli"d"#, r#"x "ab"|" y"#),
        // 複数バイトの文字で終わる中身も、中身と見る
        (r#"x "|あい" y"#, r#"vi"i"d"#, "x | y"),
        // 行をまたぐ選択は広げない
        ("x \"|ab\"\ny", r#"vji"d"#, r#"x |""#),
        // 行単位は文字単位に、矩形は矩形のまま
        (r#"x "|ab" "cd" y"#, r#"Vli"d"#, r#"x | "cd" y"#),
        (r#"x "|ab" "cd" y"#, r#"<C-v>i"i"d"#, r#"x | "cd" y"#),
    ]);
}

/// オペレータのあとの `v` で形を決めた `i"` `a"` は、範囲の後ろの文字まで含める（回数のない `dvi"` は閉じる
/// 引用符まで消す）。行の終わりで終わる範囲は、最後の文字を含めない
#[test]
fn forced_quote_objects_take_the_character_after_the_range() {
    check(&[
        ("(|b c) 's'", "dvi'", "(b c) |'"),
        ("x '|sa' y", "dvi'", "x '| y"),
        ("x '|sa' y", "dva'", "x| "),
        ("x '|sa'", "dva'", "x|'"),
    ]);
}

/// Visual の `ip` `ap`: 選択が複数の行にわたるか、行単位の選択の行から段落が始まるなら、動く側の端を段落か
/// 空白の行のかたまり 1 つ分広げる（種類はそのまま）。そうでなければ段落を行単位で選ぶ
#[test]
fn paragraphs_in_visual_grow_the_selection() {
    check(&[
        ("a\n\nb|\n\nc", "vipipd", "a\n\n|c"),
        ("|a\n\nb\n\nc", "vipipd", "|b\n\nc"),
        ("|a\n\nb\n\nc", "vapapd", "|c"),
        ("a\n\n|b\n\nc", "vipipipd", "a\n|"),
        ("a\n\n|b\n\nc", "vipoipd", "a\n\n|c"),
        ("a\nb|\n\nc", "Vjipd", "|a"),
        ("|a\nb\n\nc\n\nd", "vjipd", "|c\n\nd"),
        ("|a\nb\n\nc\n\nd", "vjapd", "|\n\nd"),
        ("|a\n\nb", "Vipd", "|b"),
        ("|a\nb\n\nc", "Vipd", "|\nc"),
        ("a\n|\nb\n\nc", "Vipipd", "a\n|c"),
        ("a\n|\nb\n\nc", "vipipd", "a\n|\nc"),
        ("|a\nb\n\nc\n\nd", "Vipipd", "|c\n\nd"),
        ("|a\nb\n\nc\n\nd", "Vapapd", "|d"),
        ("a\n\nb\n\n|c", "vipoipipd", "a\n\nb\n|"),
        ("a\n\nb\n\n|c", "vapoapd", "|a"),
    ]);
}

/// Visual の `it` `at`: 選択が 1 文字より広ければ、選択を囲むタグの組を選び、`it` で中身が今の選択と同じなら
/// タグごと選ぶ。選択が 1 文字でも、中身がカーソルの 1 文字だけならタグごと、中身がなければ閉じタグの頭の
/// 1 文字を選ぶ
#[test]
fn tags_in_visual_grow_the_selection() {
    check(&[
        ("<a><b>x|y</b></a>", "vititd", "<a>|</a>"),
        ("<a><b>x|y</b></a>", "vitititd", "|"),
        ("<a><b>x|y</b></a>", "vatatd", "|"),
        ("<a> <b>x|y</b> </a>", "vatatd", "|"),
        ("<a> <b>x|y</b> </a>", "vititd", "<a> | </a>"),
        ("<a> <b>x|y</b> </a>", "vitititd", "<a>|</a>"),
        ("<a><b>x|y</b></a>", "vllllitd", "<a>|</a>"),
        ("<a><b>x|y</b></a>", "vhhhhitd", "<a>|</a>"),
        ("<a>\n  <b>x|y</b>\n</a>", "vititd", "<a>\n | \n</a>"),
        ("<a>\n  <b>x|y</b>\n</a>", "vitititd", "<a>|</a>"),
        // 選択が 1 文字
        ("<a><b>|x</b></a>", "vitd", "<a>|</a>"),
        ("<b>|</b>", "vitd", "|"),
        ("<b><|/b>", "vitd", "<b>|/b>"),
        ("|<b></b>", "vitd", "<b>|/b>"),
        ("<b>x<|/b>", "vitd", "<b>|</b>"),
        ("<a><b>|</b>x</a>", "vitd", "<a>|x</a>"),
    ]);
}
