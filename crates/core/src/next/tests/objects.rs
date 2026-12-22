//! テキストオブジェクト（`iw` `aw` `i(` `a"` `it` `ip` `il` `al`）。期待値は Neovim（`nvim --clean --headless`）で
//! 確かめた。`c` は消して打つモードに入る

use crate::mode::ModeKind;
use crate::next::harness::Harness;
use crate::next::machine::Taken;

/// 1 ケースから 1 つの `#[test]` を作る: 前のテキストでキーを押すと、あとのテキスト（カーソルは `|`）になり、
/// 名前のないレジスタが `register` になる（見つからなければテキストもレジスタも変わらない）
macro_rules! like_neovim {
    ($(
        $(#[$attribute:meta])*
        $name:ident: $before:literal, $keys:literal => $after:literal, $register:expr;
    )*) => {
        $(
            $(#[$attribute])*
            #[test]
            fn $name() {
                let mut vim = Harness::new($before);
                vim.keys($keys);
                assert_eq!(vim.marked(), $after, "{:?} on {:?}", $keys, $before);
                let register = vim.register('"');
                assert_eq!(register.as_deref(), $register, "{:?} on {:?}", $keys, $before);
            }
        )*
    };
}

// 単語

like_neovim! {
    diw_deletes_the_word: "foo b|ar baz", "diw" => "foo | baz", Some("bar");
    /// `aw` は後ろの空白も含める
    daw_takes_the_trailing_blanks: "foo b|ar baz", "daw" => "foo |baz", Some("bar ");
    /// 後ろに空白がなければ前の空白を含める
    daw_at_the_line_end_takes_the_leading_blanks: "foo b|ar", "daw" => "fo|o", Some(" bar");
    /// ただし字下げは含めない
    daw_keeps_the_indent: "  f|oo", "daw" => " | ", Some("foo");
    /// 空白の上の `aw` は、その空白と後ろの単語
    daw_on_blanks_takes_the_next_word_too:
        "foo |  bar baz", "daw" => "foo| baz", Some("   bar");
    /// `y` はカーソルを範囲の頭へ動かす
    yiw_moves_to_the_start_of_the_word: "a.b|cd.e", "yiw" => "a.|bcd.e", Some("bcd");
    i_upper_w_includes_symbols: "x a.b|-c y", "diW" => "x | y", Some("a.b-c");
    /// 回数は、単語と空白のかたまりを 1 つずつ数える
    counted_inner_word_counts_blanks_too: "|foo bar baz", "d3iw" => "| baz", Some("foo bar");
    counted_around_word: "|a b c d", "d2aw" => "|c d", Some("a b ");
    /// 回数を付けた `aw` も、行の最後の単語まで選んで後ろに空白がなければ、前の空白を含める
    counted_around_word_to_the_line_end_takes_the_leading_blanks:
        "-7 |foo bar\nzz", "2daw" => "-|7\nzz", Some(" foo bar");
    counted_around_word_to_the_line_end_keeps_the_indent:
        "  |foo bar", "2daW" => " | ", Some("foo bar");
    /// 最初の単語の後ろに空白がなくても、続けた終わりが空白なら前の空白は含めない
    counted_around_word_ending_on_a_blank_leaves_the_leading_blanks:
        "a fo|o.bar 's'", "d3aw" => "a |'s'", Some("foo.bar ");
}

#[test]
fn ciw_deletes_the_word_and_starts_typing() {
    let mut vim = Harness::new("say he|llo!");
    vim.keys("ciw");
    assert_eq!(vim.marked(), "say |!");
    assert_eq!(vim.register('"').as_deref(), Some("hello"));
    assert_eq!(vim.mode(), ModeKind::Insert);
}

/// 単語の回数は行をまたがない。行の終わりで足りなければ失敗し、カーソルも動かさない（Neovim は次の行へ続け、
/// テキストの終わりで足りなければ止まった所へカーソルを動かして失敗する）
#[test]
fn counted_words_do_not_cross_lines() {
    let mut vim = Harness::new("foo |bar\nbaz qux");
    vim.keys("d3iw");
    assert_eq!(vim.marked(), "foo |bar\nbaz qux");
    assert_eq!(vim.last, Taken::Failed);
    let mut vim = Harness::new("foo |bar baz");
    vim.keys("d5iw");
    assert_eq!(vim.marked(), "foo |bar baz");
    assert_eq!(vim.last, Taken::Failed);
}

// 引用符

like_neovim! {
    /// エスケープされた引用符は飛ばす
    inner_quote_skips_escaped_quotes:
        r#"x = "a\"b|c" + y"#, r#"di""# => r#"x = "|" + y"#, Some(r#"a\"bc"#);
    /// カーソルが組の外なら後ろの組。`a"` は後ろの空白も含める
    around_quote_after_the_cursor: r#"|say "hi" now"#, r#"da""# => "say |now", Some(r#""hi" "#);
    /// 後ろに空白がなければ前の空白を含める
    around_quote_at_the_line_end_takes_the_leading_blanks:
        r#"  foo "|x""#, r#"da""# => "  fo|o", Some(r#" "x""#);
    /// 回数を付けた `i"` は引用符も含める
    counted_inner_quote_takes_the_quotes:
        r#"x = "a|b" + y"#, r#"d2i""# => "x = | + y", Some(r#""ab""#);
    /// 中身が空なら何も消さずに成功する（カーソルは閉じる引用符へ）
    inner_quote_of_empty_quotes: r#"x |"" y"#, r#"di""# => r#"x "|" y"#, None;
}

#[test]
fn ci_quote_deletes_the_inside() {
    let mut vim = Harness::new(r#"f("a|bc", 'd')"#);
    vim.keys(r#"ci""#);
    assert_eq!(vim.marked(), r#"f("|", 'd')"#);
    assert_eq!(vim.register('"').as_deref(), Some("abc"));
    assert_eq!(vim.mode(), ModeKind::Insert);
}

// 括弧

like_neovim! {
    inner_bracket_takes_the_innermost_pair:
        "f(a, (b|), c)", "di(" => "f(a, (|), c)", Some("b");
    /// 開き括弧の上でも使える
    around_bracket_on_the_open_bracket: "f(a, |(b), c)", "da)" => "f(a, |, c)", Some("(b)");
    yank_inner_square_bracket: "x[1, 2|]", "yi]" => "x[|1, 2]", Some("1, 2");
    /// 組は入れ子を数えて探す（カーソルの前にも後ろにも、別の組があってよい）
    inner_bracket_skips_a_nested_pair_before_the_cursor:
        "f(a, (b), |c)", "di(" => "f(|)", Some("a, (b), c");
    inner_bracket_skips_a_nested_pair_after_the_cursor:
        "f(|a, (b), c)", "di(" => "f(|)", Some("a, (b), c");
    /// 回数を付けると外側の組
    counted_inner_bracket_takes_the_outer_pair:
        "f(a, (b|), c)", "d2i(" => "f(|)", Some("a, (b), c");
    /// 中身が空なら何も消さずに成功する（カーソルは閉じ括弧へ）
    inner_bracket_of_empty_brackets: "f|() y", "di(" => "f(|) y", None;
}

// 囲む組がなければ同じ行の後ろの組を選ぶが、手前の閉じ括弧と組になる開き括弧は飛ばす。手前の開き括弧が
// 閉じていないなら、後ろは探さない

like_neovim! {
    later_pair_after_a_stray_closing_bracket_is_skipped:
        "|a)b(c)", "da(" => "|a)b(c)", None;
    later_pair_after_a_stray_closing_bracket_takes_the_inner_one:
        "|x)y((z))", "da(" => "x)y(|)", Some("(z)");
    later_pairs_after_two_stray_closing_brackets_are_skipped:
        "|a)b)c((d))", "da(" => "|a)b)c((d))", None;
    later_pair_from_a_closing_bracket: "a|)b(c)", "da(" => "a)|b", Some("(c)");
    later_pair_after_a_closing_bracket_under_the_cursor: "|)(a)", "da(" => "|)", Some("(a)");
    later_pair_before_a_stray_closing_bracket:
        "|a(b)c)d(e)", "da(" => "a|c)d(e)", Some("(b)");
    unclosed_open_bracket_before_the_cursor_stops_the_search:
        "(x |a (b)", "da(" => "(x |a (b)", None;
    later_angle_pair_after_a_stray_closing_angle_is_skipped:
        "|-i>t</i>", "da<" => "|-i>t</i>", None;
}

// 行をまたぐ括弧

like_neovim! {
    /// 閉じ括弧の前に文字があれば、その行の中身も含める（閉じ括弧の行を残すのは、閉じ括弧が行頭にあるときだけ）
    inner_braces_take_the_text_before_a_closing_brace:
        "if x {\n    a|\n    b }", "di{" => "if x {\n|}", Some("    a\n    b ");
    /// 中身が閉じ括弧の前の字下げだけ（間に行がない）なら、中身は空で何も消さない
    inner_braces_of_an_indented_empty_block: "if x {|\n    }", "di{" => "if x {\n|    }", None;
    inner_braces_of_an_empty_block: "if x {|\n}", "di{" => "if x {\n|}", None;
    around_braces_over_lines: "if x {\n    a|\n}", "da{" => "if x| ", Some("{\n    a\n}");
}

/// 括弧の行を残して中身の行を消す（`cc` と同じく、最初の行の字下げを残す。Neovim も打つモードの間は残す）
#[test]
fn ci_braces_over_lines_keeps_the_brace_lines() {
    let mut vim = Harness::new("if x {\n    a|\n    b\n}");
    vim.keys("ci{");
    assert_eq!(vim.text(), "if x {\n    \n}");
    assert_eq!(vim.register('"').as_deref(), Some("    a\n    b\n"));
}

/// 囲む組がなければ失敗し、オペレータも待たない（次のキーはふつうに働く）
#[test]
fn inner_bracket_without_a_pair_fails() {
    let mut vim = Harness::new("a|bc");
    vim.keys("di(");
    assert_eq!(vim.marked(), "a|bc");
    assert_eq!(vim.last, Taken::Failed);
    vim.keys("x");
    assert_eq!(vim.marked(), "a|c");
}

// タグ

like_neovim! {
    inner_tag: "<a><b>x|y</b></a>", "dit" => "<a><b>|</b></a>", Some("xy");
    /// 回数を付けると外側のタグ
    counted_inner_tag_takes_the_outer_tag:
        "<a><b>x|y</b></a>", "d2it" => "<a>|</a>", Some("<b>xy</b>");
}

#[test]
fn inner_tag_without_a_tag_fails() {
    let mut vim = Harness::new("a|b");
    vim.keys("dit");
    assert_eq!(vim.marked(), "a|b");
    assert_eq!(vim.last, Taken::Failed);
}

// 段落

like_neovim! {
    inner_paragraph: "|a\nb\n\nc", "dip" => "|\nc", Some("a\nb\n");
    /// `ap` は後ろの空白の行も含める
    around_paragraph_takes_the_blank_lines_after: "a\n|b\n\nc", "dap" => "|c", Some("a\nb\n\n");
    /// 後ろに空白の行がなければ前の空白の行を含める
    around_last_paragraph_takes_the_blank_lines_before:
        "a\n\n|b\nc", "dap" => "|a", Some("\nb\nc\n");
    /// 空白の行の上の `ap` は、空白の行と後ろの段落
    around_paragraph_on_a_blank_line_takes_the_next_paragraph:
        "a\n|\nb", "dap" => "|a", Some("\nb\n");
    /// 回数は、段落と空白の行のかたまりを 1 つずつ数える
    counted_inner_paragraph_counts_blank_lines_too:
        "|a\nb\n\nc\n\nd", "d2ip" => "|c\n\nd", Some("a\nb\n\n");
    counted_around_paragraph: "|a\nb\n\nc\n\nd", "d2ap" => "|d", Some("a\nb\n\nc\n\n");
    /// 回数を付けても、最後の段落の後ろに空白の行がなければ前の空白の行を含める
    counted_around_last_paragraph_takes_the_blank_lines_before:
        "x\n\n|a\n\nb\n", "d2ap" => "|x\n", Some("\na\n\nb\n");
}

/// 空白の行からの `2ap` は、空白の行と段落の次に、もう 1 つ段落が要る（なければ失敗。Neovim と同じ）
#[test]
fn counted_around_paragraph_from_blank_lines_needs_another_paragraph() {
    let mut vim = Harness::new("|\na\n \n");
    vim.keys("d2ap");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.marked(), "|\na\n \n");
}

// 行（`il` は前後の空白を除いた行の中身、`al` はテキスト全体の行）

like_neovim! {
    inner_line_leaves_the_blanks_around:
        "a\n  f|oo bar  \nc", "dil" => "a\n  |  \nc", Some("foo bar");
    /// 行は回数を使わない
    counted_inner_line_is_one_line:
        "a\n  f|oo bar  \nc", "d3il" => "a\n  |  \nc", Some("foo bar");
    around_line_deletes_every_line:
        "a\n  f|oo bar  \nc", "dal" => "|", Some("a\n  foo bar  \nc\n");
    /// `yal` はカーソルを動かさない
    yank_around_line_keeps_the_cursor:
        "a\n  f|oo bar  \nc", "yal" => "a\n  f|oo bar  \nc", Some("a\n  foo bar  \nc\n");
}

#[test]
fn inner_line_on_a_blank_line_fails() {
    let mut vim = Harness::new("a\n |  \nc");
    vim.keys("dil");
    assert_eq!(vim.marked(), "a\n |  \nc");
    assert_eq!(vim.last, Taken::Failed);
}

// オペレータのあとの `v` `Ctrl-V`: 範囲を最後の文字までの包含にしてから、`v` が排他的に入れ替える

like_neovim! {
    /// `dvi(` は最後の文字を残す
    v_after_d_keeps_the_last_character_of_inner_bracket:
        "f(a|bc)", "dvi(" => "f(|c)", Some("ab");
    v_after_d_keeps_the_last_character_of_around_bracket:
        "f(a|bc)", "dva(" => "f|)", Some("(abc");
    v_after_d_keeps_the_last_character_of_inner_word:
        "foo b|ar baz", "dviw" => "foo |r baz", Some("ba");
    v_after_d_keeps_the_last_character_of_inner_line:
        "a\n  f|oo bar  \nc", "dvil" => "a\n  |r  \nc", Some("foo ba");
    /// 引用符は排他的のまま渡すので、`dvi"` は閉じる引用符まで消す
    v_after_d_takes_the_closing_quote: r#"x "a|bc" y"#, r#"dvi""# => r#"x "| y"#, Some(r#"abc""#);
    /// 中身が空なら排他的のまま渡すので、`v` で閉じ括弧を消す
    v_after_d_on_empty_brackets_takes_the_closing_bracket: "f|()", "dvi(" => "f|(", Some(")");
    /// 中身が行頭で終わる（閉じ括弧の前が字下げだけ）なら排他的のまま渡すので、`v` で閉じ括弧まで消す
    v_after_d_on_braces_ending_at_a_line_start_takes_the_closing_brace:
        "if x {\n    a|\n}\nz", "dvi{" => "if x {\n|\nz", Some("    a\n}");
    /// `Ctrl-V` は最後の文字までの矩形
    ctrl_v_after_d_takes_the_whole_inner_bracket: "f(a|bc)", "d<C-v>i(" => "f(|)", Some("abc");
}

// Visual で選択が 1 文字のとき: テキストオブジェクトの範囲を選び直す

#[test]
fn visual_inner_word_selects_the_word() {
    let mut vim = Harness::new("foo b|ar baz");
    vim.keys("viw");
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selected_text(), "bar");
    assert_eq!(vim.marked(), "foo ba|r baz");
}

#[test]
fn visual_inner_bracket_then_delete() {
    let mut vim = Harness::new("call(x|y)");
    vim.keys("vi(d");
    assert_eq!(vim.marked(), "call(|)");
}

/// 行単位の Visual で選び直すと文字単位になる
#[test]
fn linewise_visual_around_bracket_becomes_characterwise() {
    let mut vim = Harness::new("a (b|) c");
    vim.keys("Va(");
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selected_text(), "(b)");
}

/// 矩形の Visual の単語・引用符は矩形のまま
#[test]
fn blockwise_visual_inner_word_stays_blockwise() {
    let mut vim = Harness::new("foo b|ar baz");
    vim.keys("<C-v>iw");
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    assert_eq!(vim.selected_text(), "bar");
}

#[test]
fn blockwise_visual_inner_quote_stays_blockwise() {
    let mut vim = Harness::new(r#"x "a|bc" y"#);
    vim.keys(r#"<C-v>i""#);
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    assert_eq!(vim.selected_text(), "abc");
}

/// 矩形の Visual でも、括弧は文字単位
#[test]
fn blockwise_visual_inner_bracket_becomes_characterwise() {
    let mut vim = Harness::new("f(a|bc)");
    vim.keys("<C-v>i(");
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selected_text(), "abc");
}

/// 段落は行単位
#[test]
fn blockwise_visual_inner_paragraph_becomes_linewise() {
    let mut vim = Harness::new("|a\nb\n\nc");
    vim.keys("<C-v>ip");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    assert_eq!(vim.selected_text(), "a\nb\n");
}

/// `il` は文字単位
#[test]
fn visual_inner_line_is_characterwise() {
    let mut vim = Harness::new("a\n  f|oo bar  \nc");
    vim.keys("vil");
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selected_text(), "foo bar");
}

/// `al` は行単位
#[test]
fn visual_around_line_selects_every_line() {
    let mut vim = Harness::new("a\n  f|oo bar  \nc");
    vim.keys("val");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    assert_eq!(vim.selected_text(), "a\n  foo bar  \nc");
}

/// `al` の動かない側の端は、テキストの頭（Neovim で確かめた）
#[test]
fn visual_around_line_anchors_at_the_start_of_the_text() {
    let mut vim = Harness::new("  ab |cd  \nxy");
    vim.keys("Valo");
    assert_eq!(vim.marked(), "|  ab cd  \nxy");
}

/// タグのテキストオブジェクトは、見つからなくても、探す前の位置をジャンプリストに足す（Neovim は探す前に覚える）
#[test]
fn a_tag_object_that_is_not_found_still_adds_to_the_jump_list() {
    for keys in ["yatj<C-o>", "vat<Esc>j<C-o>"] {
        let mut vim = Harness::new("q\n|x\ny\n");
        vim.keys(keys);
        assert_eq!(vim.marked(), "q\n|x\ny\n", "{keys}");
    }
}

/// 空の行の `iw` はその行の改行を選ぶ
#[test]
fn visual_inner_word_on_an_empty_line_selects_the_line_break() {
    let mut vim = Harness::new("a\n|\nb");
    vim.keys("viw");
    assert_eq!(vim.selected_text(), "\n");
    vim.keys("d");
    assert_eq!(vim.marked(), "a\n|b");
}

/// 閉じ括弧の前が字下げだけなら、最後の行の改行まで選ぶ
#[test]
fn visual_inner_braces_select_to_the_line_break() {
    let mut vim = Harness::new("if x {\n    a|\n}");
    vim.keys("vi{");
    assert_eq!(vim.selected_text(), "    a\n");
    vim.keys("d");
    assert_eq!(vim.text(), "if x {\n}");
}

/// `it` で中身がカーソルの 1 文字だけならタグごと選ぶ
#[test]
fn visual_inner_tag_of_one_character_selects_the_tag() {
    let mut vim = Harness::new("<b>|x</b>");
    vim.keys("vit");
    assert_eq!(vim.selected_text(), "<b>x</b>");
    let mut vim = Harness::new("<b>|xy</b>");
    vim.keys("vit");
    assert_eq!(vim.selected_text(), "xy");
}

// Visual で選択が 1 文字より広いとき: 広げる

/// 単語は動く側の端を回数分先へ（空白も 1 つと数える）
#[test]
fn visual_inner_word_extends_the_selection() {
    let mut vim = Harness::new("|foo bar baz");
    vim.keys("viwiw");
    assert_eq!(vim.selected_text(), "foo ");
    vim.keys("iw");
    assert_eq!(vim.selected_text(), "foo bar");
    let mut vim = Harness::new("|foo bar baz");
    vim.keys("viw2iw");
    assert_eq!(vim.selected_text(), "foo bar");
}

#[test]
fn visual_around_word_extends_the_selection() {
    let mut vim = Harness::new("|foo bar baz");
    vim.keys("vawaw");
    assert_eq!(vim.selected_text(), "foo bar ");
}

/// 行の終わりより先へは広げられず、失敗する（選択は変えない）
#[test]
fn visual_inner_word_at_the_line_end_fails() {
    let mut vim = Harness::new("foo b|ar");
    vim.keys("viwiw");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.selected_text(), "bar");
}

#[test]
fn visual_inner_paragraph_extends_the_selection() {
    let mut vim = Harness::new("|a\nb\n\nc\n\nd");
    vim.keys("vipip");
    assert_eq!(vim.selected_text(), "a\nb\n\n");
    vim.keys("ip");
    assert_eq!(vim.selected_text(), "a\nb\n\nc\n");
}

/// 行単位の 1 行の選択で、その行が段落（か空の行のかたまり）の最初の行なら、`ip` はもう選んだとみて次へ広げる:
/// 1 行の段落の `Vip` は後ろの空の行まで、1 行の空の行の `Vip` は次の段落まで選ぶ（Neovim と同じ）
#[test]
fn linewise_inner_paragraph_from_its_first_line_extends() {
    let mut vim = Harness::new("|a\n\n\nc\n");
    vim.keys("Vip");
    assert_eq!(vim.selected_text(), "a\n\n\n");
    vim.keys("ip");
    assert_eq!(vim.selected_text(), "a\n\n\nc\n");
    let mut vim = Harness::new("a\n|\nb\nc\n");
    vim.keys("Vip");
    assert_eq!(vim.selected_text(), "\nb\nc\n");
    let mut vim = Harness::new("|a\n\n\nc\n");
    vim.keys("vip");
    assert_eq!(vim.selected_text(), "a\n");
    // 最後の段落の `ap` は前の空の行から始まるので、広げずに選び直す
    let mut vim = Harness::new("\n\nab| c");
    vim.keys("Vap");
    assert_eq!(vim.selected_text(), "\n\nab c");
}

/// 選択を `ap` で広げると、隣のかたまり（段落か空白の行）と、その先の別の種類のかたまりを越える。後ろに段落の
/// ない空白の行も越え、上へ広げるときも同じ（Neovim で確かめた）
#[test]
fn visual_around_paragraph_extends_over_two_kinds_of_lines() {
    let mut vim = Harness::new("日|本語\n\n\n");
    vim.keys("Vapd");
    assert_eq!(vim.marked(), "|");
    let mut vim = Harness::new("a\n\nb\nc\n\n|d\n");
    vim.keys("Vkkapd");
    assert_eq!(vim.marked(), "|a\n");
    let mut vim = Harness::new("a\n\nb\nc\n|\nd\n");
    vim.keys("Vkapd");
    assert_eq!(vim.marked(), "a\n|d\n");
}

/// 選択を段落で広げられなくても、カーソルは行頭へ動く（Neovim と同じ）
#[test]
fn visual_paragraph_that_cannot_extend_moves_to_the_line_start() {
    let mut vim = Harness::new("x.|]\n");
    vim.keys("Vap");
    assert_eq!(vim.last, Taken::Failed);
    vim.keys("<Esc>");
    assert_eq!(vim.marked(), "|x.]\n");
}

/// 段落で広げる回数の途中でテキストの端に着いたら、そこまで広げて失敗する（Neovim と同じ）
#[test]
fn visual_counted_paragraph_extends_up_to_the_end_of_the_text() {
    let mut vim = Harness::new("|\n-7\nx\n");
    vim.keys("V2ip");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.selected_text(), "\n-7\nx\n");
    let mut vim = Harness::new("|a\nb\n\nc\n");
    vim.keys("vjip3ip");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.selected_text(), "a\nb\n\nc");
}

/// 引用符は、今の選択より広い組（`vi"i"` は引用符も含める）
#[test]
fn visual_inner_quote_twice_takes_the_quotes() {
    let mut vim = Harness::new(r#"x "a|b" y"#);
    vim.keys(r#"vi"i""#);
    assert_eq!(vim.selected_text(), r#""ab""#);
}

/// 空の引用符の `vi"` は、引用符の 2 つを選ぶ（カーソルは開く方。Neovim と同じ）
#[test]
fn visual_inner_quote_of_empty_quotes_takes_the_quotes() {
    let mut vim = Harness::new(r#"x "|" y"#);
    vim.keys(r#"vi""#);
    assert_eq!(vim.selected_text(), r#""""#);
    assert_eq!(vim.vim.cursor, 2);
}

/// 括弧は、今の選択より広い組の中身
#[test]
fn visual_inner_bracket_twice_takes_the_outer_pair() {
    let mut vim = Harness::new("f(a, (b|c), c)");
    vim.keys("vi(i(");
    assert_eq!(vim.selected_text(), "a, (bc), c");
}

/// タグの中身を選んでいれば、まずタグごと、次に 1 つ外のタグの中身
#[test]
fn visual_inner_tag_repeats_take_the_tag_and_then_the_outer_text() {
    let mut vim = Harness::new("<a>x<b>y|z</b></a>");
    vim.keys("vitit");
    assert_eq!(vim.selected_text(), "<b>yz</b>");
    vim.keys("it");
    assert_eq!(vim.selected_text(), "x<b>yz</b>");
}

/// 広い組がなければ失敗する（選択は変えない）
#[test]
fn visual_inner_bracket_without_an_outer_pair_fails() {
    let mut vim = Harness::new("(a|b)");
    vim.keys("vi(i(");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.selected_text(), "ab");
}

// 重ねる・選択を広げてから当てる（消した結果で確かめる）

like_neovim! {
    inner_bracket_from_a_selection_past_the_pair_takes_the_pair:
        "f(a, (b|b), c)", "vlli(d" => "f(a, (|), c)", Some("bb");
    inner_bracket_from_a_selection_on_the_closing_bracket:
        "f(a, (b|b), c)", "vli(d" => "f(a, (|), c)", Some("bb");
    inner_bracket_from_a_selection_starting_outside:
        "f(a, (b|b), c)", "vhhi(d" => "f(|)", Some("a, (bb), c");
    around_then_inner_bracket_without_an_outer_pair_fails:
        "x (a|bc) y", "va(i(d" => "x | y", Some("(abc)");
    around_word_going_back_takes_the_word_before:
        "aa bb c|c dd", "vawoawd" => "aa |dd", Some("bb cc ");
    around_word_going_back_from_the_word_start_takes_the_word_before:
        "aa bb c|c dd", "vhawd" => "aa | dd", Some("bb cc");
    around_word_going_back_inside_a_word_takes_the_blank_before:
        "aa bb cc|c dd", "vhawd" => "aa bb| dd", Some(" ccc");
    around_word_going_back_from_a_blank_takes_the_blank_before_the_word:
        "aa bb c|c dd", "vhhawd" => "aa| dd", Some(" bb cc");
    counted_around_word_going_back:
        "aa bb c|c dd", "vh2awd" => "| dd", Some("aa bb cc");
    inner_word_going_back:
        "aa bb c|c dd", "vhiwiwd" => "aa | dd", Some("bb cc");
    inner_quote_three_times_reaches_the_next_string:
        "x \"|ab\" \"cd\" y", "vi\"i\"i\"d" => "x |\" y", Some("\"ab\" \"cd");
    around_quote_twice_reaches_the_next_string:
        "x \"|ab\" \"cd\" y", "va\"a\"d" => "x |y", Some("\"ab\" \"cd\" ");
    around_then_inner_quote_leaves_the_last_quote:
        "x \"|ab\" \"cd\" y", "va\"i\"d" => "x |\" y", Some("\"ab\" \"cd");
    around_quote_after_the_inner_text:
        "x \"|ab\" \"cd\" y", "vi\"a\"d" => "x |\"cd\" y", Some("\"ab\" ");
    inner_quote_after_the_ends_are_swapped:
        "x \"|ab\" \"cd\" y", "vi\"oi\"d" => "x | \"cd\" y", Some("\"ab\"");
    counted_inner_quote_after_the_inner_text:
        "x \"|ab\" \"cd\" y", "vi\"2i\"d" => "x | \"cd\" y", Some("\"ab\"");
    inner_quote_from_a_selection_ending_on_the_quote:
        "x \"|ab\" \"cd\" y", "vf\"i\"d" => "x \"|\" y", Some("ab\" \"cd");
    around_quote_going_back:
        "x \"ab\" \"c|d\" y", "vF\"a\"d" => "x |\" y", Some("\"ab\" \"cd");
    inner_quote_between_strings_goes_to_the_next_quote:
        "x \"ab\"| \"cd\" y", "vli\"d" => "x \"ab\"|\" y", Some(" \"cd");
    inner_quote_from_before_the_string:
        "|x \"ab\" \"cd\" y", "vli\"d" => "x \"|\" \"cd\" y", Some("ab");
    inner_quote_of_wide_characters_twice_takes_the_quotes:
        "x \"|あい\" y", "vi\"i\"d" => "x | y", Some("\"あい\"");
    inner_quote_over_two_lines_fails:
        "x \"|ab\"\ny", "vji\"d" => "x |\"", Some("ab\"\ny");
    inner_quote_in_linewise_visual_becomes_charwise:
        "x \"|ab\" \"cd\" y", "Vli\"d" => "x | \"cd\" y", Some("\"ab\"");
    inner_tag_twice_takes_the_tag_itself:
        "<a><b>x|y</b></a>", "vititd" => "<a>|</a>", Some("<b>xy</b>");
    inner_tag_three_times_takes_the_outer_tag:
        "<a><b>x|y</b></a>", "vitititd" => "|", Some("<a><b>xy</b></a>");
    inner_tag_three_times_with_blanks_takes_the_outer_text:
        "<a> <b>x|y</b> </a>", "vitititd" => "<a>|</a>", Some(" <b>xy</b> ");
    inner_tag_twice_over_lines:
        "<a>\n  <b>x|y</b>\n</a>", "vititd" => "<a>\n | \n</a>", Some("<b>xy</b>");
    around_then_inner_tag:
        "<a><b>x|y</b></a>", "vatitd" => "|", Some("<a><b>xy</b></a>");
    around_tag_twice:
        "<a><b>x|y</b></a>", "vatatd" => "|", Some("<a><b>xy</b></a>");
    inner_tag_from_a_selection_past_the_text_takes_the_text:
        "<a><b>x|y</b></a>", "vlitd" => "<a><b>|</b></a>", Some("xy");
}

// 括弧・タグは、選ぶ前の位置を `''` とジャンプリストに覚える

#[test]
fn inner_bracket_remembers_the_place_before() {
    let mut vim = Harness::new("f(a,\n  b|c)");
    vim.keys("yi(");
    assert_eq!(vim.marked(), "f(|a,\n  bc)");
    vim.keys("``");
    assert_eq!(vim.marked(), "f(a,\n  b|c)");
    let mut vim = Harness::new("f(a,\n  b|c)");
    vim.keys("yi(''");
    assert_eq!(vim.marked(), "f(a,\n  |bc)");
}

#[test]
fn inner_bracket_adds_to_the_jump_list() {
    let mut vim = Harness::new("f(a,\n  b|c)");
    vim.keys("yi(<C-o>");
    assert_eq!(vim.marked(), "f(a,\n  b|c)");
}

#[test]
fn inner_tag_remembers_the_place_before() {
    let mut vim = Harness::new("<a>\n  x|y\n</a>");
    vim.keys("yit``");
    assert_eq!(vim.marked(), "<a>\n  x|y\n</a>");
}

/// Visual で選び直したときも覚えるが、広げるときは覚えない（戻る先は最初の `vi(` の前の位置）
#[test]
fn widening_does_not_remember_the_place() {
    let mut vim = Harness::new("(x (|ab) y)");
    vim.keys("vi(i(<Esc>");
    assert_eq!(vim.marked(), "(x (ab) |y)");
    vim.keys("``");
    assert_eq!(vim.marked(), "(x (|ab) y)");
}
