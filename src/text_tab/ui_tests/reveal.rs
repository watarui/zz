//! スクロールして見せる: 折り返さないときの横のスクロールと、次の同じ語を選んだあと

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::untitled_session;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys};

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
