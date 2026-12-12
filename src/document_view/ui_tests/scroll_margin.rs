//! カーソルを動かしたとき、カーソルの上下に [`SCROLL_MARGIN`] 段を空けて見せる（Vim の 'scrolloff'）。
//!
//! キーで上下に動かしたとき（Vim を使うときの `j` `k`、使わないときの ↓ ↑）と、検索バーで一致へ動いたとき・
//! 置き換えたとき、元に戻す・やり直すのとき（Vim の `u` `Ctrl-R`、メニュー、Cmd-Z）、同じ語を選ぶ（Cmd-D）で
//! 出現を足したとき、ホイールで画面の外へ出したカーソルへキーで戻ったとき。差分の一覧の次の変更 / 前の変更は `diff_view::ui_tests`、`zz file:line` は
//! `workspace::ui_tests::arguments_tests` で確かめる。
//!
//! 数えるのは、本文の枠（エディタコンポーネントが行を並べる所）に全部見えている段。枠がステータスバーに
//! 隠れていないことも確かめる。ファイルの終わりでも、最後の行の下の空き（エディタコンポーネントが最後の行より
//! 下までスクロールさせる所）を使って空ける。検索バーを閉じて本文が高くなったら、その空きのうち
//! カーソルの下の 3 段より余分な所を詰める（カーソルが動かなくても）。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, ScrollDelta, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::app::screen::SCROLL_MARGIN;

use super::super::DocumentView;
use super::super::editor::display_row;
use super::super::status_bar::MODE_BADGE_ID;
use super::find_bar::find_and_replace;
use super::{act, keys, open, open_untitled, press, primary, summary, without_vim};
use crate::actions::{OpenFind, SelectNextOccurrence};
use crate::host::memory::MemoryHost;
use crate::test_support::{self, Room, click};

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
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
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
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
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
    let (view, cx) = open_untitled(cx, &host, &numbered(10));
    let after = press_down(&view, cx, "j", 15);
    assert_eq!((after.row, after.top), (9, 0), "{after:?}");
}

/// `H` `M` `L` は、上下に残す段の内側へ動くので、何度押してもスクロールしない（Neovim の 'scrolloff' と同じ）
#[gpui_kit::test]
fn h_m_and_l_move_inside_the_margin_without_scrolling(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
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

/// `l1`〜`l200` の行のうち、`long`（0 始まりの行）だけを、画面より長く折り返す行にしたもの（最後に改行）
fn with_long_line(long: usize) -> String {
    (0..200)
        .map(|line| {
            if line == long {
                format!("{}\n", "word ".repeat(3000))
            } else {
                format!("l{}\n", line + 1)
            }
        })
        .collect()
}

/// `line` 行目（0 始まり）の段
fn rows_of(view: &Entity<DocumentView>, cx: &mut VisualTestContext, line: usize) -> Range<usize> {
    view.read_with(cx, |view, cx| {
        let map = view.editor.read(cx).display_map();
        map.buffer_line_to_display_row_range(line)
            .expect("the line is shown")
    })
}

/// 一番上を `row` の段の頭にそろえる（ホイールで動かしたのと同じく、zz は余白を空けない）
fn scroll_to_row(view: &Entity<DocumentView>, cx: &mut VisualTestContext, row: usize) {
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        editor.update(cx, |state, cx| {
            let line_height = f64::from(f32::from(state.line_height().expect("laid out")));
            #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
            let y = -(row as f64) * line_height;
            state.set_scroll_y_f64(y, cx);
        });
    });
}

/// `keys` を順に押す。押すたびに、表示が `start` から動かず、カーソルの上下に `SCROLL_MARGIN` 段が空いていること
fn press_without_scrolling(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    start: Room,
    keys_to_press: &[&str],
) {
    for key in keys_to_press {
        keys(cx, key);
        let now = room(view, cx);
        assert_eq!(now.top, start.top, "{key}: {now:?}\n{}", summary(view, cx));
        assert!(
            now.above >= SCROLL_MARGIN && now.below >= SCROLL_MARGIN,
            "{key}: {now:?}"
        );
    }
}

/// 画面の下の端に、折り返した長い行が途中まで見えていても、`H` `L` はスクロールしない。余白はエディタと同じく
/// 段で数え、長い行の頭の段の上下に余白が空くなら、その行へ動く（行で数えると、上の短い行へ動いて、エディタが
/// 上の余白を空けるためにスクロールしていた）
#[gpui_kit::test]
fn h_and_l_do_not_scroll_with_a_long_line_cut_at_the_bottom(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &with_long_line(53));
    keys(cx, "53G");
    // 短い 50〜52 行目（0 始まり）の下に、長い 53 行目が下の端の外まで続く
    scroll_to_row(&view, cx, 50);
    let start = room(&view, cx);
    let long = rows_of(&view, cx, 53);
    assert!(
        long.end > start.top + start.above + start.below + 1,
        "長い行が下の端で切れていない: {long:?} {start:?}"
    );
    press_without_scrolling(&view, cx, start, &["H", "L", "H"]);
}

/// 画面の上の端に、折り返した長い行の終わりの段だけが見えていても、`H` `L` はスクロールしない（行で数えると、
/// 下の短い行の数が足りず、下の余白の欠ける行へ動いていた）
#[gpui_kit::test]
fn h_and_l_do_not_scroll_with_a_long_line_cut_at_the_top(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &with_long_line(50));
    let screen = room(&view, cx);
    let screen = screen.above + screen.below + 1;
    let long = rows_of(&view, cx, 50);
    keys(cx, "55G");
    // 長い 50 行目（0 始まり）の終わりの段と、そのあとの短い 4 行が見える。カーソルは 4 行目
    scroll_to_row(&view, cx, long.end + 4 - screen);
    let start = room(&view, cx);
    assert_eq!(start.below, 0, "短い 4 行目が下の端にない: {start:?}");
    press_without_scrolling(&view, cx, start, &["H", "L", "H"]);
}

/// 折り返した長い 1 行目の途中から見えているとき（下から `k` で戻ってきた所など）、`H` は 1 行目の頭へ戻って
/// スクロールせず、頭の見えている 2 行目に止まる
#[gpui_kit::test]
fn h_does_not_scroll_back_to_the_head_of_a_long_first_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let content = format!("{}\n{}", "word ".repeat(300), numbered(100));
    let (view, cx) = open_untitled(cx, &host, &content);
    let first = rows_of(&view, cx, 0);
    assert!(first.len() > 2, "1 行目が折り返していない: {first:?}");
    keys(cx, "21G");
    scroll_to_row(&view, cx, 2);
    let start = room(&view, cx);
    press_without_scrolling(&view, cx, start, &["H"]);
    assert_eq!(room(&view, cx).row, first.end, "2 行目の頭にない");
}

/// カーソルのある行（0 始まり）
fn cursor_line(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| {
        use gpui_kit::base::input::RopeExt as _;
        let state = view.editor.read(cx);
        state.text().offset_to_point(state.cursor()).row
    })
}

/// 大きく畳んだ所が画面の端の近くにあっても、`H` `L` は畳んで隠れた行へ動かず、スクロールしない（畳んだ所は
/// 頭の行の 1 段だけを余白に数える）
#[gpui_kit::test]
fn h_and_l_skip_a_folded_range(cx: &mut TestAppContext) {
    // 0〜99 行目、100 行目の関数の中身（101〜400 行目）、401 行目の `}`、そのあとの 200 行
    let content = format!(
        "{}fn f() {{\n{}}}\n{}",
        "// a\n".repeat(100),
        "    g();\n".repeat(300),
        "// b\n".repeat(200)
    );
    let (view, cx) = open(cx, "a.rs", &content, |_| {});
    let folded = view.update(cx, |view, cx| {
        view.editor
            .update(cx, |state, cx| state.set_folded(100, true, cx))
    });
    assert!(folded, "100 行目の関数は畳める");
    assert_eq!(
        rows_of(&view, cx, 401),
        101..102,
        "400 行目まで畳めていない"
    );
    // 一番上は 98 行目。上の余白の 3 段は 98・99・100 行目
    keys(cx, "406G");
    scroll_to_row(&view, cx, 98);
    let start = room(&view, cx);
    press_without_scrolling(&view, cx, start, &["H"]);
    assert_eq!(cursor_line(&view, cx), 401, "畳んだ所のあとの行にない");
    // 一番下は 402 行目。下の余白の 3 段は 100・401・402 行目
    let screen = start.above + start.below + 1;
    keys(cx, "90G");
    scroll_to_row(&view, cx, 103 - screen);
    let start = room(&view, cx);
    press_without_scrolling(&view, cx, start, &["L"]);
    assert_eq!(cursor_line(&view, cx), 99, "畳んだ所の前の行にない");
}

/// Visual モードでは、`j` `k` で動かす選択の端（カーソルを描く所）の上下に空ける。選択の起点が画面の外へ
/// 出ても、表示は起点へ戻らない（エディタコンポーネントは選択範囲を置くと起点へ寄せる）
#[gpui_kit::test]
fn visual_mode_keeps_the_margin_around_the_moving_end(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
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
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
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
    let (view, cx) = open_untitled(cx, &host, &content);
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

// MARK: 検索バー・元に戻す

/// どちら側の余白を確かめるか（画面の外から来た側）
#[derive(Debug, Clone, Copy)]
enum Side {
    Above,
    Below,
}

/// カーソルが `row` の段にあり、`side` の側にちょうど `SCROLL_MARGIN` 段が空いていること
fn assert_revealed(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    what: &str,
    row: usize,
    side: Side,
) {
    let now = room(view, cx);
    let margin = match side {
        Side::Above => now.above,
        Side::Below => now.below,
    };
    assert_eq!(
        (now.row, margin),
        (row, SCROLL_MARGIN),
        "{what}（{side:?}）: {now:?}\n{}",
        summary(view, cx)
    );
}

/// 検索バーで画面の外の一致へ動くと、描くカーソル（Vim を使うときは一致の頭）の上下に 3 段を空けて見せる。
/// 打つたびに探すとき・Enter・Shift-Enter・次へのボタン・閉じたあとの前を探すショートカットのどれでも
#[gpui_kit::test]
fn the_find_bar_moves_to_a_match_off_the_screen_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[100, 180]), |_| {});
    act(cx, OpenFind);
    keys(cx, "mark");
    assert_revealed(&view, cx, "打って探す", 100, Side::Below);
    keys(cx, "<enter>");
    assert_revealed(&view, cx, "Enter", 180, Side::Below);
    keys(cx, "<s-enter>");
    assert_revealed(&view, cx, "Shift-Enter", 100, Side::Above);
    click(cx, "next");
    assert_revealed(&view, cx, "次へのボタン", 180, Side::Below);
    keys(cx, "<esc>");
    press(cx, &primary("shift-g"));
    assert_revealed(&view, cx, "閉じたあとの前を探す", 100, Side::Above);
}

/// Vim の Visual モードから検索バーで動いたときも、一致の上下に 3 段を空けて見せる。一致を選ぶと Visual モードを
/// 抜けるので、描いているカーソルも一致の所にある（動く前の Visual モードの端が画面の外に残らない）
#[gpui_kit::test]
fn the_find_bar_shows_the_match_from_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[100]), |_| {});
    keys(cx, "Vj");
    act(cx, OpenFind);
    keys(cx, "mark");
    let now = room(&view, cx);
    assert_eq!((now.row, now.below), (100, SCROLL_MARGIN), "{now:?}");
}

/// 1 つ置換して次の一致へ動くときも同じ（置換欄の Enter・置換のボタン）
#[gpui_kit::test]
fn replacing_one_match_moves_to_the_next_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 80, 120]), |_| {});
    keys(cx, "100Gzz");
    find_and_replace(cx, "mark", "done");
    // 120 行目を置き換え、先頭へ戻って 10 行目の一致へ
    keys(cx, "<enter>");
    assert_revealed(&view, cx, "置換欄の Enter", 10, Side::Above);
    click(cx, "replace");
    assert_revealed(&view, cx, "置換のボタン", 80, Side::Below);
}

/// すべて置換すると、カーソルは最後に置き換えた所の行へ行く（Neovim の `:%s` と同じ）。画面の外なら、来た側に
/// 3 段を空けて見せる。下へ（打って探した最初の一致の先）も、上へ（閉じて `G` で離れてから開き直す。開き直しても
/// 一致へは動かない）も
#[gpui_kit::test]
fn replacing_all_moves_to_the_last_replaced_line_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 80, 150]), |_| {});
    find_and_replace(cx, "mark", "done");
    click(cx, "replace-all");
    assert_revealed(&view, cx, "下へ", 150, Side::Below);
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 40]), |_| {});
    find_and_replace(cx, "mark", "done");
    keys(cx, "<esc>G");
    press(cx, super::find_bar::replace_key());
    click(cx, "replace-all");
    assert!(!super::text(&view, cx).contains("mark"), "置き換えていない");
    assert_revealed(&view, cx, "上へ", 40, Side::Above);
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
    assert_eq!(super::find_bar::state(&view, cx), BarState::Hidden);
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
    assert_revealed(&view, cx, "バーを開いて最後の一致へ", 199, Side::Below);
    keys(cx, "<esc>");
    assert_revealed(&view, cx, "バーを閉じる", 199, Side::Below);
}

/// 最後の行より下の空きへ自分でスクロールしてから（ホイールと同じく、スクロールの位置だけを動かす）バーを
/// 閉じると、詰めるのは閉じて本文が高くなった分だけ。自分で空けた分は残す（閉じただけで引き戻さない）
#[gpui_kit::test]
fn closing_the_bar_keeps_the_space_scrolled_to_by_hand(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 199]), |_| {});
    bar_at_the_last_match(cx);
    assert_revealed(&view, cx, "バーを開いて最後の一致へ", 199, Side::Below);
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

/// Vim を使わないとき、同じ語を選ぶ（Cmd-D）で画面の外の次の出現を足すと、足した出現の上下に 3 段を空けて見せる
#[gpui_kit::test]
fn selecting_the_next_occurrence_off_the_screen_shows_it_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[0, 150]), without_vim);
    act(cx, SelectNextOccurrence);
    act(cx, SelectNextOccurrence);
    let now = room_at(&view, cx, |view, cx| {
        // 足した出現（主の選択のほかで、いちばん後ろのもの）
        let selections = view.editor.read(cx).selections();
        selections.last().map_or(0, |(last, _)| last.end)
    });
    assert_eq!(
        (now.row, now.below),
        (150, SCROLL_MARGIN),
        "{now:?}\n{}",
        summary(&view, cx)
    );
}

/// Vim を使わないとき、Cmd-Z（Linux は Ctrl-Z）で画面の外の変更へ戻ると、上下に 3 段を空けて見せる。
/// やり直す（Cmd-Shift-Z）も同じ
#[gpui_kit::test]
fn undo_without_vim_shows_the_change_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &numbered(200), without_vim);
    keys(cx, &"<down>".repeat(149));
    keys(cx, "X");
    keys(cx, &"<up>".repeat(149));
    press(cx, &primary("z"));
    assert_revealed(&view, cx, "Cmd-Z", 149, Side::Below);
    keys(cx, &"<down>".repeat(60));
    press(cx, &primary("shift-z"));
    assert_revealed(&view, cx, "Cmd-Shift-Z", 149, Side::Above);
}

/// Vim を使うとき、メニューの元に戻す・やり直すと Cmd-Z でも、Vim の `u` `Ctrl-R` と同じく 3 段を空ける
#[gpui_kit::test]
fn undo_from_the_menu_shows_the_change_with_the_margin(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    keys(cx, "150Gxgg");
    act(cx, Undo);
    assert_revealed(&view, cx, "メニューの元に戻す", 149, Side::Below);
    keys(cx, "G");
    act(cx, Redo);
    assert_revealed(&view, cx, "メニューのやり直す", 149, Side::Above);
    keys(cx, "gg");
    press(cx, &primary("z"));
    assert_revealed(&view, cx, "Cmd-Z", 149, Side::Below);
    keys(cx, "G<c-r>");
    assert_revealed(&view, cx, "Ctrl-R", 149, Side::Above);
    keys(cx, "ggu");
    assert_revealed(&view, cx, "u", 149, Side::Below);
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

/// 本文の上でホイールを `lines` 行ぶん回す（正は上へ、負は下へ）。表示だけが動き、カーソルは動かない
fn wheel(view: &Entity<DocumentView>, cx: &mut VisualTestContext, lines: f32) {
    let cursor = view.read_with(cx, DocumentView::shown_cursor);
    cx.update(|window, cx| {
        let delta = ScrollDelta::Lines(gpui_kit::point(0., lines));
        window.scroll("input-state", delta, cx);
    });
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    let after = view.read_with(cx, DocumentView::shown_cursor);
    assert_eq!(after, cursor, "ホイールでカーソルが動いた");
}

/// カーソルを 100 行目（段 99）に置いてから、ホイールで画面の外へ出し、`down`・`up` を押す。押すたびに、カーソルの
/// 所へ戻り、画面の外から来た側にちょうど 3 段を空けて見せる
fn keys_after_the_wheel_go_back_to_the_cursor(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    down: &str,
    up: &str,
) {
    assert_eq!(room(view, cx).row, 99);
    // いちばん上まで戻す。カーソルは画面の下の外
    wheel(view, cx, 300.);
    let scroll = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_y_f64());
    assert!(
        scroll.abs() < f64::EPSILON,
        "いちばん上まで戻っていない: {scroll}"
    );
    keys(cx, down);
    assert_revealed(view, cx, "ホイールで上へ回したあと", 100, Side::Below);
    // いちばん下まで送る。カーソルは画面の上の外
    wheel(view, cx, -300.);
    let scroll = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_y_f64());
    let line_height = view.read_with(cx, |view, cx| {
        let height = view.editor.read(cx).line_height().expect("laid out");
        f64::from(f32::from(height))
    });
    assert!(
        -scroll / line_height > 101.0,
        "段 100 が画面に残る: {scroll}"
    );
    keys(cx, up);
    assert_revealed(view, cx, "ホイールで下へ回したあと", 99, Side::Above);
}

/// Vim の `j` `k` で
#[gpui_kit::test]
fn j_and_k_after_the_wheel_go_back_to_the_cursor_with_the_margin(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, &numbered(200));
    keys(cx, "100G");
    keys_after_the_wheel_go_back_to_the_cursor(&view, cx, "j", "k");
}

/// Vim を使わないときの ↓ ↑ も同じ
#[gpui_kit::test]
fn arrow_keys_after_the_wheel_go_back_to_the_cursor_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &numbered(200), without_vim);
    keys(cx, &"<down>".repeat(99));
    keys_after_the_wheel_go_back_to_the_cursor(&view, cx, "<down>", "<up>");
}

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
