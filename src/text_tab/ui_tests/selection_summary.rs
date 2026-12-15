//! 選択の要約（ステータスバーの位置の左）: どの選択を数えるか（行ごと・Vim を使わない・複数のカーソル・表のセル）、
//! テキストや選んだセルが変わったら数え直し、同じなら数え直さないこと、狭いウインドウで縮むのは要約だけなこと。
//!
//! 数え方と文は Core の `app::selection_summary`・`text::selection_summary`・`sheet::summary` のテストにある。
//! 選んでいる間だけ出ること・描き直しで数え直さないこと・矩形選択で出さないことは `status_bar.rs`、表の合計は
//! `table.rs`。

use std::fmt::Write as _;
use std::sync::Arc;

use gpui_kit::base::input::SelectAll;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use zz_core::config::{AppConfig, KeyStyle};

use super::super::TextTab;
use super::super::status_bar::{POSITION_ID, SUMMARY_ID};
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, untitled_session};
use crate::actions::{ClearFilter, OpenFilter, SelectNextOccurrence};
use crate::host::memory::MemoryHost;
use crate::status_parts::MODE_BADGE_ID;
use crate::test_support::{act, keys, render};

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

/// CSV のファイル `text` を表で開く
fn open_table<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    const PATH: &str = "/w/a.csv";
    let host = Arc::new(MemoryHost::default().with_file(PATH, text));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    assert!(tab.read_with(cx, |tab, _| tab.shows_table()));
    (tab, cx)
}

/// ステータスバーに出す選択の要約
fn shown(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    tab.read_with(cx, TextTab::selection_summary)
}

// MARK: テキスト

/// 行ごとの選択（`V`）は、選んだ行の数になる（終わりの改行の先の行は数えない）
#[gpui_kit::test]
fn linewise_selection_counts_the_selected_lines(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one\ntwo\nthree\nfour\n", |_| {});
    keys(cx, "V");
    assert_eq!(shown(&tab, cx).as_deref(), Some("3 characters"));
    keys(cx, "jj");
    assert_eq!(
        shown(&tab, cx).as_deref(),
        Some("3 lines, 11 characters"),
        "{}",
        summary(&tab, cx)
    );
}

/// Vim を使わないときも、選択を数える。打って選択が置き換わると消える
#[gpui_kit::test]
fn selection_without_vim_is_summarized(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab\ncd\nef", without_vim);
    assert_eq!(shown(&tab, cx), None);
    act(cx, SelectAll);
    assert_eq!(shown(&tab, cx).as_deref(), Some("3 lines, 6 characters"));
    keys(cx, "x");
    assert_eq!(shown(&tab, cx), None, "{}", summary(&tab, cx));
}

/// 複数のカーソルがあるときは、主の選択だけを数える
#[gpui_kit::test]
fn only_the_primary_selection_is_summarized_with_several_cursors(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "foo bar foo\nfoo\n", without_vim);
    act(cx, SelectNextOccurrence);
    assert_eq!(shown(&tab, cx).as_deref(), Some("3 characters"));
    act(cx, SelectNextOccurrence);
    act(cx, SelectNextOccurrence);
    assert_eq!(shown(&tab, cx).as_deref(), Some("3 characters"));
}

/// テキストが変わったら数え直す（同じ範囲・同じ長さでも、古い結果を使わない）
#[gpui_kit::test]
fn the_summary_is_counted_again_after_the_text_changes(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab\ncd\n", |_| {});
    keys(cx, "vj");
    assert_eq!(shown(&tab, cx).as_deref(), Some("2 lines, 3 characters"));
    // 2 行を 1 行につないでから、同じ打ち方で選び直す
    keys(cx, "<esc>ggJvj");
    assert_eq!(
        shown(&tab, cx).as_deref(),
        Some("1 character"),
        "{}",
        summary(&tab, cx)
    );
}

// MARK: 狭いウインドウ

/// ステータスバーの要素の位置（描いたあと）
struct Placed {
    /// ウインドウの幅
    window: Pixels,
    badge: Bounds<Pixels>,
    summary: Bounds<Pixels>,
    /// 位置とメニュー（位置の左端から、いちばん右のメニューの右端まで）
    fixed: Bounds<Pixels>,
}

fn placed(cx: &mut VisualTestContext) -> Placed {
    render(cx);
    cx.update(|window, _| {
        let position = window.find(POSITION_ID).bounds();
        let last = window.find("encoding").bounds();
        Placed {
            window: window.viewport_size().width,
            badge: window.find(MODE_BADGE_ID).bounds(),
            summary: window.find(SUMMARY_ID).bounds(),
            fixed: Bounds::from_corners(position.origin, last.bottom_right()),
        }
    })
}

/// 要約が収まらないほどウインドウを狭くしても、縮むのは要約だけ。要約は折り返さずに切り詰め、
/// 位置とメニューは同じ幅のままウインドウの中に収まる
#[gpui_kit::test]
fn a_narrow_window_truncates_only_the_summary(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &"abcdefghi\n".repeat(20_000), without_vim);
    act(cx, SelectAll);
    assert_eq!(
        shown(&tab, cx).as_deref(),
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
    let (_tab, cx) = open(cx, &"abcdefghi\n".repeat(20_000), without_vim);
    act(cx, SelectAll);
    let wide = placed(cx);
    // モード表示・位置とメニューと、その間と右端の余白がやっと入る幅
    cx.simulate_resize(size(
        wide.badge.size.width + wide.fixed.size.width + px(40.),
        px(400.),
    ));
    let Placed { window, fixed, .. } = placed(cx);
    assert_eq!(fixed.size, wide.fixed.size, "{fixed:?}");
    assert!(fixed.right() <= window, "{fixed:?} {window:?}");
    assert!(fixed.left() >= wide.badge.right(), "{fixed:?}");
}

// MARK: 表

/// 数の列のある表（見出しと 4 行）
const SALES: &str = "item,price,count\napple,100,3\nbanana,0.1,x\ncherry,0.2,\ndate,250,7\n";

/// 選んだセルの要約を数えた回数
fn counted_cells(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, |tab, _| tab.status.cells.counted())
}

/// 1 つのセルだけなら、選び始めても出さない
#[gpui_kit::test]
fn one_cell_in_a_table_has_no_summary(cx: &mut TestAppContext) {
    let (tab, cx) = open_table(cx, SALES);
    keys(cx, "jl");
    assert_eq!(shown(&tab, cx), None);
    keys(cx, "v");
    assert_eq!(shown(&tab, cx), None);
    render(cx);
    assert!(cx.update(|window, _| window.try_find(SUMMARY_ID).is_none()));
}

/// 絞り込みで隠れている行は数えない（コピーと同じ）
#[gpui_kit::test]
fn rows_hidden_by_the_filter_are_not_counted(cx: &mut TestAppContext) {
    let text = "city,n\ntokyo,1\nosaka,10\ntokyo,100\nkyoto,1000\ntokyo,10000\n";
    let (tab, cx) = open_table(cx, text);
    keys(cx, "jlvG");
    assert_eq!(
        shown(&tab, cx).as_deref(),
        Some("Count: 5  Sum: 11111  Avg: 2222.2")
    );
    keys(cx, "<esc>");
    act(cx, OpenFilter);
    keys(cx, "tokyo<enter>");
    keys(cx, "ggjvG");
    assert_eq!(
        shown(&tab, cx).as_deref(),
        Some("Count: 3  Sum: 10101  Avg: 3367"),
        "{}",
        summary(&tab, cx)
    );
    // 絞り込みをやめて選び直すと、隠れていた行も数える
    act(cx, ClearFilter);
    keys(cx, "<esc>ggjvG");
    assert_eq!(
        shown(&tab, cx).as_deref(),
        Some("Count: 5  Sum: 11111  Avg: 2222.2")
    );
}

/// セルを書き換えたら数え直す
#[gpui_kit::test]
fn the_table_summary_follows_edits(cx: &mut TestAppContext) {
    let (tab, cx) = open_table(
        cx,
        "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n",
    );
    keys(cx, "jvj");
    assert_eq!(shown(&tab, cx).as_deref(), Some("2 cells"));
    keys(cx, "<esc>s5<esc>kvj");
    assert_eq!(
        shown(&tab, cx).as_deref(),
        Some("Count: 1  Sum: 5  Avg: 5"),
        "{}",
        summary(&tab, cx)
    );
}

/// 同じセルを選んでいる間は、何度描いても数えるのは 1 回。選択を変えたら数え直す
#[gpui_kit::test]
fn the_same_cells_are_counted_once(cx: &mut TestAppContext) {
    let (tab, cx) = open_table(cx, SALES);
    keys(cx, "jlvjj");
    render(cx);
    let before = counted_cells(&tab, cx);
    for _ in 0..5 {
        render(cx);
        assert!(shown(&tab, cx).is_some());
    }
    assert_eq!(counted_cells(&tab, cx), before);
    keys(cx, "j");
    render(cx);
    assert_eq!(counted_cells(&tab, cx), before + 1);
}

// MARK: 重さを測る

/// 覚えを捨ててから 1 回数える時間（`counted`）と、覚えから答える時間（`remembered`。描くたびにかかる分）
fn measure(label: &str, tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    let time = |cx: &mut VisualTestContext| {
        let started = std::time::Instant::now();
        let shown = shown(tab, cx);
        (started.elapsed(), shown)
    };
    let mut counted = Vec::new();
    for _ in 0..5 {
        tab.read_with(cx, |tab, _| {
            tab.status.summary.forget();
            tab.status.cells.forget();
        });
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
    let (tab, window) = open(cx, &ascii, without_vim);
    act(window, SelectAll);
    measure(&format!("text, ascii, {} bytes", ascii.len()), &tab, window);

    let wide = format!("{}\n", "日本語 text ".repeat(4)).repeat(200_000);
    let (tab, window) = open(cx, &wide, without_vim);
    act(window, SelectAll);
    measure(&format!("text, wide, {} bytes", wide.len()), &tab, window);

    // (b) 改行のない 10 MB の 1 行の中の、数文字の選択
    let line = "abcdefghi ".repeat(1024 * 1024);
    let (tab, window) = open(cx, &line, |_| {});
    keys(window, "vlll");
    measure(&format!("one line, {} bytes", line.len()), &tab, window);

    // (c) 20 万行 × 5 列の表の全選択と、半分の行に絞り込んだときの全選択
    let mut rows = String::new();
    for row in 0..200_000 {
        let kind = if row % 2 == 0 { "even" } else { "odd" };
        let (value, rate, name) = (row * 7 % 1000, row % 97, row % 13);
        let _ = writeln!(rows, "{row},{kind},{value},{rate}.5,name {name}");
    }
    let (tab, window) = open_table(cx, &rows);
    keys(window, "ggVG");
    measure(&format!("table, {} bytes", rows.len()), &tab, window);
    keys(window, "<esc>");
    act(window, OpenFilter);
    keys(window, "even<enter>");
    keys(window, "ggVG");
    measure("table, filtered to half of the rows", &tab, window);

    eprintln!("{}", crate::instrument::report());
}
