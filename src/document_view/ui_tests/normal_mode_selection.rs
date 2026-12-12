//! Vim の Normal モードで、Vim のキーでない道（メニューの「すべてを選択」・マウスのドラッグ・Shift + 矢印）で選ぶ。
//!
//! Normal モードではフォーカスはエディタコンポーネントでなく置き場所にあるので、選んだあとに Vim が Visual モードに
//! 入り、エディタコンポーネントが選択を塗るかを確かめる（Neovim の `Shift-矢印` は既定の `keymodel` では選ばないが、
//! zz はほかのアプリと同じく選ぶ。台帳にある）。右クリックのメニューを開いたあとは `right_click_menus` で確かめる
//! （Linux だけが描くメニュー）。

use gpui_kit::base::input::SelectAll;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{act, keys, mode, open, painted, selected, text};

/// 本文の 1 行目の左端から、同じ行の右端の近くまでドラッグする
pub(super) fn drag_across_the_first_line(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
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
}

/// メニューの「すべてを選択」（アクション）で、全文を選んで Visual モードに入る。Vim も選択を知っている
#[gpui_kit::test]
fn select_all_enters_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    act(cx, SelectAll);
    assert_eq!(selected(&view, cx), 0..8);
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(0..8));
    keys(cx, "d");
    assert_eq!(text(&view, cx), "");
}

/// Visual モードの途中で「すべてを選択」しても、Normal から選んだときと同じく `d` は最後の改行まで消す
/// （Vim のキーで最後の行の終わりまで選んでいて、選択の範囲が変わらなくても）
#[gpui_kit::test]
fn select_all_in_visual_mode_reaches_the_final_newline(cx: &mut TestAppContext) {
    for before in ["v", "ggvG$", "Vj", "Gvgg0"] {
        let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
        keys(cx, before);
        act(cx, SelectAll);
        assert_eq!(selected(&view, cx), 0..8, "{before}");
        keys(cx, "d");
        assert_eq!(text(&view, cx), "", "{before}");
    }
}

/// 「すべてを選択」のあと Esc で抜けても、`gv` で選び直した範囲は最後の改行まで届く（`d` で本文が空になる）
#[gpui_kit::test]
fn gv_after_select_all_reaches_the_final_newline(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    act(cx, SelectAll);
    keys(cx, "<esc>gv");
    assert_eq!(selected(&view, cx), 0..8);
    keys(cx, "d");
    assert_eq!(text(&view, cx), "");
}

/// マウスのドラッグで選び、Visual モードに入る（編集したあとでも）
#[gpui_kit::test]
fn dragging_enters_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def ghi\nsecond\n", |_| {});
    keys(cx, "x");
    drag_across_the_first_line(&view, cx);
    let chosen = selected(&view, cx);
    assert!(!chosen.is_empty(), "{chosen:?}");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(chosen));
}

/// 終わりの行より下から 1 行目の頭へ、下から上へ引っ張って選ぶと、カーソルは引っ張った先（選択の始まり）にあり、
/// Visual のまま動かすのもそちらの端
#[gpui_kit::test]
fn dragging_upward_leaves_the_cursor_where_the_drag_ends(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\nsecond\nthird\n", |_| {});
    let bounds = view.read_with(cx, |view, cx| view.editor.read(cx).input_bounds());
    let start = gpui_kit::point(
        bounds.right() - gpui_kit::px(4.),
        bounds.bottom() - gpui_kit::px(4.),
    );
    let end = gpui_kit::point(
        bounds.left() + gpui_kit::px(1.),
        bounds.top() + gpui_kit::px(4.),
    );
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(start, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_move(end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_up(end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    let chosen = selected(&view, cx);
    assert_eq!(chosen.start, 0, "{chosen:?}");
    assert_eq!(view.read_with(cx, DocumentView::shown_cursor), 0);
    keys(cx, "l");
    assert_eq!(selected(&view, cx), 1..chosen.end);
}

/// Shift + 矢印で選び、Visual モードに入る（右へ 2 つで 3 文字）
#[gpui_kit::test]
fn shift_arrows_enter_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\nghi\n", |_| {});
    keys(cx, "<s-right><s-right>");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(selected(&view, cx), 0..3);
    assert_eq!(painted(&view, cx), Some(0..3));
    keys(cx, "<s-down>");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(selected(&view, cx)));
}
