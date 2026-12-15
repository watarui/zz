//! スクロールして見せる: 折り返さないときの横のスクロールと、次の同じ語を選んだあと。本文の左右の外まで引いたときの
//! 横のスクロール

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::untitled_session;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys};

/// 横に送った量（px）
fn left_edge(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f64 {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).left_edge())
}

/// 本文の上の `from` で左のボタンを押し、x が `x` の所（y は `from` と同じ）まで `moves` 回動かしてから離す
fn drag_to_x(
    cx: &mut VisualTestContext,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    x: gpui_kit::Pixels,
    moves: usize,
) {
    let button = gpui_kit::MouseButton::Left;
    let none = gpui_kit::Modifiers::none();
    let to = gpui_kit::point(x, from.y);
    cx.simulate_mouse_down(from, button, none);
    for _ in 0..moves {
        cx.simulate_mouse_move(to, button, none);
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(to, button, none);
    cx.run_until_parked();
}

/// 折り返さない設定で、中身 `text` の無題のタブを開く
fn open_unwrapped<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = text_pane_config();
    config.editor.soft_wrap = false;
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), config);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// テキストの位置 `offset` のカーソルが、本文の範囲の左右の中に描かれているか
fn shown_sideways(tab: &Entity<TextTab>, offset: usize, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        let (Some(rect), Some(screen)) = (pane.cursor_rect(offset), pane.drawn_screen()) else {
            return false;
        };
        rect.x >= 0.0 && rect.x + rect.width <= screen.width
    })
}

/// 折り返さないとき、カーソルが本文の範囲の右の外へ出たら横にスクロールし、行の頭へ戻れば戻る
#[gpui_kit::test]
fn the_view_scrolls_sideways_to_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open_unwrapped(cx, &"x".repeat(500));
    keys(cx, "$");
    assert!(shown_sideways(&tab, 499, cx), "{}", summary(&tab, cx));
    keys(cx, "0");
    assert!(shown_sideways(&tab, 0, cx), "{}", summary(&tab, cx));
}

/// 次の同じ語を選んだら、足した選択が見える所までスクロールする（下の行）
#[gpui_kit::test]
fn select_next_occurrence_reveals_a_selection_below(cx: &mut TestAppContext) {
    let text = format!("ab{}ab", "\n".repeat(200));
    let (tab, cx) = open_unwrapped(cx, &text);
    keys(cx, "i");
    act(cx, crate::actions::SelectNextOccurrence);
    act(cx, crate::actions::SelectNextOccurrence);
    assert!(
        shown_sideways(&tab, text.len(), cx),
        "{}",
        summary(&tab, cx)
    );
}

/// 次の同じ語を選んだら、足した選択が見える所までスクロールする（右の外）
#[gpui_kit::test]
fn select_next_occurrence_reveals_a_selection_to_the_right(cx: &mut TestAppContext) {
    let text = format!("ab{}ab", " ".repeat(500));
    let (tab, cx) = open_unwrapped(cx, &text);
    keys(cx, "i");
    act(cx, crate::actions::SelectNextOccurrence);
    act(cx, crate::actions::SelectNextOccurrence);
    assert!(
        shown_sideways(&tab, text.len(), cx),
        "{}",
        summary(&tab, cx)
    );
}

/// 1 行目の、本文の左右の真ん中（ウインドウの座標）と、本文の左端と右端
fn middle_of_the_first_line(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> (
    gpui_kit::Point<gpui_kit::Pixels>,
    gpui_kit::Pixels,
    gpui_kit::Pixels,
) {
    cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        let (left, right) = pane.text_left_and_right().unwrap();
        let y = pane.point_of(0).unwrap().y;
        (gpui_kit::point((left + right) / 2.0, y), left, right)
    })
}

/// 折り返さないとき、本文の右の外まで引くと、横にスクロールしながら選ぶ
#[gpui_kit::test]
fn dragging_right_of_the_pane_scrolls_sideways(cx: &mut TestAppContext) {
    let (tab, cx) = open_unwrapped(cx, &"x".repeat(500));
    let (from, _, right) = middle_of_the_first_line(&tab, cx);
    drag_to_x(cx, from, right + gpui_kit::px(20.0), 5);
    assert!(left_edge(&tab, cx) > 0.0, "{}", summary(&tab, cx));
}

/// 折り返さないとき、本文の左の外（ガターの上）まで引くと、横に左へ戻りながら選ぶ
#[gpui_kit::test]
fn dragging_left_of_the_pane_scrolls_back(cx: &mut TestAppContext) {
    let (tab, cx) = open_unwrapped(cx, &"x".repeat(500));
    keys(cx, "$");
    let scrolled = left_edge(&tab, cx);
    assert!(scrolled > 0.0, "{}", summary(&tab, cx));
    let (from, left, _) = middle_of_the_first_line(&tab, cx);
    drag_to_x(cx, from, left - gpui_kit::px(10.0), 5);
    assert!(left_edge(&tab, cx) < scrolled, "{}", summary(&tab, cx));
}
