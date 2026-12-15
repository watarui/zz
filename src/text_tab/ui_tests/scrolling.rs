//! スクロールのつなぎ込み: キー・検索バー・元に戻す・ホイールのあとにカーソルの上下に [`SCROLL_MARGIN`] 段を空けて
//! 見せる（Vim の 'scrolloff'）。Vim の `zt` `zz` `zb`・`Ctrl-E` `Ctrl-Y`・画面送り、`gj` `gk` が本文の画面の
//! 折り返しで動くこと。
//!
//! どれだけ動かすか（余白の数え方・折り返した行・最後の行の下の空き）は Core の `layout::scroll` のテストにある。
//! ここでは、それぞれの入口が本文の画面にカーソルを見せるよう頼むことを確かめる。本文の画面の大きさが変わったとき
//! （ウインドウの大きさ・検索バーの開け閉め）は `scrolling/resizing.rs`。

mod resizing;

use std::sync::Arc;

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::{Entity, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point};
use zz_core::app::screen::SCROLL_MARGIN;
use zz_core::config::{AppConfig, KeyStyle};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::find_bar::find_and_replace;
use super::untitled_session;
use crate::actions::{OpenFind, ToggleSoftWrap};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, click, keys, press, primary, render};

/// 中身 `text` の無題のタブを、設定を `configure` で変えて開く（Vim のキー）
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = text_pane_config();
    configure(&mut config);
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), config);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// Vim を使わない
fn without_vim(config: &mut AppConfig) {
    config.keymap = KeyStyle::Plain;
}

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

/// 描くカーソルの行の上と下に、全部見えている画面の行の数（折り返さないテキストで使う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Room {
    /// カーソルの行（0 始まり）
    line: usize,
    above: usize,
    below: usize,
    /// 一番上に見えている行
    top: usize,
}

/// 描き直してから、描くカーソルの行の上と下に全部見えている画面の行を数える。カーソルが見えていなければ落ちる
fn room(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Room {
    render(cx);
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        let pane = tab.pane().read(cx);
        let screen = pane.drawn_screen().expect("the pane is drawn");
        let rect = pane
            .cursor_rect(tab.text_cursor())
            .expect("the cursor is on screen");
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "画面の中の行の番号は小さい正の数"
        )]
        let index = (rect.y / screen.line_height).round() as usize;
        let rows = screen.rows();
        assert!(
            index < rows,
            "カーソルが下の端で欠けている: {index} / {rows}"
        );
        let line = tab.text()[..tab.text_cursor()].matches('\n').count();
        Room {
            line,
            above: index,
            below: rows - 1 - index,
            top: pane.top().line,
        }
    })
}

/// `key` を `times` 回押す。押すたびに、カーソルの下に `SCROLL_MARGIN` 段が空いていて、スクロールしたあとは
/// ちょうど `SCROLL_MARGIN` 段であること（余分に動かない）を確かめる。最後の数を返す
fn press_down(tab: &Entity<TextTab>, cx: &mut VisualTestContext, key: &str, times: usize) -> Room {
    let mut last = room(tab, cx);
    for step in 1..=times {
        keys(cx, key);
        let now = room(tab, cx);
        assert!(
            now.below >= SCROLL_MARGIN,
            "{step} 回目の {key}: {now:?}\n{}",
            summary(tab, cx)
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
fn press_up(tab: &Entity<TextTab>, cx: &mut VisualTestContext, key: &str, times: usize) -> Room {
    let mut last = room(tab, cx);
    for step in 1..=times {
        keys(cx, key);
        let now = room(tab, cx);
        assert!(
            now.above >= SCROLL_MARGIN.min(now.line),
            "{step} 回目の {key}: {now:?}\n{}",
            summary(tab, cx)
        );
        if now.top < last.top {
            assert_eq!(now.above, SCROLL_MARGIN, "{step} 回目の {key}: {now:?}");
        }
        last = now;
    }
    last
}

// MARK: キー

/// Vim の `j` で下へ動くと、カーソルの下に 3 段を空けてスクロールする。`k` で上へ戻ると、上に 3 段を空ける
#[gpui_kit::test]
fn j_and_k_keep_the_margin_below_and_above_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    let rows = room(&tab, cx).below + 1;
    let after = press_down(&tab, cx, "j", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    let after = press_up(&tab, cx, "k", rows + 10);
    assert_eq!((after.line, after.top), (0, 0), "{after:?}");
}

/// Vim を使わないときの ↓ ↑ も同じ
#[gpui_kit::test]
fn arrow_keys_without_vim_keep_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), without_vim);
    let rows = room(&tab, cx).below + 1;
    let after = press_down(&tab, cx, "<down>", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    let after = press_up(&tab, cx, "<up>", rows + 10);
    assert_eq!((after.line, after.top), (0, 0), "{after:?}");
}

/// `H` `M` `L` は、上下に残す段の内側へ動くので、何度押してもスクロールしない（Neovim の 'scrolloff' と同じ）
#[gpui_kit::test]
fn h_m_and_l_move_inside_the_margin_without_scrolling(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "100Gzz");
    let start = room(&tab, cx);
    for key in ["H", "H", "L", "L", "M", "H"] {
        keys(cx, key);
        let now = room(&tab, cx);
        assert_eq!(now.top, start.top, "{key}: {now:?}");
        match key {
            "H" => assert_eq!(now.above, SCROLL_MARGIN, "{key}: {now:?}"),
            "L" => assert_eq!(now.below, SCROLL_MARGIN, "{key}: {now:?}"),
            _ => assert!(now.above >= SCROLL_MARGIN && now.below >= SCROLL_MARGIN),
        }
    }
}

/// Visual モードでは、`j` `k` で動かす選択の端（カーソルを描く所）の上下に空ける
#[gpui_kit::test]
fn visual_mode_keeps_the_margin_around_the_moving_end(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    let rows = room(&tab, cx).below + 1;
    keys(cx, "V");
    let after = press_down(&tab, cx, "j", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
    press_up(&tab, cx, "k", rows + 10);
}

/// Insert モードで Enter を打って行を足していくときも、カーソルの下に 3 段を空ける
#[gpui_kit::test]
fn typing_enter_keeps_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    let rows = room(&tab, cx).below + 1;
    keys(cx, "A");
    let after = press_down(&tab, cx, "<enter>", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
}

/// Vim を使わないときに Enter を打つときも同じ
#[gpui_kit::test]
fn typing_enter_without_vim_keeps_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), without_vim);
    let rows = room(&tab, cx).below + 1;
    let after = press_down(&tab, cx, "<enter>", rows + 10);
    assert!(after.top > 0, "スクロールしていない: {after:?}");
}

// MARK: 検索バー・元に戻す

/// どちら側の余白を確かめるか（画面の外から来た側）
#[derive(Debug, Clone, Copy)]
enum Side {
    Above,
    Below,
}

/// カーソルが `line` 行目にあり、`side` の側にちょうど `SCROLL_MARGIN` 段が空いていること
fn assert_revealed(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    what: &str,
    line: usize,
    side: Side,
) {
    let now = room(tab, cx);
    let margin = match side {
        Side::Above => now.above,
        Side::Below => now.below,
    };
    assert_eq!(
        (now.line, margin),
        (line, SCROLL_MARGIN),
        "{what}（{side:?}）: {now:?}\n{}",
        summary(tab, cx)
    );
}

/// 検索バーで画面の外の一致へ動くと、描くカーソル（Vim を使うときは一致の頭）の上下に 3 段を空けて見せる。
/// 打つたびに探すとき・Enter・Shift-Enter・次へのボタン・閉じたあとの前を探すショートカットのどれでも
#[gpui_kit::test]
fn the_find_bar_moves_to_a_match_off_the_screen_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &with_marks(200, &[100, 180]), |_| {});
    act(cx, OpenFind);
    keys(cx, "mark");
    assert_revealed(&tab, cx, "打って探す", 100, Side::Below);
    keys(cx, "<enter>");
    assert_revealed(&tab, cx, "Enter", 180, Side::Below);
    keys(cx, "<s-enter>");
    assert_revealed(&tab, cx, "Shift-Enter", 100, Side::Above);
    click(cx, "next");
    assert_revealed(&tab, cx, "次へのボタン", 180, Side::Below);
    keys(cx, "<esc>");
    press(cx, &primary("shift-g"));
    assert_revealed(&tab, cx, "閉じたあとの前を探す", 100, Side::Above);
}

/// 1 つ置換して次の一致へ動くときも同じ（置換欄の Enter・置換のボタン）
#[gpui_kit::test]
fn replacing_one_match_moves_to_the_next_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &with_marks(200, &[10, 80, 120]), |_| {});
    keys(cx, "100Gzz");
    find_and_replace(cx, "mark", "done");
    // 120 行目を置き換え、先頭へ戻って 10 行目の一致へ
    keys(cx, "<enter>");
    assert_revealed(&tab, cx, "置換欄の Enter", 10, Side::Above);
    click(cx, "replace");
    assert_revealed(&tab, cx, "置換のボタン", 80, Side::Below);
}

/// すべて置換すると、カーソルは最後に置き換えた所の行へ行く（Neovim の `:%s` と同じ）。画面の外なら、来た側に
/// 3 段を空けて見せる
#[gpui_kit::test]
fn replacing_all_moves_to_the_last_replaced_line_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &with_marks(200, &[10, 80, 150]), |_| {});
    find_and_replace(cx, "mark", "done");
    click(cx, "replace-all");
    assert_revealed(&tab, cx, "すべて置換", 150, Side::Below);
}

/// Vim を使わないとき、Cmd-Z（Linux は Ctrl-Z）で画面の外の変更へ戻ると、上下に 3 段を空けて見せる。
/// やり直す（Cmd-Shift-Z）も同じ
#[gpui_kit::test]
fn undo_without_vim_shows_the_change_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), without_vim);
    keys(cx, &"<down>".repeat(149));
    keys(cx, "X");
    keys(cx, &"<up>".repeat(149));
    press(cx, &primary("z"));
    assert_revealed(&tab, cx, "Cmd-Z", 149, Side::Below);
    keys(cx, &"<down>".repeat(60));
    press(cx, &primary("shift-z"));
    assert_revealed(&tab, cx, "Cmd-Shift-Z", 149, Side::Above);
}

/// Vim を使うとき、メニューの元に戻す・やり直すと Cmd-Z でも、Vim の `u` `Ctrl-R` と同じく 3 段を空ける
#[gpui_kit::test]
fn undo_from_the_menu_shows_the_change_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "150Gxgg");
    act(cx, Undo);
    assert_revealed(&tab, cx, "メニューの元に戻す", 149, Side::Below);
    keys(cx, "G");
    act(cx, Redo);
    assert_revealed(&tab, cx, "メニューのやり直す", 149, Side::Above);
    keys(cx, "gg");
    press(cx, &primary("z"));
    assert_revealed(&tab, cx, "Cmd-Z", 149, Side::Below);
    keys(cx, "G<c-r>");
    assert_revealed(&tab, cx, "Ctrl-R", 149, Side::Above);
    keys(cx, "ggu");
    assert_revealed(&tab, cx, "u", 149, Side::Below);
}

// MARK: ホイールのあと

/// 本文の上でホイールを `lines` 行ぶん回す（正は上へ、負は下へ）。表示だけが動き、カーソルは動かない
fn wheel(tab: &Entity<TextTab>, cx: &mut VisualTestContext, lines: f32) {
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    let middle = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).middle())
        .expect("the pane is drawn");
    cx.simulate_mouse_move(middle, None, gpui_kit::Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: middle,
        delta: ScrollDelta::Lines(point(0., lines)),
        ..ScrollEvent::default()
    });
    render(cx);
    let after = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(after, cursor, "ホイールでカーソルが動いた");
}

/// 一番上に見えている行
fn top_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).top().line)
}

/// カーソルを 100 行目（0 始まりで 99）に置いてから、ホイールで画面の外へ出し、`down`・`up` を押す。押すたびに、
/// カーソルの所へ戻り、画面の外から来た側にちょうど 3 段を空けて見せる
fn keys_after_the_wheel_go_back_to_the_cursor(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    down: &str,
    up: &str,
) {
    assert_eq!(room(tab, cx).line, 99);
    // いちばん上まで戻す。カーソルは画面の下の外
    wheel(tab, cx, 300.);
    assert_eq!(top_line(tab, cx), 0, "いちばん上まで戻っていない");
    keys(cx, down);
    assert_revealed(tab, cx, "ホイールで上へ回したあと", 100, Side::Below);
    // いちばん下まで送る。カーソルは画面の上の外
    wheel(tab, cx, -300.);
    assert!(top_line(tab, cx) > 101, "100 行目が画面に残る");
    keys(cx, up);
    assert_revealed(tab, cx, "ホイールで下へ回したあと", 99, Side::Above);
}

/// Vim の `j` `k` で
#[gpui_kit::test]
fn j_and_k_after_the_wheel_go_back_to_the_cursor_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "100G");
    keys_after_the_wheel_go_back_to_the_cursor(&tab, cx, "j", "k");
}

/// Vim を使わないときの ↓ ↑ も同じ
#[gpui_kit::test]
fn arrow_keys_after_the_wheel_go_back_to_the_cursor_with_the_margin(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), without_vim);
    keys(cx, &"<down>".repeat(99));
    keys_after_the_wheel_go_back_to_the_cursor(&tab, cx, "<down>", "<up>");
}

// MARK: Vim のスクロールのキー

/// 全部見えている画面の行の数
fn rows(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_screen())
        .expect("the pane is drawn")
        .rows()
}

/// `zt` `zz` `zb` は、カーソルの行を画面の上（上の余白を残す）・真ん中・下（下の余白を残す）に置く
#[gpui_kit::test]
fn z_keys_put_the_cursor_line_at_the_top_middle_and_bottom(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    let rows = rows(&tab, cx);
    assert!(rows > 10, "the window shows {rows} lines");
    keys(cx, "100Gzt");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.above), (99, SCROLL_MARGIN), "{now:?}");
    keys(cx, "zb");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.below), (99, SCROLL_MARGIN), "{now:?}");
    // Neovim と同じく、表示行が偶数なら下側を 1 行多く残す
    keys(cx, "zz");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.above), (99, (rows - 1) / 2), "{now:?}");
}

/// `Ctrl-E` `Ctrl-Y` は表示だけを 1 行ずつ動かし、カーソルが余白の内にあれば、カーソルへ戻らない
#[gpui_kit::test]
fn ctrl_e_and_ctrl_y_scroll_without_jumping_back(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    keys(cx, "100Gzz");
    let start = room(&tab, cx);
    keys(cx, "<c-e>");
    let now = room(&tab, cx);
    assert_eq!((now.top, now.line), (start.top + 1, 99), "{now:?}");
    keys(cx, "3<c-y>");
    let now = room(&tab, cx);
    assert_eq!((now.top, now.line), (start.top - 2, 99), "{now:?}");
}

/// `Ctrl-D` `Ctrl-U` `Ctrl-F` `Ctrl-B` は、表示とカーソルを同じ行数だけ動かす
#[gpui_kit::test]
fn page_keys_scroll_the_view_with_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    let rows = rows(&tab, cx);
    let half = rows / 2;
    // `Ctrl-F` `Ctrl-B` は 1 画面より 2 行少なく（Vim と同じ）
    let page = rows - 2;
    keys(cx, "<c-d>");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.top), (half, half), "{now:?}");
    keys(cx, "<c-f>");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.top), (half + page, half + page), "{now:?}");
    keys(cx, "<c-b>");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.top), (half, half), "{now:?}");
    keys(cx, "<c-u>");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.top), (0, 0), "{now:?}");
}

/// `PageDown` `PageUp` は `Ctrl-F` `Ctrl-B` と同じく 1 画面動く
#[gpui_kit::test]
fn page_down_and_page_up_move_one_screen(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &numbered(200), |_| {});
    let page = rows(&tab, cx) - 2;
    keys(cx, "<pagedown>");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.top), (page, page), "{now:?}");
    keys(cx, "<pageup>");
    let now = room(&tab, cx);
    assert_eq!((now.line, now.top), (0, 0), "{now:?}");
}

// MARK: 画面の行で動く

/// 長い 1 行目（`word ` の繰り返し）と、短い 2・3 行目
fn long_first_line() -> String {
    format!("{}\nend\nlast\n", "word ".repeat(200))
}

/// 描き直してから、1 行目の画面の行の頭（行頭からのバイト）を、本文の画面が描いた行から読む
fn row_starts(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<usize> {
    render(cx);
    let rows = cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_rows());
    let mut start = 0;
    rows.into_iter()
        .filter(|row| row.line == 0)
        .map(|row| {
            let at = start;
            start += row.text.len();
            at
        })
        .collect()
}

/// `gj` `gk` は、本文の画面が折り返した画面の行の中を上下に動く。回数も効く
#[gpui_kit::test]
fn gj_and_gk_move_through_the_rows_the_pane_wraps(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &long_first_line(), |_| {});
    let starts = row_starts(&tab, cx);
    assert!(starts.len() >= 3, "the first line wraps: {starts:?}");
    keys(cx, "3lgj");
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(cursor, starts[1] + 3, "{}", summary(&tab, cx));
    keys(cx, "gk");
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(cursor, 3, "{}", summary(&tab, cx));
    keys(cx, "2gj");
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(cursor, starts[2] + 3, "{}", summary(&tab, cx));
}

/// 折り返しを切ったら、`gj` `gk` は `j` `k` と同じ（行単位）
#[gpui_kit::test]
fn without_wrapping_gj_and_gk_are_j_and_k(cx: &mut TestAppContext) {
    let content = long_first_line();
    let (tab, cx) = open(cx, &content, |_| {});
    act(cx, ToggleSoftWrap);
    let second = content.find('\n').unwrap_or_default() + 1;
    keys(cx, "3lgj");
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(cursor, second + 2, "{}", summary(&tab, cx));
    keys(cx, "gk");
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(cursor, 3, "{}", summary(&tab, cx));
}
