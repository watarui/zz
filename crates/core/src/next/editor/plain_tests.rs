//! Vim を切っているときの打鍵と、Markdown のリスト（置き換えの決まりそのものは `transform::lists` のテスト）

use super::tests::{cursors, editor_with, keys, marked, one, plain, text};
use super::{Editing, Editor, KeyStyle, Taken};
use crate::mode::ModeKind;
use crate::next::state::Settings;
use crate::transform::lists::Lists;

/// Vim を切った、言語が Markdown のエディタ
fn markdown(marked: &str) -> Editor {
    let settings = Settings {
        lists: Lists::Markdown,
        ..Settings::default()
    };
    let mut editor = editor_with(marked, settings);
    editor.set_key_style(KeyStyle::Plain);
    editor.place_cursor(marked.find('|').unwrap_or(0));
    editor
}

#[test]
fn characters_are_typed_as_they_are() {
    let mut editor = plain("|");
    assert_eq!(keys(&mut editor, "ix"), Taken::Editor);
    assert_eq!(text(&editor), "ix");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert!(editor.accepts_composition());
}

/// 続けて打った文字は、元に戻す 1 段になる
#[test]
fn typed_characters_are_undone_together() {
    let mut editor = plain("|");
    keys(&mut editor, "abc");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "");
}

#[test]
fn arrows_home_and_end_move() {
    let mut editor = plain("a|bc\ndef");
    keys(&mut editor, "<Down>");
    assert_eq!(marked(&editor), "abc\nd|ef");
    keys(&mut editor, "<End>");
    assert_eq!(marked(&editor), "abc\ndef|");
    keys(&mut editor, "<Home><Left>");
    assert_eq!(marked(&editor), "abc|\ndef");
}

#[test]
fn backspace_and_delete_erase_a_character() {
    let mut editor = plain("ab|cd");
    keys(&mut editor, "<BS><Del>");
    assert_eq!(marked(&editor), "a|d");
}

/// Enter は、カーソルの後ろの空白を残し、行の字下げを次の行にも入れる
#[test]
fn enter_keeps_the_indent_and_the_blanks_after_the_cursor() {
    let mut editor = plain("  a|  b");
    keys(&mut editor, "<CR>");
    assert_eq!(marked(&editor), "  a\n  |  b");
}

#[test]
fn tab_inserts_the_indent_width() {
    let mut editor = plain("a|b");
    keys(&mut editor, "<Tab>");
    assert_eq!(marked(&editor), "a    |b");
}

#[test]
fn tab_with_a_selection_is_not_taken() {
    let mut editor = plain("|ab");
    editor.select(&one(0, 1));
    assert_eq!(keys(&mut editor, "<Tab>"), Taken::Nobody);
    assert_eq!(text(&editor), "ab");
}

#[test]
fn shift_arrows_extend_the_selection() {
    let mut editor = plain("|abc");
    keys(&mut editor, "<S-Right><S-Right>");
    assert_eq!(editor.selection(), 0..2);
    keys(&mut editor, "x");
    assert_eq!(text(&editor), "xc");
}

#[test]
fn escape_is_not_taken() {
    let mut editor = plain("|abc");
    assert_eq!(keys(&mut editor, "<Esc>"), Taken::Nobody);
}

#[test]
fn every_cursor_types_and_erases() {
    let mut editor = plain("|ab\ncd");
    editor.select(&cursors(&[1, 4]));
    keys(&mut editor, "xy<BS><Del>");
    assert_eq!(text(&editor), "ax\ncx");
    assert_eq!(editor.block_selections(), [2..2, 5..5]);
}

#[test]
fn every_cursor_breaks_its_line() {
    let mut editor = plain("| a\n b");
    editor.select(&cursors(&[2, 5]));
    keys(&mut editor, "<CR>");
    assert_eq!(text(&editor), " a\n \n b\n ");
}

#[test]
fn every_cursor_moves() {
    let mut editor = plain("|ab\ncd");
    editor.select(&cursors(&[1, 4]));
    keys(&mut editor, "<Left>");
    assert_eq!(editor.block_selections(), [0..0, 3..3]);
}

// MARK: リスト

/// Enter は項目を続け（番号は進める）、Tab・Shift-Tab は字下げを変え、記号だけの項目の Enter は項目を終える
#[test]
fn enter_and_tabs_work_on_items() {
    let mut editor = markdown("1. cat|\n");
    keys(&mut editor, "<CR>dog<Tab>");
    assert_eq!(marked(&editor), "1. cat\n   2. dog|\n");
    keys(&mut editor, "<S-Tab>");
    assert_eq!(marked(&editor), "1. cat\n2. dog|\n");
    keys(&mut editor, "<CR><CR>");
    assert_eq!(text(&editor), "1. cat\n2. dog\n\n");
}

/// 上の項目で字下げの行き先を決め、下の項目で番号を決める（前後の行を読む）
#[test]
fn the_items_around_decide_the_depth_and_the_number() {
    let mut editor = markdown("1. cat\n- dog|\n");
    keys(&mut editor, "<Tab>");
    assert_eq!(text(&editor), "1. cat\n   - dog\n");
    let mut editor = markdown("1. cat|\n1. dog\n");
    keys(&mut editor, "<CR>owl");
    assert_eq!(text(&editor), "1. cat\n1. owl\n1. dog\n");
}

#[test]
fn other_languages_keep_the_plain_keys() {
    let mut editor = plain("- cat|\n");
    keys(&mut editor, "<CR>dog");
    assert_eq!(text(&editor), "- cat\ndog\n");
}

#[test]
fn a_list_key_is_undone_at_once() {
    let mut editor = markdown("- |\n");
    keys(&mut editor, "cat<CR>");
    assert_eq!(text(&editor), "- cat\n- \n");
    editor.undo_outside_vim();
    assert_eq!(text(&editor), "- cat\n");
}

/// 当てるのは主のカーソルの行だけで、ほかのカーソルは消える
#[test]
fn only_the_primary_cursor_continues_the_item() {
    let mut editor = markdown("|- a\n- b\n");
    editor.select(&cursors(&[3, 7]));
    keys(&mut editor, "<CR>");
    assert_eq!(text(&editor), "- a\n- \n- b\n");
    assert_eq!(editor.buffer().selections().as_slice().len(), 1);
}

/// 選択があれば、ふつうの改行
#[test]
fn a_selection_is_replaced_by_a_plain_line_break() {
    let mut editor = markdown("|- cat\n");
    editor.select(&one(2, 5));
    keys(&mut editor, "<CR>");
    assert_eq!(text(&editor), "- \n\n");
}

#[test]
fn read_only_blocks_list_keys() {
    let mut editor = markdown("- cat|\n");
    editor.set_editing(Editing::Blocked);
    assert_eq!(keys(&mut editor, "<CR>"), Taken::Blocked);
    assert_eq!(text(&editor), "- cat\n");
}
