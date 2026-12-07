//! カーソルを動かしたとき、カーソルの上下に [`SCROLL_MARGIN`] 段を空けて見せる（Vim の 'scrolloff'）。
//!
//! キーで上下に動かしたとき（Vim を使うときの `j` `k`、使わないときの ↓ ↑）と、検索バーで一致へ動いたとき・
//! 置き換えたとき・一括置換のプレビューで本文が低くなったとき、元に戻す・やり直すのとき（Vim の `u` `Ctrl-R`、
//! メニュー、Cmd-Z）、同じ語を選ぶ（Cmd-D）で出現を足したとき。差分の一覧の次の変更 / 前の変更は
//! `diff_view::ui_tests`、`zz file:line` は `workspace::ui_tests::arguments_tests` で確かめる。
//!
//! 数えるのは、本文の枠（エディタコンポーネントが行を並べる所）に全部見えている段。枠がステータスバーに
//! 隠れていないことも確かめる。ファイルの終わりでも、最後の行の下の空き（エディタコンポーネントが最後の行より
//! 下までスクロールさせる所）を使って空ける。検索バーかプレビューを閉じて本文が高くなったら、その空きのうち
//! カーソルの下の 3 段より余分な所を詰める（カーソルが動かなくても）。

use std::sync::Arc;

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;

use super::super::DocumentView;
use super::super::editor::SCROLL_MARGIN;
use super::super::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use super::super::status_bar::MODE_BADGE_ID;
use super::find_bar::find_and_replace;
use super::{act, keys, open, open_scratch, press, primary, summary, without_vim};
use crate::actions::{OpenFind, SelectNextOccurrence};
use crate::host::memory::MemoryHost;
use crate::test_support::{self, Room, click, render};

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

/// プレビューを当てたときも、最後に置き換えた所の行へ行き、下に 3 段を空けて見せる（見せる位置を決めるのは
/// プレビューを閉じて本文が高くなってから。閉じる前の低い本文で決めると、下に空く段が 3 より多くなる）
#[gpui_kit::test]
fn applying_the_preview_moves_to_the_last_replaced_line_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 80, 150]), |_| {});
    find_and_replace(cx, "mark", "done");
    press(cx, &primary("enter"));
    keys(cx, "<enter>");
    assert!(!super::text(&view, cx).contains("mark"), "当てていない");
    assert_revealed(&view, cx, "プレビューを当てる", 150, Side::Below);
}

/// 画面に収まる短いファイルでプレビューを当てても、ファイルの頭から見える。プレビューで低くなった本文では最後の
/// 行の下に 3 段を空けるのにスクロールが要るが、当てるとプレビューが閉じて本文が高くなるので、高くなった本文で
/// 見せる位置を決める（スクロールは要らない）。バーを閉じても同じ
#[gpui_kit::test]
fn applying_the_preview_in_a_short_file_keeps_the_head_in_view(cx: &mut TestAppContext) {
    let marks: Vec<usize> = (0..30).collect();
    let (view, cx) = open(cx, "a.txt", &with_marks(30, &marks), |_| {});
    find_and_replace(cx, "mark", "done");
    press(cx, &primary("enter"));
    render(cx);
    // プレビューの本文は低く、最後の行の下に 3 段を空けるとファイルの頭が隠れる（この確かめの前提）
    let preview = room(&view, cx);
    assert!(
        preview.below + preview.above + 1 < 30 + SCROLL_MARGIN,
        "プレビューの本文が低くない: {preview:?}"
    );
    keys(cx, "<enter>");
    assert!(!super::text(&view, cx).contains("mark"), "当てていない");
    let applied = room(&view, cx);
    assert_eq!(
        (applied.row, applied.top),
        (29, 0),
        "当てたあと: {applied:?}\n{}",
        summary(&view, cx)
    );
    assert!(applied.below >= SCROLL_MARGIN, "当てたあと: {applied:?}");
    keys(cx, "<esc>");
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.top),
        (29, 0),
        "バーを閉じたあと: {closed:?}"
    );
}

/// プレビューを出して最後の一致へ動く（検索欄で Shift-Enter。先頭の一致から戻って最後へ）
fn preview_at_the_last_match(cx: &mut VisualTestContext) {
    find_and_replace(cx, "mark", "done");
    press(cx, &primary("enter"));
    click(cx, PATTERN_ID);
    keys(cx, "<s-enter>");
}

/// 画面に収まる短いファイルで、プレビューを出したまま最後の一致へ動くと、低い本文で最後の行の下に 3 段を空ける
/// ためスクロールする。カーソルを動かさずにプレビューを閉じると、本文が高くなって最後の行より下に余分な空きが
/// できるので、詰めてファイルの頭から見せる（カーソルの下の 3 段は残す。頭が見えるので上には余白を空けない）。
/// 続けてバーを閉じても同じ（1 行目が欠けない）
#[gpui_kit::test]
fn closing_the_preview_in_a_short_file_shows_the_head_again(cx: &mut TestAppContext) {
    let marks: Vec<usize> = (0..30).collect();
    let (view, cx) = open(cx, "a.txt", &with_marks(30, &marks), |_| {});
    preview_at_the_last_match(cx);
    // プレビューの低い本文では、最後の一致の下に 3 段を空けるとファイルの頭が隠れる（この確かめの前提）
    let previewing = room(&view, cx);
    assert!(
        previewing.row == 29 && previewing.top > 0,
        "プレビュー中: {previewing:?}\n{}",
        summary(&view, cx)
    );
    keys(cx, "<esc>");
    assert_eq!(super::find_bar::state(&view, cx), BarState::Open);
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.top),
        (29, 0),
        "プレビューを閉じたあと: {closed:?}\n{}",
        summary(&view, cx)
    );
    assert!(closed.below >= SCROLL_MARGIN, "{closed:?}");
    keys(cx, "<esc>");
    assert_eq!(super::find_bar::state(&view, cx), BarState::Hidden);
    let hidden = room(&view, cx);
    assert_eq!(
        (hidden.row, hidden.top),
        (29, 0),
        "バーを閉じたあと: {hidden:?}\n{}",
        summary(&view, cx)
    );
}

/// 長いファイルの終わりで同じことをすると、カーソルの下にちょうど 3 段を残すところまで詰める
/// （閉じるたびに本文が高くなるが、最後の行の下の空きが広がらない）
#[gpui_kit::test]
fn closing_the_preview_at_the_end_of_a_long_file_keeps_just_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 199]), |_| {});
    preview_at_the_last_match(cx);
    assert_revealed(&view, cx, "プレビュー中に最後の一致へ", 199, Side::Below);
    keys(cx, "<esc>");
    assert_revealed(&view, cx, "プレビューを閉じる", 199, Side::Below);
    keys(cx, "<esc>");
    assert_revealed(&view, cx, "バーを閉じる", 199, Side::Below);
}

/// プレビューを出したまま最後の一致へ動いてから当てても、最後に置き換えた行（同じ行）の下にちょうど 3 段。
/// 当てるとプレビューが閉じて本文が高くなり、カーソルの下の余白は足りたまま、最後の行より下に余分な空きができる
/// ので、それを詰める
#[gpui_kit::test]
fn applying_the_preview_at_the_last_match_keeps_just_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 199]), |_| {});
    preview_at_the_last_match(cx);
    assert_revealed(&view, cx, "プレビュー中に最後の一致へ", 199, Side::Below);
    click(cx, REPLACEMENT_ID);
    keys(cx, "<enter>");
    assert!(!super::text(&view, cx).contains("mark"), "当てていない");
    assert_revealed(&view, cx, "プレビューを当てる", 199, Side::Below);
}

/// 最後の行より下の空きへ自分でスクロールしてから（ホイールと同じく、スクロールの位置だけを動かす）プレビューや
/// バーを閉じると、詰めるのは閉じて本文が高くなった分だけ。自分で空けた分は残す（閉じただけで引き戻さない）
#[gpui_kit::test]
fn closing_the_preview_keeps_the_space_scrolled_to_by_hand(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[10, 199]), |_| {});
    preview_at_the_last_match(cx);
    assert_revealed(&view, cx, "プレビュー中に最後の一致へ", 199, Side::Below);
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
    for step in ["プレビューを閉じる", "バーを閉じる"] {
        keys(cx, "<esc>");
        let now = room(&view, cx);
        assert_eq!(
            (now.row, now.below),
            (scrolled.row, scrolled.below),
            "{step}: {now:?}\n{}",
            summary(&view, cx)
        );
    }
}

/// 本文の途中でプレビューやバーを閉じても、最後の行より下に空きはできないので動かさない
#[gpui_kit::test]
fn closing_the_preview_in_the_middle_of_a_long_file_does_not_scroll(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[100]), |_| {});
    find_and_replace(cx, "mark", "done");
    press(cx, &primary("enter"));
    let previewing = room(&view, cx);
    assert_eq!(previewing.row, 100, "{previewing:?}");
    for step in ["プレビューを閉じる", "バーを閉じる"] {
        keys(cx, "<esc>");
        let now = room(&view, cx);
        assert_eq!(
            (now.row, now.top),
            (previewing.row, previewing.top),
            "{step}: {now:?}"
        );
    }
}

/// プレビューを開くと本文が低くなる。今の一致が隠れたり、下の余白が欠けたりするなら、上下に 3 段を空けて見せ直す
/// （見せ直すのは、本文を低くして配置したあとなので、次の描画で当たる。2 回描いてから数える）
#[gpui_kit::test]
fn opening_the_preview_keeps_the_current_match_in_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[100]), |_| {});
    find_and_replace(cx, "mark", "done");
    assert_revealed(&view, cx, "打って探す", 100, Side::Below);
    press(cx, &primary("enter"));
    render(cx);
    assert_revealed(&view, cx, "プレビューを開く", 100, Side::Below);
}

/// プレビューの高さが変わるたび（置換欄に打つたびの作り直し）も、今の一致を上下に 3 段を空けて見せ直す。
/// 置換文字列が一致と同じあいだは差分の行がなく（上の行だけ）、変えると差分の行が出て高くなる
#[gpui_kit::test]
fn rebuilding_the_preview_keeps_the_current_match_in_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[100]), |_| {});
    find_and_replace(cx, "mark", "mark");
    assert_revealed(&view, cx, "打って探す", 100, Side::Below);
    press(cx, &primary("enter"));
    render(cx);
    assert_revealed(&view, cx, "差分の行がないプレビュー", 100, Side::Below);
    keys(cx, "s");
    render(cx);
    assert_revealed(
        &view,
        cx,
        "差分の行が出て高くなったプレビュー",
        100,
        Side::Below,
    );
}

/// Vim を使わないとき、同じ語を選ぶ（Cmd-D）で画面の外の次の出現を足すと、足した出現の上下に 3 段を空けて見せる
#[gpui_kit::test]
fn selecting_the_next_occurrence_off_the_screen_shows_it_with_the_margin(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &with_marks(200, &[0, 150]), without_vim);
    act(cx, SelectNextOccurrence);
    act(cx, SelectNextOccurrence);
    let now = room_at(&view, cx, |view, _| {
        view.occurrences.last().map_or(0, |last| last.end)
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
    let (view, cx) = open_scratch(cx, &host, &numbered(200));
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
