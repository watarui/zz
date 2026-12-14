//! ミューテーションテストで見逃していた所: オペレータのあとの打ち切り・行の端で失敗するモーション・`{N}%`・
//! 回数の多すぎる `}`・文字単位の Visual で改行の位置にいるとき。期待値はすべて Neovim
//! （`nvim --clean --headless`）で確かめた。
//!
//! `marked` の `|` はカーソル（Visual では選択の始まり）。

use super::Harness;
use crate::text::TextSource as _;
use crate::vim::effect::VimEffect;

/// `(テキスト, キー, 結果)` を順に確かめる
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}

/// Visual で動かす側（head）に `|` を入れたテキスト
fn head_marked(vim: &Harness) -> String {
    let mut text = vim.text().whole().to_string();
    let head = vim.vim.visual_head().expect("Visual モード");
    text.insert(head.min(text.len()), '|');
    text
}

// MARK: オペレータのあと

/// `dN` は前の一致まで、`dn` は次の一致まで
#[test]
fn an_operator_with_n_and_upper_n_goes_each_way() {
    check(&[
        ("a foo b |foo c foo", "/foo<CR>dN", "a foo b |foo"),
        ("a foo b |foo c foo", "/foo<CR>dn", "a |foo"),
    ]);
}

/// オペレータのあとの `q` `@` は打ちかけを捨てるだけ（記録も再生も始めない。次のキーはふつうに効く）
#[test]
fn q_and_at_after_an_operator_only_cancel_it() {
    check(&[("|ab\ncd", "dqjx", "ab\n|d"), ("|ab\ncd", "d@jx", "ab\n|d")]);
}

/// オペレータのあとの `Ctrl-A` `Ctrl-X` は数を変えず、打ちかけを捨てる
#[test]
fn increment_after_an_operator_only_cancels_it() {
    check(&[
        ("|5 a", "d<C-a>", "|5 a"),
        ("|5 a", "d<C-a>x", "| a"),
        ("|5 a", "d<C-x>x", "| a"),
    ]);
}

/// オペレータのあとの `gJ` `gi` は何もしない（つながない・入力を始めない）
#[test]
fn g_commands_after_an_operator_do_nothing() {
    check(&[("|a\nb", "dgJ", "|a\nb"), ("a|bcd", "dgix", "a|cd")]);
}

/// オペレータのあとのスクロール（`Ctrl-D` `Ctrl-E` など）は、スクロールを頼まない
#[test]
fn scrolling_after_an_operator_asks_for_nothing() {
    for ch in ['d', 'u', 'f', 'b', 'e', 'y'] {
        let mut vim = Harness::new("|a\nb\nc");
        vim.keys("d");
        vim.control(ch);
        assert_eq!(vim.marked(), "|a\nb\nc", "Ctrl-{ch}");
        assert!(
            !vim.others
                .iter()
                .any(|effect| matches!(effect, VimEffect::ScrollLines(_))),
            "Ctrl-{ch}: {:?}",
            vim.others
        );
    }
}

/// 見えている行が分からないとき、`Ctrl-E` は下へ、`Ctrl-Y` は上へ回数の行だけスクロールを頼む
#[test]
fn ctrl_e_and_ctrl_y_scroll_opposite_ways_without_a_viewport() {
    let scrolled = |ch: char| {
        let mut vim = Harness::new("|a\nb\nc");
        vim.keys("3");
        vim.control(ch);
        vim.others.iter().find_map(|effect| match effect {
            VimEffect::ScrollLines(lines) => Some(*lines),
            _ => None,
        })
    };
    assert_eq!(scrolled('e'), Some(3));
    assert_eq!(scrolled('y'), Some(-3));
}

// MARK: 行の端で失敗するモーション

/// 改行で終わらないテキストに `o<Esc>` で足した空の行からの `j` は動かない
#[test]
fn j_from_the_added_empty_last_line_does_not_move() {
    check(&[("|a", "o<Esc>jix<Esc>", "a\n|x")]);
}

/// `+` は最後の行で、`-` は最初の行で失敗する（オペレータも何もしない）
#[test]
fn plus_and_minus_fail_at_the_edge_lines() {
    check(&[
        ("a\n|b", "d+", "a\n|b"),
        ("|a\nb", "d-", "|a\nb"),
        ("|a\nb", "d+", "|"),
        ("a\n|b", "d-", "|"),
    ]);
}

/// 回数付きの `_` `g_` は最後の行で失敗する。ほかの行では回数 - 1 行だけ下まで
#[test]
fn counted_underscore_fails_only_on_the_last_line() {
    check(&[
        ("a\n|b", "d2_", "a\n|b"),
        ("a\n|b", "d2g_", "a\n|b"),
        ("|a\nb\nc", "d2_", "|c"),
        ("a\n|b", "d1_", "|a"),
    ]);
}

/// `{N}%` は行を切り上げる（`100%` は最後の行）。100 を超えると動かない
#[test]
fn percent_goes_to_the_rounded_up_line() {
    check(&[
        ("|a\nb\nc", "100%", "a\nb\n|c"),
        ("|a\nb\nc", "50%", "a\n|b\nc"),
        ("|a\nb\nc", "101%", "|a\nb\nc"),
    ]);
}

/// `}` は回数が残ったまま端に着くと失敗する（動かず、オペレータも何もしない）。ちょうど端までなら成功
#[test]
fn a_paragraph_motion_with_too_large_a_count_fails() {
    check(&[
        ("|a\n\nb\n\nc", "9}", "|a\n\nb\n\nc"),
        ("|a\n\nb\n\nc", "d9}", "|a\n\nb\n\nc"),
        ("|a\n\nb\n\nc", "d2}", "|\nc"),
    ]);
}

/// `ge` を回数だけ戻る途中でテキストの先頭に着いたとき: 先頭が空の行ならオペレータは何もしない
/// （カーソルは先頭へ動く。Neovim と同じ）。先頭が単語の途中・空白なら、先頭までに当てる
#[test]
fn counted_ge_reaching_the_start_of_the_text() {
    check(&[
        ("\nab |cd", "d3ge", "|\nab cd"),
        ("\nab |cd", "3ge", "|\nab cd"),
        (" ab |cd", "d3ge", "|d"),
        ("ab |cd", "d3ge", "|d"),
    ]);
}

// MARK: Visual で改行の位置に置く

/// 文字単位の Visual で改行の位置にいるとき、動けなかったモーションのあともそこにいる
#[test]
fn charwise_visual_keeps_the_head_on_the_newline_position_after_a_failed_motion() {
    let mut vim = Harness::new("ab|c");
    vim.keys("v$w");
    assert_eq!(head_marked(&vim), "abc|");
}

// MARK: テキストオブジェクト

/// `ip` `ap` は、段落の途中の行からでも段落の最初の行から取る
#[test]
fn a_paragraph_object_starts_at_the_first_line_of_the_paragraph() {
    check(&[
        ("a\n|b\nc\n\nd", "dip", "|\nd"),
        ("a\nb\n|c\n\nd", "dip", "|\nd"),
        ("a\n|b\nc\n\nd", "dap", "|d"),
        ("x\n\na\n|b\nc\n\nd", "yipP", "x\n\n|a\nb\nc\na\nb\nc\n\nd"),
    ]);
}

/// 空の行の上の `ip` は空の行のかたまり（途中の行からでも）、`ap` はそれと次の段落
#[test]
fn a_paragraph_object_on_blank_lines() {
    check(&[
        ("a\n\n|\n\nb\nc\n\nd", "dip", "a\n|b\nc\n\nd"),
        ("a\n\n|\n\nb\nc\n\nd", "dap", "a\n|\nd"),
    ]);
}

/// `ap` は後ろの空の行をすべて含める。最後の段落（後ろに空の行がない）なら、前の空の行をすべて含める
#[test]
fn around_a_paragraph_takes_all_the_blank_lines_on_one_side() {
    check(&[
        ("a\n|b\n\n\nc", "dap", "|c"),
        ("a\n\nb\n|c", "dap", "|a"),
        ("x\n\n\nb\n|c", "dap", "|x"),
        ("\n\na\n|b", "dap", "|"),
    ]);
}

/// 閉じ括弧が行頭（字下げだけのあと）にあるとき、`i{` `i(` は閉じ括弧の行の前の改行までで、閉じ括弧の行は残す
#[test]
fn inside_brackets_leaves_the_line_of_a_closing_bracket_on_its_own_line() {
    check(&[
        ("{\n    a|b\n}", "di{", "{\n|}"),
        ("{\n    a|b\n    }", "di{", "{\n    |}"),
        ("f(\n    a|b\n)", "di(", "f(\n|)"),
    ]);
}

/// `a"` は後ろの空白を含める。後ろに空白がなければ前の空白を含める
#[test]
fn around_a_quote_takes_the_blanks_after_it_or_else_before_it() {
    check(&[
        ("x \"a|b\" y", "da\"", "x |y"),
        ("x \"a|b\"", "da\"", "|x"),
        ("  \"a|b\"", "da\"", "|"),
    ]);
}

/// `g_` は空白だけの行では行頭に止まる（前の行へ出ない）
#[test]
fn last_non_blank_stays_on_a_blank_only_line() {
    check(&[
        ("a\n  |  ", "g_", "a\n|    "),
        ("a\n |  x", "g_", "a\n   |x"),
    ]);
}

// MARK: マクロの記録・Ex の番地

/// 記録中のマクロのレジスタ（ステータスバーに出す）
#[test]
fn the_register_being_recorded_is_reported() {
    let mut vim = Harness::new("|a");
    assert_eq!(vim.vim.recording_macro(), None);
    vim.keys("qb");
    assert_eq!(vim.vim.recording_macro(), Some('b'));
    vim.keys("q");
    assert_eq!(vim.vim.recording_macro(), None);
}

/// `'<` `'>` は選んでいた行（1 行目から始まらない選択でも）
#[test]
fn visual_marks_address_the_selected_lines() {
    let mut vim = Harness::new("a\n|b\nc\nd");
    vim.keys("Vj:");
    vim.command_line("'<,'>d");
    assert_eq!(vim.text().whole(), "a\nd");
    let mut vim = Harness::new("a\n|b\nc\nd");
    vim.keys("Vj:");
    vim.command_line("'<d");
    assert_eq!(vim.text().whole(), "a\nc\nd");
}

// MARK: `.` で繰り返す

/// 1 行の中の文字単位の Visual に当てた変更の `.` は、カーソルから同じ文字数を選び直す（行頭からではない）
#[test]
fn repeating_a_charwise_visual_change_selects_the_same_width_from_the_cursor() {
    check(&[
        ("a|bcd efgh", "vldw.", "ad |gh"),
        ("ab|cdefghij", "vlldl.", "abf|j"),
        ("x\na|bcd efgh", "vldw.", "x\nad |gh"),
    ]);
}

// MARK: エディタの側の選択・Shift 付きのキー

/// Visual の途中でエディタの選択が両端とも変わったら（マウスで選び直した）、右端を動かす側にする
#[test]
fn a_new_external_selection_in_visual_puts_the_head_on_its_right_end() {
    use crate::vim::Event;

    let mut vim = Harness::new("|abcdef");
    vim.keys("vl");
    vim.set_selection(3..5);
    vim.handle(Event::SelectionChanged);
    let visual = vim.vim.mode.visual().expect("Visual モード");
    assert_eq!((visual.anchor, visual.head), (3, 4));
    // 左端はそのままで右端だけ動いたときも、右端を動かす側にする
    vim.set_selection(3..6);
    vim.handle(Event::SelectionChanged);
    let visual = vim.vim.mode.visual().expect("Visual モード");
    assert_eq!((visual.anchor, visual.head), (3, 5));
}

/// Visual で Shift を押しながらの矢印でないキー（Shift-Enter など）は受け取らない
#[test]
fn shift_with_a_key_other_than_an_arrow_is_not_taken_in_visual() {
    use crate::key::{Key, Modifier};

    let mut vim = Harness::new("a|b\ncd");
    vim.keys("v");
    vim.press((Key::Enter, Modifier::Shift), 10);
    assert!(!vim.last_handled);
    assert_eq!(head_marked(&vim), "a|b\ncd");
    // 矢印なら動かす
    vim.press((Key::Down, Modifier::Shift), 10);
    assert!(vim.last_handled);
    assert_eq!(head_marked(&vim), "ab\nc|d");
}

/// 文のモーションと文のテキストオブジェクトの端（どれも Neovim の結果）:
/// 終わりの記号だけの行、nroff のマクロの行、回数が残ったとき、閉じ括弧の続き
#[test]
fn sentence_motions_and_objects_at_the_edges() {
    check(&[
        // 終わりの記号だけ・回数が残る
        ("|.", "d2)", "|"),
        (".| ", "(", ".| "),
        ("|b?", "2)", "b|?"),
        ("|!)", "d2(", "|"),
        ("|a\"", "2)", "|a\""),
        ("]|\"", "d2)", "]|\""),
        // 閉じ括弧の続き
        ("?)|  ", "d2)", "?|)"),
        ("a. aa?]|]", "d(", "a. |]"),
        ("|.]", "vasd", "|."),
        // マクロの行（`.H` は 1 文字のマクロ）
        ("\n|.H", "visd", "|H"),
        ("|\n.H", "d2as", "|.H"),
        ("]\n|.H x", "vlisd", "|H x"),
        ("\n.H xab\n.H| x !", "vlisd", "\n.H xa|x !"),
    ]);
}

/// Visual の選択を、前へ文で広げる（動かす側が選択の前にある）。どれも Neovim の結果
#[test]
fn sentence_objects_extend_a_visual_selection_backward() {
    check(&[
        ("|\n.", "vasd", "|"),
        ("|\n]", "vhasd", "|"),
        (". \n.P|P'?", "vkisd", ".|'?"),
        ("] \n.|sh \n", "vhhisd", "]|h \n"),
        ("\n.|Pa", "vbisd", "|a"),
        ("\n\n!|!", "vkasd", "|"),
        (".  '|ab", "vhisd", ".|b"),
        ("\n a|b", "v(isd", "\n|"),
        ("\n.|'b", "vhhisd", "|b"),
    ]);
}

// MARK: テキストオブジェクト（括弧の内側）

/// 選択が括弧の中身をもう覆っていたら、`i(` は選択を縮めない（Neovim は外側の組へ広げ、なければ何もしない）
#[test]
fn inner_block_does_not_shrink_a_selection_that_covers_it() {
    check(&[
        ("x (a|bc) y", "va(i(d", "x | y"),
        ("x (a|bc) y", "vi(i(d", "x (|) y"),
    ]);
}
