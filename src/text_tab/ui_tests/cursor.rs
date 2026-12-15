//! カーソル: Visual の動く側の端に描くブロック・Vim を使わない選択の間の現在行・マウスで押した所（Visual を
//! 抜けたあとの `gv`・覚えた終わりの空の行）・Vim のキーを通らない元に戻すのあとの位置。
//!
//! 元に戻したあとの位置のきまりそのものは Core の `vim/tests/undo_cursor.rs`、終わりの空の行を覚えるきまりは
//! `vim/tests/trailing_line.rs`。ここでは画面の入口（ショートカット・メニュー・検索バー・マウス）がそこへつながる
//! ことを確かめる。

use gpui_kit::base::input::Undo;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::layout::view::CursorShape;
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::summary;
use super::find_bar::find_and_replace;
use super::{click_at, cursor, mode, open_plain, open_text, selected, text};
use crate::test_support::{act, keys, press, primary};

/// ステータスバーの位置（`行:列`）
fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

fn drawn_cursors(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<(usize, CursorShape)> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors())
}

/// Visual モードのブロックは、選択の動く側の端の文字に描く（`o` で端を替えたら、そちら）
#[gpui_kit::test]
fn visual_mode_draws_the_block_cursor_on_the_moving_end(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\nefgh\n");
    keys(cx, "lvl");
    assert_eq!(drawn_cursors(&tab, cx), [(2, CursorShape::Block)]);
    keys(cx, "o");
    assert_eq!(drawn_cursors(&tab, cx), [(1, CursorShape::Block)]);
    keys(cx, "<esc>Vj");
    assert_eq!(drawn_cursors(&tab, cx), [(6, CursorShape::Block)]);
}

/// Vim を使わないときも、選んでいる間はカーソルの行に現在行の背景を塗る
#[gpui_kit::test]
fn selecting_without_vim_keeps_the_current_line_marked(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "ab\ncd\nef\n");
    press(cx, "shift-down");
    press(cx, "shift-down");
    assert!(!selected(&tab, cx).is_empty(), "{}", summary(&tab, cx));
    let (line, cursor) = cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        (pane.current_line(), pane.cursor().1)
    });
    let line = line.expect("the current line is drawn");
    let cursor = cursor.expect("the cursor is drawn");
    assert!(
        (line.y - cursor.y).abs() < f32::EPSILON,
        "{line:?} {cursor:?}"
    );
}

/// Visual モードを本文のクリックで抜けても、`gv` は抜ける前の選択を選び直す（Neovim と同じ。検索バーで抜けた
/// ときと同じ）。カーソルは押した所
#[gpui_kit::test]
fn a_click_out_of_visual_mode_keeps_the_selection_for_gv(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\nghi\n");
    keys(cx, "Vj");
    click_at(&tab, cx, 9, 1, false);
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), 9);
    keys(cx, "gv");
    assert_eq!(mode(&tab, cx), ModeKind::VisualLine);
    assert_eq!(selected(&tab, cx), 0..8, "{}", summary(&tab, cx));
}

/// 覚えた終わりの空の行は、Normal モードでマウスで押してもそこに置く。Insert モードで Enter のあと、マウスで上の
/// 行を押して離れても覚える
#[gpui_kit::test]
fn a_remembered_empty_last_line_takes_clicks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "");
    keys(cx, "iabc<enter><esc>k");
    click_at(&tab, cx, 4, 1, false);
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
    keys(cx, "kj");
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
    let (_, tab, cx) = open_text(cx, "");
    keys(cx, "iabc<enter>");
    click_at(&tab, cx, 1, 1, false);
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    keys(cx, "<esc>j");
    assert_eq!(cursor(&tab, cx), 4, "{}", summary(&tab, cx));
}

/// 検索バーで 1 つずつ置き換えた（`cat` を `cow` に。頭の `c` は同じ）のを元に戻すと、置き換えた語の頭へ
/// （Neovim の `cgn` で置き換えたときと同じ）。やり直しも同じ
#[gpui_kit::test]
fn undoing_replacements_from_the_find_bar_lands_on_the_replaced_word(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "cat cat cat\n");
    find_and_replace(cx, "cat", "cow");
    keys(cx, "<enter><enter><enter>");
    assert_eq!(text(&tab, cx), "cow cow cow\n", "{}", summary(&tab, cx));
    keys(cx, "<esc>");
    for expected in ["1:9", "1:5", "1:1"] {
        keys(cx, "u");
        assert_eq!(position(&tab, cx), expected, "元に戻す");
    }
    assert_eq!(text(&tab, cx), "cat cat cat\n");
    for expected in ["1:1", "1:5", "1:9"] {
        keys(cx, "<c-r>");
        assert_eq!(position(&tab, cx), expected, "やり直す");
    }
    assert_eq!(text(&tab, cx), "cow cow cow\n");
}

/// Vim のキーを通さずに（Cmd-Z・メニューで）元に戻しても、`u` と同じ所（`:2t3` で写した行を、写した行の行末から
/// 消し戻すと、`:` を打つ前のカーソル。Neovim の `u` と同じ `1:3`）
fn undo_lands_like_vim_undo(cx: &mut TestAppContext, undo: impl FnOnce(&mut VisualTestContext)) {
    let (_, tab, cx) = open_text(cx, "abc\nfoo bar\nxyz\n");
    keys(cx, "ll:2t3<enter>G$");
    undo(cx);
    assert_eq!(
        text(&tab, cx),
        "abc\nfoo bar\nxyz\n",
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(position(&tab, cx), "1:3");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

#[gpui_kit::test]
fn undo_from_the_shortcut_lands_like_vim_undo(cx: &mut TestAppContext) {
    undo_lands_like_vim_undo(cx, |cx| press(cx, &primary("z")));
}

#[gpui_kit::test]
fn undo_from_the_menu_lands_like_vim_undo(cx: &mut TestAppContext) {
    undo_lands_like_vim_undo(cx, |cx| act(cx, Undo));
}

/// Vim を使わないときも同じきまり（変わった行に置くなら変更の始まり）。Backspace で消したのを戻すと、消し始めた所
/// （戻した文字列の後ろ）。打った文字を戻すと、打ち始めた所
#[gpui_kit::test]
fn undo_without_vim_lands_on_the_cursor_before_the_change(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc def\n");
    keys(cx, "<right><right><right><right><bs><bs>");
    assert_eq!(text(&tab, cx), "abdef\n");
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), "abc def\n");
    assert_eq!(cursor(&tab, cx), 4, "消し始めた所");
    keys(cx, "xy");
    assert_eq!(text(&tab, cx), "abc xydef\n");
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), "abc def\n");
    assert_eq!(cursor(&tab, cx), 4, "打ち始めた所");
}
