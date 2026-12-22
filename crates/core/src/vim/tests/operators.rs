//! オペレータ・レジスタ・元に戻す

use crate::vim::harness::Harness;
use crate::vim::machine::Taken;
use crate::vim::state::Settings;

#[test]
fn x_deletes_the_character_under_the_cursor() {
    let mut vim = Harness::new("|abc");
    vim.keys("x");
    assert_eq!(vim.marked(), "|bc");
    vim.keys("2x");
    assert_eq!(vim.marked(), "|");
    assert_eq!(vim.register('"').as_deref(), Some("bc"));
}

#[test]
fn x_at_line_end_moves_cursor_back() {
    let mut vim = Harness::new("ab|c\nd");
    vim.keys("x");
    assert_eq!(vim.marked(), "a|b\nd");
}

/// 空の行の `x` は何も消さず、レジスタも変えない
#[test]
fn x_on_an_empty_line_keeps_the_register() {
    let mut vim = Harness::new("|a\n\nb");
    vim.keys("xj");
    vim.keys("x");
    assert_eq!(vim.marked(), "\n|\nb");
    assert_eq!(vim.register('"').as_deref(), Some("a"));
}

#[test]
fn dd_keeps_the_column() {
    let mut vim = Harness::new("one\nt|wo\nthree");
    vim.keys("dd");
    // 列を保つ（Neovim の既定 `nostartofline`）
    assert_eq!(vim.marked(), "one\nt|hree");
    assert_eq!(vim.register('"').as_deref(), Some("two\n"));
}

#[test]
fn dd_on_last_line_removes_preceding_newline() {
    let mut vim = Harness::new("a\n  |b");
    vim.keys("dd");
    assert_eq!(vim.marked(), "|a");
    assert_eq!(vim.register('"').as_deref(), Some("  b\n"));
}

/// 改行で終わるテキストの最後の行の `dd` は、その行と改行を消す
#[test]
fn dd_on_the_last_line_of_a_text_ending_with_a_newline() {
    let mut vim = Harness::new("a\n|b\n");
    vim.keys("dd");
    assert_eq!(vim.marked(), "|a\n");
    let mut vim = Harness::new("|a\n");
    vim.keys("dd");
    assert_eq!(vim.marked(), "|");
}

#[test]
fn dd_with_count() {
    let mut vim = Harness::new("1\n|2\n3\n4");
    vim.keys("2dd");
    assert_eq!(vim.marked(), "1\n|4");
    vim.keys("u");
    assert_eq!(vim.text(), "1\n2\n3\n4");
}

/// 最後の行で回数を付けた `dd` は失敗する（途中の行からなら最後の行までに縮める）
#[test]
fn counted_dd_on_the_last_line_fails() {
    let mut vim = Harness::new("1\n|2");
    vim.keys("2dd");
    assert_eq!(vim.marked(), "1\n|2");
    assert_eq!(vim.last, Taken::Failed);
    let mut vim = Harness::new("|1\n2");
    vim.keys("5dd");
    assert_eq!(vim.marked(), "|");
}

#[test]
fn dw_keeps_newline() {
    let mut vim = Harness::new("foo |bar\nbaz");
    vim.keys("dw");
    assert_eq!(vim.marked(), "foo| \nbaz");
    let mut vim = Harness::new("|foo bar");
    vim.keys("dw");
    assert_eq!(vim.marked(), "|bar");
}

/// 回数分の単語を消す（Neovim で確かめた）
#[test]
fn counted_dw() {
    let mut vim = Harness::new("|a b c d");
    vim.keys("3dw");
    assert_eq!(vim.marked(), "|d");
}

/// `cw` は単語の終わりまで（後ろの空白は残す）。単語の最後の文字なら、その 1 文字
#[test]
fn cw_changes_to_word_end() {
    let mut vim = Harness::new("|foo bar");
    vim.keys("cw");
    assert_eq!(vim.text(), " bar");
    let mut vim = Harness::new("fo|o bar");
    vim.keys("cw");
    assert_eq!(vim.text(), "fo bar");
    let mut vim = Harness::new("|a b c");
    vim.keys("2cw");
    assert_eq!(vim.text(), " c");
}

#[test]
fn cc_keeps_indent() {
    let mut vim = Harness::new("a\n  b|c\nd");
    vim.keys("cc");
    assert_eq!(vim.text(), "a\n  \nd");
}

#[test]
fn upper_d() {
    let mut vim = Harness::new("ab|cd\ne");
    vim.keys("D");
    assert_eq!(vim.marked(), "a|b\ne");
    vim.keys("0C");
    assert_eq!(vim.text(), "\ne");
}

#[test]
fn d_dollar_de_and_d0() {
    let mut vim = Harness::new("ab|cd ef");
    vim.keys("de");
    assert_eq!(vim.marked(), "ab| ef");
    vim.keys("d0");
    assert_eq!(vim.marked(), "| ef");
    vim.keys("d$");
    assert_eq!(vim.marked(), "|");
}

#[test]
fn d_upper_g_and_dgg() {
    let mut vim = Harness::new("1\n|2\n3");
    vim.keys("dG");
    assert_eq!(vim.marked(), "|1");
    let mut vim = Harness::new("1\n2\n|3");
    vim.keys("dgg");
    assert_eq!(vim.marked(), "|");
}

/// オペレータのあとの `v` は、行単位を排他的な文字単位にする（Neovim で確かめた）
#[test]
fn v_after_d_makes_a_linewise_motion_exclusive() {
    let mut vim = Harness::new("a|bc\ndef");
    vim.keys("dvj");
    assert_eq!(vim.marked(), "a|ef");
}

/// オペレータのあとの `V` は行単位にする
#[test]
fn upper_v_after_d_makes_a_motion_linewise() {
    let mut vim = Harness::new("a|bc\ndef\nghi");
    vim.keys("dVe");
    assert_eq!(vim.marked(), "d|ef\nghi");
}

/// 重ねた形の前の `v` `Ctrl-V` は、最後の行の最初の空白でない文字までの範囲にする（`y` は列を保つ。Neovim の
/// `nv_lineop`。Neovim で確かめた）
#[test]
fn v_before_a_doubled_operator_reaches_the_first_non_blank() {
    let mut vim = Harness::new("  a|bc\nde");
    vim.keys("dvd");
    assert_eq!(vim.marked(), "  |bc\nde");
    let mut vim = Harness::new("  a|bc\nde");
    vim.keys("d<C-v>d");
    assert_eq!(vim.marked(), "  |c\nde");
    let mut vim = Harness::new("a|bc def");
    vim.keys("gUvgU");
    assert_eq!(vim.marked(), "|Abc def");
    let mut vim = Harness::new("a|bc\nde\n");
    vim.keys("3d<C-v>d");
    assert_eq!(vim.marked(), "|c\n\n");
}

/// オペレータのあとの `Ctrl-V` で作った矩形は、カーソルを左上の角に置く（Neovim で確かめた）
#[test]
fn a_forced_block_puts_the_cursor_at_its_top_left_corner() {
    let mut vim = Harness::new(" | \n\"q");
    vim.keys("><C-v>+");
    assert_eq!(vim.marked(), "|      \n    \"q");
}

/// 行末へ動くモーション（`$` `g_`）をオペレータのあとの `Ctrl-V` で矩形にすると、どの行も行末まで
#[test]
fn a_forced_block_to_the_line_end_takes_every_line_to_its_end() {
    let mut vim = Harness::new("a|bc def\nxy\nlonger line");
    vim.keys("2d<C-v>$");
    assert_eq!(vim.marked(), "|a\nx\nlonger line");
    let mut vim = Harness::new("a|bc def\nxy\nlonger line");
    vim.keys("d<C-v>2g_");
    assert_eq!(vim.marked(), "|a\nx\nlonger line");
}

/// 排他的な範囲が次の行の頭で終わったら、前の行の終わりまで。始まりより前が空白だけなら行単位
#[test]
fn exclusive_motions_ending_at_a_line_start_stop_at_the_previous_line() {
    let mut vim = Harness::new("|a\nb\n\nc");
    vim.keys("d}");
    assert_eq!(vim.marked(), "|\nc");
    let mut vim = Harness::new("x |a\nb\n\nc");
    vim.keys("d}");
    assert_eq!(vim.marked(), "x| \n\nc");
}

/// `^` をオペレータに渡しても、空白だけの行の最後の空白は範囲に入らない
#[test]
fn d_first_non_blank_on_a_blank_line() {
    let mut vim = Harness::new("a\n|   \nb");
    vim.keys("d^");
    assert_eq!(vim.marked(), "a\n| \nb");
}

#[test]
fn yank_keeps_the_text_and_moves_to_the_start_of_the_range() {
    let mut vim = Harness::new("foo b|ar");
    vim.keys("yb");
    assert_eq!(vim.marked(), "foo |bar");
    assert_eq!(vim.register('"').as_deref(), Some("b"));
    assert_eq!(vim.register('0').as_deref(), Some("b"));
}

#[test]
fn yanking_three_lines_or_more_reports_the_count() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("3yy");
    assert_eq!(vim.messages, ["3 lines yanked"]);
    vim.keys("2yy");
    assert_eq!(vim.messages.len(), 1);
    vim.keys("3dd");
    assert_eq!(vim.messages[1], "3 fewer lines");
}

/// 全部の行を消したら、消した行の数でなく、行がないことを知らせる（Neovim と同じ。行の数によらない）
#[test]
fn deleting_every_line_says_there_are_no_lines() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("dG");
    assert_eq!(vim.messages, ["--No lines in buffer--"]);
}

#[test]
fn deleting_the_only_line_says_there_are_no_lines() {
    let mut vim = Harness::new("|a");
    vim.keys("dd");
    assert_eq!(vim.messages, ["--No lines in buffer--"]);
}

/// 名前を付けたレジスタは、名前のないレジスタも同じ中身にする。大文字は後ろに足す
#[test]
fn named_registers_and_appending() {
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("\"ayl");
    vim.keys("j\"Ayy");
    assert_eq!(vim.register('a').as_deref(), Some("a\ncd\n"));
    assert_eq!(vim.register('"').as_deref(), Some("a\ncd\n"));
}

/// 行をまたいで消したものは `"1` に、1 行の中から消したものは `"-` に入る
#[test]
fn deletions_go_to_the_numbered_and_small_delete_registers() {
    let mut vim = Harness::new("|ab\ncd\nef");
    vim.keys("dd");
    vim.keys("x");
    vim.keys("dd");
    assert_eq!(vim.register('1').as_deref(), Some("d\n"));
    assert_eq!(vim.register('2').as_deref(), Some("ab\n"));
    assert_eq!(vim.register('-').as_deref(), Some("c"));
}

/// `"_` には書かない
#[test]
fn the_black_hole_register_keeps_the_others() {
    let mut vim = Harness::new("|ab");
    vim.keys("yl");
    vim.keys("\"_x");
    assert_eq!(vim.text(), "b");
    assert_eq!(vim.register('"').as_deref(), Some("a"));
}

/// 読むだけのレジスタへの `d` は、消さずに失敗する
#[test]
fn deleting_into_a_read_only_register_fails() {
    let mut vim = Harness::new("|ab");
    vim.keys("\"%x");
    assert_eq!(vim.text(), "ab");
    assert_eq!(vim.last, Taken::Failed);
}

/// 行単位の選択を読むだけのレジスタへ消そうとすると、カーソルは選択の前の端（行頭へ寄せない。Neovim で
/// 確かめた）
#[test]
fn deleting_selected_lines_into_a_read_only_register_stays_at_the_selection_start() {
    let mut vim = Harness::new("ab|cd\nefgh");
    vim.keys("Vj\"/d");
    assert_eq!(vim.marked(), "ab|cd\nefgh");
    assert_eq!(vim.last, Taken::Failed);
}

/// `>` `<` のあとのカーソルは、保っていた見た目の列（字下げの中でも。Neovim で確かめた）
#[test]
fn shift_lines_keeps_the_column() {
    let mut vim = Harness::new("a|b\ncd");
    vim.keys(">j");
    assert_eq!(vim.marked(), " |   ab\n    cd");
    vim.keys("<<");
    assert_eq!(vim.marked(), "a|b\n    cd");
}

/// 保つ列を決めるモーション（`g$` は行き先の列、`g_` は行末）で `>` `<` を当てると、カーソルはその列
/// （Neovim で確かめた）
#[test]
fn shift_by_a_motion_that_sets_the_column_lands_on_it() {
    let mut vim = Harness::new("(b |c) xyz");
    vim.keys(">g$");
    assert_eq!(vim.marked(), "    (b c|) xyz");
    let mut vim = Harness::new("a|bc def");
    vim.keys(">g_");
    assert_eq!(vim.marked(), "    abc de|f");
}

/// オペレータに渡したモーションが途中で失敗したら、オペレータは当てずに、カーソルだけをモーションが止まった所へ
/// 動かす（Neovim で確かめた）
#[test]
fn a_motion_that_stops_partway_moves_the_cursor_without_operating() {
    let mut vim = Harness::new("a b |c");
    vim.keys("d5ge");
    assert_eq!(vim.marked(), "|a b c");
    assert_eq!(vim.last, Taken::Failed);
    let mut vim = Harness::new("|foo\nbar");
    vim.wrap_at(80);
    vim.keys("3yg$");
    assert_eq!(vim.marked(), "foo\nba|r");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.register('"'), None);
}

/// `y_` は `yy` と同じくカーソルを動かさない（`gU_` などは最初の空白でない文字へ。Neovim で確かめた）
#[test]
fn yank_to_the_current_line_keeps_the_cursor() {
    let mut vim = Harness::new("  [e]| ,");
    vim.keys("y_");
    assert_eq!(vim.marked(), "  [e]| ,");
    assert_eq!(vim.register('"').as_deref(), Some("  [e] ,\n"));
    let mut vim = Harness::new("  [e]| ,");
    vim.keys("gU_");
    assert_eq!(vim.marked(), "  |[E] ,");
}

/// 行単位の `d` が読むだけのレジスタで失敗しても、カーソルは最初の行の保っていた列へ（Neovim は行単位の `d`
/// `>` `<` のあと、列を打つ前に戻す。Neovim で確かめた）
#[test]
fn deleting_lines_into_a_read_only_register_keeps_the_column() {
    let mut vim = Harness::new("  [e]| ,");
    vim.keys("\"/d_");
    assert_eq!(vim.marked(), "  [e]| ,");
    assert_eq!(vim.last, Taken::Failed);
    let mut vim = Harness::new(" |   ");
    vim.keys("VgM<Esc>gv\"/x");
    assert_eq!(vim.marked(), "  |  ");
    assert_eq!(vim.last, Taken::Failed);
}

/// `V` で行単位にしたら、列を決めるモーションでもカーソルの列を保つ（Neovim で確かめた）
#[test]
fn shift_by_a_motion_forced_linewise_keeps_the_column() {
    let mut vim = Harness::new("    -|7 ab");
    vim.keys(">V$");
    assert_eq!(vim.marked(), "     |   -7 ab");
    let mut vim = Harness::new("    -|7 ab");
    vim.keys(">Vg$");
    assert_eq!(vim.marked(), "     |   -7 ab");
}

/// `al` は、`y` のほかはカーソルをテキストの頭へ動かす（Neovim で確かめた）
#[test]
fn around_all_lines_moves_to_the_start_except_for_a_yank() {
    let mut vim = Harness::new("ab\nc|de\nf");
    vim.keys("gUal");
    assert_eq!(vim.marked(), "|AB\nCDE\nF");
    let mut vim = Harness::new("ab\nc|de\nf");
    vim.keys("yal");
    assert_eq!(vim.marked(), "ab\nc|de\nf");
    // `Ctrl-V` で矩形にしても、`y` はカーソルを動かさない
    let mut vim = Harness::new("ab\nc|de\nf");
    vim.keys("y<C-v>al");
    assert_eq!(vim.marked(), "ab\nc|de\nf");
}

#[test]
fn case_operators() {
    let mut vim = Harness::new("|hello World");
    vim.keys("gUe");
    assert_eq!(vim.marked(), "|HELLO World");
    vim.keys("guu");
    assert_eq!(vim.marked(), "|hello world");
    vim.keys("w~");
    assert_eq!(vim.text(), "hello World");
    vim.keys("g??");
    assert_eq!(vim.text(), "uryyb Jbeyq");
}

/// `guu` のカーソルは、最初の空白でない文字と元の位置の前の方
#[test]
fn guu_moves_to_the_first_non_blank_when_the_cursor_is_after_it() {
    let mut vim = Harness::new("  AB|C");
    vim.keys("guu");
    assert_eq!(vim.marked(), "  |abc");
}

fn with_comment(marked: &str) -> Harness {
    Harness::with_settings(
        marked,
        Settings {
            line_comment: Some("//".to_string()),
            ..Settings::default()
        },
    )
}

#[test]
fn gcc_toggles_a_line_comment() {
    let mut vim = with_comment("  a|b\n  c");
    vim.keys("gcj");
    // カーソルは範囲の頭の行と列のまま
    assert_eq!(vim.marked(), "  /|/ ab\n  // c");
    vim.keys("gcc");
    assert_eq!(vim.marked(), "  a|b\n  // c");
}

/// 選択の端が空の行なら、その行にはコメントを付けない（Neovim と同じ）
#[test]
fn visual_gc_ending_on_an_empty_line_leaves_that_line() {
    let mut vim = with_comment("\n, x|1\n\n");
    vim.keys("vjgc");
    assert_eq!(vim.marked(), "\n// |, x1\n\n");
}

/// 空の行から上へ選んでも、空の行にはコメントを付けない（Neovim と同じ）
#[test]
fn visual_gc_upward_from_an_empty_line_leaves_that_line() {
    let mut vim = with_comment("\n, x1\n|\n");
    vim.keys("vkgc");
    assert_eq!(vim.marked(), "\n|// , x1\n\n");
}

/// 間の空の行にも、いちばん浅い字下げに合わせてコメントを付ける（Neovim と同じ）
#[test]
fn visual_gc_comments_empty_lines_between_lines() {
    let mut vim = with_comment("  a|b\n\n    cd\n");
    vim.keys("vjjgc");
    assert_eq!(vim.marked(), "  /|/ ab\n  //\n  //   cd\n");
}

/// もう一度当てると元に戻る（Neovim と同じ）
#[test]
fn visual_gc_twice_restores_the_lines() {
    let mut vim = with_comment("  a|b\n\n    cd\n");
    vim.keys("vjjgcgvgc");
    assert_eq!(vim.marked(), "  a|b\n\n    cd\n");
}

/// 空の行だけなら何もしない（Neovim と同じ）
#[test]
fn gcc_on_an_empty_line_does_nothing() {
    let mut vim = with_comment("a\n|\n");
    vim.keys("gcc");
    assert_eq!(vim.marked(), "a\n|\n");
}

#[test]
fn gc_without_a_comment_mark_reports_it() {
    let mut vim = Harness::new("|a");
    vim.keys("gcc");
    assert_eq!(vim.text(), "a");
    assert_eq!(
        vim.messages,
        ["This language has no line comment, so gc does nothing"]
    );
}

#[test]
fn undo_and_redo() {
    let mut vim = Harness::new("|abc");
    vim.keys("xx");
    assert_eq!(vim.text(), "c");
    vim.keys("u");
    assert_eq!(vim.text(), "bc");
    vim.keys("<C-r>");
    assert_eq!(vim.text(), "c");
    vim.keys("uu");
    assert_eq!(vim.marked(), "|abc");
    vim.keys("u");
    assert_eq!(vim.last, Taken::Failed, "戻すものがない");
}

/// 元に戻したカーソルは、戻した変更の頭（Neovim は元のカーソルの所。zz の決まり）
#[test]
fn undo_puts_the_cursor_at_the_start_of_the_change() {
    let mut vim = Harness::new("|a\nb\nc");
    vim.keys("jddu");
    assert_eq!(vim.marked(), "a\n|b\nc");
    let mut vim = Harness::new("ab|c def");
    vim.keys("wdwu");
    assert_eq!(vim.marked(), "abc |def");
}

/// 1 つのコマンドは 1 段で戻る
#[test]
fn one_command_is_one_undo_step() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("Vjj>");
    assert_eq!(vim.text(), "    a\n    b\n    c\nd");
    vim.keys("u");
    assert_eq!(vim.text(), "a\nb\nc\nd");
}

// 読むだけのレジスタを付けた `c`: 失敗するが、消さずに範囲の始まりから入力を始める（どれも Neovim で確かめた）

cases! {
    change_into_a_read_only_register_types_without_deleting:
        "ab|c d\n", "\".cwZ<Esc>" => "ab|Zc d\n";
    change_back_into_a_read_only_register_types_at_the_start:
        "ab|c d\n", "\".cbZ<Esc>" => "|Zabc d\n";
    change_line_into_a_read_only_register_types_at_the_indent:
        "  ab|c d\n", "\"/ccZ<Esc>" => "  |Zabc d\n";
    change_lines_into_a_read_only_register_types_at_the_cursor:
        "  ab|c d\nef\n", "\"/2ccZ<Esc>" => "  ab|Zc d\nef\n";
    change_up_into_a_read_only_register_types_on_the_upper_line:
        "abc\nab|cd\n", "\"/ckZ<Esc>" => "ab|Zc\nabcd\n";
    change_to_a_search_into_a_read_only_register_types_at_the_cursor:
        "a|b cd\n", "\"/c/d<CR>Z<Esc>" => "a|Zb cd\n";
    substitute_line_into_a_read_only_register_types_at_the_indent:
        "  ab|c d\n", "\"/SZ<Esc>" => "  |Zabc d\n";
    change_to_the_line_end_into_a_read_only_register:
        "  ab|c d\n", "\"/CZ<Esc>" => "  ab|Zc d\n";
    substitute_into_a_read_only_register: "ab|c d\n", "\"/sZ<Esc>" => "ab|Zc d\n";
    change_selected_characters_into_a_read_only_register:
        "ab|c d\n", "vh\"/cZ<Esc>" => "a|Zbc d\n";
    change_selected_line_into_a_read_only_register_types_at_the_line_start:
        "  ab|c d\nef\n", "V\"/cZ<Esc>" => "|Z  abc d\nef\n";
    change_lines_selected_down_into_a_read_only_register:
        "abcd\nab|cd\nx\n", "Vj\"/cZ<Esc>" => "abcd\n|Zabcd\nx\n";
    change_lines_selected_up_into_a_read_only_register_types_at_the_cursor:
        "abc\nab|c\n", "Vk\"/cZ<Esc>" => "ab|Zc\nabc\n";
    change_lines_selected_up_past_the_line_end_into_a_read_only_register:
        "abc\nabc|d\n", "Vk\"/cZ<Esc>" => "abc|Z\nabcd\n";
    change_lines_selected_to_the_line_end_into_a_read_only_register:
        "ab\nc|d\n", "Vk$\"/c<Esc>" => "a|b\ncd\n";
    change_whole_lines_of_characters_into_a_read_only_register:
        "abc\nab|c\n", "vk\"/SZ<Esc>" => "ab|Zc\nabc\n";
    change_block_into_a_read_only_register_types_on_the_lines_it_reaches:
        "ab|c d\nefgh\nx\nabcdefg\n", "l<C-v>jjj\"/cZ<Esc>" => "abc|Z d\nefgZh\nx\nabcZdefg\n";
    change_block_to_the_line_end_into_a_read_only_register:
        "ab|c d\nefgh\n", "<C-v>j\"/CZ<Esc>" => "ab|Zc d\nefZgh\n";
    change_into_a_read_only_register_stops_the_macro:
        "ab|c d\n", "qa\"/cwZ<Esc>xq@a<Esc>" => "a|bc d\n";
    dot_of_a_change_into_a_read_only_register_stops_in_insert:
        "ab|c d\n", "\".cwZ<Esc>.Q<Esc>" => "ab|QZc d\n";
    dot_of_selected_lines_into_a_read_only_register_stops_in_insert:
        "abc\nabc\nab|c\n", "Vk\"/cQ<Esc>ll.<Esc>" => "ab|c\nabQc\nabc\n";
    norm_of_a_change_into_a_read_only_register_leaves_insert:
        "  ab|cd ef\n", ":norm \"/cwZ<CR>" => "  a|bcd ef\n";
    an_empty_change_into_a_read_only_register_does_not_fail:
        "|abc\n", "qa\"/c0Z<Esc>q@a" => "|ZZabc\n";
    undo_after_a_change_into_a_read_only_register:
        "ab|c d\n", "\"/ciwZ<Esc>u" => "|abc d\n";
}

/// 消さないので、レジスタも変えない
#[test]
fn change_into_a_read_only_register_keeps_the_registers() {
    let mut vim = Harness::new("a|b cd");
    vim.keys("yl\"/cw");
    assert_eq!(vim.last, Taken::Failed);
    vim.keys("x<Esc>");
    assert_eq!(vim.text(), "axb cd");
    assert_eq!(vim.register('"').as_deref(), Some("b"));
}
