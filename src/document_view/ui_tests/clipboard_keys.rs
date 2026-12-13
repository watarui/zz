//! コピー・カット・貼り付けのキー（macOS は Cmd-C / X / V、Linux は Ctrl-Insert / Shift-Delete / Shift-Insert）。
//!
//! Vim の Normal・Visual モードでは、フォーカスはエディタコンポーネントでなく置き場所にあるので、キーはアプリの割り当て
//! （`keymap` の文脈なしの割り当て）から届く。アクションを直に送るテスト（`body_menu`）と違い、キーを押して
//! 割り当てからタブの画面に届くまでの道を確かめる。

use gpui_kit::base::input::Copy;
use gpui_kit::{ClipboardItem, TestAppContext};
use zz_core::vim::ModeKind;

use super::{clipboard, keys, message, mode, open, open_with_host, press, text, without_vim};
use crate::test_support::{act, capture_log, clipboard_key, summary};

#[gpui_kit::test]
fn copy_key_copies_the_visual_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    assert_eq!(text(&view, cx), "abc def\n");
}

#[gpui_kit::test]
fn copy_key_copies_the_visual_line_selection(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "jV");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

#[gpui_kit::test]
fn cut_key_removes_the_visual_selection_and_copies_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), " def\n");
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
}

#[gpui_kit::test]
fn cut_key_removes_the_visual_line_selection_and_copies_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "jV");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), "abc\nghi\n");
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

/// 矩形をアプリのキーで切り取ると、Vim の `p` は矩形で貼る（Vim のキーで切り取ったときと同じ。期待値は Neovim の
/// `l<C-v>jld$p` で確かめた）
#[gpui_kit::test]
fn cut_block_is_put_as_a_block_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("x"));
    keys(cx, "$p");
    assert_eq!(text(&view, cx), "adbc\nehfg\n", "{}", summary(&view, cx));
}

/// 矩形をアプリのキーで写しても、Vim の `p` は矩形で貼る（期待値は Neovim の `l<C-v>jly<Esc>gg$p` で確かめた）
#[gpui_kit::test]
fn copied_block_is_put_as_a_block_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>gg$p");
    assert_eq!(
        text(&view, cx),
        "abcdbc\nefghfg\n",
        "{}",
        summary(&view, cx)
    );
}

/// 改行まで選んだ文字単位の選択（`v$`）をアプリのキーで切り取っても、Vim の `p` は文字単位で貼る（行単位にしない。
/// 期待値は Neovim の `v$d$p` で確かめた）
#[gpui_kit::test]
fn cut_characters_through_the_newline_are_put_as_characters_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "v$");
    press(cx, &clipboard_key("x"));
    keys(cx, "$p");
    assert_eq!(text(&view, cx), "cdab\n\nef\n", "{}", summary(&view, cx));
}

/// Visual で写したものを、Normal で貼る（別の所に 1 回だけ入る。カーソルの文字の後ろ）
#[gpui_kit::test]
fn copied_visual_selection_pastes_once_elsewhere(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>j0");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), "abc\ndabcef\n");
}

/// Visual でキーで写したものは、書き終えたあとに読み直されて Vim の `p` で貼れる
#[gpui_kit::test]
fn copied_visual_selection_is_put_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    keys(cx, "<esc>j0P");
    assert_eq!(text(&view, cx), "abc\nabcdef\n");
}

/// Wayland では、書いた直後のクリップボードを読むと、デスクトップから知らせが届くまで書く前の中身が返る。
/// 書いた直後には読まず、次のキーの前に読む（知らせはキーより先に届く）ので、`P` は写したものを貼る
#[gpui_kit::test]
fn copied_visual_selection_is_put_even_if_the_clipboard_lags(cx: &mut TestAppContext) {
    let path = "/nonexistent/zz/a.txt";
    let (host, view, cx) = open_with_host(cx, path, "abc\ndef\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    host.lag_clipboard(Some("old"));
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    host.lag_clipboard(None);
    keys(cx, "<esc>j0P");
    assert_eq!(text(&view, cx), "abc\nabcdef\n");
}

/// `:` のコマンドラインを開いたまま、このタブでコピーした（右クリックの Copy。次のキーの前に読む印だけを立てる）
/// あとでも、確定した `:norm p` はコピーしたものを貼る
#[gpui_kit::test]
fn norm_put_submitted_on_the_command_line_reads_the_clipboard_first(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "yy:norm p");
    cx.write_to_clipboard(ClipboardItem::new_string("new".to_string()));
    cx.update(|_, cx| view.update(cx, |view, _| view.vim.clipboard_unread = true));
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "anewbc\n", "{}", summary(&view, cx));
}

/// `:` のコマンドラインを開いたまま、このタブでコピーしたあとでも、確定した `:reg` はコピーしたものを見せる
/// （確定したコマンドを渡す前に、まだ読んでいないクリップボードを読む）
#[gpui_kit::test]
fn registers_submitted_on_the_command_line_read_the_clipboard_first(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "yy:reg");
    cx.write_to_clipboard(ClipboardItem::new_string("new".to_string()));
    cx.update(|_, cx| view.update(cx, |view, _| view.vim.clipboard_unread = true));
    keys(cx, "<enter>");
    let (shown, _) = message(&view, cx);
    assert!(shown.contains("new"), "{shown}");
}

/// Visual でキーで切り取ったものも、Vim の `P` で貼れる
#[gpui_kit::test]
fn cut_visual_selection_is_put_by_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("x"));
    keys(cx, "<esc>$p");
    assert_eq!(text(&view, cx), " defabc\n");
}

/// Visual でキーで切り取ると Normal に戻る（Visual の `d` のあとと同じ。カーソルは切り取った範囲の先頭）。
/// 続けて打った `$p` は Normal の `p` になる
#[gpui_kit::test]
fn cut_key_in_visual_returns_to_normal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "vll");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(super::selected(&view, cx), 0..0);
    keys(cx, "$p");
    assert_eq!(text(&view, cx), " defabc\n");
}

/// 行の終わりまで切り取ったら、カーソルは残った最後の文字の上（改行の上には置かない）
#[gpui_kit::test]
fn cut_key_in_visual_to_the_line_end_puts_the_cursor_on_the_last_character(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "wv$");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    // 改行まで選ぶので、改行も切り取られる
    assert_eq!(text(&view, cx), "abc ");
    assert_eq!(super::selected(&view, cx), 3..3);
}

/// 行単位の Visual でも Normal に戻る（カーソルは切り取った行の所に来た行の先頭）
#[gpui_kit::test]
fn cut_key_in_visual_line_returns_to_normal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "jV");
    press(cx, &clipboard_key("x"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "abc\nghi\n");
    assert_eq!(super::selected(&view, cx), 4..4);
    keys(cx, "P");
    assert_eq!(text(&view, cx), "abc\ndef\nghi\n");
}

/// 矩形の Visual でも、すべての行の範囲を切り取って Normal に戻る
#[gpui_kit::test]
fn cut_key_in_visual_block_cuts_every_row_and_returns_to_normal(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\nijkl\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "l<c-v>jl");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), "ad\neh\nijkl\n");
    assert_eq!(clipboard(cx).as_deref(), Some("bc\nfg"));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(super::selected(&view, cx), 1..1);
}

/// キーで写したあとは Visual のまま（選択も残る）
#[gpui_kit::test]
fn copy_key_in_visual_keeps_the_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "vll");
    press(cx, &clipboard_key("c"));
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(super::selected(&view, cx), 0..3);
}

/// マウスでなぞって選び（Vim は Visual になる）、キーで写す
#[gpui_kit::test]
fn copy_key_copies_a_selection_made_by_dragging(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def ghi\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    let bounds = view.read_with(cx, |view, cx| view.editor.read(cx).input_bounds());
    let row = bounds.top() + gpui_kit::px(4.);
    let start = gpui_kit::point(bounds.left() + gpui_kit::px(1.), row);
    // 行末より右まで（テストでは文字の幅が本物と違うので、行の途中の位置は決められない）
    let end = gpui_kit::point(bounds.right() - gpui_kit::px(4.), row);
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(start, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_move(end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_up(end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    let chosen = super::selected(&view, cx);
    assert!(!chosen.is_empty(), "{chosen:?}");
    press(cx, &clipboard_key("c"));
    let expected = &"abc def ghi\n"[chosen];
    assert_eq!(clipboard(cx).as_deref(), Some(expected));
}

#[gpui_kit::test]
fn clipboard_keys_work_once_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    keys(cx, "A");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), "abcxy\n");
}

#[gpui_kit::test]
fn clipboard_keys_work_once_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", without_vim);
    cx.write_to_clipboard(ClipboardItem::new_string("old".to_string()));
    keys(cx, "<s-right><s-right><s-right>");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&view, cx), " def\n");
    keys(cx, "<end>");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), " defabc\n");
}

#[gpui_kit::test]
fn yy_yanked_line_goes_to_clipboard(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jyy");
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

#[gpui_kit::test]
fn p_pastes_text_copied_elsewhere(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    // ウインドウに戻ってきたときに読む
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "axybc\n");
}

/// ほかでコピーした文の CRLF と CR だけの改行は、LF にそろえて Vim に渡す（`p` も `"+p` も同じ）
#[gpui_kit::test]
fn p_turns_carriage_returns_copied_elsewhere_into_newlines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("x\ry\r\nz".to_string()));
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "ax\ny\nzbc\n");
    keys(cx, "u0\"+P");
    assert_eq!(text(&view, cx), "x\ny\nzabc\n");
}

#[gpui_kit::test]
fn p_pastes_text_copied_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    // Insert モードで選んでコピー（エディタコンポーネントがクリップボードに書く）
    keys(cx, "i");
    view.update(cx, |view, cx| view.select(1..3, cx));
    act(cx, Copy);
    keys(cx, "<esc>0P");
    assert_eq!(text(&view, cx), "bcabc\n");
}

/// 数万文字を貼っても、Vim の Event → Effect の行（`vim.handled`。trace）は、Event と反応のそれぞれが上限で切れ、
/// 貼った長さに比例して伸びない（読んだクリップボードの知らせは Event が、`p` は置き換えの依頼が全部を持つ）
#[gpui_kit::test]
fn the_handled_lines_of_a_long_paste_are_cut_at_the_limit(cx: &mut TestAppContext) {
    use crate::logger::{CUT, SHAPE_LIMIT};

    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    let long = "0123456789".repeat(5000);
    cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
    let lines = capture_log(|| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
        keys(cx, "p");
    });
    assert_eq!(text(&view, cx), format!("a{long}bc\n"));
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
