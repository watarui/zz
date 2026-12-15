//! 本文の高さや幅が変わったとき（ウインドウの大きさを変えた・検索バーを開け閉めした）も、見えていたカーソルの
//! 上下に [`SCROLL_MARGIN`] 段を空けて見せ続ける。
//!
//! 残す理由: テキストのタブには、本文の大きさが変わったときにカーソルを見せ直す動きがまだない（キー・検索バー・
//! 元に戻す・ホイールのあとのスクロールは `text_tab::ui_tests::scrolling` に移した）。
//!
//! 数えるのは、本文の枠（エディタコンポーネントが行を並べる所）に全部見えている段。枠がステータスバーに
//! 隠れていないことも確かめる。検索バーを閉じて本文が高くなったら、最後の行の下の空きのうち、カーソルの下の 3 段
//! より余分な所を詰める（カーソルが動かなくても）。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::app::screen::SCROLL_MARGIN;

use super::super::DocumentView;
use super::super::editor::display_row;
use super::super::status_bar::MODE_BADGE_ID;
use super::{act, keys, open, open_untitled, summary};
use crate::actions::OpenFind;
use crate::host::memory::MemoryHost;
use crate::test_support::{self, Room};

/// `l1`〜`l{count}` の行（最後に改行）
fn numbered(count: usize) -> String {
    with_marks(count, &[])
}

/// `l1`〜`l{count}` の行のうち、`marks`（0 始まりの行）だけを `mark` にしたもの（最後に改行）
fn with_marks(count: usize, marks: &[usize]) -> String {
    let lines: Vec<String> = (0..count)
        .map(|line| {
            if marks.contains(&line) {
                "mark".to_string()
            } else {
                format!("l{}", line + 1)
            }
        })
        .collect();
    lines.join("\n") + "\n"
}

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

// MARK: 検索バー・元に戻す

/// カーソルが `row` の段にあり、その下にちょうど `SCROLL_MARGIN` 段が空いていること
fn assert_revealed(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    what: &str,
    row: usize,
) {
    let now = room(view, cx);
    assert_eq!(
        (now.row, now.below),
        (row, SCROLL_MARGIN),
        "{what}: {now:?}\n{}",
        summary(view, cx)
    );
}

/// 検索バーを開いて、最後の一致へ動く（検索欄で Shift-Enter。打って探した先頭の一致から戻って最後へ）
fn bar_at_the_last_match(cx: &mut VisualTestContext) {
    act(cx, OpenFind);
    keys(cx, "mark");
    keys(cx, "<s-enter>");
}

/// 画面に収まる短いファイルで、検索バーを開いたまま最後の一致へ動くと、バーの分だけ低い本文で最後の行の下に
/// 3 段を空けるためスクロールする。カーソルを動かさずにバーを閉じると、本文が高くなって最後の行より下に余分な
/// 空きができるので、詰めてファイルの頭から見せる（カーソルの下の 3 段は残す。頭が見えるので上には余白を空けない）
#[gpui_kit::test]
fn closing_the_bar_in_a_short_file_shows_the_head_again(cx: &mut TestAppContext) {
    // 最後の行の下に 3 段を空けると、バーを閉じた本文にちょうど収まる長さ（バーを開いた本文には収まらない）
    let (view, cx) = open(cx, "a.txt", &numbered(200), |_| {});
    let lines = room(&view, cx).below + 1 - SCROLL_MARGIN;
    let marks: Vec<usize> = (0..lines).collect();
    let (view, cx) = open(cx, "a.txt", &with_marks(lines, &marks), |_| {});
    bar_at_the_last_match(cx);
    let opened = room(&view, cx);
    // バーの分だけ低い本文では、最後の一致の下に 3 段を空けるとファイルの頭が隠れる（この確かめの前提）
    assert!(
        opened.row == lines - 1 && opened.top > 0,
        "バーを開いたまま: {opened:?}\n{}",
        summary(&view, cx)
    );
    keys(cx, "<esc>");
    assert_eq!(super::find_bar_state(&view, cx), BarState::Hidden);
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.top),
        (lines - 1, 0),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&view, cx)
    );
    assert!(closed.below >= SCROLL_MARGIN, "{closed:?}");
}

/// 長いファイルの終わりで同じことをすると、カーソルの下にちょうど 3 段を残すところまで詰める
/// （閉じて本文が高くなっても、最後の行の下の空きが広がらない）
#[gpui_kit::test]
fn closing_the_bar_at_the_end_of_a_long_file_keeps_just_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 199]), |_| {});
    bar_at_the_last_match(cx);
    assert_revealed(&view, cx, "バーを開いて最後の一致へ", 199);
    keys(cx, "<esc>");
    assert_revealed(&view, cx, "バーを閉じる", 199);
}

/// 最後の行より下の空きへ自分でスクロールしてから（ホイールと同じく、スクロールの位置だけを動かす）バーを
/// 閉じると、詰めるのは閉じて本文が高くなった分だけ。自分で空けた分は残す（閉じただけで引き戻さない）
#[gpui_kit::test]
fn closing_the_bar_keeps_the_space_scrolled_to_by_hand(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 199]), |_| {});
    bar_at_the_last_match(cx);
    assert_revealed(&view, cx, "バーを開いて最後の一致へ", 199);
    let by_hand: u8 = 5;
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| {
            let line_height = f64::from(f32::from(
                state.line_height().expect("the editor has been laid out"),
            ));
            let y = state.scroll_y_f64() - line_height * f64::from(by_hand);
            state.set_scroll_y_f64(y, cx);
        });
    });
    let scrolled = room(&view, cx);
    assert_eq!(
        scrolled.below,
        SCROLL_MARGIN + usize::from(by_hand),
        "{scrolled:?}"
    );
    keys(cx, "<esc>");
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.below),
        (scrolled.row, scrolled.below),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&view, cx)
    );
}

/// 本文の途中でバーを閉じても、最後の行より下に空きはできないので動かさない
#[gpui_kit::test]
fn closing_the_bar_in_the_middle_of_a_long_file_does_not_scroll(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[100]), |_| {});
    act(cx, OpenFind);
    keys(cx, "mark");
    let found = room(&view, cx);
    assert_eq!(found.row, 100, "{found:?}");
    keys(cx, "<esc>");
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.top),
        (found.row, found.top),
        "バーを閉じたあと: {closed:?}"
    );
}

/// 折り返した長い行のある文書の終わりで同じことをしても、段（画面の見た目の行）で数えて、カーソルの下に
/// ちょうど 3 段を残すところまで詰める（最後の行も折り返していて、カーソルはその頭の段にある）
#[gpui_kit::test]
fn closing_the_bar_at_the_end_of_wrapped_lines_keeps_just_the_margin(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let lines: Vec<String> = (1..=120)
        .map(|line| format!("l{line} {}", "wrapping words ".repeat(20)))
        .collect();
    let content = lines.join("\n") + "\n";
    let (view, cx) = open_untitled(cx, &host, &content);
    assert_wraps(&view, cx);
    act(cx, OpenFind);
    keys(cx, "l120 ");
    let opened = room(&view, cx);
    let last_row = view.read_with(cx, |view, cx| {
        view.editor.read(cx).display_map().display_row_count() - 1
    });
    // カーソルは最後の行の頭の段で、その下に最後の行の続きの段と、最後の改行のあとの空の段がある（この確かめの前提）
    assert!(
        opened.row + 1 < last_row && opened.below == SCROLL_MARGIN,
        "バーを開いたまま: {opened:?}（最後の段は {last_row}）\n{}",
        summary(&view, cx)
    );
    keys(cx, "<esc>");
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.below),
        (opened.row, SCROLL_MARGIN),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&view, cx)
    );
}

/// 画面に収まる、折り返した長い行のある短いファイルで、バーを開いたまま最後の一致へ動いてから閉じると、段で
/// 数えて詰め、ファイルの頭から見せる（[`closing_the_bar_in_a_short_file_shows_the_head_again`] の、頭に折り返した
/// 行があるもの）
#[gpui_kit::test]
fn closing_the_bar_in_a_short_file_with_wrapped_lines_shows_the_head_again(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    // バーを閉じた本文の段の数と、頭に置く折り返した行の段の数を測る
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    let rows = room(&view, cx).below + 1;
    let head = format!("head {}\n", "wrapping words ".repeat(20));
    let (view, cx) = open_untitled(cx, &host, &head);
    let head_rows = view.read_with(cx, |view, cx| {
        let map = view.editor.read(cx).display_map();
        map.display_row_count() - map.buffer_line_count()
    }) + 1;
    assert!(head_rows > 1, "頭の行が折り返していない");
    // 最後の行の下に 3 段を空けると、バーを閉じた本文にちょうど収まる段の数にする
    let short = rows - SCROLL_MARGIN - head_rows;
    let marks: Vec<usize> = (0..short).collect();
    let content = head + &with_marks(short, &marks);
    let (view, cx) = open_untitled(cx, &host, &content);
    assert_wraps(&view, cx);
    bar_at_the_last_match(cx);
    let opened = room(&view, cx);
    let last_row = head_rows + short - 1;
    assert!(
        opened.row == last_row && opened.top > 0,
        "バーを開いたまま: {opened:?}\n{}",
        summary(&view, cx)
    );
    keys(cx, "<esc>");
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.top),
        (last_row, 0),
        "バーを閉じたあと: {closed:?}\n{}",
        summary(&view, cx)
    );
    assert!(closed.below >= SCROLL_MARGIN, "{closed:?}");
}

/// 長い行が折り返していること（折り返しのテストの前提）
fn assert_wraps(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    let wraps = view.read_with(cx, |view, cx| {
        let map = view.editor.read(cx).display_map();
        map.display_row_count() > map.buffer_line_count()
    });
    assert!(wraps, "長い行が折り返していない");
}

/// 今のウインドウの高さを `ratio` 倍にする（幅はそのまま）
fn lower_window(cx: &mut VisualTestContext, ratio: f32) {
    resize_window(cx, 1.0, ratio);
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

/// ウインドウを低くしても、見えていたカーソルは上下に 3 段を空けて見えたまま（Vim は画面の大きさが変わっても
/// カーソルを見せる）。前はスクロールの位置がそのままで、画面の下のほうのカーソルが外に出ていた
#[gpui_kit::test]
fn lowering_the_window_keeps_the_cursor_in_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    keys(cx, "120G");
    let before = room(&view, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    lower_window(cx, 0.6);
    let after = room(&view, cx);
    assert_eq!(after.row, before.row, "{after:?}");
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
}

/// ホイールなどでカーソルを画面の外へ出していたときは、ウインドウを低くしてもカーソルへ戻らない
#[gpui_kit::test]
fn lowering_the_window_leaves_a_cursor_scrolled_away(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    keys(cx, "G");
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| state.set_scroll_y_f64(0.0, cx));
    });
    cx.update(TestWindowExt::render_frame);
    lower_window(cx, 0.6);
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    let scroll = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_y_f64());
    assert!(scroll.abs() < f64::EPSILON, "カーソルへ戻った: {scroll}");
}

/// 低くなって隠れるのは下の端だけなので、カーソルの下の余白が残っていれば、上の余白のために動かさない
/// （ホイールでカーソルを一番上の段に置いたあと、ウインドウを少し低くしても上へスクロールしない）
#[gpui_kit::test]
fn lowering_the_window_does_not_scroll_for_the_margin_above(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    keys(cx, "100G");
    // カーソルの段（99）を一番上に置く（ホイールで動かしたのと同じく、zz は余白を空けない）
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| {
            let line_height = f64::from(f32::from(state.line_height().expect("laid out")));
            state.set_scroll_y_f64(-99.0 * line_height, cx);
        });
    });
    let before = room(&view, cx);
    assert_eq!((before.row, before.above), (99, 0), "{before:?}");
    lower_window(cx, 0.9);
    let after = room(&view, cx);
    assert_eq!((after.top, after.above), (before.top, 0), "{after:?}");
}

/// 検索バーを開いて本文が低くなったときも、画面の下のほうのカーソルは下に 3 段を空けて見えたまま
#[gpui_kit::test]
fn opening_the_find_bar_keeps_the_cursor_in_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    keys(cx, "120G");
    let before = room(&view, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    act(cx, OpenFind);
    let after = room(&view, cx);
    assert_eq!(after.row, before.row, "{after:?}");
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
}

// MARK: ホイールのあと

/// カーソルの段（折り返したあとの画面の行。0 始まり）
fn cursor_row(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| {
        display_row(view.editor.read(cx), view.shown_cursor(cx))
    })
}

/// 幅と高さを 1 度に変えて折り返しが変わり、カーソルの段が増えても、見えていたカーソルは下に 3 段を空けて
/// 見えたまま。前に見えていたかは、前の描画で覚えたもので決める（新しい折り返しの段を前の高さで見ると、
/// 狭めて段が増えたカーソルを「前から見えていなかった」とみなし、画面の外へ出したままにしていた）
#[gpui_kit::test]
fn narrowing_and_lowering_the_window_keeps_a_wrapped_cursor_in_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &long_lines(200));
    keys(cx, "60G");
    let before = room(&view, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    resize_window(cx, 0.3, 0.9);
    let after = room(&view, cx);
    assert!(
        after.row > before.row,
        "折り返しで段が増えていない: {after:?}"
    );
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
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

/// 幅と高さを 1 度に変えて折り返しが減り、画面の外へ出していたカーソルの段が前の高さの内に入っても、
/// 前の描画で見えていなかったのでカーソルへ戻らない
#[gpui_kit::test]
fn widening_and_lowering_the_window_leaves_a_wrapped_cursor_scrolled_away(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &long_lines(200));
    resize_window(cx, 0.3, 1.0);
    let rows = room(&view, cx);
    let rows = rows.below + rows.above + 1;
    // 広げると（1 行 1 段）カーソルの段が、少し低くした画面の下の余白にかかる行。狭い今は 2 段以上に折り返す
    let line = rows - 2;
    keys(cx, &format!("{line}G"));
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| state.set_scroll_y_f64(0.0, cx));
    });
    cx.update(TestWindowExt::render_frame);
    assert!(
        cursor_row(&view, cx) >= rows,
        "カーソルが画面の内にある（前提）"
    );
    resize_window(cx, 1.0 / 0.3, 0.95);
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    assert_eq!(
        cursor_row(&view, cx),
        line - 1,
        "1 行 1 段に戻っていない（前提）"
    );
    let scroll = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_y_f64());
    assert!(scroll.abs() < f64::EPSILON, "カーソルへ戻った: {scroll}");
}

/// 高さを変えずに幅だけ狭めて折り返しが増え、カーソルの段が下へ動いても、見えていたカーソルは下に 3 段を空けて
/// 見えたまま
#[gpui_kit::test]
fn narrowing_the_window_keeps_a_wrapped_cursor_in_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &long_lines(200));
    keys(cx, "60G");
    let before = room(&view, cx);
    assert_eq!(before.below, SCROLL_MARGIN, "{before:?}");
    resize_window(cx, 0.3, 1.0);
    let after = room(&view, cx);
    assert!(
        after.row > before.row,
        "折り返しで段が増えていない: {after:?}"
    );
    assert_eq!(after.below, SCROLL_MARGIN, "{after:?}");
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

/// 幅だけ広げて折り返しが減り、画面の外へ出していたカーソルの段が画面の下の余白に入っても、前の描画で
/// 見えていなかったのでカーソルへ戻らない
#[gpui_kit::test]
fn widening_the_window_leaves_a_wrapped_cursor_scrolled_away(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &long_lines(200));
    resize_window(cx, 0.3, 1.0);
    let rows = room(&view, cx);
    let rows = rows.below + rows.above + 1;
    // 広げると（1 行 1 段）カーソルの段が、下から 2 段目（下の余白の中）に来る行。狭い今は 2 段以上に折り返す
    let line = rows - 1;
    keys(cx, &format!("{line}G"));
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| state.set_scroll_y_f64(0.0, cx));
    });
    cx.update(TestWindowExt::render_frame);
    assert!(
        cursor_row(&view, cx) >= rows,
        "カーソルが画面の内にある（前提）"
    );
    resize_window(cx, 1.0 / 0.3, 1.0);
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    assert_eq!(
        cursor_row(&view, cx),
        line - 1,
        "1 行 1 段に戻っていない（前提）"
    );
    let scroll = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_y_f64());
    assert!(scroll.abs() < f64::EPSILON, "カーソルへ戻った: {scroll}");
}

/// 折り返さないタブでは、幅を変えても段は動かないので、縦にスクロールしない（ホイールでカーソルを一番上の段に
/// 置いていても、上の余白のために動かさない）
#[gpui_kit::test]
fn narrowing_the_window_does_not_scroll_an_unwrapped_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &long_lines(200), |config| {
        config.editor.soft_wrap = false;
    });
    keys(cx, "100G");
    // カーソルの段（99）を一番上に置く（ホイールで動かしたのと同じく、zz は余白を空けない）
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| {
            let line_height = f64::from(f32::from(state.line_height().expect("laid out")));
            state.set_scroll_y_f64(-99.0 * line_height, cx);
        });
    });
    let before = room(&view, cx);
    assert_eq!((before.row, before.above), (99, 0), "{before:?}");
    resize_window(cx, 0.3, 1.0);
    let after = room(&view, cx);
    assert_eq!(
        (after.row, after.top, after.above),
        (99, 99, 0),
        "{after:?}"
    );
}
