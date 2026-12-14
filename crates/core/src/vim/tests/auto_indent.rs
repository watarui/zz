//! 自動で入れた字下げの後始末（Vim の 'autoindent' と同じ）。
//!
//! `o` `O` `cc` `S` は前の行の字下げを入れて Insert モードに入る。何も打たずに抜けたら、その字下げを消す
//! （空の行に空白を残さない）。何も打たずに改行したら、その行の字下げを消して新しい行へ移す。
//! 打った・カーソルを動かしたら、もう消さない。

use super::Harness;
use crate::text::TextSource as _;
use crate::vim::ModeKind;

#[test]
fn leaving_an_untouched_auto_indent_removes_it() {
    let mut vim = Harness::new("    a|bc\nd");
    vim.keys("o<Esc>");
    assert_eq!(vim.marked(), "    abc\n|\nd");
    let mut vim = Harness::new("    a|bc");
    vim.keys("O<Esc>");
    assert_eq!(vim.marked(), "|\n    abc");
    let mut vim = Harness::new("x\n\ta|bc\ny");
    vim.keys("cc<Esc>");
    assert_eq!(vim.marked(), "x\n|\ny");
    let mut vim = Harness::new("x\n  a|bc\ny");
    vim.keys("S<Esc>");
    assert_eq!(vim.marked(), "x\n|\ny");
}

/// `jk` で抜けても同じ（打った `j` を消してから、字下げを消す）
#[test]
fn leaving_with_jk_also_removes_an_untouched_auto_indent() {
    let mut vim = Harness::new("    a|bc");
    vim.keys_with_interval("ojk", 50);
    assert_eq!(vim.marked(), "    abc\n|");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn typed_text_keeps_the_auto_indent() {
    let mut vim = Harness::new("    a|bc");
    vim.keys("ox<Esc>");
    assert_eq!(vim.marked(), "    abc\n    |x");
    // 脱出シーケンスの 1 文字目に見えた `j` も、続けて抜けなければ打った文字
    let mut vim = Harness::new("    a|bc");
    vim.keys_with_interval("oj<Esc>", 50);
    assert_eq!(vim.marked(), "    abc\n    |j");
    // 打った空白も残す
    let mut vim = Harness::new("  a|bc");
    vim.keys("o <Esc>");
    assert_eq!(vim.text().whole(), "  abc\n   ");
}

/// 矢印でカーソルを動かしたら、もう消さない（Vim と同じ）
#[test]
fn moving_the_cursor_keeps_the_auto_indent() {
    let mut vim = Harness::new("    a|bc");
    vim.keys("o<Left><Esc>");
    assert_eq!(vim.text().whole(), "    abc\n    ");
}

/// 字下げを Backspace で減らしただけなら、まだ何も打っていない
#[test]
fn backspace_alone_still_removes_the_auto_indent() {
    let mut vim = Harness::new("    a|bc");
    vim.keys("o<BS><Esc>");
    assert_eq!(vim.marked(), "    abc\n|");
    // 字下げが残っていても消す（Neovim で確かめた）
    let mut vim = Harness::new("        |a");
    vim.keys("o<BS><Esc>");
    assert_eq!(vim.marked(), "        a\n|");
}

/// 字下げを入れない入り方（`i` `A` など）では、空白だけの行でも消さない
#[test]
fn other_ways_into_insert_mode_leave_blank_lines_alone() {
    let mut vim = Harness::new("a\n  |  \nb");
    vim.keys("i<Esc>");
    assert_eq!(vim.text().whole(), "a\n    \nb");
    vim.keys("A<Esc>");
    assert_eq!(vim.text().whole(), "a\n    \nb");
}

/// 何も打たずに改行したら、改行した行の字下げを消す（字下げは新しい行へ移る）
#[test]
fn breaking_an_untouched_auto_indent_moves_it_to_the_new_line() {
    let mut vim = Harness::new("    a|bc");
    vim.keys("o<CR>x<Esc>");
    assert_eq!(vim.marked(), "    abc\n\n    |x");
    // 続けて改行しても、空の行に空白を残さない
    let mut vim = Harness::new("    a|bc");
    vim.keys("o<CR><CR><Esc>");
    assert_eq!(vim.marked(), "    abc\n\n\n|");
    // エディタが Enter で入れた字下げも同じ
    let mut vim = Harness::new("    a|bc");
    vim.keys("A<CR><CR>x<Esc>");
    assert_eq!(vim.marked(), "    abc\n\n    |x");
}

/// 打った行や、字下げのない行の改行はエディタに任せる（Vim は受け取らない）
#[test]
fn breaking_a_typed_line_is_left_to_the_editor() {
    let mut vim = Harness::new("    a|bc");
    vim.keys("ox");
    vim.keys("<CR>");
    assert!(!vim.last_handled);
    let mut vim = Harness::new("a|bc");
    vim.keys("o<CR>");
    assert!(!vim.last_handled);
    assert_eq!(vim.text().whole(), "abc\n\n");
}

/// `.` で繰り返しても、改行した行の字下げを消す
#[test]
fn repeating_a_break_after_open_line_also_removes_the_indent() {
    let mut vim = Harness::new("    a|bc\n    d");
    vim.keys("o<CR>x<Esc>");
    assert_eq!(vim.text().whole(), "    abc\n\n    x\n    d");
    vim.keys("j.");
    assert_eq!(vim.text().whole(), "    abc\n\n    x\n    d\n\n    x");
}

/// `.` で繰り返しても同じ（何も打たなかった `o` は字下げを消し、打った `o` は残す）
#[test]
fn repeating_follows_the_same_rule() {
    let mut vim = Harness::new("    a|bc\n    d");
    vim.keys("o<Esc>j.");
    assert_eq!(vim.text().whole(), "    abc\n\n    d\n");
    let mut vim = Harness::new("  a|bc\n  d");
    vim.keys("o <Esc>jj.");
    assert_eq!(vim.text().whole(), "  abc\n   \n  d\n   ");
}

/// 矩形の `A` `$A` `c` で入力している途中に改行し、何も打たずに抜けたら、入った字下げを消す（改行したら、
/// ほかの行には入れない）。期待値は Neovim（`nvim --clean --headless`）で確かめた
#[test]
fn a_break_in_a_block_insert_also_removes_an_untouched_indent() {
    const TEXT: &str = "    |ab\n    cd\nxy";
    for (keys, after) in [
        ("<C-v>j$A<CR><Esc>", "    ab\n|\n    cd\nxy"),
        ("l<C-v>jA<CR><Esc>", "    ab\n|\n    cd\nxy"),
        ("<C-v>lA<CR><Esc>", "    ab\n|\n    cd\nxy"),
        ("<C-v>j$Ax<CR><Esc>", "    abx\n|\n    cd\nxy"),
        ("l<C-v>jc<CR><Esc>", "    a\n|\n    c\nxy"),
        ("<C-v>jlcx<CR><Esc>", "    x\n|\n    \nxy"),
        // 続けて改行したら、前の行の字下げも消す
        ("<C-v>j$A<CR><CR><Esc>", "    ab\n\n|\n    cd\nxy"),
        // 抜けたあとの上下は、消した字下げの後ろの列から
        ("<C-v>j$A<CR><Esc>j", "    ab\n\n    |cd\nxy"),
        // 打ったら残す。行の途中で改行したら、後ろの文字があるので残す
        ("<C-v>j$A<CR>x<Esc>", "    ab\n    |x\n    cd\nxy"),
        ("<C-v>jA<CR><Esc>", "    a\n   | b\n    cd\nxy"),
        ("<C-v>jI<CR><Esc>", "    \n   | ab\n    cd\nxy"),
        // `.` で繰り返しても同じ
        ("<C-v>j$A<CR><Esc>.", "    ab\n\n|\n    cd\nxy"),
    ] {
        let mut vim = Harness::new(TEXT);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?}");
    }
}
