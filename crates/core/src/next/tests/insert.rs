//! 打つモード（Insert）のキー: 入り方・打つモードのキー・`Ctrl-O`・矩形の `I` `A` `c`・元に戻す段

use crate::config::EscapeSequence;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::mode::ModeKind;
use crate::next::harness::Harness;
use crate::next::machine::Taken;
use crate::next::state::{Settings, TabInput};
use crate::transform::lists::Lists;

// 入り方

cases! {
    i_inserts_before_the_cursor: "|ab\n", "ix<Esc>" => "|xab\n";
    a_inserts_after_the_cursor: "a|b\n", "ax<Esc>" => "ab|x\n";
    capital_i_inserts_after_the_indent: "  a|b\n", "Ix<Esc>" => "  |xab\n";
    capital_a_inserts_at_the_line_end: "a|b\n", "Ax<Esc>" => "ab|x\n";
    g_capital_i_inserts_at_the_line_start: "  a|b\n", "gIx<Esc>" => "|x  ab\n";
    gi_inserts_where_typing_last_stopped: "|ab\ncd\n", "Ax<Esc>jgiy<Esc>" => "abx|y\ncd\n";
    a_count_types_the_text_again: "|ab\n", "3ix<Esc>" => "xx|xab\n";
    o_opens_a_line_below_with_the_indent: "  |ab\n", "ox<Esc>" => "  ab\n  |x\n";
    capital_o_opens_a_line_above_with_the_indent: "  |ab\n", "Ox<Esc>" => "  |x\n  ab\n";
    leaving_an_untouched_indent_removes_it: "  |ab\n", "o<Esc>" => "  ab\n|\n";
    o_with_a_count_opens_the_lines_again: "  |ab\n", "3ox<Esc>" => "  ab\n  x\n  x\n  |x\n";
    o_on_an_empty_line_keeps_its_marks: "x\n|\ny\n", "maoz<Esc>gg'a" => "x\n|\nz\ny\n";
    o_on_the_last_line_without_a_newline: "x\n|y", "oz<Esc>" => "x\ny\n|z";
    cw_changes_to_the_word_end: "|a b\n", "cwfoo<Esc>" => "fo|o b\n";
    cc_keeps_the_indent_of_the_first_line: "  |ab\ncd\n", "ccx<Esc>" => "  |x\ncd\n";
    cc_without_typing_removes_the_indent: "  |ab\n", "cc<Esc>" => "|\n";
    s_changes_a_character: "a|bc\n", "sx<Esc>" => "a|xc\n";
    capital_c_changes_to_the_line_end: "a|bc\n", "Cx<Esc>" => "a|x\n";
}

// Enter・Tab・消すキー・字下げ

cases! {
    enter_turns_a_tab_indent_into_spaces: "\tfoo| bar\n", "i<CR><Esc>" => "\tfoo\n   | bar\n";
    enter_turns_spaces_and_a_tab_into_spaces_of_the_same_width: "  \tfoo|bar\n", "i<CR>x<Esc>" => "  \tfoo\n    |xbar\n";
    o_turns_a_tab_indent_into_spaces: "\tfo|o\n", "ox<Esc>" => "\tfoo\n    |x\n";
    capital_o_turns_a_tab_indent_into_spaces: "\tfo|o\n", "Ox<Esc>" => "    |x\n\tfoo\n";
    replace_mode_enter_turns_a_tab_indent_into_spaces: "\tfoo| bar\n", "R<CR>x<Esc>" => "\tfoo\n    |xar\n";
    r_enter_turns_a_tab_indent_into_spaces: "\tfoo| bar\n", "r<CR>" => "\tfoo\n   | bar\n";
    two_enters_leave_an_empty_line: "  foo| bar\n", "i<CR><CR><Esc>" => "  foo\n\n | bar\n";
    shift_enter_drops_the_blanks_after_the_cursor: "  foo|  bar\n", "i<S-CR>x<Esc>" => "  foo\n  |xbar\n";
    dot_after_enter_drops_the_blanks_again: "foo|   bar\nbaz   qux\n", "i<CR><Esc>j03l." => "foo\nbar\nbaz\n|qux\n";
    enter_keeps_the_indent_in_the_middle_of_a_line: "    foo|bar\n", "i<CR><Esc>" => "    foo\n   | bar\n";
    enter_in_the_indent_takes_the_blanks_before_the_cursor: "  |  ok\n", "i<CR><Esc>" => "  \n | ok\n";
    enter_drops_the_blanks_after_the_cursor: "    foo|  bar\n", "i<CR>x<Esc>" => "    foo\n    |xbar\n";
    enter_on_an_untouched_indent_moves_it_down: "  |ab\n", "A<CR><CR>x<Esc>" => "  ab\n\n  |x\n";
    tab_inserts_spaces_to_the_next_stop: "|ab\n", "ix<Tab>y<Esc>" => "x   |yab\n";
    a_typed_tab_keeps_the_indent: "  |ab\n", "o<Tab><Esc>" => "  ab\n   | \n";
    backspace_in_the_indent_goes_back_a_stop: "    |ab\n", "i<BS>x<Esc>" => "|xab\n";
    backspace_after_a_tab_in_the_indent: "\t    |x\n", "i<BS>y<Esc>" => "\t|yx\n";
    backspace_at_a_line_start_joins_the_lines: "a\n|b\n", "i<BS>x<Esc>" => "a|xb\n";
    backspace_in_an_auto_indent: "  |ab\n", "o<BS>x<Esc>" => "  ab\n|x\n";
    delete_removes_the_character_after: "ab|c\n", "i<Del>x<Esc>" => "ab|x\n";
    delete_at_the_line_end_joins_the_next_line: "|ab\ncd\n", "A<Del>x<Esc>" => "ab|xcd\n";
    ctrl_w_erases_a_word: "foo b|ar\n", "a<C-w>x<Esc>" => "foo |xr\n";
    ctrl_w_after_blanks_on_an_opened_line: "    |a\n", "o  <C-w>-<Esc>" => "    a\n|-\n";
    ctrl_u_after_blanks_on_an_opened_line: "    |a\n", "O  <C-u>-<Esc>" => "|-\n    a\n";
    ctrl_w_on_an_opened_line_joined_to_the_line_above: "ab|c\n", "o<BS>x<C-w>-<Esc>" => "abc|-\n";
    ctrl_w_after_blanks_stops_at_the_insert_start: "    |a\n", "A  <C-w>-<Esc>" => "    a|-\n";
    ctrl_w_stops_once_at_the_insert_start: "ab|c\n", "ix<C-w><C-w>y<Esc>" => "|yc\n";
    ctrl_u_keeps_the_indent: "  foo b|ar\n", "a<C-u>x<Esc>" => "  |xr\n";
    ctrl_u_erases_to_the_line_start: "ab|c\n", "a<C-u>y<Esc>" => "|y\n";
    ctrl_t_indents_the_line: "  |ab\n", "ix<C-t>y<Esc>" => "    x|yab\n";
    ctrl_d_outdents_the_line: "      a|b\n", "a<C-d>x<Esc>" => "    ab|x\n";
    ctrl_t_on_an_untouched_indent: "  |ab\n", "o<C-t><Esc>" => "  ab\n|\n";
    ctrl_t_after_erasing_the_auto_indent: "  |ab\n", "o<BS><C-t><Esc>" => "  ab\n   | \n";
    ctrl_t_after_erasing_part_of_the_auto_indent: "        |ab\n", "o<BS><C-t><Esc>" => "        ab\n|\n";
    ctrl_u_after_ctrl_t_stops_at_the_shifted_start: "|ab\n", "A-<C-t><C-u>x<Esc>" => "    ab|x\n";
    ctrl_y_copies_the_character_above: "abc\n|xy\n", "i<C-y><C-y><Esc>" => "abc\na|bxy\n";
    ctrl_y_without_a_line_above: "|ab\n", "i<C-y>x<Esc>" => "|xab\n";
}

// 矢印・Home・End（入力を区切る）

cases! {
    an_arrow_starts_a_new_insert: "|abc\n", "ixy<Left>z<Esc>" => "x|zyabc\n";
    an_arrow_drops_the_count: "|xy\n", "3ia<Left>b<Esc>" => "|baxy\n";
    up_keeps_the_column: "ab\n|cd\n", "lix<Up>y<Esc>" => "ab|y\ncxd\n";
    end_goes_to_the_line_end: "|abc\n", "ix<End>y<Esc>" => "xabc|y\n";
    home_goes_to_the_line_start: "ab|c\n", "ix<Home>y<Esc>" => "|yabxc\n";
}

// `Ctrl-R`

cases! {
    ctrl_r_inserts_the_register: "|ab cd\n", "yiwwi<C-r>\"<Esc>" => "ab a|bcd\n";
    ctrl_r_inserts_a_line_register: "|ab\ncd\n", "yyjo<C-r>0<Esc>" => "ab\ncd\nab\n|\n";
    ctrl_r_ctrl_r_inserts_the_register: "|ab cd\n", "yiwwi<C-r><C-r>\"<Esc>" => "ab a|bcd\n";
    // どのレジスタも、中身をそのまま 1 つの編集で入れる（改行のあとに字下げを足さない）
    ctrl_r_inserts_a_one_line_register_as_it_is:
        "foo  bar\n  |x\n", "k0\"ay$jA<CR><C-r>a<Esc>" => "foo  bar\n  x\n  foo  ba|r\n";
    ctrl_r_inserts_a_register_of_lines_as_it_is:
        "    foo\n    bar\n  |x\n", "gg\"a2yyGA<CR><C-r>a<Esc>" => "    foo\n    bar\n  x\n      foo\n    bar\n|\n";
    ctrl_r_inserts_a_charwise_register_with_a_newline_as_it_is:
        "foo x\n  bar y\n  ab|cd\n", "gg0vj$h\"ayGA<CR><C-r>az<Esc>" => "foo x\n  bar y\n  abcd\n  foo x\n  bar y|z\n";
    ctrl_r_ctrl_r_ctrl_r_cancels_the_register: "|ab\n", "\"byl\"ayli<C-r><C-r><C-r>b<Esc>" => "|bab\n";
}

// `Ctrl-O`（打っている途中で終わるものは、zz の打つモードのカーソルで書いた）

cases! {
    ctrl_o_runs_one_command: "|abcd\n", "ix<C-o>ly<Esc>" => "xa|ybcd\n";
    ctrl_o_at_the_line_end_comes_back_to_the_line_end: "|ab\n", "Ax<C-o>zzy<Esc>" => "abx|y\n";
    ctrl_o_waits_for_the_command: "|ab\ncd\n", "Ax<C-o>" => "ab|x\ncd\n";
    ctrl_o_after_an_operator: "ab\n|cd\n", "ix<C-o>dd" => "a|b\n";
    ctrl_o_with_a_count_types_once: "|ab\n", "3ix<C-o>ly<Esc>" => "xa|yb\n";
}

// 矩形の `I` `A` `c`

cases! {
    block_i_types_on_every_line: "a|bc\ndef\n", "<C-v>jIxyz<Esc>" => "a|xyzbc\ndxyzef\n";
    block_a_types_after_the_block: "a|bc\ndef\n", "<C-v>jAxyz<Esc>" => "a|bxyzc\ndexyzf\n";
    block_c_changes_every_line: "a|bc\ndef\n", "<C-v>jcxyz<Esc>" => "axy|zc\ndxyzf\n";
    block_i_with_a_count: "a|bc\ndef\n", "<C-v>j3Ix<Esc>" => "a|xxxbc\ndxxxef\n";
    block_i_includes_lines_ending_at_the_left_column: "|abc\nab\nabcd\n", "ll<C-v>jjIX<Esc>" => "ab|Xc\nabX\nabXcd\n";
    block_i_skips_short_lines: "|abcd\n\nabcd\n", "l<C-v>jjlIX<Esc>" => "a|Xbcd\n\naXbcd\n";
    block_a_pads_short_lines: "|abcd\n\nabcd\n", "l<C-v>jjlAX<Esc>" => "a|bcXd\n   X\nabcXd\n";
    block_a_to_the_line_end_does_not_pad: "|abcd\n\nabcd\n", "l<C-v>jj$AX<Esc>" => "a|bcdX\nX\nabcdX\n";
    block_c_skips_short_lines: "|abcd\n\nabcd\n", "l<C-v>jjlcX<Esc>" => "a|Xd\n\naXd\n";
    block_a_moved_off_its_first_line_leaves_like_escape: "(|a\na", "<C-v>jA<CR><Esc>" => "(a\n|\na\n";
}

// 元に戻す（`u` のあとのカーソルは変更の頭。Neovim と違うものは、zz の位置で書いた）

cases! {
    undo_after_insert: "|ab\n", "ix<Esc>u" => "|ab\n";
    undo_after_a_counted_insert: "|ab\n", "3ix<Esc>u" => "|ab\n";
    undo_after_an_arrow: "|abc\n", "ixy<Left>z<Esc>u" => "x|yabc\n";
    undo_after_ctrl_o: "|abcd\n", "ix<C-o>ly<Esc>u" => "xa|bcd\n";
    undo_after_ctrl_w: "foo b|ar\n", "ax<C-w>y<Esc>u" => "foo ba|xr\n";
    undo_after_o: "  |ab\n", "3ox<Esc>u" => "  a|b\n";
}

// Neovim との差分テストで見つけたもの

cases! {
    enter_in_the_middle_drops_an_untouched_indent: "  a|b  cd\n", "i<CR><CR><Esc>" => "  a\n\n | b  cd\n";
    a_backspace_that_erases_nothing_is_not_retyped: "|ab\n", "3i<BS>x<Esc>" => "xx|xab\n";
    ctrl_u_that_erases_nothing_is_not_retyped: "|009\n", "3i<C-u><Tab>(<Esc>" => "    (   (   |(009\n";
    a_backspace_that_erases_nothing_is_not_repeated: "|ab\n", "i<BS>x<Esc>$." => "xa|xb\n";
    ctrl_o_w_on_the_last_word_comes_back_before_the_last_character: "a|bc\n", "i<C-o>2wx<Esc>" => "ab|xc\n";
    up_keeps_the_column_over_a_short_line: "bar\n\na !?| bar\n", "i<Up><Up><Esc>" => "ba|r\n\na !? bar\n";
    down_after_end_goes_to_the_line_end: "|\n \n", "i<End><Down>foo<Esc>" => "\n fo|o\n";
    ctrl_o_after_end_keeps_the_line_end: "a|b\n-7\n", "i<End><C-o>jx<Esc>" => "ab\n-7|x\n";
    undo_after_ctrl_o_keeps_the_typing_apart: "  ab|c\nxy\n", "O<C-o>dd}<Esc>u" => "  |abc\nxy\n";
    ctrl_o_zero_on_a_one_character_line_comes_back_to_the_line_end: "a|\n", "A<C-o>0-<Esc>" => "a|-\n";
    ctrl_o_h_on_a_short_line_comes_back_to_the_line_end: "a|\n", "A<C-o>h-<Esc>" => "a|-\n";
    ctrl_o_dollar_comes_back_to_the_line_end: "a|bc\n", "i<C-o>$x<Esc>" => "abc|x\n";
    ctrl_o_down_after_ctrl_o_dollar_goes_to_the_line_end: "a|bc\nbcdef\n", "i<C-o>$<C-o>jx<Esc>" => "abc\nbcdef|x\n";
    ctrl_o_down_to_a_shorter_line_comes_back_to_the_line_end: "abcd|e\nab\n", "i<C-o>jx<Esc>" => "abcde\nab|x\n";
    ctrl_o_put_types_after_the_put_text: "ab|cd\n", "yli<C-o>pZ<Esc>" => "abcc|Zd\n";
    ctrl_o_put_before_types_after_the_put_text: "ab|cd\n", "yli<C-o>PZ<Esc>" => "abc|Zcd\n";
    ctrl_o_put_at_the_line_end_types_after_the_put_text: "a|b\n", "yli<C-o>px<Esc>" => "abb|x\n";
    o_with_a_count_moves_the_untouched_indent_down: "  |ab\n", "2oa<CR><Esc>" => "  ab\n  a\n\n  a\n|\n";
    capital_o_with_a_count_opens_the_lines_again: "|ab\n", "3Ox<Esc>" => "x\nx\n|x\nab\n";
    open_line_count_with_a_failing_arrow: "| \n", "3o<Down><Esc>" => " \n\n\n|\n";
    ctrl_r_with_an_empty_register_inserts_nothing: "|ab\n", "i<C-r>bx<Esc>" => "|xab\n";
    ctrl_r_with_an_empty_register_keeps_the_indent_untouched: "  |ab\n", "cc<C-r>-<Esc>" => "|\n";
    ctrl_r_ctrl_r_with_an_empty_register_keeps_the_indent_untouched: "  |ab\n", "cc<C-r><C-r>b<Esc>" => "|\n";
    delete_at_the_end_of_the_last_line_does_nothing: "a|b\n", "A<Del>x<Esc>" => "ab|x\n";
    a_failing_arrow_keeps_the_count: "|ab\n", "3i<Left>x<Esc>" => "xx|xab\n";
    a_failing_arrow_does_not_split_the_undo_step: "|ab\n", "s<Left>x<Esc>u" => "|ab\n";
    up_removes_an_untouched_indent: "ab\n  |cd\n", "o<Up>x<Esc>" => "ab\n  |xcd\n\n";
    down_removes_an_untouched_indent: "  |ab\ncd\n", "O<Down>x<Esc>" => "\n  |xab\ncd\n";
    left_keeps_an_untouched_indent: "  |ab\n", "o<Left><Esc>" => "  ab\n|  \n";
    home_drops_the_count: "|ab\n", "3ix<Home><Esc>" => "|xab\n";
    ctrl_t_before_text_touches_the_auto_indent: "|ab\n", "i<CR><C-t><CR><Esc>" => "\n    \n   | ab\n";
    ctrl_d_before_text_touches_the_auto_indent: "        |ab\n", "i<CR><C-d><CR><Esc>" => "        \n    \n   | ab\n";
    block_a_with_a_count_after_finding_an_o_types_the_text_again: "a |end. oxa\n", "<C-v>fo3A0<Esc>" => "a |end. o000xa\n";
    ctrl_y_that_copies_nothing_keeps_the_column: "|\n  -\n", "i<End><C-y><Down><Esc>" => "\n  |-\n";
    a_backspace_that_erases_nothing_keeps_the_column: "|\n  -\n", "i<End><BS><Down><Esc>" => "\n  |-\n";
    ctrl_r_with_an_empty_register_keeps_the_column: "|\n  -\n", "i<End><C-r>b<Down><Esc>" => "\n  |-\n";
    a_failing_right_keeps_the_column: "  bar\n|x\n", "i<End><Right><Up><Esc>" => "  ba|r\nx\n";
}

/// 矩形の `I` は、打つたびに選んだ全部の行に入る（打っている途中は、どの行にもカーソルがある）
#[test]
fn block_insert_types_on_every_line_as_it_goes() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("<C-v>jIx");
    assert_eq!(vim.marked(), "x|ab\nx|cd\n");
    assert_eq!(vim.mode(), ModeKind::Insert);
    assert_eq!(vim.buffer.selections().as_slice().len(), 2);
}

/// 矩形の `I` で改行すると、どの行も改行する（Neovim は最初の行だけ）。最初の行から出たので、カーソルは矩形の
/// 左上へ戻らず、打った所に残る（Neovim と同じ）
#[test]
fn block_insert_breaks_every_line() {
    let mut vim = Harness::new("|abc\ndef\n");
    vim.keys("<C-v>jIx<CR>y<Esc>");
    assert_eq!(vim.marked(), "x\n|yabc\nx\nydef\n");
}

cases! {
    block_append_without_typing_removes_the_padding: "|abcd\n\nabcd\n", "l<C-v>jjlA<Esc>" => "ab|cd\n\nabcd\n";
    block_insert_without_typing_moves_left: "|abcd\nabcd\n", "ll<C-v>jI<Esc>" => "a|bcd\nabcd\n";
    block_insert_erasing_the_typed_text_moves_left: "|abcd\nabcd\n", "ll<C-v>jIx<BS><Esc>" => "a|bcd\nabcd\n";
}

/// 外で足されたカーソルにも打つ。外でカーソルが動いたら、入力を区切る
#[test]
fn typing_follows_carets_made_outside() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("i");
    vim.carets(&[1, 4]);
    vim.keys("x");
    assert_eq!(vim.marked(), "ax|b\ncx|d\n");
    vim.keys("<Esc>");
    assert_eq!(vim.marked(), "a|xb\ncxd\n");
}

/// `jk` は、2 文字目が 200 ミリ秒のうちに来たら 1 文字目を消して抜ける
#[test]
fn an_escape_sequence_leaves_typing() {
    let settings = Settings {
        escape_sequences: vec![EscapeSequence::new('j', 'k')],
        ..Settings::default()
    };
    let mut vim = Harness::with_settings("|ab\n", settings.clone());
    vim.keys("ixjk");
    assert_eq!(vim.marked(), "|xab\n");
    assert_eq!(vim.mode(), ModeKind::Normal);
    // 遅れた 2 文字目は文字として入る
    let mut vim = Harness::with_settings("|ab\n", settings.clone());
    vim.keys("ij");
    vim.wait(500);
    vim.keys("k");
    assert_eq!(vim.marked(), "jk|ab\n");
    // 何も打っていない字下げは、`jk` で抜けても消す
    let mut vim = Harness::with_settings("  |ab\n", settings);
    vim.keys("ojk");
    assert_eq!(vim.marked(), "  ab\n|\n");
}

/// `jk` の 1 文字目が後ろの結合文字とまとまっても、`jk` は Esc と同じに抜ける（その 1 文字だけを消す）
#[test]
fn an_escape_sequence_before_a_combining_mark_leaves_like_escape() {
    let settings = Settings {
        escape_sequences: vec![EscapeSequence::new('j', 'k')],
        ..Settings::default()
    };
    let mut vim = Harness::with_settings("|\u{301}\n", settings);
    vim.keys("ijk");
    assert_eq!(vim.marked(), "|\u{301}\n");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// 矩形の `A` で BS を打って行が短くなったあとも、`jk` で抜けたカーソルは Esc で抜けたときと同じ（矩形の左上の角）
#[test]
fn an_escape_sequence_leaves_a_shortened_block_like_escape() {
    let settings = Settings {
        escape_sequences: vec![EscapeSequence::new('j', 'k')],
        ..Settings::default()
    };
    let marked = "|\n \u{1f1ef}(\n\u{3042}";
    let mut escape = Harness::with_settings(marked, settings.clone());
    escape.keys("e<C-v>j$A<BS>x<Esc>");
    assert_eq!(escape.marked(), "\n |\u{1f1ef}x\nx");
    let mut sequence = Harness::with_settings(marked, settings);
    sequence.keys("e<C-v>j$A<BS>xjk");
    assert_eq!(sequence.marked(), escape.marked());
}

/// 矩形の `A` で行をつないで 1 行にカーソルがいくつもあっても、`jk` で抜けたカーソルは Esc で抜けたときと同じ
#[test]
fn an_escape_sequence_leaves_a_joined_block_like_escape() {
    let settings = Settings {
        escape_sequences: vec![EscapeSequence::new('j', 'k')],
        ..Settings::default()
    };
    let mut escape = Harness::with_settings("|\na", settings.clone());
    escape.keys("<C-v>jA<Del><Esc>");
    let mut sequence = Harness::with_settings("|\na", settings);
    sequence.keys("<C-v>jA<Del>jk");
    assert_eq!(sequence.marked(), escape.marked());
}

/// Tab をタブの文字で入れる設定
#[test]
fn tab_can_insert_a_tab_character() {
    let settings = Settings {
        tab_input: TabInput::Tab,
        ..Settings::default()
    };
    let mut vim = Harness::with_settings("|ab\n", settings);
    vim.keys("i<Tab><Esc>");
    assert_eq!(vim.text(), "\tab\n");
}

/// Markdown のリストの項目は、Enter で続け、`o` で開く
#[test]
fn list_items_continue() {
    let settings = Settings {
        lists: Lists::Markdown,
        ..Settings::default()
    };
    let mut vim = Harness::with_settings("|- a\n", settings.clone());
    vim.keys("A<CR>b<Esc>");
    assert_eq!(vim.marked(), "- a\n- |b\n");
    let mut vim = Harness::with_settings("|1. a\n", settings);
    vim.keys("ob<Esc>");
    assert_eq!(vim.marked(), "1. a\n2. |b\n");
}

/// Cmd の付いたキーと、打つモードの表にない Ctrl のキーは、アプリに任せる
#[test]
fn other_keys_are_passed() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("i");
    vim.press(KeyInput {
        modifier: Modifier::Primary,
        ..KeyInput::plain(Key::Char('s'), Millis(0))
    });
    assert_eq!(vim.last, Taken::Passed);
    vim.keys("<C-k>");
    assert_eq!(vim.last, Taken::Passed);
    assert_eq!(vim.mode(), ModeKind::Insert);
}

/// `".` は、入力の始まりからカーソルまでの文字列
#[test]
fn the_dot_register_holds_the_last_typed_text() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("Axyz<Esc>");
    vim.keys("\".p");
    assert_eq!(vim.marked(), "abxyzxy|z\n");
}

/// 矢印と `Ctrl-O` で消した触っていない字下げは、その前の入力と同じ段に入る（`u` 1 回で入る前に戻る。Neovim と同じ）
#[test]
fn a_dropped_indent_belongs_to_the_typing_before() {
    let mut vim = Harness::new("  ab|c\n");
    vim.keys("Ox<CR><Up><Esc>u");
    assert_eq!(vim.text(), "  abc\n");
    let mut vim = Harness::new("  ab|c\nxy\n");
    vim.keys("O<C-o>dd<Esc>uu");
    assert_eq!(vim.text(), "  abc\nxy\n");
}

/// 打つモードの間に外で空でない選択を作ったら（ドラッグ・すべてを選択）、入力を終えて Visual に移り、Visual を
/// 抜けたら打つモードに戻る。Vim が受けなかったキーでは、選択を書き換えない
#[test]
fn a_selection_made_outside_while_typing_turns_into_visual() {
    let mut vim = Harness::new("|abcd\n");
    vim.keys("ix");
    vim.select(1, 4);
    assert_eq!(vim.mode(), ModeKind::Visual);
    vim.press(KeyInput {
        modifier: Modifier::Primary,
        ..KeyInput::plain(Key::Char('c'), Millis(0))
    });
    assert_eq!(vim.last, Taken::Passed);
    assert_eq!(vim.selection(), (1, 4));
    vim.keys("d");
    assert_eq!(vim.mode(), ModeKind::Insert);
    vim.keys("y<Esc>");
    assert_eq!(vim.marked(), "x|yd\n");
}

/// 同じ行の 2 つのカーソルは、行を丸ごと置き換える編集（`Ctrl-T` `Ctrl-D`）を 1 度だけ作り、どちらも同じ文字の
/// 上に残る。重なる `Ctrl-U` `Ctrl-W` は、消す範囲をまとめる
#[test]
fn two_carets_on_a_line_shift_it_once() {
    let mut vim = Harness::new("|    ab cd ef\n");
    vim.keys("i");
    vim.carets(&[6, 9]);
    vim.keys("<C-t>");
    assert_eq!(vim.marked(), "        ab| cd| ef\n");
    vim.keys("<C-d><C-d>");
    assert_eq!(vim.marked(), "ab| cd| ef\n");
    let mut vim = Harness::new("|    ab cd ef\n");
    vim.keys("i");
    vim.carets(&[6, 9]);
    vim.keys("<C-u>");
    assert_eq!(vim.marked(), "    | ef\n");
    let mut vim = Harness::new("|    ab cd ef\n");
    vim.keys("i");
    vim.carets(&[6, 7]);
    vim.keys("<C-w>");
    assert_eq!(vim.marked(), "    |cd ef\n");
}

// `Ctrl-O` のあとの `".p` `".P` と `~`

cases! {
    dot_register_put_after_ctrl_o_keeps_typing: "fo|o\n", "ixy<C-o>\".pz<Esc>" => "foxyox|zy\n";
    dot_register_put_before_after_ctrl_o_keeps_typing: "fo|o\n", "ixy<C-o>\".Pz<Esc>" => "foxyx|zyo\n";
    dot_register_put_at_the_line_end_after_ctrl_o_keeps_typing: "fo|o\n", "Axy<C-o>\".pz<Esc>" => "fooxyxy|z\n";
    dot_register_put_after_ctrl_o_goes_after_the_typed_enter: "|ab\n", "i<CR><C-o>\".Px<Esc>" => "\n\n|xab\n";
    ctrl_o_and_esc_without_typing_keep_the_dot_register: "abc|def\n", "i0<C-o>l<Esc>\".p" => "abc0d|0ef\n";
    join_with_an_empty_line_after_ctrl_o_types_at_the_line_end: "ab|c\n\nd\n", "i<C-o>gJy<Esc>" => "abc|y\nd\n";
    join_in_visual_after_ctrl_o_types_at_the_line_end: "a|bc\n\nd\n", "i<C-o>vjJy<Esc>" => "abc|y\nd\n";
    screen_row_end_after_ctrl_o_goes_past_the_text: "a|bc\n", "i<C-o>g$Z<Esc>" => "abc|Z\n";
    screen_row_end_after_ctrl_o_keeps_the_column_past_the_text: "a|bc\nabcdefgh\n", "i<C-o>g$<C-o>jZ<Esc>" => "abc\nabc|Zdefgh\n";
    indent_to_the_screen_row_end_after_ctrl_o: "a|bc\n", "i<C-o>>g$Z<Esc>" => "   |Z abc\n";
    indent_to_the_line_end_after_ctrl_o: "a|bc\n", "i<C-o>>$Z<Esc>" => "    abc|Z\n";
    outdent_to_the_screen_row_end_after_ctrl_o: "  a|bc\n", "i<C-o><g$Z<Esc>" => "abc|Z\n";
    tilde_at_the_line_end_after_ctrl_o_goes_past_the_text: "fo|o\n", "A<C-o>~x<Esc>" => "foO|x\n";
    tilde_on_the_last_character_after_ctrl_o_goes_past_the_text: "fo|o\n", "i<C-o>~x<Esc>" => "foO|x\n";
    tilde_with_a_count_to_the_line_end_after_ctrl_o_goes_past_the_text: "f|oo\n", "i<C-o>5~x<Esc>" => "fOO|x\n";
}

/// Tab でタブを入れる設定なら、字下げのタブをそのまま新しい行に入れる
#[test]
fn enter_keeps_a_tab_indent_when_tab_types_a_tab() {
    let settings = Settings {
        tab_input: TabInput::Tab,
        ..Settings::default()
    };
    let mut vim = Harness::with_settings("\tfoo| bar\n", settings);
    vim.keys("i<CR>x<Esc>");
    assert_eq!(vim.marked(), "\tfoo\n\t|xbar\n");
}
