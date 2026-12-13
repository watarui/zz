//! 本文の右クリックメニュー。
//!
//! メニューは OS のもの（macOS）で、画面を出さないテストでは開けない。選んだ項目のアクションはフォーカスの
//! ある所へ送られる（`Window::dispatch_action`）ので、ここでも同じようにアクションを送って確かめる
//! （メニューバーの「編集」から選んだときも同じ道を通る）。Vim の Normal モード・Visual モードでは、フォーカスは
//! エディタコンポーネントでなく置き場所にあるので、届いたアクションをエディタコンポーネントへ回せているかが要になる。

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{ClipboardItem, TestAppContext};
use zz_core::vim::ModeKind;

use super::{act, clipboard, keys, message, mode, open, selected, text, text_cursor};
use crate::actions::ToggleReadOnly;

/// 読み取り専用のタブで、テキストを変えようとしたときの知らせ
const READ_ONLY: &str = "Cannot edit: the tab is read-only";

#[gpui_kit::test]
fn copy_copies_the_visual_selection(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "vll");
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
}

#[gpui_kit::test]
fn cut_removes_the_visual_selection_and_copies_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "vll");
    act(cx, Cut);
    assert_eq!(text(&view, cx), " def\n");
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
}

/// Normal モードでは、カーソルの文字の後ろに入れ、貼った最後の文字の上に置く（Neovim の `nvim_paste` と同じ）。
/// 入れたあとのカーソルの位置は Vim も知っている
#[gpui_kit::test]
fn paste_inserts_the_clipboard_after_the_cursor_in_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    keys(cx, "l");
    act(cx, Paste);
    assert_eq!(text(&view, cx), "abxyc\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abxc\n");
}

/// 空の行では行頭に入れる。改行で終わるものを貼ったら、次の行の頭に置く（Neovim と同じ）
#[gpui_kit::test]
fn paste_in_normal_mode_on_an_empty_line_and_with_a_final_newline(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "\nabc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    act(cx, Paste);
    assert_eq!(text(&view, cx), "xy\nabc\n");
    assert_eq!(text_cursor(&view, cx), 1);
    cx.write_to_clipboard(ClipboardItem::new_string("z\n".to_string()));
    keys(cx, "j0");
    act(cx, Paste);
    assert_eq!(text(&view, cx), "xy\naz\nbc\n");
    assert_eq!(text_cursor(&view, cx), 6);
}

/// クリップボードの CRLF と CR だけの改行は、LF にそろえて貼る
#[gpui_kit::test]
fn paste_in_normal_mode_turns_carriage_returns_into_newlines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("x\ry\r\nz".to_string()));
    act(cx, Paste);
    assert_eq!(text(&view, cx), "ax\ny\nzbc\n");
}

#[gpui_kit::test]
fn select_all_selects_the_whole_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    act(cx, SelectAll);
    assert_eq!(selected(&view, cx), 0..8);
}

/// 元に戻すは、ショートカット（`u` や Cmd-Z）と同じく、戻した所の先頭へカーソルを動かす
/// （行末の文字を戻しても、カーソルは改行の上に来ない）
#[gpui_kit::test]
fn undo_moves_the_cursor_to_the_start_of_the_change_like_the_shortcut(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "$x");
    act(cx, Undo);
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(text_cursor(&view, cx), 2);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "ab\n");
}

#[gpui_kit::test]
fn redo_moves_the_cursor_to_the_change_like_the_shortcut(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jxu");
    keys(cx, "gg");
    act(cx, Redo);
    assert_eq!(text(&view, cx), "abc\nef\n");
    assert_eq!(text_cursor(&view, cx), 4);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 読み取り専用のタブでは、テキストを変える項目は効かず、理由を知らせる
#[gpui_kit::test]
fn a_read_only_tab_refuses_undo_cut_and_paste(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "x");
    act(cx, ToggleReadOnly);
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    act(cx, Undo);
    assert_eq!(text(&view, cx), "bc\n");
    assert_eq!(message(&view, cx), (READ_ONLY.to_string(), true));
    keys(cx, "vl");
    act(cx, Cut);
    act(cx, Paste);
    assert_eq!(text(&view, cx), "bc\n");
    assert_eq!(message(&view, cx), (READ_ONLY.to_string(), true));
}

/// 読み取り専用のタブでも、コピーはできる
#[gpui_kit::test]
fn a_read_only_tab_still_allows_copy(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    act(cx, ToggleReadOnly);
    keys(cx, "vl");
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("ab"));
}
