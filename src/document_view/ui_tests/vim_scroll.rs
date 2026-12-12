//! Vim の `zt` `zz` `zb` と `Ctrl-E` `Ctrl-Y` を、本物のエディタコンポーネントで動かす。
//! スクロールしたあと、エディタがカーソルを見える所へ戻そうとして表示を動かし直さないことも確かめる。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::super::editor::scroll_margin;
use super::super::vim_effects::viewport;
use super::{keys, open_untitled};
use crate::host::memory::MemoryHost;

/// `l1`〜`l200` の 200 行
fn many_lines() -> String {
    (1..=200)
        .map(|number| format!("l{number}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// 全部見えている行（0 始まり。描き直してから、Vim に渡すのと同じ形で読む）
fn visible(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Range<usize> {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    let lines = view
        .read_with(cx, |view, cx| {
            viewport(view.editor.read(cx), false).visible_lines
        })
        .expect("the editor has been laid out")
        .lines();
    *lines.start()..*lines.end() + 1
}

/// カーソルの行（0 始まり）
fn cursor_line(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        state.text().to_string()[..state.cursor()]
            .matches('\n')
            .count()
    })
}

#[gpui_kit::test]
fn z_keys_put_the_cursor_line_at_the_top_middle_and_bottom(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &many_lines());
    let rows = visible(&view, cx).len();
    assert!(rows > 10, "the window shows {rows} lines");
    let margin = scroll_margin(rows);

    keys(cx, "100Gzt");
    let shown = visible(&view, cx);
    assert_eq!(cursor_line(&view, cx), 99);
    assert_eq!(shown.start, 99 - margin, "{shown:?}");

    keys(cx, "zb");
    let shown = visible(&view, cx);
    assert_eq!(cursor_line(&view, cx), 99);
    assert!(shown.contains(&(99 + margin)), "{shown:?}");
    assert!(!shown.contains(&(99 + margin + 1)), "{shown:?}");

    // Neovim と同じく、表示行が偶数なら下側を 1 行多く残す（10 行なら上に 4 行、下に 5 行）
    keys(cx, "zz");
    let shown = visible(&view, cx);
    assert_eq!(shown.start, 99 - (rows - 1) / 2, "{shown:?}");

    // 回数があれば、その行へ動いてから
    keys(cx, "50zt");
    assert_eq!(cursor_line(&view, cx), 49);
    assert_eq!(visible(&view, cx).start, 49 - margin);

    // 先頭の行は一番上より上へは行かない
    keys(cx, "ggzb");
    assert_eq!(visible(&view, cx).start, 0);
}

#[gpui_kit::test]
fn ctrl_e_and_ctrl_y_scroll_without_jumping_back(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &many_lines());
    let rows = visible(&view, cx).len();
    let margin = scroll_margin(rows);

    // 先頭で 5 行下へ。カーソルは一番上から `margin` 行の内側まで押し出される
    keys(cx, "5<c-e>");
    let shown = visible(&view, cx);
    assert_eq!(shown.start, 5, "{shown:?}");
    assert_eq!(cursor_line(&view, cx), 5 + margin);

    // カーソルが真ん中にあれば、カーソルは動かずに表示だけ動く
    keys(cx, "100Gzz");
    let top = visible(&view, cx).start;
    keys(cx, "<c-e>");
    assert_eq!(visible(&view, cx).start, top + 1);
    assert_eq!(cursor_line(&view, cx), 99);
    keys(cx, "3<c-y>");
    assert_eq!(visible(&view, cx).start, top - 2);
    assert_eq!(cursor_line(&view, cx), 99);

    // 下の端まで押し上げる。カーソルは一番下から `margin` 行の内側へ
    keys(cx, "100Gzt");
    let shown = visible(&view, cx);
    keys(cx, "<c-y>");
    let after = visible(&view, cx);
    assert_eq!(after.start + 1, shown.start, "{after:?}");
    assert_eq!(cursor_line(&view, cx), 99);
    keys(cx, &format!("{rows}<c-y>"));
    let after = visible(&view, cx);
    assert!(cursor_line(&view, cx) < 99);
    assert!(
        after.contains(&(cursor_line(&view, cx) + margin)),
        "{after:?}"
    );
}

/// `Ctrl-D` `Ctrl-U` `Ctrl-F` `Ctrl-B` は、表示とカーソルを同じ行数だけ動かす（カーソルを動かしたあとで
/// エディタが表示を戻さない）
#[gpui_kit::test]
fn page_keys_scroll_the_view_with_the_cursor(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &many_lines());
    let rows = visible(&view, cx).len();
    let half = rows / 2;
    // `Ctrl-F` `Ctrl-B` は 1 画面より 2 行少なく（Vim と同じ）
    let page = rows - 2;
    keys(cx, "<c-d>");
    assert_eq!(cursor_line(&view, cx), half);
    assert_eq!(visible(&view, cx).start, half);
    keys(cx, "<c-f>");
    assert_eq!(cursor_line(&view, cx), half + page);
    assert_eq!(visible(&view, cx).start, half + page);
    keys(cx, "<c-b>");
    assert_eq!(cursor_line(&view, cx), half);
    assert_eq!(visible(&view, cx).start, half);
    keys(cx, "<c-u>");
    assert_eq!(cursor_line(&view, cx), 0);
    assert_eq!(visible(&view, cx).start, 0);
}

/// `PageDown` `PageUp` は `Ctrl-F` `Ctrl-B` と同じく 1 画面動く（Ctrl-F / Ctrl-B に読み替えるのは Vim の入口）
#[gpui_kit::test]
fn page_down_and_page_up_move_one_screen(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &many_lines());
    let page = visible(&view, cx).len() - 2;
    keys(cx, "<pagedown>");
    assert_eq!(cursor_line(&view, cx), page);
    assert_eq!(visible(&view, cx).start, page);
    keys(cx, "<pagedown><pageup>");
    assert_eq!(cursor_line(&view, cx), page);
    assert_eq!(visible(&view, cx).start, page);
    keys(cx, "<pageup>");
    assert_eq!(cursor_line(&view, cx), 0);
    assert_eq!(visible(&view, cx).start, 0);
}
