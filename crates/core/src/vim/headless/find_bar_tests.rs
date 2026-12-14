//! 画面のないエディタの、検索バーからの入口: 一致を選ぶ・一致を置き換える（Vim には選択が変わったと知らせない）

use super::{Editing, HeadlessEditor, Taken};
use crate::config::KeyStyle;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::RopeText;
use crate::vim::{ModeKind, Settings};

fn editor(text: &str) -> HeadlessEditor {
    HeadlessEditor::new(RopeText::new(text), 0, Settings::default())
}

/// Vim を切った画面のないエディタ
fn plain(text: &str) -> HeadlessEditor {
    let mut editor = editor(text);
    editor.set_key_style(KeyStyle::Plain);
    editor
}

fn text(editor: &HeadlessEditor) -> String {
    editor.text().rope().to_string()
}

/// キーを順に押す。`<Esc>` と Ctrl の付いた文字（`<C-o>`）は 1 つのキー、ほかは文字
fn type_keys(editor: &mut HeadlessEditor, keys: &str) {
    let mut rest = keys;
    while let Some(first) = rest.chars().next() {
        let (key, modifier, after) = if let Some(after) = rest.strip_prefix("<Esc>") {
            (Key::Escape, Modifier::None, after)
        } else if let Some(after) = rest.strip_prefix("<C-o>") {
            (Key::Char('o'), Modifier::Control, after)
        } else {
            (Key::Char(first), Modifier::None, &rest[first.len_utf8()..])
        };
        editor.press(KeyInput {
            key,
            modifier,
            at: Millis(0),
        });
        rest = after;
    }
}

// ---- 一致を選ぶ ----

/// Normal モードで一致を選ぶと、選択は一致、描くカーソルは一致の頭。Vim は Normal モードのまま、次のキーは一致の
/// 頭に効く（Neovim の `/two<CR>x` と同じ）
#[test]
fn selecting_a_match_in_normal_mode_puts_the_cursor_at_its_head() {
    let mut editor = editor("one\nthree two\n");
    editor.select_match(10..13);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.selection(), 10..13);
    assert_eq!(editor.shown_cursor(), 10);
    type_keys(&mut editor, "x");
    assert_eq!(text(&editor), "one\nthree wo\n");
}

/// Visual モードから一致を選ぶと、Visual モードを抜けて Normal モードになる。次のキーは一致の頭から。`gv` は抜ける
/// 前の選択を選び直す
#[test]
fn selecting_a_match_from_visual_mode_returns_to_normal_mode() {
    let mut editor = editor("one\nx\nthree two\n");
    type_keys(&mut editor, "Vj");
    assert_eq!(editor.mode(), ModeKind::VisualLine);
    editor.select_match(12..15);
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.selection(), 12..15);
    assert_eq!(editor.shown_cursor(), 12);
    type_keys(&mut editor, "x");
    assert_eq!(text(&editor), "one\nx\nthree wo\n");
    type_keys(&mut editor, "gv");
    assert_eq!(editor.mode(), ModeKind::VisualLine);
    assert_eq!(editor.selection(), 0..6);
}

/// Insert モードの `Ctrl-O` から入った Visual モードで一致を選ぶと、Insert モードへ戻る（`Ctrl-O` のコマンドの待ちを
/// 残さない）。打つ文字は一致を置き換え、元に戻す 1 段になる
#[test]
fn selecting_a_match_from_visual_mode_entered_with_ctrl_o_returns_to_insert_mode() {
    let mut editor = editor("one\nx\nthree two\n");
    type_keys(&mut editor, "i<C-o>vj");
    assert_eq!(editor.mode(), ModeKind::Visual);
    editor.select_match(12..15);
    assert_eq!(editor.mode(), ModeKind::Insert);
    assert_eq!(editor.vim().pending_keys(), "");
    assert_eq!(editor.selection(), 12..15);
    type_keys(&mut editor, "ZZ<Esc>");
    assert_eq!(text(&editor), "one\nx\nthree ZZ\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
    type_keys(&mut editor, "u");
    assert_eq!(text(&editor), "one\nx\nthree two\n");
}

/// Vim を切っていれば、カーソルは一致の後ろ（選択の動く側の端）。描くカーソル（ステータスバーの行と列）もそこ
#[test]
fn selecting_a_match_with_vim_off_puts_the_cursor_after_it() {
    let mut editor = plain("one\nthree two\n");
    editor.select_match(10..13);
    assert_eq!(editor.selection(), 10..13);
    assert_eq!(editor.buffer().selections().primary().head(), 13);
    assert_eq!(editor.shown_cursor(), 13);
}

/// Insert モードで打っている途中に一致を選んだら、入力を区切る（選ぶ前と後の入力は、別々に戻る）
#[test]
fn selecting_a_match_while_typing_cuts_the_undo_step() {
    let mut editor = editor("ab cd\n");
    type_keys(&mut editor, "Axy");
    editor.select_match(0..0);
    type_keys(&mut editor, "z<Esc>");
    assert_eq!(text(&editor), "zab cdxy\n");
    type_keys(&mut editor, "u");
    assert_eq!(text(&editor), "ab cdxy\n");
}

// ---- 一致を置き換える ----

/// 置き換えは元に戻す 1 回分。Normal モードでは、置き換えた文字の後ろが行末なら行の最後の文字へ置く
#[test]
fn replacing_a_match_is_one_undo_step() {
    let mut editor = editor("x cat\n");
    let pressed = editor.replace_match(2..5, "dog");
    assert_eq!(pressed.taken, Taken::Editor);
    assert_eq!(text(&editor), "x dog\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.shown_cursor(), 4);
    type_keys(&mut editor, "u");
    assert_eq!(text(&editor), "x cat\n");
}

/// Visual モードで置き換えると、Visual モードを抜けて Normal モードになり、置ける所（行の最後の文字）へ
#[test]
fn replacing_a_match_from_visual_mode_returns_to_normal_mode() {
    let mut editor = editor("x cat\n");
    type_keys(&mut editor, "wviw");
    assert_eq!(editor.mode(), ModeKind::Visual);
    editor.replace_match(2..5, "dog");
    assert_eq!(text(&editor), "x dog\n");
    assert_eq!(editor.mode(), ModeKind::Normal);
    assert_eq!(editor.shown_cursor(), 4);
    type_keys(&mut editor, "x");
    assert_eq!(text(&editor), "x do\n");
}

/// 置き換えた文字の後ろが、改行で終わるテキストの後ろの空の行なら、Vim ではそこに入らず最後の行の行頭へ
#[test]
fn replacing_a_match_keeps_the_cursor_off_the_trailing_line() {
    let mut editor = editor("cat\n");
    editor.replace_match(2..4, "\n");
    assert_eq!(text(&editor), "ca\n");
    assert_eq!(editor.shown_cursor(), 0);
}

/// Vim を切っていれば、カーソルは置き換えた文字の後ろ
#[test]
fn replacing_a_match_with_vim_off_puts_the_cursor_after_it() {
    let mut editor = plain("x cat\n");
    editor.replace_match(2..5, "dog");
    assert_eq!(text(&editor), "x dog\n");
    assert_eq!(editor.selection(), 5..5);
}

/// Insert モードで打っている途中に置き換えても、置き換えは打った分とも、あとで打つ分とも別の段。`.` は置き換えた
/// あとに打った分だけを繰り返す
#[test]
fn replacing_while_typing_repeats_only_what_was_typed_after_it() {
    let mut editor = editor("foo bar\nbaz\n");
    type_keys(&mut editor, "Axy");
    editor.replace_match(0..3, "fooooo");
    editor.select_match(0..0);
    assert_eq!(editor.mode(), ModeKind::Insert);
    type_keys(&mut editor, "z<Esc>j.");
    assert_eq!(text(&editor), "zfooooo barxy\nzbaz\n");
    type_keys(&mut editor, "uu");
    assert_eq!(text(&editor), "fooooo barxy\nbaz\n");
    type_keys(&mut editor, "u");
    assert_eq!(text(&editor), "foo barxy\nbaz\n");
}

/// 止めていれば置き換えず、選択も動かさない
#[test]
fn replacing_a_match_in_a_read_only_editor_is_blocked() {
    let mut editor = editor("cat cat\n");
    editor.select_match(0..3);
    editor.set_editing(Editing::Blocked);
    assert_eq!(editor.replace_match(0..3, "dog").taken, Taken::Blocked);
    assert_eq!(text(&editor), "cat cat\n");
    assert_eq!(editor.selection(), 0..3);
}
