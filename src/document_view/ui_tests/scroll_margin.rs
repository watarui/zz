//! テキストのタブは幅を変えてもいちばん上の行を保つので、広げてもカーソルが画面の上へ外れず、上の余白が 3 段に
//! ならない（期待値が違う）ため、この 2 本を残す。
//!
//! 本文の幅が変わったとき（ウインドウの大きさを変えた）も、見えていたカーソルの上下に [`SCROLL_MARGIN`] 段を空けて
//! 見せ続ける。数えるのは、本文の枠（エディタコンポーネントが行を並べる所）に全部見えている段。枠がステータスバーに
//! 隠れていないことも確かめる。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::screen::SCROLL_MARGIN;

use super::super::DocumentView;
use super::super::status_bar::MODE_BADGE_ID;
use super::{keys, open_untitled};
use crate::host::memory::MemoryHost;
use crate::test_support::{self, Room};

fn room(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Room {
    room_at(view, cx, DocumentView::shown_cursor)
}

/// [`test_support::room_at`] に、数える所（本文の枠）がステータスバーに隠れていないことの確かめを足したもの
fn room_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    cursor: impl Fn(&DocumentView, &gpui_kit::App) -> usize,
) -> Room {
    let room = test_support::room_at(view, cx, cursor);
    cx.update(|window, cx| {
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        let bounds = view.read(cx).editor.read(cx).text_bounds();
        let bounds = bounds.expect("the editor has been laid out");
        assert!(
            bounds.bottom() <= status_top,
            "{bounds:?} の下がステータスバー（{status_top:?}）に隠れる"
        );
    });
    room
}

/// 今のウインドウの幅を `width` 倍、高さを `height` 倍にする（1 度に変える）
fn resize_window(cx: &mut VisualTestContext, width: f32, height: f32) {
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(gpui_kit::size(
        viewport.width * width,
        viewport.height * height,
    ));
}

/// `l1`〜`l{count}` に、折り返す長さの語を続けた行（最後に改行）
fn long_lines(count: usize) -> String {
    let lines: Vec<String> = (1..=count)
        .map(|line| format!("l{line} {}", "wrapping words ".repeat(8)))
        .collect();
    lines.join("\n") + "\n"
}

/// 幅と高さを 1 度に変えて折り返しが減り、カーソルの段が減って画面の上へ外れても、見えていたカーソルは上に
/// 3 段を空けて見えたまま（低くなって隠れるのは下の端だけだが、折り返しが変わると上の端からも外れる）
#[gpui_kit::test]
fn widening_and_lowering_the_window_keeps_a_wrapped_cursor_in_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &long_lines(200));
    resize_window(cx, 0.3, 1.0);
    keys(cx, "60G");
    let before = room(&view, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    resize_window(cx, 1.0 / 0.3, 0.9);
    let after = room(&view, cx);
    assert!(
        after.row < before.row,
        "折り返しで段が減っていない: {after:?}"
    );
    assert_eq!(after.above, SCROLL_MARGIN, "{after:?}");
}

/// 高さを変えずに幅だけ広げて折り返しが減り、カーソルの段が画面の上へ外れても、見えていたカーソルは上に 3 段を
/// 空けて見えたまま
#[gpui_kit::test]
fn widening_the_window_keeps_a_wrapped_cursor_in_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &long_lines(200));
    resize_window(cx, 0.3, 1.0);
    keys(cx, "60G");
    let before = room(&view, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    resize_window(cx, 1.0 / 0.3, 1.0);
    let after = room(&view, cx);
    assert!(
        after.row < before.row,
        "折り返しで段が減っていない: {after:?}"
    );
    assert_eq!(after.above, SCROLL_MARGIN, "{after:?}");
}
