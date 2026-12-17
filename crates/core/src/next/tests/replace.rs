//! Replace モード（`R`）

use crate::mode::ModeKind;
use crate::next::harness::Harness;

cases! {
    r_overwrites_characters: "|abc\n", "Rxy<Esc>" => "x|yc\n";
    r_appends_at_the_line_end: "ab|c\n", "Rxyz<Esc>" => "abxy|z\n";
    backspace_before_the_start_only_moves: "|abc\n", "R<BS><BS>x<Esc>" => "|xbc\n";
    backspace_restores_the_original_characters: "|abc\n", "lRxy<BS><BS><BS>z<Esc>" => "|zbc\n";
    backspace_removes_a_line_break: "|abc\n", "Rx<CR>y<BS><BS>z<Esc>" => "x|zc\n";
    backspace_over_a_line_break_restores_the_dropped_blanks: "'s'| !?\n", "R<CR><BS><Esc>" => "'s|' !?\n";
    backspace_over_the_indent_and_a_line_break_restores_the_dropped_blanks: "  a|b  cd\n", "Rx<CR><BS><BS><Esc>" => "  a|x  cd\n";
    // Enter で入れた字下げの中でも、BS はずらす幅の倍数の列まで戻す（Neovim と同じ）
    backspace_in_the_indent_of_a_line_break_goes_back_a_shift_width: "      a|bc\n", "R<CR><BS>x<Esc>" => "      a\n    |xc\n";
    backspace_twice_in_the_indent_of_a_line_break_removes_it: "      a|bc\n", "R<CR><BS><BS>x<Esc>" => "      a\n|xc\n";
    r_with_a_count_overwrites_again: "|abcdef\n", "2Rxy<Esc>" => "xyx|yef\n";
    backspace_removes_appended_characters: "|abc\n", "Rxyzw<BS><BS><BS><BS><BS>q<Esc>" => "|qbc\n";
    an_arrow_restarts_replacing: "|abc\n", "lR<Left>x<Esc>" => "|xbc\n";
    undo_after_replace: "|abc\n", "Rxy<Esc>u" => "|abc\n";
    enter_does_not_overwrite: "a|bc\n", "Rx<CR>y<Esc>" => "ax\n|y\n";
    tab_overwrites_with_spaces: "|abcdef\n", "Rx<Tab>y<Esc>" => "x   |ydef\n";
    ctrl_w_restores_the_word: "ab |cd ef\n", "Rxyz<C-w>q<Esc>" => "ab |qd ef\n";
    replace_repeats_with_dot: "|abc\n", "Rxy<Esc>$." => "xyx|y\n";
    replace_ctrl_o: "|abcd\n", "Rx<C-o>ly<Esc>" => "xb|yd\n";
    enter_drops_an_untouched_indent: "  | \n", "Rfoo<CR><CR><Up><Esc>" => "  foo\n|\n\n";
    enter_drops_the_blanks_after_the_cursor: "  a|b  cd\n", "Rx<CR>y<Esc>" => "  ax\n  |yd\n";
    enter_in_the_middle_drops_an_untouched_indent: "  a|b  cd\n", "R<CR><CR><Esc>" => "  a\n\n | b  cd\n";
    ctrl_u_stops_at_the_line_start: "|\n", "R  <CR><C-u>x<Esc>" => "  \n|x\n";
    ctrl_u_erases_the_typed_text_first: "|\n", "R  <CR>x<C-u>y<Esc>" => "  \n  |y\n";
    ctrl_u_at_the_line_start_takes_back_the_line_break: "ab|cd\n", "R<CR><C-u>x<Esc>" => "ab|xd\n";
    ctrl_w_at_the_line_start_takes_back_the_line_break: "ab|cd\n", "Ry<CR><C-w>x<Esc>" => "aby|x\n";
    backspace_at_the_text_start_is_not_retyped: "|abc\n", "3R<BS>x<Esc>" => "xx|x\n";
    ctrl_w_at_the_text_start_is_not_retyped: "|abc\n", "3R<C-w>x<Esc>" => "xx|x\n";
    backspace_at_the_line_start_moves_to_the_line_above: "ab\n|cd\n", "R<BS><BS>x<Esc>" => "a|x\ncd\n";
    backspace_in_the_indent_goes_back_a_shift_width: "  |ab\n", "R<BS>x<Esc>" => "|x ab\n";
    backspace_in_the_indent_restores_the_typed_characters: "      |x\n", "Rab<BS><BS><BS>y<Esc>" => "    |y x\n";
    backspace_at_the_text_start_restores_nothing: "|a b\n", "Re\u{301}<BS><BS><Esc>" => "| b\n";
    backspace_after_a_tab_removes_one_space: "|!?\n", "R}<Tab><BS><Esc>" => "} | \n";
    backspace_after_a_tab_restores_the_overwritten_character_last: "|!?\n", "R}<Tab><BS><BS><BS><Esc>" => "|}?\n";
}

/// Replace は主のカーソル 1 つだけ（矩形の選択から入っても 1 つにする）
#[test]
fn replace_keeps_one_caret() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("i");
    vim.carets(&[0, 3]);
    vim.keys("<Esc>R");
    assert_eq!(vim.mode(), ModeKind::Replace);
    vim.keys("x");
    assert_eq!(vim.marked(), "x|b\ncd\n");
}

/// 回数付きの Replace を `jk` で抜けても、残りの回数は Esc で抜けたときと同じに打ち直す（`j` で上書きした文字は
/// 戻したので、BS で戻す文字に数えない）
#[test]
fn an_escape_sequence_leaves_a_counted_replace_like_escape() {
    let settings = crate::next::state::Settings {
        escape_sequences: vec![crate::config::EscapeSequence::new('j', 'k')],
        ..crate::next::state::Settings::default()
    };
    let mut vim = Harness::with_settings("1|\"\n", settings);
    vim.keys("2R<BS>jk");
    assert_eq!(vim.marked(), "|1\"\n");
}

/// `jk` で抜けたときのカーソルは、Esc で抜けたときと同じ
#[test]
fn an_escape_sequence_leaves_replace_like_escape() {
    let settings = crate::next::state::Settings {
        escape_sequences: vec![crate::config::EscapeSequence::new('j', 'k')],
        ..crate::next::state::Settings::default()
    };
    let mut vim = Harness::with_settings("|abcd\n", settings.clone());
    vim.keys("Rxjk");
    assert_eq!(vim.marked(), "|xbcd\n");
    let mut vim = Harness::with_settings("|abcd\n", settings);
    vim.keys("Rjk");
    assert_eq!(vim.marked(), "|abcd\n");
}

/// Enter で足した、何も打っていない字下げは、`jk` で抜けても消す（Esc と同じ。Neovim の Esc も消す）
#[test]
fn an_escape_sequence_after_enter_drops_the_untouched_indent() {
    let settings = crate::next::state::Settings {
        escape_sequences: vec![crate::config::EscapeSequence::new('j', 'k')],
        ..crate::next::state::Settings::default()
    };
    let mut vim = Harness::with_settings("  qux 4|1\n", settings);
    vim.keys("Ra<CR>jk");
    assert_eq!(vim.marked(), "  qux 4a\n|\n");
}

/// 行の途中の Enter のあとの `jk` は、字下げを残す（Esc と同じ。Neovim の Esc も残す）
#[test]
fn an_escape_sequence_after_enter_in_the_middle_keeps_the_indent() {
    let settings = crate::next::state::Settings {
        escape_sequences: vec![crate::config::EscapeSequence::new('j', 'k')],
        ..crate::next::state::Settings::default()
    };
    let mut vim = Harness::with_settings("  qux 4|1\n", settings);
    vim.keys("R<CR>jk");
    assert_eq!(vim.marked(), "  qux 4\n | 1\n");
}
