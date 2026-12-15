//! コピー・切り取り・貼り付けのキー（macOS は Cmd-C / X / V、Linux は Ctrl-Insert / Shift-Delete / Shift-Insert）と、
//! Vim のレジスタ: テキストのタブがクリップボードに書いたものを次のキーの前に読み、Vim が写したときの形（文字・
//! 行・矩形）のまま `p` で貼ること。
//!
//! キーがアプリの割り当てからタブに届くこと（`Root` で包んだウインドウ）は `workspace/ui_tests/clipboard_keys_tests.rs`、
//! アクションを直に送るコピー・切り取り・貼り付けは `ui_tests.rs`。

use std::sync::Arc;

use gpui_kit::TestAppContext;
use zz_core::vim::ModeKind;

use super::super::ClipboardState;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{message, mode, open_plain, open_text, text};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, capture_log, clipboard, clipboard_key, keys, press, set_clipboard};

fn selected(
    tab: &gpui_kit::Entity<super::super::TextTab>,
    cx: &mut gpui_kit::VisualTestContext,
) -> std::ops::Range<usize> {
    tab.read_with(cx, |tab, _| tab.selected())
}

/// 行単位の Visual で切り取ると、行を写して Normal に戻る（カーソルは切り取った行の所に来た行の先頭）。`P` は行で貼る
#[gpui_kit::test]
fn cut_key_in_visual_line_returns_to_normal(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\nghi\n");
    set_clipboard(cx, "old");
    keys(cx, "jV");
    press(cx, &clipboard_key("x"));
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(text(&tab, cx), "abc\nghi\n", "{}", summary(&tab, cx));
    assert_eq!(selected(&tab, cx), 4..4);
    keys(cx, "P");
    assert_eq!(text(&tab, cx), "abc\ndef\nghi\n", "{}", summary(&tab, cx));
}

/// 矩形をアプリのキーで切り取ると、Vim の `p` は矩形で貼る（Vim のキーで切り取ったときと同じ。期待値は Neovim の
/// `l<C-v>jld$p` で確かめた）
#[gpui_kit::test]
fn cut_block_is_put_as_a_block_by_vim(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\nefgh\n");
    set_clipboard(cx, "old");
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("x"));
    keys(cx, "$p");
    assert_eq!(text(&tab, cx), "adbc\nehfg\n", "{}", summary(&tab, cx));
}

/// 矩形をアプリのキーで写しても、Vim の `p` は矩形で貼る（期待値は Neovim の `l<C-v>jly<Esc>gg$p` で確かめた）
#[gpui_kit::test]
fn copied_block_is_put_as_a_block_by_vim(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\nefgh\n");
    set_clipboard(cx, "old");
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>gg$p");
    assert_eq!(text(&tab, cx), "abcdbc\nefghfg\n", "{}", summary(&tab, cx));
}

/// 改行まで選んだ文字単位の選択（`v$`）をアプリのキーで切り取っても、Vim の `p` は文字単位で貼る（行単位にしない。
/// 期待値は Neovim の `v$d$p` で確かめた）
#[gpui_kit::test]
fn cut_characters_through_the_newline_are_put_as_characters_by_vim(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "ab\ncd\nef\n");
    set_clipboard(cx, "old");
    keys(cx, "v$");
    press(cx, &clipboard_key("x"));
    keys(cx, "$p");
    assert_eq!(text(&tab, cx), "cdab\n\nef\n", "{}", summary(&tab, cx));
}

/// Visual で写したものを、Normal で貼り付けのキーで貼る（別の所に 1 回だけ入る。カーソルの文字の後ろ）
#[gpui_kit::test]
fn copied_visual_selection_pastes_once_elsewhere(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\n");
    set_clipboard(cx, "old");
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>j0");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&tab, cx), "abc\ndabcef\n", "{}", summary(&tab, cx));
}

/// Visual でキーで写したものは、次のキーの前に読み直されて Vim の `P` で貼れる
#[gpui_kit::test]
fn copied_visual_selection_is_put_by_vim(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\n");
    set_clipboard(cx, "old");
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>j0P");
    assert_eq!(text(&tab, cx), "abc\nabcdef\n", "{}", summary(&tab, cx));
}

/// Wayland では、書いた直後のクリップボードを読むと、デスクトップから知らせが届くまで書く前の中身が返る。
/// 書いた直後には読まず、次のキーの前に読む（知らせはキーより先に届く）ので、`P` は写したものを貼る
#[gpui_kit::test]
fn copied_visual_selection_is_put_even_if_the_clipboard_lags(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Some(super::untitled_session("abc\ndef\n"));
    let (workspace, cx) = open_window(cx, &host, session, text_pane_config());
    let tab = selected_tab(&workspace, cx);
    set_clipboard(cx, "old");
    host.lag_clipboard(Some("old"));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    host.lag_clipboard(None);
    keys(cx, "<esc>j0P");
    assert_eq!(text(&tab, cx), "abc\nabcdef\n", "{}", summary(&tab, cx));
}

/// `:` のパレットを開いたまま、このタブでコピーした（読んでいない印だけを立てる）あとでも、確定した `:norm p` は
/// コピーしたものを貼る
#[gpui_kit::test]
fn norm_put_submitted_on_the_command_line_reads_the_clipboard_first(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "yy:norm p");
    set_clipboard(cx, "new");
    tab.update(cx, |tab, _| tab.clipboard = ClipboardState::Unread);
    keys(cx, "<enter>");
    assert_eq!(text(&tab, cx), "anewbc\n", "{}", summary(&tab, cx));
}

/// `:` のパレットを開いたまま、このタブでコピーしたあとでも、確定した `:reg` はコピーしたものを見せる
#[gpui_kit::test]
fn registers_submitted_on_the_command_line_read_the_clipboard_first(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "yy:reg");
    set_clipboard(cx, "new");
    tab.update(cx, |tab, _| tab.clipboard = ClipboardState::Unread);
    keys(cx, "<enter>");
    let shown = message(&tab, cx).unwrap_or_default();
    assert!(shown.contains("new"), "{}", summary(&tab, cx));
}

/// 行の終わりまで切り取ったら、カーソルは残った最後の文字の上（改行の上には置かない）
#[gpui_kit::test]
fn cut_key_in_visual_to_the_line_end_puts_the_cursor_on_the_last_character(
    cx: &mut TestAppContext,
) {
    let (_, tab, cx) = open_text(cx, "abc def\n");
    keys(cx, "wv$");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    // 改行まで選ぶので、改行も切り取られる
    assert_eq!(text(&tab, cx), "abc ", "{}", summary(&tab, cx));
    assert_eq!(selected(&tab, cx), 3..3);
}

/// 矩形の Visual でも、すべての行の範囲を切り取って Normal に戻る
#[gpui_kit::test]
fn cut_key_in_visual_block_cuts_every_row_and_returns_to_normal(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\nefgh\nijkl\n");
    set_clipboard(cx, "old");
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&tab, cx), "ad\neh\nijkl\n", "{}", summary(&tab, cx));
    assert_eq!(clipboard(cx).as_deref(), Some("bc\nfg"));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(selected(&tab, cx), 1..1);
}

/// キーで写したあとは Visual のまま（選択も残る）
#[gpui_kit::test]
fn copy_key_in_visual_keeps_the_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def\n");
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
    assert_eq!(selected(&tab, cx), 0..3, "{}", summary(&tab, cx));
}

/// Vim を切っていても、コピー・切り取り・貼り付けのキーが 1 回ずつ効く
#[gpui_kit::test]
fn clipboard_keys_work_once_without_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc def\n");
    set_clipboard(cx, "old");
    keys(cx, "<s-right><s-right><s-right>");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&tab, cx), " def\n", "{}", summary(&tab, cx));
    keys(cx, "<end>");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&tab, cx), " defabc\n", "{}", summary(&tab, cx));
}

/// ほかでコピーした文の CRLF と CR だけの改行は、LF にそろえて Vim に渡す（`p` も `"+p` も同じ）
#[gpui_kit::test]
fn p_turns_carriage_returns_copied_elsewhere_into_newlines(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    set_clipboard(cx, "x\ry\r\nz");
    keys(cx, "p");
    assert_eq!(text(&tab, cx), "ax\ny\nzbc\n", "{}", summary(&tab, cx));
    keys(cx, "u0\"+P");
    assert_eq!(text(&tab, cx), "x\ny\nzabc\n", "{}", summary(&tab, cx));
}

/// Insert モードで選んでコピーしたものを、Normal モードの `P` で貼る
#[gpui_kit::test]
fn p_pastes_text_copied_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "i<right><s-right><s-right>");
    assert_eq!(selected(&tab, cx), 1..3, "{}", summary(&tab, cx));
    act(cx, gpui_kit::base::input::Copy);
    keys(cx, "<esc>0P");
    assert_eq!(text(&tab, cx), "bcabc\n", "{}", summary(&tab, cx));
}

/// 数万文字を貼っても、Vim の Event → Effect の行（`vim.handled`。trace）は、Event と反応のそれぞれが上限で切れ、
/// 貼った長さに比例して伸びない（読んだクリップボードの知らせは Event が、`p` は置き換えの依頼が全部を持つ）
#[gpui_kit::test]
fn the_handled_lines_of_a_long_paste_are_cut_at_the_limit(cx: &mut TestAppContext) {
    use crate::logger::{CUT, SHAPE_LIMIT};

    let (_, tab, cx) = open_text(cx, "abc\n");
    let long = "0123456789".repeat(5000);
    set_clipboard(cx, &long);
    let lines = capture_log(|| keys(cx, "p"));
    assert_eq!(text(&tab, cx), format!("a{long}bc\n"));
    let handled: Vec<&str> = lines
        .iter()
        .filter(|line| line.text.starts_with("vim.handled "))
        .map(|line| line.text.as_str())
        .collect();
    // Event と反応の 2 つの形に、モードの名前と区切りの分だけ足したもの
    let longest = 2 * (SHAPE_LIMIT + CUT.len()) + 64;
    for line in &handled {
        assert!(line.len() <= longest, "{} バイト", line.len());
    }
    let read = handled
        .iter()
        .find(|line| line.starts_with("vim.handled ClipboardRead("))
        .expect("クリップボードを読んだ行");
    assert!(read.contains(CUT), "Event が切れていない: {read}");
    let pasted = handled
        .iter()
        .find(|line| line.starts_with("vim.handled Key("))
        .expect("p の行");
    assert!(pasted.ends_with(CUT), "反応が切れていない: {pasted}");
}
