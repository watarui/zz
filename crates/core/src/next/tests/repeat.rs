//! `.`（最後の変更をくり返す）

use crate::next::harness::Harness;

cases! {
    dot_repeats_a_delete: "|a b c d\n", "dw." => "|c d\n";
    dot_repeats_an_insert: "|ab\n", "ix<Esc>l." => "x|xab\n";
    dot_repeats_a_change: "|a b\n", "cwfoo<Esc>w." => "foo fo|o\n";
    a_count_on_dot_replaces_the_count: "|a b c d e f g h i j k l m\n", "2d3w4." => "|k l m\n";
    a_count_on_dot_is_kept: "|a b c d e f g h i j k l m\n", "2d3w4.." => "|\n";
    dot_repeats_an_open_line_with_a_count: "|ab\n", "3ox<Esc>j." => "ab\nx\nx\nx\nx\nx\n|x\n";
    dot_repeats_a_counted_insert: "|ab\n", "3ix<Esc>." => "xxxx|xxab\n";
    a_count_on_dot_of_an_insert_is_kept: "|\n", "i}<Esc>3.." => "}}}}|}}}\n";
    dot_retypes_a_tab_at_its_column: "|ab\ncd\n", "i<Tab>x<Esc>jl." => "    xab\nc   |xd\n";
    dot_retypes_a_backspace: "ab|c\nabc\n", "ix<BS>y<Esc>j." => "abyc\nab|yc\n";
    dot_after_ctrl_o_repeats_the_rest: "|abc\n", "ix<C-o>ly<Esc>$." => "xayb|yc\n";
    dot_after_ctrl_o_without_typing_repeats_the_part_before: "|abcdef\n", "ix<C-o>l<Esc>$." => "xabcde|xf\n";
    dot_after_ctrl_o_without_typing_keeps_the_count: "|abcdef\n", "2Ix<C-o>$<Esc>0." => "x|xxabcdef\n";
    dot_after_ctrl_o_without_typing_keeps_an_open_line: "ab|c\n", "O<C-o>l<Esc>." => "|\n\nabc\n";
    dot_after_a_change_by_ctrl_o_repeats_the_change: "ab|cdefg\n", "I<C-o>x<Esc>3." => "|efg\n";
    dot_after_gi_inserts_at_the_cursor: "a|bc\ndef\n", "iy<Esc>jgiz<Esc>j0." => "ayzbc\n|zdef\n";
    dot_repeats_the_keys_of_a_visual_selection: "|abc defgh xyz\n", "viwdw." => " | xyz\n";
    dot_reselects_inside_quotes: "\"|bc\"\n\"fghij\"\n", "vi\"dj0." => "\"\"\n\"|\"\n";
    dot_repeats_a_visual_find: "|abxcdefxgh\n", "vfxd0." => "|gh\n";
    dot_repeats_a_visual_change: "|abc abc\n", "viwcx<Esc>w." => "x |x\n";
    dot_repeats_a_block_insert: "|ab\ncd\nef\ngh\n", "<C-v>jIx<Esc>jj." => "xab\nxcd\n|xef\nxgh\n";
    dot_steps_through_numbered_registers: "|a\nb\nc\nd\n", "dddddd\"1p.." => "d\nc\nb\n|a\n";
    dot_repeats_a_put: "|ab\n", "yl3p." => "aaaaaa|ab\n";
    dot_repeats_replace_char: "|abcd\n", "2rxll." => "xxc|d\n";
    dot_repeats_join: "|a\nb\nc\nd\n", "Jj." => "a b\nc| d\n";
    dot_repeats_indent: "|a\nb\n", ">>j." => "    a\n|    b\n";
    dot_repeats_ctrl_a: "|1 1\n", "3<C-a>w." => "4 |4\n";
    dot_repeats_ctrl_r_typed: "|ab cd\n", "yiwA <C-r>\"<Esc>." => "ab cd ab a|b\n";
    a_count_on_a_failed_dot_is_dropped: "|abcdef\n", "r-$3.0." => "|-bcdef\n";
    dot_does_nothing_without_a_change: "|ab\n", "." => "|ab\n";
    undo_after_dot: "|a b c\n", "dw.u" => "|b c\n";
    dot_after_an_arrow_without_typing_repeats_the_part_before: "|ab\n", "ix<Left><Esc>." => "|xxab\n";
    dot_in_ctrl_o_repeats_the_input_cut_by_ctrl_o: "|abc def\n", "xiy<C-o>.z<Esc>" => "y|zybc def\n";
    dot_in_ctrl_o_right_after_entering_repeats_the_empty_input: "|abc def\n", "xi<C-o>.z<Esc>" => "|zbc def\n";
    dot_after_a_change_cut_by_an_arrow_types_the_rest: "|ab cd\n", "wcw<Left>x<Esc>0." => "|xabx \n";
    dot_after_gv_of_a_selection_to_the_line_end_reaches_the_line_end: "a|b\ncdef\nxyz\n", "v$<Esc>gvUj0." => "aB\n|CDEF\nxyz\n";
    dot_after_gv_of_lines_to_the_line_end_reaches_the_line_end: "|ab\ncd\nefgh\nijklmn\n", "vj$<Esc>gvUjj0." => "AB\nCD\n|EFGH\nIJKLMN\n";
}

/// `Ctrl-R` で入れた入力の `.` は、レジスタを読み直す（Neovim は入った文字を打ち直す。違ってよいと決めた）
#[test]
fn dot_reads_the_register_of_ctrl_r_again() {
    let mut vim = Harness::new("|ab cd\n");
    vim.keys("yiwA <C-r>\"<Esc>");
    vim.keys("0wyiw");
    vim.keys(".");
    assert_eq!(vim.marked(), "ab cd ab c|d\n");
}

/// Visual で失敗した動きは、`.` で選び直すキーに入らない（Neovim と同じ）
#[test]
fn dot_skips_a_failed_visual_motion() {
    let mut vim = Harness::new("ab |cd ef\n");
    vim.keys("vkeU");
    assert_eq!(vim.marked(), "ab |CD ef\n");
    vim.keys("w.");
    assert_eq!(vim.marked(), "ab CD |EF\n");
}

/// `.` で選び直すのに失敗したら、変えずに Visual を抜ける（Neovim と同じ）
#[test]
fn dot_leaves_visual_when_reselecting_fails() {
    let mut vim = Harness::new("ab cd (|b\n");
    vim.keys("vBUu0.");
    assert_eq!(vim.marked(), "|ab cd (b\n");
    assert_eq!(vim.mode(), crate::mode::ModeKind::Normal);
}

/// `.` を 1 回押した変更は、`u` 1 回で戻る
#[test]
fn undo_after_dot_of_an_insert() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("3ix<Esc>");
    vim.keys("$.");
    assert_eq!(vim.text(), "xxxaxxxb\n");
    vim.keys("u");
    assert_eq!(vim.text(), "xxxab\n");
}

/// 打つモードの中の矢印で区切ったら、`.` は最後の区切りから打った字だけをくり返す（Neovim は矢印もくり返す）
#[test]
fn dot_after_an_arrow_types_the_last_piece() {
    let mut vim = Harness::new("|abc\n");
    vim.keys("ixy<Left>z<Esc>$.");
    assert_eq!(vim.marked(), "xzyab|zc\n");
}
