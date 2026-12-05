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

/// 中身のない組（`{}`）と、選択がもう中身を覆っているときの Visual は、選択を変えない
#[test]
fn inner_block_in_visual_keeps_a_selection_that_already_covers_it() {
    check(&[
        ("f{|}x", "vi{d", "f{|x"),
        ("|f{}x", "vi{d", "|{}x"),
        ("f{a|b}", "vhi{d", "f{|}"),
        ("f{ab|}", "vi{d", "f{|}"),
        ("f({a|b})", "vi{i(d", "f(|)"),
        ("|f{ab}x", "vi{d", "f{|}x"),
    ]);
}
