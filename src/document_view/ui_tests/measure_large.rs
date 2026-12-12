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
//! - `measure_large_csv_diff_toggles`: CSV どうしの差分で、上のバーの折り返しと並べ方を往復する（1 回ずつと連打）
//! - `measure_large_text` / `measure_large_text_with_wrapping` / `measure_large_csv_as_text`: 行の多いテキスト
//! - `measure_huge_text` / `measure_giant_text`: 行の多いテキスト（50 MB / 100 MB）
//! - `measure_large_single_line`: 改行のない 1 行（行の頭・真ん中・終わりでの移動も）
//! - `measure_single_line_search`: 改行のない 1 行で、検索の一致を塗る所だけ

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};
use zz_core::app::diff::{DiffInput, Granularity};
use zz_core::sheet::Delimiter;

use super::super::DocumentView;
use super::super::find_bar::REPLACEMENT_ID;
use super::super::table::SortAscending;
use super::{open_in, table, text_view};
use crate::actions::{
    ClearFilter, CloseFind, FitColumnWidths, NoHeaderRow, OpenFilter, OpenFind, OpenReplace,
    ResetColumnWidths, ToggleDiffLayout, ToggleDiffScope, ToggleInvisibles, ToggleSoftWrap,
    ToggleTable, UseThisRowAsHeader,
};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, click, keys, render, settle_frames};

const SIZE: usize = 10 * 1024 * 1024;

/// 20 万行ほどのテキスト（1 行 50 バイトほど。行ごとに番号が違う）
fn many_lines() -> String {
    many_lines_of(SIZE)
}

/// `size` バイトほどの、行の多いテキスト（1 行 50 バイトほど。行ごとに番号が違う）
fn many_lines_of(size: usize) -> String {
    let mut text = String::with_capacity(size + 64);
    let mut row = 0;
    while text.len() < size {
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

/// 操作 1 回（送ってから描き終えるまで）の時間を出す。大きいテキストの折り返しは、知らせを描いたあとのフレームで
/// 入れるので、次のフレームの仕事がなくなるまでフレームを進めたところまでを測る
fn timed(cx: &mut VisualTestContext, label: &str, run: impl FnOnce(&mut VisualTestContext)) {
    let started = Instant::now();
    run(cx);
    settle_frames(cx);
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
    // 動きは減らす（端を越えたスクロールの戻りは GPUI の時計で進み、テストの時計は進めたときだけ進むので、
    // 戻りきらずに毎フレーム描き直し、フレームを進めても次のフレームの仕事がなくならない）
    cx.update(|cx| cx.set_reduce_motion(true));
    let started = Instant::now();
    let (view, cx) = open_in(cx, &host, path, configure);
    eprintln!(
        "{:<58} {:>10.2} ms",
        format!("open {path}"),
        started.elapsed().as_secs_f64() * 1000.
    );
    (host, view, cx)
}

/// テキストのエディタでの操作（行の多いテキストと 1 行のテキストで同じものを測る）。`host` の `path` が開いたファイル
/// （保存したあと、ほかで書き換えられたことにして読み直す）
fn measure_editing(
    host: &MemoryHost,
    path: &str,
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    middle: &str,
) {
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

    timed(cx, "find bar: open", |cx| act(cx, OpenFind));
    each(cx, "find bar: type", &["f", "o", "x"]);
    key(cx, "find bar: next", "<enter>");
    timed(cx, "find bar: close", |cx| act(cx, CloseFind));
    key(cx, "insert with the last find kept: i", "i");
    each(cx, "insert with the last find kept", &["x"]);
    key(cx, "leave insert: <esc>", "<esc>");

    timed(cx, "toggle wrapping", |cx| act(cx, ToggleSoftWrap));
    key(cx, "move after toggling: j", "j");
    timed(cx, "toggle wrapping back", |cx| act(cx, ToggleSoftWrap));
    // 不可視文字は開いたときから見せている
    timed(cx, "toggle invisibles off", |cx| act(cx, ToggleInvisibles));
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

    timed(cx, "switch to this tab (on_selected)", |cx| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.on_selected(window, cx)));
        cx.run_until_parked();
    });
    key(cx, "save: :w", ":w<enter>");
    // ほかで頭に 1 行足されたことにして、タブに戻る（保存していない変更がないので読み直す）
    let changed = format!(
        "changed elsewhere\n{}",
        view.read_with(cx, DocumentView::text)
    );
    host.write_file(path, &changed);
    drop(changed);
    timed(cx, "reload: changed elsewhere, then return", |cx| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
        cx.run_until_parked();
    });
    key(cx, "select all: ggVG", "ggVG");
    each(cx, "move in a selection of everything", &["k", "k"]);
    key(cx, "leave visual: <esc>", "<esc>");
    key(cx, ":%s/fox/cat/g", ":%s/fox/cat/g<enter>");
    key(cx, "u (after :%s)", "u");
    // 10 行に 1 行ほど（行の番号が 9 で終わる行）に当たる
    key(cx, ":g/9: /s/quick/slow/", ":g/9: /s/quick/slow/<enter>");
    key(cx, "u (after :g)", "u");
    // 検索欄には前に打った語（fox）が残っているので、置換欄にだけ打つ
    timed(cx, "find bar: open for replace", |cx| act(cx, OpenReplace));
    timed(cx, "find bar: type the replacement", |cx| {
        click(cx, REPLACEMENT_ID);
        keys(cx, "cat");
    });
    timed(cx, "find bar: replace all", |cx| click(cx, "replace-all"));
    let replaced = view
        .read_with(cx, DocumentView::text)
        .matches("cat")
        .count();
    eprintln!("{:<58} {replaced:>10} replaced", "find bar: replace all");
    timed(cx, "find bar: close", |cx| act(cx, CloseFind));
    key(cx, "u (after replace all)", "u");
    key(cx, "delete all: ggdG", "ggdG");
    key(cx, "u (after ggdG)", "u");
}

/// 行の中の場所ごとの移動（1 行がとても長いとき、行の頭からの長さに比例する仕事が見える）
fn measure_moves_in_a_line(cx: &mut VisualTestContext, middle: &str) {
    for (place, jump) in [("start", "0"), ("middle", middle), ("end", "$")] {
        key(cx, &format!("jump to the {place} of the line"), jump);
        timed(cx, &format!("draw again (at the {place})"), render);
        each(cx, &format!("move at the {place}"), &["h", "l", "b", "w"]);
    }
    key(cx, "back to the start: 0", "0");
}

/// 100 MB の `:%s` と、その `u` の内訳（キーごとに、スパンの集計の表を出す。表はそこまでの合計なので、前の表との
/// 差を読む）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_giant_substitute_and_undo(cx: &mut TestAppContext) {
    let text = many_lines_of(10 * SIZE);
    eprintln!("text: {} bytes, {} lines", text.len(), text.lines().count());
    let (_, _, cx) = open_file(cx, "/w/large.txt", &text, |_| {});
    drop(text);
    for (label, typed) in [
        ("move: l", "l"),
        (":%s/fox/cat/g", ":%s/fox/cat/g<enter>"),
        ("u (after :%s)", "u"),
        ("<C-r>", "<c-r>"),
        ("u (after <C-r>)", "u"),
    ] {
        key(cx, label, typed);
        eprintln!("{}", crate::instrument::report());
    }
}

/// 1 MiB を超えるので、折り返さずに開く
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_text(cx: &mut TestAppContext) {
    let text = many_lines();
    eprintln!("text: {} bytes, {} lines", text.len(), text.lines().count());
    let (host, view, cx) = open_file(cx, "/w/large.txt", &text, |_| {});
    measure_editing(&host, "/w/large.txt", &view, cx, "100000G");
    eprintln!("{}", crate::instrument::report());
}

/// 50 MB・100 万行ほど（折り返さずに開く）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_huge_text(cx: &mut TestAppContext) {
    measure_text_of(cx, 5 * SIZE);
}

/// 100 MB・200 万行ほど（折り返さずに開く）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_giant_text(cx: &mut TestAppContext) {
    measure_text_of(cx, 10 * SIZE);
}

/// `size` バイトほどの行の多いテキストで、[`measure_editing`] を測る
fn measure_text_of(cx: &mut TestAppContext, size: usize) {
    let text = many_lines_of(size);
    let lines = text.lines().count();
    eprintln!("text: {} bytes, {lines} lines", text.len());
    let (host, view, cx) = open_file(cx, "/w/large.txt", &text, |_| {});
    drop(text);
    measure_editing(&host, "/w/large.txt", &view, cx, &format!("{}G", lines / 2));
    eprintln!("{}", crate::instrument::report());
}

/// 開いてから `:set wrap` で折り返して、同じものを測る（折り返しの計算の分を分ける）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_text_with_wrapping(cx: &mut TestAppContext) {
    let text = many_lines();
    let (host, view, cx) = open_file(cx, "/w/large.txt", &text, |_| {});
    key(cx, "wrap: :set wrap", ":set wrap<enter>");
    measure_editing(&host, "/w/large.txt", &view, cx, "100000G");
    eprintln!("{}", crate::instrument::report());
}

/// 1 MiB を超えるので、折り返さずに開く（設定は折り返すでも。改行のない 1 行を折り返した重さは測らない）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_single_line(cx: &mut TestAppContext) {
    let text = single_line();
    eprintln!("single line: {} bytes", text.len());
    let (host, view, cx) = open_file(cx, "/w/large.json", &text, |_| {});
    measure_moves_in_a_line(cx, "5000000|");
    measure_editing(&host, "/w/large.json", &view, cx, "5000000|");
    eprintln!("{}", crate::instrument::report());
}

/// 改行のない 1 行で、検索の一致を塗る所だけを測る（一致を塗っている間の 1 回の描画・キー 1 つ・塗る一致の数）。
/// 1 MiB を超えるので、折り返さずに開いた画面で測る
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_single_line_search(cx: &mut TestAppContext) {
    let text = single_line();
    eprintln!("single line: {} bytes", text.len());
    let (_, view, cx) = open_file(cx, "/w/large.json", &text, |_| {});
    let painted = |cx: &mut VisualTestContext, label: &str| {
        let count = view.read_with(cx, |view, cx| view.match_mark_ranges(cx).len());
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
    timed(cx, "find bar: open", |cx| act(cx, OpenFind));
    each(cx, "find bar: type", &["f", "o", "x"]);
    painted(cx, "find bar");
    key(cx, "find bar: next", "<enter>");
    timed(cx, "find bar: close", |cx| act(cx, CloseFind));
    eprintln!("{}", crate::instrument::report());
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
    timed(cx, "table: filter bar open", |cx| act(cx, OpenFilter));
    each(cx, "table: filter type", &["c", "i", "t", "y", " ", "3"]);
    key(cx, "table: filter confirm", "<enter>");
    key(cx, "table: filtered j", "j");
    key(cx, "table: filtered G", "G");
    key(cx, "table: filtered: edit a cell (s x <esc>)", "sx<esc>");
    key(cx, "table: u", "u");
    timed(cx, "table: filter bar close", |cx| act(cx, ClearFilter));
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
        act(cx, UseThisRowAsHeader);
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
    eprintln!("{}", crate::instrument::report());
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
    let side = |title: &str, text: Arc<str>| DiffInput {
        title: title.to_string(),
        text,
    };
    let new = super::measure::edited(old);
    let (old, new) = (side("old.csv", old.into()), side("new.csv", new.into()));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        // 動きは減らす（端を越えたスクロールの戻りが試験用の時計では終わらず、フレームを進めても落ち着かない）
        cx.set_reduce_motion(true);
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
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
    cx.update(|window, cx| view.update(cx, |view, cx| view.on_selected(window, cx)));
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
    eprintln!("{}", crate::instrument::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_diff(cx: &mut TestAppContext) {
    measure_diff(cx, &wide_csv(SIZE));
}

/// 一覧の画面の折り返しの状態（上下なら 1 つ、左右なら左・右）
fn listing_soft_wraps(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<bool> {
    view.read_with(cx, |view, cx| {
        view.listing_views()
            .iter()
            .map(|listing| listing.read(cx).soft_wraps())
            .collect()
    })
}

/// 待ち行列にたまったクリックが、止まっていた画面のスレッドに一度に届いたのと同じように、
/// `ids` のボタンを描き直さずに続けて押す（ボタンの位置は、押す前に描いた画面のもの）
fn burst(cx: &mut VisualTestContext, ids: &[&'static str]) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let positions: Vec<_> = ids
            .iter()
            .map(|id| window.find(*id).bounds().center())
            .collect();
        let modifiers = Modifiers::default();
        for position in positions {
            let (button, click_count) = (MouseButton::Left, 1);
            let events = [
                MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers,
                }
                .to_platform_input(),
                MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                }
                .to_platform_input(),
                MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                }
                .to_platform_input(),
            ];
            for event in events {
                window.dispatch_event(event, cx);
            }
        }
    });
}

/// 10 万行 × 10 列ほどの CSV で、[`wide_csv`] とはどの行も違うもの（別のファイルどうしを比べたとき）
fn other_csv(size: usize) -> String {
    let mut text = String::with_capacity(size + 128);
    text.push_str("year,industry,area,count,a,b,c,d,e,f\n");
    let mut row = 0;
    while text.len() < size {
        let _ = writeln!(
            text,
            "{},industry {},area {},{},{},{},{},{},{},cat {}",
            2000 + row % 27,
            row % 89,
            row % 31,
            row * 3 % 1000,
            row * 29 % 1000,
            row * 31 % 1000,
            row * 37 % 1000,
            row * 41 % 1000,
            row * 43 % 1000,
            row % 7,
        );
        row += 1;
    }
    text
}

/// 少し変えた CSV どうし（変わった行は 1000 行に 1 行ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv_diff_toggles(cx: &mut TestAppContext) {
    let old = wide_csv(SIZE);
    let new = super::measure::edited(&old);
    measure_toggles(cx, old, new);
}

/// どの行も違う CSV どうし（別のファイルを比べた。変更箇所だけでも両方の全行が並び、計算は時間の上限で打ち切る）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv_diff_toggles_replaced(cx: &mut TestAppContext) {
    measure_toggles(cx, wide_csv(SIZE), other_csv(SIZE));
}

/// CSV どうし（比較のコマンドで開くのと同じく、行の中はセルごとに比べる）の差分で、
/// 上のバーの折り返しと並べ方を往復する。変更箇所だけと全行の両方で、1 回ずつと連打（描き直さずに 5 回）を測る。
///
/// テストの実行環境の文字の計測は何もしない偽物（`NoopTextSystem`。1 文字を決まった幅にするだけ）なので、
/// 折り返しの計算（全行を幅で測る）は実機よりずっと軽く出る。実機の重さはログの `perf.slow` と `perf.stall` の行で見る
fn measure_toggles(cx: &mut TestAppContext, old: String, new: String) {
    eprintln!(
        "csv: {} / {} bytes, {} / {} lines",
        old.len(),
        new.len(),
        old.lines().count(),
        new.lines().count()
    );
    let side = |title: &str, text: String| DiffInput {
        title: title.to_string(),
        text: text.into(),
    };
    let (old, new) = (side("old.csv", old), side("new.csv", new));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    cx.update(|window, _| window.activate_window());
    let started = Instant::now();
    let view = cx.update(|window, cx| {
        let config = zz_core::config::AppConfig::default();
        let granularity = Granularity::Cells(Delimiter::Comma);
        let view = cx
            .new(|cx| DiffView::with_granularity(old, new, granularity, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    render(cx);
    let (status, rows) = view.read_with(cx, |view, cx| {
        let rows = view
            .listing_views()
            .first()
            .map_or(0, |listing| listing.read(cx).text(cx).lines().count());
        (view.diff().status(), rows)
    });
    eprintln!(
        "diff: computed (background) and drawn in {:?} ({status:?}, {rows} rows, wraps: {:?})",
        started.elapsed(),
        listing_soft_wraps(&view, cx)
    );
    cx.update(|window, cx| view.update(cx, |view, cx| view.on_selected(window, cx)));
    cx.run_until_parked();
    let soft_wraps = |cx: &mut VisualTestContext| {
        eprintln!("{:<58} {:?}", "  wraps", listing_soft_wraps(&view, cx));
    };
    let alternating = [
        "diff-split",
        "diff-unified",
        "diff-split",
        "diff-unified",
        "diff-split",
    ];
    for scope in ["changes", "all lines"] {
        let label = |what: &str| format!("diff ({scope}): {what}");
        if scope == "all lines" {
            // 選んだ折り返しのまま一覧を作り直す
            timed(cx, &label("show all lines"), |cx| click(cx, "diff-scope"));
            soft_wraps(cx);
        }
        timed(cx, &label("wrap button"), |cx| click(cx, "diff-wrap"));
        soft_wraps(cx);
        timed(cx, &label("wrap button again"), |cx| click(cx, "diff-wrap"));
        soft_wraps(cx);
        timed(cx, &label("split"), |cx| click(cx, "diff-split"));
        timed(cx, &label("unified"), |cx| click(cx, "diff-unified"));
        timed(cx, &label("wrap button x5 at once"), |cx| {
            burst(cx, &["diff-wrap"; 5]);
        });
        soft_wraps(cx);
        timed(cx, &label("split/unified x5 at once"), |cx| {
            burst(cx, &alternating);
        });
        timed(cx, &label("unified"), |cx| click(cx, "diff-unified"));
        timed(cx, &label("wrap button"), |cx| click(cx, "diff-wrap"));
        soft_wraps(cx);
    }
    eprintln!("{}", crate::instrument::report());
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
    let (host, view, cx) = open_file(cx, "/w/large.csv", &text, text_view);
    measure_editing(&host, "/w/large.csv", &view, cx, "50000G");
    eprintln!("{}", crate::instrument::report());
}

/// 並べ替えと、その取り消しだけを測る（100 MB ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_huge_sort(cx: &mut TestAppContext) {
    let text = wide_csv(10 * SIZE);
    eprintln!("csv: {} bytes, {} lines", text.len(), text.lines().count());
    let (_, _, cx) = open_file(cx, "/w/large.csv", &text, table);
    key(cx, "table: go to a number column (gg, j, 3l)", "ggj3l");
    eprintln!("{}", crate::instrument::report());
    timed(cx, "table: sort ascending", |cx| act(cx, SortAscending));
    key(cx, "table: u (after sorting)", "u");
    key(cx, "table: redo (after sorting)", "<c-r>");
    key(cx, "table: u (again)", "u");
    eprintln!("{}", crate::instrument::report());
}
