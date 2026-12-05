//! Vim の `gj` `gk` を、本物のエディタコンポーネントの折り返しで動かす。
//!
//! 段の頭は、エディタコンポーネントの折り返しの表（`display_map`）から読んで期待値にする（ウインドウの幅と字の幅で
//! 変わるので、テストに数を書かない）。続きの段の字下げは、画面の x が同じ所に着くことで確かめる。

use std::sync::Arc;

use gpui_kit::base::input::DisplayPoint;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext};

use super::super::{DocumentView, ToggleWrap};
use super::{act, keys, open_scratch, summary};
use crate::host::memory::MemoryHost;

/// 長い 1 行目（`word ` の繰り返し。`indent` 個の空白で始める）と、短い 2・3 行目
fn long_first_line(indent: usize) -> String {
    format!("{}{}\nend\nlast\n", " ".repeat(indent), "word ".repeat(200))
}

/// 描き直してから、`line` 行目の段の頭（行頭からのバイト）を、エディタコンポーネントの折り返しの表で読む
fn row_starts(view: &Entity<DocumentView>, line: usize, cx: &mut VisualTestContext) -> Vec<usize> {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        let map = view.state.read(cx).display_map();
        map.buffer_line_to_display_row_range(line)
            .into_iter()
            .flatten()
            .map(|row| map.display_pos_to_buffer_pos(DisplayPoint::new(row, 0)).col)
            .collect()
    })
}

/// エディタのカーソル（バイトオフセット）
fn caret(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.state.read(cx).cursor())
}

/// 描き直したあとの、`offset` の文字を描いた x
fn x_of(view: &Entity<DocumentView>, offset: usize, cx: &mut VisualTestContext) -> Pixels {
    cx.update(|window, cx| {
        TestWindowExt::render_frame(window, cx);
        view.read(cx)
            .state
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .origin
            .x
    })
}

fn text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::text).to_string()
}

/// 折り返した長い行の中を、段ごとに同じ x で上下に動く。回数・次の行へ・次の行から戻る
#[gpui_kit::test]
fn gj_and_gk_move_through_the_rows_the_editor_wraps(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let content = long_first_line(0);
    let (view, cx) = open_scratch(cx, &host, &content);
    let starts = row_starts(&view, 0, cx);
    assert!(starts.len() >= 3, "the first line wraps: {starts:?}");

    keys(cx, "3l");
    let x = x_of(&view, 3, cx);
    keys(cx, "gj");
    assert_eq!(caret(&view, cx), starts[1] + 3, "{}", summary(&view, cx));
    let moved = x_of(&view, caret(&view, cx), cx);
    assert!((moved - x).abs() < gpui_kit::px(0.5), "{moved:?} {x:?}");
    keys(cx, "gk");
    assert_eq!(caret(&view, cx), 3, "{}", summary(&view, cx));
    keys(cx, "2gj");
    assert_eq!(caret(&view, cx), starts[2] + 3, "{}", summary(&view, cx));

    // 最後の段から次の行へ（`end` は x = 3 より短いので最後の文字）、戻ると最後の段の同じ x
    let line_end = content.find('\n').unwrap_or_default();
    keys(cx, &format!("gg0{}gj", starts.len()));
    assert_eq!(caret(&view, cx), line_end + 1, "{}", summary(&view, cx));
    keys(cx, "gg03l");
    keys(cx, &format!("{}gj", starts.len()));
    assert_eq!(caret(&view, cx), line_end + 3, "{}", summary(&view, cx));
    keys(cx, "gk");
    let last = starts.last().copied().unwrap_or_default();
    assert_eq!(caret(&view, cx), last + 3, "{}", summary(&view, cx));
}

/// 続きの段は行頭の空白の分だけ下げて描くので、字下げの右の x は続きの段の頭へ着く
#[gpui_kit::test]
fn gj_keeps_the_x_over_indented_continuation_rows(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &long_first_line(8));
    let starts = row_starts(&view, 0, cx);
    assert!(starts.len() >= 2, "the first line wraps: {starts:?}");

    keys(cx, "^");
    assert_eq!(caret(&view, cx), 8);
    let x = x_of(&view, 8, cx);
    keys(cx, "gj");
    assert_eq!(caret(&view, cx), starts[1], "{}", summary(&view, cx));
    let moved = x_of(&view, starts[1], cx);
    assert!((moved - x).abs() < gpui_kit::px(0.5), "{moved:?} {x:?}");
    keys(cx, "gk");
    assert_eq!(caret(&view, cx), 8, "{}", summary(&view, cx));
}

/// オペレータは排他的な文字単位、Visual は包含。`.` も段で繰り返す
#[gpui_kit::test]
fn operators_and_visual_take_the_range_to_the_next_row(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let content = long_first_line(0);
    let (view, cx) = open_scratch(cx, &host, &content);
    let starts = row_starts(&view, 0, cx);
    assert!(starts.len() >= 3, "the first line wraps: {starts:?}");

    keys(cx, "3ldgj");
    let expected = format!("{}{}", &content[..3], &content[starts[1] + 3..]);
    assert_eq!(text(&view, cx), expected, "{}", summary(&view, cx));
    assert_eq!(caret(&view, cx), 3);

    keys(cx, "u");
    keys(cx, "gg03lvgjd");
    let expected = format!("{}{}", &content[..3], &content[starts[1] + 4..]);
    assert_eq!(text(&view, cx), expected, "{}", summary(&view, cx));

    // 消したあとの段で `.` を繰り返す
    keys(cx, "u");
    keys(cx, "gg03ldgj");
    let after = text(&view, cx);
    let rows = row_starts(&view, 0, cx);
    keys(cx, ".");
    let expected = format!("{}{}", &after[..3], &after[rows[1] + 3..]);
    assert_eq!(text(&view, cx), expected, "{}", summary(&view, cx));
}

/// 折り返さないなら `j` `k` と同じ（行単位）
#[gpui_kit::test]
fn without_wrapping_gj_and_gk_are_j_and_k(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let content = long_first_line(0);
    let (view, cx) = open_scratch(cx, &host, &content);
    act(cx, ToggleWrap);
    assert!(!view.read_with(cx, |view, _| view.wraps()));
    let second = content.find('\n').unwrap_or_default() + 1;

    keys(cx, "3lgj");
    assert_eq!(caret(&view, cx), second + 2, "{}", summary(&view, cx));
    keys(cx, "gk");
    assert_eq!(caret(&view, cx), 3, "{}", summary(&view, cx));
    keys(cx, "dgj");
    assert_eq!(text(&view, cx), "last\n", "{}", summary(&view, cx));
}
