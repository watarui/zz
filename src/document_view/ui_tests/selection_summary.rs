//! 選択の要約（ステータスバーの位置の左）: 選んでいる間だけ出て、選択に合わせて変わる。
//!
//! 数え方と文（英語・日本語）は `zz-core` と `selection_summary` の単体テストで確かめている。
//! ここでは画面とのつなぎ込み（エディタコンポーネントと表の選択を読むこと・描くこと・数え直さないこと）を確かめる。

use std::fmt::Write as _;

use gpui_kit::base::input::SelectAll;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};

use super::super::DocumentView;
use super::super::status_bar::{FIXED_ID, MODE_BADGE_ID, RIGHT_ID, SUMMARY_ID};
use super::{PEOPLE, act, keys, open, primary, selected, table, without_vim};
use crate::actions::{ClearFilter, SelectNextOccurrence};
use crate::test_support::{input, render};

/// ステータスバーに出す選択の要約
fn shown(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, DocumentView::selection_summary)
}

/// 要約を数えた回数
fn counted(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, _| view.selection_summary_count())
}

/// ステータスバーに要約を描いているか（描いていれば、右側の中にある）
fn drawn(cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|window, _| {
        let right = window.find(RIGHT_ID).bounds();
        window.try_find(SUMMARY_ID).is_some_and(|summary| {
            let summary = summary.bounds();
            assert!(right.origin.x <= summary.origin.x, "{right:?} {summary:?}");
            assert!(
                summary.origin.x + summary.size.width <= right.origin.x + right.size.width,
                "{right:?} {summary:?}"
            );
            true
        })
    })
}

// MARK: テキスト表示

#[gpui_kit::test]
fn nothing_is_shown_without_a_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "hello world\nsecond\n", |_| {});
    assert_eq!(shown(&view, cx), None);
    assert!(!drawn(cx));
    // 動かしても、Insert モードで打っても、選んでいなければ出ない
    keys(cx, "wjiab<esc>");
    assert_eq!(shown(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(counted(&view, cx), 0, "選んでいなければ数えない");
}

#[gpui_kit::test]
fn selecting_text_shows_the_number_of_characters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "hello world\nsecond\n", |_| {});
    keys(cx, "v");
    assert_eq!(shown(&view, cx).as_deref(), Some("1 character"));
    assert!(drawn(cx));
    keys(cx, "e");
    assert_eq!(shown(&view, cx).as_deref(), Some("5 characters"));
    // 選択をやめると消える
    keys(cx, "<esc>");
    assert_eq!(shown(&view, cx), None);
    assert!(!drawn(cx));
}

#[gpui_kit::test]
fn the_summary_follows_the_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "hello world\nsecond\nthird\n", |_| {});
    keys(cx, "vl");
    assert_eq!(shown(&view, cx).as_deref(), Some("2 characters"));
    keys(cx, "$");
    assert_eq!(shown(&view, cx).as_deref(), Some("11 characters"));
    // 次の行にかかると、行数も出す（改行は文字に数えない）
    keys(cx, "j0");
    assert_eq!(shown(&view, cx).as_deref(), Some("2 lines, 12 characters"));
}

/// 複数行にかかっていて 1 文字だけのとき（行末の 1 文字と改行）は、単数形で出す
#[gpui_kit::test]
fn one_character_across_lines_is_singular(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n\ncd\n", |_| {});
    keys(cx, "lvj");
    assert_eq!(shown(&view, cx).as_deref(), Some("2 lines, 1 character"));
}

/// 行ごとの選択（`V`）は、選んだ行の数になる（終わりの改行の先の行は数えない）
#[gpui_kit::test]
fn linewise_selection_counts_the_selected_lines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\ntwo\nthree\nfour\n", |_| {});
    keys(cx, "V");
    assert_eq!(shown(&view, cx).as_deref(), Some("3 characters"));
    keys(cx, "jj");
    assert_eq!(shown(&view, cx).as_deref(), Some("3 lines, 11 characters"));
}

#[gpui_kit::test]
fn wide_and_combining_characters_count_as_one(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "日本語e\u{301}👨‍👩‍👧\n", without_vim);
    act(cx, SelectAll);
    assert_eq!(shown(&view, cx).as_deref(), Some("5 characters"));
}

/// Vim を使わないときも、エディタコンポーネントの選択を数える
#[gpui_kit::test]
fn selection_without_vim_is_summarized(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef", without_vim);
    assert_eq!(shown(&view, cx), None);
    act(cx, SelectAll);
    assert_eq!(shown(&view, cx).as_deref(), Some("3 lines, 6 characters"));
    assert!(drawn(cx));
    // 打って選択が置き換わると消える
    input(cx, "x");
    assert_eq!(shown(&view, cx), None);
}

/// 複数のカーソルがあるときは、主の選択（エディタコンポーネントが答える 1 つ）だけを数える
#[gpui_kit::test]
fn only_the_primary_selection_is_summarized_with_several_cursors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\nfoo\n", without_vim);
    act(cx, SelectNextOccurrence);
    assert_eq!(shown(&view, cx).as_deref(), Some("3 characters"));
    act(cx, SelectNextOccurrence);
    act(cx, SelectNextOccurrence);
    assert_eq!(selected(&view, cx).len(), 3);
    assert_eq!(shown(&view, cx).as_deref(), Some("3 characters"));
}

/// 矩形選択（`Ctrl-V`）は、エディタコンポーネントから読める 1 つの範囲（矩形の 1 行分）を数える。
/// Vim の矩形選択の間は出さない（エディタコンポーネントが答えるのは矩形の 1 行分だけで、数えると少なくなる）。
/// 文字単位の選択に替えると、また出る
#[gpui_kit::test]
fn block_selection_has_no_summary(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\nijkl\n", |_| {});
    keys(cx, "<c-v>jl");
    assert_eq!(shown(&view, cx), None);
    keys(cx, "v");
    assert_eq!(shown(&view, cx).as_deref(), Some("2 lines, 6 characters"));
}

/// テキストが変わったら数え直す（同じ範囲・同じ長さでも、古い結果を使わない）
#[gpui_kit::test]
fn the_summary_is_counted_again_after_the_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |_| {});
    keys(cx, "vj");
    assert_eq!(shown(&view, cx).as_deref(), Some("2 lines, 3 characters"));
    // 2 行を 1 行につないでから、同じ打ち方で選び直す
    keys(cx, "<esc>ggJvj");
    assert_eq!(shown(&view, cx).as_deref(), Some("1 character"));
}

/// 20 万行をすべて選んでも、数えるのは 1 回だけ（描くたびに数え直さない）
#[gpui_kit::test]
fn a_large_selection_is_counted_once_however_often_it_is_drawn(cx: &mut TestAppContext) {
    let text = "abcdefghi\n".repeat(200_000);
    let (view, cx) = open(cx, "big.txt", &text, without_vim);
    act(cx, SelectAll);
    for _ in 0..5 {
        render(cx);
        assert_eq!(
            shown(&view, cx).as_deref(),
            Some("200000 lines, 1800000 characters")
        );
    }
    assert_eq!(counted(&view, cx), 1);
}

// MARK: 狭いウインドウ

/// ステータスバーの要素の位置（描いたあと）
struct Placed {
    /// ウインドウの幅
    window: Pixels,
    badge: Bounds<Pixels>,
    summary: Bounds<Pixels>,
    /// 位置とメニュー
    fixed: Bounds<Pixels>,
}

fn placed(cx: &mut VisualTestContext) -> Placed {
    render(cx);
    cx.update(|window, _| Placed {
        window: window.viewport_size().width,
        badge: window.find(MODE_BADGE_ID).bounds(),
        summary: window.find(SUMMARY_ID).bounds(),
        fixed: window.find(FIXED_ID).bounds(),
    })
}

/// 要約が収まらないほどウインドウを狭くしても、縮むのは要約だけ。要約は折り返さずに切り詰め、
/// 位置とメニューは同じ幅のままウインドウの中に収まる
#[gpui_kit::test]
fn a_narrow_window_truncates_only_the_summary(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.txt", &"abcdefghi\n".repeat(20_000), without_vim);
    act(cx, SelectAll);
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("20000 lines, 180000 characters")
    );
    let wide = placed(cx);
    assert!(wide.summary.right() <= wide.fixed.left(), "広いウインドウ");
    assert!(wide.fixed.right() <= wide.window, "広いウインドウ");
    // 要約の半分ほどしか入らない幅にする
    let narrow = wide.badge.size.width + wide.summary.size.width / 2. + wide.fixed.size.width;
    assert!(narrow < wide.window, "{narrow:?}");
    cx.simulate_resize(size(narrow + px(48.), px(400.)));
    let Placed {
        window,
        badge,
        summary,
        fixed,
    } = placed(cx);
    // 位置とメニューは縮まず、右端まで見えている
    assert_eq!(fixed.size, wide.fixed.size, "{fixed:?}");
    assert!(fixed.right() <= window, "{fixed:?} {window:?}");
    // 要約は 1 行のまま（折り返さない）で、幅だけが縮む。モード表示にも位置にも重ならない
    assert_eq!(summary.size.height, wide.summary.size.height, "{summary:?}");
    assert!(summary.size.width < wide.summary.size.width, "{summary:?}");
    assert!(summary.size.width > px(0.), "{summary:?}");
    assert!(badge.right() <= summary.left(), "{badge:?} {summary:?}");
    assert!(summary.right() <= fixed.left(), "{summary:?} {fixed:?}");
    assert_eq!(badge.size, wide.badge.size, "モード表示は変わらない");
}

/// 要約がまったく入らない幅でも、位置とメニューは押し出されない
#[gpui_kit::test]
fn the_position_and_menus_are_never_pushed_out_by_the_summary(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "big.txt", &"abcdefghi\n".repeat(20_000), without_vim);
    act(cx, SelectAll);
    let wide = placed(cx);
    // モード表示・位置とメニューと、その間と右端の余白（36px）がやっと入る幅
    cx.simulate_resize(size(
        wide.badge.size.width + wide.fixed.size.width + px(40.),
        px(400.),
    ));
    let Placed { window, fixed, .. } = placed(cx);
    assert_eq!(fixed.size, wide.fixed.size, "{fixed:?}");
    assert!(fixed.right() <= window, "{fixed:?} {window:?}");
    assert!(fixed.left() >= wide.badge.right(), "{fixed:?}");
}

// MARK: 表表示

/// 数の列のある表（見出しと 4 行）
const SALES: &str = "item,price,count\napple,100,3\nbanana,0.1,x\ncherry,0.2,\ndate,250,7\n";

#[gpui_kit::test]
fn one_cell_in_a_table_has_no_summary(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "s.csv", SALES, table);
    assert_eq!(shown(&view, cx), None);
    keys(cx, "jl");
    assert_eq!(shown(&view, cx), None);
    // 選び始めても、1 つのセルなら出さない
    keys(cx, "v");
    assert_eq!(shown(&view, cx), None);
    assert!(!drawn(cx));
}

#[gpui_kit::test]
fn selected_numbers_show_count_sum_and_average(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "s.csv", SALES, table);
    keys(cx, "jlvj");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 2  Sum: 100.1  Avg: 50.05")
    );
    assert!(drawn(cx));
    // 選択を広げると変わる
    keys(cx, "j");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 3  Sum: 100.3  Avg: 33.433333")
    );
    // 小数の和は丸めて出す（0.1 + 0.2 が 0.3）
    keys(cx, "<esc>ggjjvj");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 2  Sum: 0.3  Avg: 0.15")
    );
    // 選択をやめると消える
    keys(cx, "<esc>");
    assert_eq!(shown(&view, cx), None);
    assert!(!drawn(cx));
}

/// 数として読めるセルだけを数える。1 つもなければセルの数を出す
#[gpui_kit::test]
fn cells_that_are_not_numbers_are_left_out(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "s.csv", SALES, table);
    // 見出しと文字の列
    keys(cx, "vjj");
    assert_eq!(shown(&view, cx).as_deref(), Some("3 cells"));
    // 行ごと選ぶ: 文字・数・空のセルが混ざる
    keys(cx, "<esc>ggjV");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 2  Sum: 103  Avg: 51.5")
    );
    keys(cx, "j");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 3  Sum: 103.1  Avg: 34.366667")
    );
}

/// 絞り込みで隠れている行は数えない（コピーと同じ）
#[gpui_kit::test]
fn rows_hidden_by_the_filter_are_not_counted(cx: &mut TestAppContext) {
    let text = "city,n\ntokyo,1\nosaka,10\ntokyo,100\nkyoto,1000\ntokyo,10000\n";
    let (view, cx) = open(cx, "c.csv", text, table);
    keys(cx, "jlvG");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 5  Sum: 11111  Avg: 2222.2")
    );
    keys(cx, "<esc>");
    cx.update(|window, cx| window.press(&primary("shift-f"), cx));
    cx.run_until_parked();
    keys(cx, "tokyo<enter>");
    keys(cx, "ggjvG");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 3  Sum: 10101  Avg: 3367")
    );
    // 絞り込みをやめて選び直すと、隠れていた行も数える
    act(cx, ClearFilter);
    keys(cx, "<esc>ggjvG");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 5  Sum: 11111  Avg: 2222.2")
    );
}

/// セルを書き換えたら数え直す
#[gpui_kit::test]
fn the_table_summary_follows_edits(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "jvj");
    assert_eq!(shown(&view, cx).as_deref(), Some("2 cells"));
    keys(cx, "<esc>s5<esc>kvj");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 1  Sum: 5  Avg: 5")
    );
}

/// 頭に 0 の付いた数（`007`）と、小数点で終わる数（`5.`）も数として足す
#[gpui_kit::test]
fn leading_zeros_and_a_trailing_point_are_numbers(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "n.csv", "007\n5.\n", table);
    keys(cx, "vj");
    assert_eq!(
        shown(&view, cx).as_deref(),
        Some("Count: 2  Sum: 12  Avg: 6")
    );
}

/// 同じセルを選んでいる間は、何度描いても数えるのは 1 回
#[gpui_kit::test]
fn the_same_cells_are_counted_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "s.csv", SALES, table);
    keys(cx, "jlvjj");
    render(cx);
    let before = counted(&view, cx);
    for _ in 0..5 {
        render(cx);
        assert!(shown(&view, cx).is_some());
    }
    assert_eq!(counted(&view, cx), before);
    // 選択を変えたら数え直す
    keys(cx, "j");
    render(cx);
    assert_eq!(counted(&view, cx), before + 1);
}

// MARK: 重さを測る

/// 覚えを捨ててから 1 回数える時間（`counted`）と、覚えから答える時間（`remembered`。描くたびにかかる分）
fn measure(label: &str, view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    let time = |cx: &mut VisualTestContext| {
        let started = std::time::Instant::now();
        let shown = shown(view, cx);
        (started.elapsed(), shown)
    };
    let mut counted = Vec::new();
    for _ in 0..5 {
        view.read_with(cx, |view, _| view.selection_summary.forget());
        counted.push(time(cx).0);
    }
    let (remembered, shown) = time(cx);
    counted.sort_unstable();
    eprintln!(
        "{label}: counted {:?} (min {:?}, max {:?}), remembered {remembered:?}, {shown:?}",
        counted[counted.len() / 2],
        counted[0],
        counted[counted.len() - 1],
    );
}

/// 大きな選択を 1 回数える時間を測る（落とさない。値を出すだけ）。速さを見るので release で動かす:
///
/// ```sh
/// cargo test --release -p zz measure_selection_summary -- --ignored --nocapture
/// ```
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_selection_summary(cx: &mut TestAppContext) {
    // (a) 20 万行・約 10 MB のテキストの全選択（ASCII だけ／全角の混ざった行）
    let ascii = format!("{}\n", "abcdefghi ".repeat(5)).repeat(200_000);
    let (view, window) = open(cx, "ascii.txt", &ascii, without_vim);
    act(window, SelectAll);
    measure(
        &format!("text, ascii, {} bytes", ascii.len()),
        &view,
        window,
    );

    let wide = format!("{}\n", "日本語 text ".repeat(4)).repeat(200_000);
    let (view, window) = open(cx, "wide.txt", &wide, without_vim);
    act(window, SelectAll);
    measure(&format!("text, wide, {} bytes", wide.len()), &view, window);

    // (b) 改行のない 10 MB の 1 行の中の、数文字の選択
    let line = "abcdefghi ".repeat(1024 * 1024);
    let (view, window) = open(cx, "line.txt", &line, |_| {});
    keys(window, "vlll");
    measure(&format!("one line, {} bytes", line.len()), &view, window);

    // (c) 20 万行 × 5 列の表の全選択と、半分の行に絞り込んだときの全選択
    let mut rows = String::new();
    for row in 0..200_000 {
        let kind = if row % 2 == 0 { "even" } else { "odd" };
        let (value, rate, name) = (row * 7 % 1000, row % 97, row % 13);
        let _ = writeln!(rows, "{row},{kind},{value},{rate}.5,name {name}");
    }
    let (view, window) = open(cx, "rows.csv", &rows, table);
    keys(window, "ggVG");
    measure(&format!("table, {} bytes", rows.len()), &view, window);
    keys(window, "<esc>");
    window.update(|window, cx| window.press(&primary("shift-f"), cx));
    window.run_until_parked();
    keys(window, "even<enter>");
    keys(window, "ggVG");
    measure("table, filtered to half of the rows", &view, window);

    eprintln!("{}", crate::instrument::report());
}
