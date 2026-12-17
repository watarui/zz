//! 読み取り専用（`Editing::Blocked`）: テキストとレジスタを変えるコマンドと、打つモードに入るコマンドを止める

use crate::mode::ModeKind;
use crate::next::harness::Harness;
use crate::next::machine::{Editing, Taken};

fn read_only(marked: &str) -> Harness {
    let mut vim = Harness::new(marked);
    vim.editing = Editing::Blocked;
    vim
}

#[test]
fn i_does_not_start_typing() {
    let mut vim = read_only("|ab\n");
    vim.keys("i");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.last, Taken::Blocked);
    vim.keys("x");
    assert_eq!(vim.marked(), "|ab\n");
}

#[test]
fn dd_changes_neither_the_text_nor_the_registers() {
    let mut vim = read_only("|ab\n");
    vim.keys("dd");
    assert_eq!(vim.marked(), "|ab\n");
    assert_eq!(vim.register('"').as_deref(), None);
    assert_eq!(vim.last, Taken::Blocked);
}

#[test]
fn motions_and_yanks_pass() {
    let mut vim = read_only("|ab cd\n");
    vim.keys("w");
    assert_eq!(vim.last, Taken::Done);
    vim.keys("yiw");
    assert_eq!(vim.marked(), "ab |cd\n");
    assert_eq!(vim.register('"').as_deref(), Some("cd"));
}

#[test]
fn undo_is_blocked() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("x");
    vim.editing = Editing::Blocked;
    vim.keys("u");
    assert_eq!(vim.marked(), "|b\n");
    assert_eq!(vim.last, Taken::Blocked);
}

/// マクロの記録は通る。流した中の変更は止まり、マクロもそこで止まる
#[test]
fn a_macro_stops_at_a_change() {
    let mut vim = read_only("|a b c\n");
    vim.keys("qawxwq");
    assert_eq!(vim.marked(), "a b |c\n");
    vim.keys("0@a");
    assert_eq!(vim.marked(), "a |b c\n");
    assert_eq!(vim.last, Taken::Blocked);
}

#[test]
fn dot_is_blocked() {
    let mut vim = Harness::new("|a b c\n");
    vim.keys("dw");
    vim.editing = Editing::Blocked;
    vim.keys(".");
    assert_eq!(vim.marked(), "|b c\n");
    assert_eq!(vim.last, Taken::Blocked);
}

/// 打つモードの途中で読み取り専用になったら、打つキーは止まり、Esc で抜けられる
#[test]
fn typing_can_be_left_after_becoming_read_only() {
    let mut vim = Harness::new("  |ab\n");
    vim.keys("o");
    vim.editing = Editing::Blocked;
    vim.keys("x");
    assert_eq!(vim.last, Taken::Blocked);
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.text(), "  ab\n  \n");
}

/// 回数付きの入力の途中で読み取り専用になっても、Esc 1 回で抜ける（残りの回数は断られて止まる）
#[test]
fn a_counted_insert_can_be_left_after_becoming_read_only() {
    let mut vim = Harness::new("|ab\n");
    vim.keys("3ix");
    vim.editing = Editing::Blocked;
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.last, Taken::Blocked);
    assert_eq!(vim.text(), "xab\n");
}
