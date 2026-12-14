//! 見た目: 最後の改行の後ろの空の行

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::TextTab;
use super::open_text;
use crate::test_support::keys;

/// 最後に描いた画面の行の行番号（折り返した続きの画面の行は `None`）
fn numbers(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Option<usize>> {
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .shown_rows()
            .into_iter()
            .map(|row| row.number)
            .collect()
    })
}

/// 改行で終わるテキストの後ろの空の行は、描かない（行番号も出さない）
#[gpui_kit::test]
fn the_empty_line_after_the_final_newline_is_not_drawn(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\n");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2)]);
}

/// Vim の編集で最後に空の行を足したら、その行は描く
#[gpui_kit::test]
fn an_empty_line_added_at_the_end_is_drawn(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\n");
    keys(cx, "Go");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2), Some(3)]);
    keys(cx, "<esc>");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2), Some(3)]);
}
