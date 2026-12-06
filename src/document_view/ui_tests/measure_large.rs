//! 10 MB くらい（と 50 MB）のファイルで、操作 1 回が画面のスレッドをどれだけ止めるかを測る（落とさない。時間を並べるだけ）。
//!
//! ファイルの形は 3 つ（20 万行のテキスト・改行のない 1 行・10 万行 × 10 列ほどの CSV）。操作ごとに、キーを送ってから
//! 描き終えるまでの時間を出し、100 ミリ秒を超えたものに `HEAVY`、1 秒を超えたものに `HANG` を付ける。
//! テスト用の実行環境は裏の仕事も同じスレッドで済ませるので、裏へ回している仕事（不可視文字の枠・差分の計算）は
//! `(background)` と書いたものが実際には画面を止めない。
//!
//! 速さを見るので release で、1 つずつ動かす（名前が前で一致するものがあるので `--exact` で）:
//!
//! ```sh
//! cargo test --release -p zz -- --ignored --nocapture --exact \
//!     document_view::ui_tests::measure_large::measure_large_table
//! ```
//!
//! - `measure_large_table` / `measure_huge_table`: 表での閲覧・編集・並べ替え・絞り込み・検索・保存（10 MB / 50 MB）
//! - `measure_large_diff` / `measure_huge_diff`: 少し変えた CSV どうしの差分を開く・動く・切り替える
//! - `measure_large_text` / `measure_large_text_without_wrapping` / `measure_large_csv_as_text`: 行の多いテキスト
//! - `measure_large_single_line`: 改行のない 1 行
//! - `measure_single_line_search`: 改行のない 1 行で、検索の一致を塗る所だけ

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::Side;

use super::super::grid::{
    FitColumnWidths, NoHeaderRow, ResetColumnWidths, SortAscending, UseRowAsHeader,
};
use super::super::{
    DocumentView, HideFilter, HideFind, ShowFilter, ShowFind, ToggleInvisibles, ToggleTable,
    ToggleWrap,
};
use super::{colored, open_in, table};
use crate::actions::{ToggleDiffLayout, ToggleDiffScope};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, render};

const SIZE: usize = 10 * 1024 * 1024;

/// 20 万行ほどのテキスト（1 行 50 バイトほど。行ごとに番号が違う）
fn many_lines() -> String {
    let mut text = String::with_capacity(SIZE + 64);
    let mut row = 0;
    while text.len() < SIZE {
        let _ = writeln!(text, "line {row:06}: the quick brown fox jumps over a dog");
        row += 1;
    }
    text
}

/// 改行のない 1 行（ミニファイされた JSON のようなもの）
fn single_line() -> String {
    let mut text = String::with_capacity(SIZE + 64);
    text.push('[');
    let mut row = 0;
    while text.len() < SIZE {
        let _ = write!(
            text,
            "{{\"id\":{row},\"name\":\"fox {}\",\"tags\":[\"a\",\"b\"]}},",
            row % 97
        );
        row += 1;
    }
    text.push_str("null]");
    text
}

/// 10 万行 × 10 列ほどの CSV
fn wide_csv(size: usize) -> String {
    let mut text = String::with_capacity(size + 128);
    text.push_str("id,name,city,a,b,c,d,e,f,g\n");
    let mut row = 0;
    while text.len() < size {
        let _ = writeln!(
            text,
            "{row},name {},city {},{},{},{},{},{},{},fox {}",
            row % 97,
            row % 13,
            row * 7 % 1000,
            row * 11 % 1000,
            row * 13 % 1000,
            row * 17 % 1000,
            row * 19 % 1000,
            row * 23 % 1000,
            row % 5,
        );
        row += 1;
    }
    text
}

/// 操作 1 回（送ってから描き終えるまで）の時間を出す
fn timed(cx: &mut VisualTestContext, label: &str, run: impl FnOnce(&mut VisualTestContext)) {
    let started = Instant::now();
    run(cx);
    render(cx);
    let elapsed = started.elapsed();
    let mark = if elapsed >= Duration::from_secs(1) {
        "  HANG"
    } else if elapsed >= Duration::from_millis(100) {
        "  HEAVY"
    } else {
        ""
    };
    eprintln!(
        "{label:<58} {:>10.2} ms{mark}",
        elapsed.as_secs_f64() * 1000.
    );
}

/// キーの並びを 1 回の操作として測る
fn key(cx: &mut VisualTestContext, label: &str, typed: &str) {
    timed(cx, label, |cx| keys(cx, typed));
}

/// キーを 1 つずつ測る（打ち込みの 1 文字ごとの重さ）
fn each(cx: &mut VisualTestContext, label: &str, typed: &[&str]) {
    for one in typed {
        key(cx, &format!("{label} [{one}]"), one);
    }
}

fn open_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    configure: impl FnOnce(&mut zz_core::config::AppConfig),
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let started = Instant::now();
    let (view, cx) = open_in(cx, &host, path, configure);
    eprintln!(
        "{:<58} {:>10.2} ms",
        format!("open {path}"),
        started.elapsed().as_secs_f64() * 1000.
    );
    (host, view, cx)
}

/// テキストのエディタでの操作（行の多いテキストと 1 行のテキストで同じものを測る）
fn measure_editing(view: &Entity<DocumentView>, cx: &mut VisualTestContext, middle: &str) {
    key(cx, "move: l", "l");
    timed(cx, "status bar: draw again without a change", |_| {});
    key(cx, "insert at the start: i", "i");
    each(cx, "insert at the start", &["x", "y"]);
    key(cx, "leave insert: <esc>", "<esc>");
    key(cx, "jump to the middle", middle);
    key(cx, "insert in the middle: i", "i");
    each(cx, "insert in the middle", &["x", "y"]);
    key(cx, "leave insert: <esc>", "<esc>");
    key(cx, "G", "G");
    key(cx, "append at the end: A", "A");
    each(cx, "insert at the end", &["x", "y"]);
    key(cx, "leave insert: <esc>", "<esc>");
    key(cx, "gg", "gg");
    key(cx, "x", "x");
    key(cx, "u (after x)", "u");
    key(cx, "dd", "dd");
    key(cx, "u (after dd)", "u");
    key(cx, ". (repeats dd)", ".");
    key(cx, "u (after .)", "u");
    key(cx, "yy", "yy");
    key(cx, "p", "p");
    key(cx, "u (after p)", "u");

    each(cx, "search", &["/", "f", "o", "x", "<enter>"]);
    each(cx, "search", &["n", "n", "N"]);
    each(cx, "search for a missing word", &["/", "q", "q", "<enter>"]);
    each(cx, "search backward", &["?", "f", "o", "<enter>"]);
    key(cx, "*", "*");
    key(cx, ":noh", ":noh<enter>");

    timed(cx, "find bar: open", |cx| act(cx, ShowFind));
    each(cx, "find bar: type", &["f", "o", "x"]);
    key(cx, "find bar: next", "<enter>");
    timed(cx, "find bar: close", |cx| act(cx, HideFind));
    key(cx, "insert with the last find kept: i", "i");
    each(cx, "insert with the last find kept", &["x"]);
    key(cx, "leave insert: <esc>", "<esc>");

    timed(cx, "toggle wrapping", |cx| act(cx, ToggleWrap));
    key(cx, "move after toggling: j", "j");
    timed(cx, "toggle wrapping back", |cx| act(cx, ToggleWrap));
    timed(cx, "toggle invisibles on", |cx| act(cx, ToggleInvisibles));
    timed(cx, "invisibles: frames (background)", |cx| {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
    });
    key(cx, "insert with invisibles shown: i x <esc>", "ix<esc>");
    timed(cx, "invisibles: frames again (background)", |cx| {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
    });
    timed(cx, "toggle invisibles off", |cx| act(cx, ToggleInvisibles));

    timed(cx, "switch to this tab (activate)", |cx| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.activate(window, cx)));
        cx.run_until_parked();
    });
    key(cx, "save: :w", ":w<enter>");
    key(cx, "select all: ggVG", "ggVG");
    key(cx, "leave visual: <esc>", "<esc>");
    key(cx, ":%s/fox/cat/g", ":%s/fox/cat/g<enter>");
    key(cx, "u (after :%s)", "u");
    key(cx, "delete all: ggdG", "ggdG");
    key(cx, "u (after ggdG)", "u");
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_text(cx: &mut TestAppContext) {
    let text = many_lines();
    eprintln!("text: {} bytes, {} lines", text.len(), text.lines().count());
    let (_, view, cx) = open_file(cx, "/w/large.txt", &text, |_| {});
    measure_editing(&view, cx, "100000G");
    eprintln!("{}", crate::telemetry::report());
}

/// 折り返さない設定で同じものを測る（折り返しの計算の分を分ける）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_text_without_wrapping(cx: &mut TestAppContext) {
    let text = many_lines();
    let (_, view, cx) = open_file(cx, "/w/large.txt", &text, |config| {
        config.editor.soft_wrap = false;
    });
    measure_editing(&view, cx, "100000G");
    eprintln!("{}", crate::telemetry::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_single_line(cx: &mut TestAppContext) {
    let text = single_line();
    eprintln!("single line: {} bytes", text.len());
    let (_, view, cx) = open_file(cx, "/w/large.json", &text, |_| {});
    measure_editing(&view, cx, "5000000|");
    eprintln!("{}", crate::telemetry::report());
}

/// 改行のない 1 行で、検索の一致を塗る所だけを測る（一致を塗っている間の 1 回の描画・キー 1 つ・塗る一致の数）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_single_line_search(cx: &mut TestAppContext) {
    let text = single_line();
    eprintln!("single line: {} bytes", text.len());
    let (_, view, cx) = open_file(cx, "/w/large.json", &text, |_| {});
    let painted = |cx: &mut VisualTestContext, label: &str| {
        let count = view.read_with(cx, |view, cx| view.search_mark_ranges(cx).len());
        eprintln!("{label:<58} {count:>10} marks");
    };
    timed(cx, "draw again (no marks)", |cx| {
        view.update(cx, |_, cx| cx.notify());
    });
    each(cx, "search", &["/", "f", "o", "x", "<enter>"]);
    painted(cx, "at the start");
    timed(cx, "draw again (marks painted)", |cx| {
        view.update(cx, |_, cx| cx.notify());
    });
    each(cx, "search", &["n", "n", "N", "l"]);
    key(cx, "jump to the middle", "5000000|");
    painted(cx, "in the middle");
    timed(cx, "draw again (in the middle)", |cx| {
        view.update(cx, |_, cx| cx.notify());
    });
    each(cx, "search (in the middle)", &["n", "N", "l"]);
    each(cx, "insert (in the middle)", &["i", "x", "<esc>"]);
    key(cx, "u", "u");
    key(cx, "$", "$");
    painted(cx, "at the end");
    each(cx, "search (at the end)", &["N", "n"]);
    key(cx, ":noh", ":noh<enter>");
    timed(cx, "find bar: open", |cx| act(cx, ShowFind));
    each(cx, "find bar: type", &["f", "o", "x"]);
    painted(cx, "find bar");
    key(cx, "find bar: next", "<enter>");
    timed(cx, "find bar: close", |cx| act(cx, HideFind));
    eprintln!("{}", crate::telemetry::report());
}

/// 表での操作（閲覧・編集・並べ替え・絞り込み・検索・保存）
fn measure_table(cx: &mut TestAppContext, text: &str) {
    let rows = text.lines().count();
    eprintln!("csv: {} bytes, {rows} lines", text.len());
    let (_, _, cx) = open_file(cx, "/w/large.csv", text, table);
    let middle = format!("{}G", rows / 2);
    key(cx, "table: l", "l");
    key(cx, "table: j", "j");
    each(cx, "table: scroll", &["<c-d>", "<c-d>", "<c-f>", "<c-f>"]);
    key(cx, "table: jump to the middle", &middle);
    key(cx, "table: G (the first time)", "G");
    key(cx, "table: gg", "gg");
    key(cx, "table: G (again)", "G");
    key(cx, "table: gg", "gg");
    key(cx, "table: first row: open a cell (s)", "s");
    each(cx, "table: first row: type in the cell", &["x", "y"]);
    key(cx, "table: first row: confirm (<esc>)", "<esc>");
    key(cx, "table: u", "u");
    key(cx, "table: jump to the middle", &middle);
    key(cx, "table: middle row: edit a cell (s x <esc>)", "sx<esc>");
    key(cx, "table: u", "u");
    key(cx, "table: G", "G");
    key(cx, "table: last row: edit a cell (s x <esc>)", "sx<esc>");
    key(cx, "table: u", "u");
    key(cx, "table: last row: add a row (o x <esc>)", "ox<esc>");
    key(cx, "table: u", "u");
    key(cx, "table: last row: dd", "dd");
    key(cx, "table: u (after dd)", "u");
    key(cx, "table: gg", "gg");
    key(cx, "table: first row: add a row (o x <esc>)", "jox<esc>");
    key(cx, "table: u", "u");
    key(cx, "table: first row: dd", "dd");
    key(cx, "table: u (after dd)", "u");
    key(cx, "table: . (repeats dd)", ".");
    key(cx, "table: u (after .)", "u");
    each(cx, "table: search", &["/", "f", "o", "x", "<enter>", "n"]);
    timed(cx, "table: filter bar open", |cx| act(cx, ShowFilter));
    each(cx, "table: filter type", &["c", "i", "t", "y", " ", "3"]);
    key(cx, "table: filter confirm", "<enter>");
    key(cx, "table: filtered j", "j");
    key(cx, "table: filtered G", "G");
    key(cx, "table: filtered: edit a cell (s x <esc>)", "sx<esc>");
    key(cx, "table: u", "u");
    timed(cx, "table: filter bar close", |cx| act(cx, HideFilter));
    timed(cx, "table: fit column widths", |cx| {
        act(cx, FitColumnWidths);
    });
    key(cx, "table: j (fitted widths)", "j");
    timed(cx, "table: reset column widths", |cx| {
        act(cx, ResetColumnWidths);
    });
    timed(cx, "table: no header row", |cx| act(cx, NoHeaderRow));
    key(cx, "table: j (no header row)", "j");
    key(cx, "table: gg (no header row)", "gg");
    timed(cx, "table: use this row as header", |cx| {
        act(cx, UseRowAsHeader);
    });
    key(cx, "table: go to a number column (gg, j, 3l)", "ggj3l");
    timed(cx, "table: sort ascending", |cx| act(cx, SortAscending));
    key(cx, "table: u (after sorting)", "u");
    timed(cx, "table: switch to text", |cx| act(cx, ToggleTable));
    key(cx, "text: j", "j");
    key(cx, "text: G", "G");
    key(cx, "text: insert a letter (i x <esc>)", "ix<esc>");
    key(cx, "text: u", "u");
    timed(cx, "text: switch to the table", |cx| act(cx, ToggleTable));
    key(cx, "table: save (:w)", ":w<enter>");
    eprintln!("{}", crate::telemetry::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_table(cx: &mut TestAppContext) {
    measure_table(cx, &wide_csv(SIZE));
}

/// 行数に対する伸び方を見る（50 MB・100 万行ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_huge_table(cx: &mut TestAppContext) {
    measure_table(cx, &wide_csv(5 * SIZE));
}

/// 少し変えた CSV どうしを比べる（差分のタブを開くまで・計算が済んで描くまで・差分の一覧を動く）
fn measure_diff(cx: &mut TestAppContext, old: &str) {
    eprintln!("csv: {} bytes, {} lines", old.len(), old.lines().count());
    let side = |title: &str, text: Arc<str>| Side {
        title: title.to_string(),
        text,
    };
    let new = super::measure::edited(old);
    let (old, new) = (side("old.csv", old.into()), side("new.csv", new.into()));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    cx.update(|window, _| window.activate_window());
    let started = Instant::now();
    let view = cx.update(|window, cx| {
        let config = zz_core::config::AppConfig::default();
        let view = cx.new(|cx| DiffView::new(old, new, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        view
    });
    eprintln!(
        "diff: the tab is shown (computing) in {:?}",
        started.elapsed()
    );
    cx.run_until_parked();
    render(cx);
    let counts = view.read_with(cx, |view, _| view.diff().counts());
    eprintln!(
        "diff: computed (background) and drawn in {:?} ({:?}, +{} -{})",
        started.elapsed(),
        view.read_with(cx, |view, _| view.diff().status()),
        counts.added,
        counts.removed
    );
    cx.update(|window, cx| view.update(cx, |view, cx| view.activate(window, cx)));
    cx.run_until_parked();
    each(cx, "diff: next change", &["]c", "]c", "]c"]);
    key(cx, "diff: j", "j");
    key(cx, "diff: G", "G");
    key(cx, "diff: previous change", "[c");
    key(cx, "diff: gg", "gg");
    timed(cx, "diff: show all lines", |cx| act(cx, ToggleDiffScope));
    each(cx, "diff: next change (all lines)", &["]c", "]c"]);
    key(cx, "diff: G (all lines)", "G");
    key(cx, "diff: previous change (all lines)", "[c");
    timed(cx, "diff: side by side", |cx| act(cx, ToggleDiffLayout));
    each(cx, "diff: next change (side by side)", &["]c", "]c"]);
    key(cx, "diff: G (side by side)", "G");
    timed(cx, "diff: changes only again", |cx| {
        act(cx, ToggleDiffScope);
    });
    eprintln!("{}", crate::telemetry::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_diff(cx: &mut TestAppContext) {
    measure_diff(cx, &wide_csv(SIZE));
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_huge_diff(cx: &mut TestAppContext) {
    measure_diff(cx, &wide_csv(5 * SIZE));
}

/// CSV を色分けしたテキストで開いて、エディタでの操作を測る
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv_as_text(cx: &mut TestAppContext) {
    let text = wide_csv(SIZE);
    let (_, view, cx) = open_file(cx, "/w/large.csv", &text, colored);
    measure_editing(&view, cx, "50000G");
    eprintln!("{}", crate::telemetry::report());
}
