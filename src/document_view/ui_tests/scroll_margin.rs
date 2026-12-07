//! キーでカーソルを上下に動かしたとき、カーソルの上下に [`SCROLL_MARGIN`] 段を空けて見せる（Vim の 'scrolloff'）。
//!
//! 数えるのは、本文の枠（エディタコンポーネントが行を並べる所）に全部見えている段。枠がステータスバーに
//! 隠れていないことも確かめる。ファイルの終わりでも、最後の行の下の空き（エディタコンポーネントが最後の行より
//! 下までスクロールさせる所）を使って空ける。Vim を使うとき（`j` `k`）も使わないとき（↓ ↑）も同じ。

use std::sync::Arc;

use gpui_kit::base::input::BufferPoint;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::text::TextSource as _;

use super::super::DocumentView;
use super::super::editor::SCROLL_MARGIN;
use super::super::status_bar::MODE_BADGE_ID;
use super::{keys, open, open_scratch, summary, without_vim};
use crate::host::memory::MemoryHost;
use crate::rope_text::RopeText;

/// `l1`〜`l{count}` の行（最後に改行）
fn numbered(count: usize) -> String {
    let lines: Vec<String> = (1..=count).map(|number| format!("l{number}")).collect();
    lines.join("\n") + "\n"
}

/// カーソルの段の上と下に、全部見えている段の数。描き直してから数える
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Room {
    /// カーソルの段（0 始まりの、折り返しを数えた段）
    row: usize,
    above: usize,
    below: usize,
    /// 一番上に見えている段（欠けていない段）
    top: usize,
}

fn room(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Room {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    cx.update(|window, cx| {
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        let view = view.read(cx);
        let cursor = view.shown_cursor(cx);
        let state = view.editor.read(cx);
        let bounds = state.text_bounds().expect("the editor has been laid out");
        // 数える所（本文の枠）は、ステータスバーに隠れていない
        assert!(
            bounds.bottom() <= status_top,
            "{bounds:?} の下がステータスバー（{status_top:?}）に隠れる"
        );
        let line_height = f64::from(f32::from(state.line_height().expect("laid out")));
        let top = -state.scroll_y_f64() / line_height;
        let height = f64::from(f32::from(bounds.size.height)) / line_height;
        // 1 px に満たない端数は、欠けていないとみなす
        let slack = 1.0 / line_height;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "段の番号は小さい正の数"
        )]
        let (first, end) = (
            (top - slack).ceil().max(0.0) as usize,
            (top + height + slack).floor() as usize,
        );
        let text = RopeText(state.text());
        let line = text.line_of(cursor);
        let column = cursor - text.line_start(line);
        let row = state
            .display_map()
            .buffer_pos_to_display_pos(BufferPoint::new(line, column))
            .row;
        assert!(
            first <= row && row < end,
            "カーソルの段 {row} が見えていない（{first}..{end}）"
        );
        Room {
            row,
            above: row - first,
            below: end - 1 - row,
            top: first,
        }
    })
}

/// `key` を `times` 回押す。押すたびに、カーソルの下に `SCROLL_MARGIN` 段が空いていて、スクロールしたあとは
/// ちょうど `SCROLL_MARGIN` 段であること（余分に動かない）を確かめる。最後の数を返す
fn press_down(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    key: &str,
    times: usize,
) -> Room {
    let mut last = room(view, cx);
    for step in 1..=times {
        keys(cx, key);
        let now = room(view, cx);
        assert!(
            now.below >= SCROLL_MARGIN,
            "{step} 回目の {key}: {now:?}\n{}",
            summary(view, cx)
        );
        if now.top > last.top {
            assert_eq!(now.below, SCROLL_MARGIN, "{step} 回目の {key}: {now:?}");
        }
        last = now;
    }
    last
}

/// `key` を `times` 回押す。押すたびに、カーソルの上に `SCROLL_MARGIN` 段（ファイルの頭ではあるだけ）が空いていて、
/// スクロールしたあとはちょうど `SCROLL_MARGIN` 段であることを確かめる。最後の数を返す
fn press_up(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    key: &str,
    times: usize,
) -> Room {
    let mut last = room(view, cx);
    for step in 1..=times {
        keys(cx, key);
        let now = room(view, cx);
        assert!(
            now.above >= SCROLL_MARGIN.min(now.row),
            "{step} 回目の {key}: {now:?}\n{}",
            summary(view, cx)
        );
        if now.top < last.top {
            assert_eq!(now.above, SCROLL_MARGIN, "{step} 回目の {key}: {now:?}");
        }
        last = now;
    }
    last
}

/// Vim の `j` で下へ動くと、カーソルの下に 3 段を空けてスクロールする。`k` で上へ戻ると、上に 3 段を空ける
#[gpui_kit::test]
fn j_and_k_keep_the_margin_below_and_above_the_cursor(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &numbered(200));
    let rows = room(&view, cx).below + 1;
    let after = press_down(&view, cx, "j", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    let after = press_up(&view, cx, "k", rows + 10);
    assert_eq!(after.row, 0, "{after:?}");
    assert_eq!(after.top, 0, "{after:?}");
}

/// Vim を使わないときの ↓ ↑ も同じ
#[gpui_kit::test]
fn arrow_keys_without_vim_keep_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &numbered(200), without_vim);
    let rows = room(&view, cx).below + 1;
    let after = press_down(&view, cx, "<down>", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    let after = press_up(&view, cx, "<up>", rows + 10);
    assert_eq!(after.row, 0, "{after:?}");
}

/// ファイルの終わりでも、最後の行の下の空きを使って 3 段を空ける（`G` で跳んでも、`j` で着いても）。
/// Vim の最後の行は、最後の改行の後ろの空の行の 1 つ上
#[gpui_kit::test]
fn the_end_of_the_file_keeps_the_margin_in_the_space_below_the_last_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &numbered(200));
    keys(cx, "G");
    let at_end = room(&view, cx);
    assert_eq!(
        (at_end.row, at_end.below),
        (199, SCROLL_MARGIN),
        "{at_end:?}"
    );
    keys(cx, "gg190G");
    let after = press_down(&view, cx, "j", 20);
    assert_eq!((after.row, after.below), (199, SCROLL_MARGIN), "{after:?}");
}

/// Vim を使わないときは、最後の改行の後ろの空の行まで動ける。そこでも下に 3 段を空ける
#[gpui_kit::test]
fn arrow_keys_reach_the_empty_last_line_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &numbered(200), without_vim);
    let after = press_down(&view, cx, "<down>", 220);
    assert_eq!((after.row, after.below), (200, SCROLL_MARGIN), "{after:?}");
}

/// 画面に収まる短いファイルでは、最後の行まで動いてもスクロールしない
#[gpui_kit::test]
fn a_file_shorter_than_the_screen_does_not_scroll(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &numbered(10));
    let after = press_down(&view, cx, "j", 15);
    assert_eq!((after.row, after.top), (9, 0), "{after:?}");
}

/// `H` `M` `L` は、上下に残す段の内側へ動くので、何度押してもスクロールしない（Neovim の 'scrolloff' と同じ）
#[gpui_kit::test]
fn h_m_and_l_move_inside_the_margin_without_scrolling(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &numbered(200));
    keys(cx, "100Gzz");
    let start = room(&view, cx);
    for key in ["H", "H", "L", "L", "M", "H"] {
        keys(cx, key);
        let now = room(&view, cx);
        assert_eq!(now.top, start.top, "{key}: {now:?}");
        match key {
            "H" => assert_eq!(now.above, SCROLL_MARGIN, "{key}: {now:?}"),
            "L" => assert_eq!(now.below, SCROLL_MARGIN, "{key}: {now:?}"),
            _ => assert!(now.above >= SCROLL_MARGIN && now.below >= SCROLL_MARGIN),
        }
    }
}

/// Visual モードでは、`j` `k` で動かす選択の端（カーソルを描く所）の上下に空ける。選択の起点が画面の外へ
/// 出ても、表示は起点へ戻らない（エディタコンポーネントは選択範囲を置くと起点へ寄せる）
#[gpui_kit::test]
fn visual_mode_keeps_the_margin_around_the_moving_end(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &numbered(200));
    let rows = room(&view, cx).below + 1;
    keys(cx, "V");
    let after = press_down(&view, cx, "j", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    press_up(&view, cx, "k", rows + 10);
}

/// Insert モードで Enter を打って行を足していくときも、カーソルの下に 3 段を空ける
#[gpui_kit::test]
fn typing_enter_keeps_the_margin(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, &numbered(200));
    let rows = room(&view, cx).below + 1;
    keys(cx, "A");
    let after = press_down(&view, cx, "<enter>", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
}

/// Vim を使わないときに Enter を打つときも同じ
#[gpui_kit::test]
fn typing_enter_without_vim_keeps_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &numbered(200), without_vim);
    let rows = room(&view, cx).below + 1;
    let after = press_down(&view, cx, "<enter>", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
}

/// 折り返した長い行があっても、段（画面の見た目の行）で数えて 3 段を空ける
#[gpui_kit::test]
fn wrapped_lines_keep_the_margin_in_screen_rows(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let long = "word ".repeat(600);
    let content: String = (1..=120)
        .map(|number| {
            if number % 7 == 0 {
                format!("{long}\n")
            } else {
                format!("l{number}\n")
            }
        })
        .collect();
    let (view, cx) = open_scratch(cx, &host, &content);
    let wraps = view.read_with(cx, |view, cx| {
        let map = view.editor.read(cx).display_map();
        map.display_row_count() > map.buffer_line_count()
    });
    assert!(wraps, "長い行が折り返していない");
    let rows = room(&view, cx).below + 1;
    let after = press_down(&view, cx, "j", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    press_up(&view, cx, "k", rows + 10);
}
