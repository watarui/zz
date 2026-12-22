//! Vim の Normal モードで、Vim のキーでない道（メニューの「すべてを選択」・マウスのドラッグ・Shift + 矢印）で選ぶと、
//! Vim が Visual モードに入り、Vim のキーで続けられる（Neovim の `Shift-矢印` は既定の `keymodel` では選ばないが、
//! zz はほかのアプリと同じく選ぶ）。

use gpui_kit::base::input::{Copy, Cut, SelectAll};
use gpui_kit::{
    Entity, Modifiers, MouseButton, MouseDownEvent, TestAppContext, VisualTestContext, px,
};
use zz_core::next::ModeKind;

use super::super::TextTab;
use super::super::testing::summary;
use super::{cursor, mode, open_text, point_of, selected, text};
use crate::actions::UseSelectionForFind;
use crate::test_support::{act, clipboard, keys};

/// 「すべてを選択」は全部の行を行単位で選び（`ggVG` と同じ）、`d` で本文が空になる
#[gpui_kit::test]
fn select_all_then_d_empties_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\n");
    act(cx, SelectAll);
    assert_eq!(selected(&tab, cx), 0..8, "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::VisualLine);
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "", "{}", summary(&tab, cx));
}

/// Visual モードの途中で「すべてを選択」しても、Normal から選んだときと同じく `d` は最後の改行まで消す
/// （Vim のキーで最後の行の終わりまで選んでいて、選択の範囲が変わらなくても）
#[gpui_kit::test]
fn select_all_in_visual_mode_reaches_the_final_newline(cx: &mut TestAppContext) {
    for before in ["v", "ggvG$", "Vj", "Gvgg0"] {
        let (_, tab, cx) = open_text(cx, "abc\ndef\n");
        keys(cx, before);
        act(cx, SelectAll);
        assert_eq!(selected(&tab, cx), 0..8, "{before}: {}", summary(&tab, cx));
        keys(cx, "d");
        assert_eq!(text(&tab, cx), "", "{before}: {}", summary(&tab, cx));
    }
}

/// 「すべてを選択」のあと Esc で抜けても、`gv` で選び直した範囲は最後の改行まで届く
#[gpui_kit::test]
fn gv_after_select_all_reaches_the_final_newline(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\n");
    act(cx, SelectAll);
    keys(cx, "<esc>gv");
    assert_eq!(selected(&tab, cx), 0..8, "{}", summary(&tab, cx));
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "");
}

/// 終わりの行より下から 1 行目の頭へ、下から上へ引っ張って選ぶと、カーソルは引っ張った先（選択の始まり）にあり、
/// Visual のまま動かすのもそちらの端
#[gpui_kit::test]
fn dragging_upward_leaves_the_cursor_where_the_drag_ends(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def\nsecond\nthird\n");
    let last = point_of(&tab, cx, "abc def\nsecond\nthir".len());
    let start = gpui_kit::point(last.x + px(40.), last.y + px(60.));
    let end = point_of(&tab, cx, 0);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    let chosen = selected(&tab, cx);
    assert_eq!(chosen.start, 0, "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), 0);
    keys(cx, "l");
    assert_eq!(selected(&tab, cx), 1..chosen.end, "{}", summary(&tab, cx));
}

/// Shift + 矢印で選び、Visual モードに入る（右へ 2 つで 3 文字）。上下でも Visual のまま広げる
#[gpui_kit::test]
fn shift_arrows_enter_visual_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def\nghi\n");
    keys(cx, "<s-right><s-right>");
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    assert_eq!(selected(&tab, cx), 0..3);
    keys(cx, "<s-down>");
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
    assert!(selected(&tab, cx).end > 8, "{}", summary(&tab, cx));
}

/// 左上から引っ張って中身を全部選んでも、行単位にせず、コピーは選んだ文字だけ（終わりの改行を入れない）
#[gpui_kit::test]
fn dragging_over_everything_copies_only_the_selected_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\n");
    let (start, end) = (point_of(&tab, cx, 0), point_of(&tab, cx, 7));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("abc\ndef"));
}

/// 1 語だけのファイルの語をダブルクリックして切り取っても、終わりの改行は残る
#[gpui_kit::test]
fn double_clicking_the_only_word_cuts_only_the_word(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    double_click(&tab, cx);
    assert_eq!(selected(&tab, cx), 0..3, "{}", summary(&tab, cx));
    act(cx, Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("abc"));
    assert_eq!(text(&tab, cx), "\n");
}

/// Insert モードから Shift + End で 1 行だけのファイルを全部選んでも、文字単位の Visual
#[gpui_kit::test]
fn shift_end_over_the_only_line_selects_characters(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "i<s-end>");
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    assert_eq!(selected(&tab, cx), 0..3);
}

/// 1 行だけのファイルを全部選んでも、「選択を検索語にする」が効く
#[gpui_kit::test]
fn the_only_word_becomes_the_search_term(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    double_click(&tab, cx);
    act(cx, UseSelectionForFind);
    let needle = tab.read_with(cx, |tab, _| tab.find().pattern().to_string());
    assert_eq!(needle, "abc");
}

/// 本文の頭の語をダブルクリックする
fn double_click(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    let at = point_of(tab, cx, 1);
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    }
    cx.run_until_parked();
}
