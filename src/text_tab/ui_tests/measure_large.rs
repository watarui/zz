//! テキストのタブで、大きいファイル（1 MB・10 MB・100 MB）の操作 1 回が画面のスレッドをどれだけ止めるかを測る。
//! 大きさの段階（大きいテキストで切る機能）を決めるための数字。落とすのは、開いてから最初の画面までが
//! [`FIRST_SCREEN`] を超えたときだけで、ほかは時間を並べるだけ。
//!
//! - `measure_text_*`: 開く（読んでから最初の画面を描くまで）・動く・スクロール・1 文字打つ・保存。そのあと、大きい
//!   テキストで切っている折り返しと不可視文字を入れて、同じ操作を測る
//! - `measure_edits_*`: 検索・検索バー・`:%s`・`:g`・すべて置換・ほかで書き換えられたファイルを読み直す・全体を
//!   選ぶ・全体を消すと、その取り消し（行の多いテキスト・改行のない 1 行・テキストで見せる CSV）
//! - `measure_table_*`・`measure_sort_100m`: 表での閲覧・編集・並べ替え・絞り込み・検索・保存
//! - `measure_change_marks_*`: 変更箇所の印の計算（1 行を変えたテキストと比べる。本物は裏のスレッドで実行する）
//! - `measure_grammar_*`: Tree-sitter の解析（JSON。本物は裏のスレッドで、編集のたびにまるごと解析し直す）
//!
//! 100 ミリ秒を超えたものに `HEAVY`、1 秒を超えたものに `HANG` を付ける。テスト用の実行環境は裏の仕事も同じ
//! スレッドで済ませるので、I/O ワーカーの仕事（読む・書く）も時間に入る。ディスクは記憶の上（[`MemoryHost`]）で、
//! 文字コードの判別は本物と同じく通る。
//!
//! 速さを見るので release で、1 つずつ動かす:
//!
//! ```sh
//! cargo test --release -p zz -- --ignored --nocapture --exact \
//!     text_tab::ui_tests::measure_large::measure_text_100m
//! ```

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use crate::actions::{
    ClearFilter, CloseFind, FitColumnWidths, NoHeaderRow, OpenFilter, OpenFind, OpenReplace,
    ResetColumnWidths, ToggleInvisibles, ToggleSoftWrap, ToggleTable, UseThisRowAsHeader,
};
use crate::find_bar::REPLACEMENT_ID;
use crate::host::memory::MemoryHost;
use crate::table_pane::SortAscending;
use crate::test_support::{act, click, keys, settle_frames};

const MIB: usize = 1024 * 1024;

/// 開いてから最初の画面を描き終えるまでの上限（100 MB でも）
const FIRST_SCREEN: Duration = Duration::from_millis(700);

/// `size` バイトほどの、行の多いテキスト（1 行 50 バイトほど。行ごとに番号が違う）
fn many_lines_of(size: usize) -> String {
    let mut text = String::with_capacity(size + 64);
    let mut row = 0;
    while text.len() < size {
        let _ = writeln!(text, "line {row:07}: the quick brown fox jumps over a dog");
        row += 1;
    }
    text
}

/// `size` バイトほどの、整形した JSON の配列（1 行に 1 つのオブジェクト）
fn json_of(size: usize) -> String {
    let mut text = String::with_capacity(size + 128);
    text.push_str("[\n");
    let mut row = 0;
    while text.len() < size {
        let _ = writeln!(
            text,
            "  {{\"id\": {row}, \"name\": \"fox {}\", \"tags\": [\"a\", \"b\"], \"ok\": true}},",
            row % 97
        );
        row += 1;
    }
    text.push_str("  null\n]\n");
    text
}

/// `size` バイトほどの、改行のない 1 行（ミニファイされた JSON のようなもの）
fn single_line_of(size: usize) -> String {
    let mut text = String::with_capacity(size + 64);
    text.push('[');
    let mut row = 0;
    while text.len() < size {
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

/// `size` バイトほどの、10 列の CSV（行ごとに値が違う）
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

/// 大きさを MiB で書く
#[expect(
    clippy::cast_precision_loss,
    reason = "見出しに書くだけ（100 MiB でも f64 で正確）"
)]
fn mib(size: usize) -> String {
    format!("{:.2} MiB", size as f64 / MIB as f64)
}

/// 時間に印を付けて並べる
fn report(label: &str, elapsed: Duration) {
    let mark = if elapsed >= Duration::from_secs(1) {
        "  HANG"
    } else if elapsed >= Duration::from_millis(100) {
        "  HEAVY"
    } else {
        ""
    };
    eprintln!(
        "{label:<52} {:>10.2} ms{mark}",
        elapsed.as_secs_f64() * 1000.
    );
}

/// 操作 1 回（始めてから描き終えるまで）の時間を出して返す
fn timed(
    cx: &mut VisualTestContext,
    label: &str,
    run: impl FnOnce(&mut VisualTestContext),
) -> Duration {
    let started = Instant::now();
    run(cx);
    settle_frames(cx);
    let elapsed = started.elapsed();
    report(label, elapsed);
    elapsed
}

fn key(cx: &mut VisualTestContext, label: &str, typed: &str) {
    timed(cx, label, |cx| keys(cx, typed));
}

/// キーを 1 つずつ測る（打ち込みの 1 文字ごとの重さ）
fn each(cx: &mut VisualTestContext, label: &str, typed: &[&str]) {
    for one in typed {
        key(cx, &format!("{label} [{one}]"), one);
    }
}

/// 外界の `path` のファイル（中身 `text`）を、設定 `configure` のテキストのタブで開き、開くまでの時間を出す
fn open_timed<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: String,
    configure: impl FnOnce(&mut AppConfig),
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, &text));
    drop(text);
    // 動きは減らす（端を越えたスクロールの戻りは GPUI の時計で進み、テストの時計は進めたときだけ進むので、
    // 戻りきらずに毎フレーム描き直し、フレームを進めても次のフレームの仕事がなくならない）
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut config = text_pane_config();
    configure(&mut config);
    let (workspace, cx) = open_window(cx, &host, None, config);
    timed(cx, &format!("open {path}"), |cx| {
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(Path::new(path), window, cx);
            });
        });
        cx.run_until_parked();
        // いちばん長い行がとても長いファイルは、開く前に尋ねる
        if cx.has_pending_prompt() {
            cx.simulate_prompt_answer("Open");
            cx.run_until_parked();
        }
    });
    let tab = selected_tab(&workspace, cx);
    (host, tab, cx)
}

/// 動く・スクロール・1 文字打つ（`what` は見出し）
fn moves_and_typing(cx: &mut VisualTestContext, what: &str) {
    key(cx, &format!("{what}move: j"), "j");
    key(cx, &format!("{what}scroll: <c-f>"), "<c-f>");
    key(cx, &format!("{what}scroll: <c-d>"), "<c-d>");
    key(cx, &format!("{what}G"), "G");
    key(cx, &format!("{what}gg"), "gg");
    key(cx, &format!("{what}insert: i"), "i");
    key(cx, &format!("{what}type one character: x"), "x");
    key(cx, &format!("{what}type one character: y"), "y");
    key(cx, &format!("{what}leave insert: <esc>"), "<esc>");
    key(cx, &format!("{what}u"), "u");
}

/// `size` バイトほどのファイルを開き、開く・動く・スクロール・1 文字打つ・保存を測る。折り返しと不可視文字を
/// 入れたときも測る
fn measure_text_of(cx: &mut TestAppContext, size: usize) {
    let path = "/w/large.txt";
    let text = many_lines_of(size);
    eprintln!("text: {} bytes, {} lines", text.len(), text.lines().count());
    let host = Arc::new(MemoryHost::default().with_file(path, &text));
    drop(text);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    let open = timed(cx, "open (read, then draw the first screen)", |cx| {
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(Path::new(path), window, cx);
            });
        });
        cx.run_until_parked();
    });
    assert!(open < FIRST_SCREEN, "{open:?}");
    let tab = selected_tab(&workspace, cx);
    let first = cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_text());
    assert!(
        first
            .first()
            .is_some_and(|line| line.starts_with("line 0000000")),
        "{first:?}"
    );
    moves_and_typing(cx, "");
    key(cx, "type at the end: Gox<esc>", "Gox<esc>");
    key(cx, "save: :w", ":w<enter>");
    timed(cx, "toggle soft wrap", |cx| act(cx, ToggleSoftWrap));
    moves_and_typing(cx, "wrapped: ");
    timed(cx, "toggle soft wrap back", |cx| act(cx, ToggleSoftWrap));
    timed(cx, "toggle invisibles", |cx| act(cx, ToggleInvisibles));
    moves_and_typing(cx, "invisibles: ");
    eprintln!("{}", crate::instrument::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_text_1m(cx: &mut TestAppContext) {
    measure_text_of(cx, MIB);
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_text_10m(cx: &mut TestAppContext) {
    measure_text_of(cx, 10 * MIB);
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_text_100m(cx: &mut TestAppContext) {
    measure_text_of(cx, 100 * MIB);
}

/// 長さ `line` バイトほどの行を、全体が `size` バイトほどになるまで並べたテキスト（語の区切りに空白がある）
fn long_lines_of(size: usize, line: usize) -> String {
    let mut text = String::with_capacity(size + line);
    let mut row = 0;
    while text.len() < size {
        let start = text.len();
        while text.len() - start < line {
            let _ = write!(text, "fox{row} jumps ");
            row += 1;
        }
        text.push('\n');
    }
    text
}

/// 長い行のファイルを開き、そのまま・不可視文字を入れて・折り返して（不可視文字も入れたまま）、行の頭・終わりで
/// 動く・1 文字打つを測る（1 MiB 以上の行を折り返すと、操作 1 回に秒の単位でかかる）
fn measure_long_lines_of(cx: &mut TestAppContext, size: usize, line: usize) {
    let path = "/w/long.txt";
    let text = long_lines_of(size, line);
    eprintln!(
        "long lines: {} bytes, {} lines of {}",
        text.len(),
        text.lines().count(),
        mib(line)
    );
    let host = Arc::new(MemoryHost::default().with_file(path, &text));
    drop(text);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    timed(cx, "open (read, then draw the first screen)", |cx| {
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(Path::new(path), window, cx);
            });
        });
        cx.run_until_parked();
        // いちばん長い行がとても長いファイルは、開く前に尋ねる
        if cx.has_pending_prompt() {
            cx.simulate_prompt_answer("Open");
            cx.run_until_parked();
        }
    });
    assert!(cx.update(|_, cx| workspace.read(cx).selected_text_tab().is_some()));
    for what in ["", "invisibles: ", "wrapped: "] {
        match what {
            "invisibles: " => {
                timed(cx, "toggle invisibles", |cx| act(cx, ToggleInvisibles));
            }
            "wrapped: " => {
                timed(cx, "toggle soft wrap", |cx| act(cx, ToggleSoftWrap));
            }
            _ => {}
        }
        key(cx, &format!("{what}move: j"), "j");
        key(cx, &format!("{what}line end: $"), "$");
        key(cx, &format!("{what}append at the line end: a"), "a");
        key(cx, &format!("{what}type one character: x"), "x");
        key(cx, &format!("{what}type one character: y"), "y");
        key(cx, &format!("{what}leave insert: <esc>"), "<esc>");
        key(cx, &format!("{what}line start: 0"), "0");
        key(cx, &format!("{what}insert at the line start: i"), "i");
        key(cx, &format!("{what}type one character: x"), "x");
        key(cx, &format!("{what}leave insert: <esc>"), "<esc>");
        key(cx, &format!("{what}scroll: <c-f>"), "<c-f>");
    }
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_long_lines_128k(cx: &mut TestAppContext) {
    measure_long_lines_of(cx, 4 * MIB, 128 * 1024);
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_long_lines_1m(cx: &mut TestAppContext) {
    measure_long_lines_of(cx, 4 * MIB, MIB);
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_long_lines_4m(cx: &mut TestAppContext) {
    measure_long_lines_of(cx, 8 * MIB, 4 * MIB);
}

/// `size` バイトほどのテキストの真ん中の 1 行を変え、変更箇所の印を計算する（本文の画面と同じく、Rope を写して
/// から比べる）
fn measure_change_marks_of(size: usize) {
    let base = many_lines_of(size);
    let middle = base.len() / 2;
    let line = base[..middle].rfind('\n').map_or(0, |at| at + 1);
    let mut edited = base.clone();
    edited.insert(line, 'x');
    let (base, edited) = (
        zz_core::text::RopeText::new(&base),
        zz_core::text::RopeText::new(&edited),
    );
    let started = Instant::now();
    let marked = zz_core::app::change_marks::marks(
        &crate::rope_text::whole(base.rope()),
        &crate::rope_text::whole(edited.rope()),
    );
    report(
        &format!("change marks: {}, one line changed", mib(size)),
        started.elapsed(),
    );
    assert_eq!(marked.hunks.len(), 1);
}

#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_change_marks() {
    for size in [MIB, 10 * MIB, 100 * MIB] {
        measure_change_marks_of(size);
    }
}

/// `size` バイトほどの JSON を Tree-sitter で解析する（ハイライタを作る・まるごと解析する・1 文字足して解析し直す）
fn measure_grammar_of(size: usize) {
    let text = json_of(size);
    let rope = gpui_kit::base::input::Rope::from(text.as_str());
    let started = Instant::now();
    let mut highlighter = SyntaxHighlighter::new("json");
    report("grammar: create the highlighter", started.elapsed());
    let started = Instant::now();
    highlighter.update(None, &rope, None);
    report(
        &format!("grammar: parse {} of JSON", mib(size)),
        started.elapsed(),
    );
    let mut edited = text;
    edited.insert(edited.len() / 2, ' ');
    let rope = gpui_kit::base::input::Rope::from(edited.as_str());
    let started = Instant::now();
    highlighter.update(None, &rope, None);
    report(
        &format!("grammar: parse again after one character ({})", mib(size)),
        started.elapsed(),
    );
}

#[test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_grammar() {
    for size in [MIB / 4, MIB, 4 * MIB, 10 * MIB] {
        measure_grammar_of(size);
    }
}

// MARK: 検索・置換・読み直し

/// 外界の `path` のファイル（中身 `text`）を開き、検索・検索バー・`:%s`・`:g`・すべて置換・読み直し・全体を選ぶ・
/// 全体を消すと、その取り消しを測る。`middle` は真ん中へ動くキー
fn measure_edits_of(
    cx: &mut TestAppContext,
    path: &str,
    text: String,
    configure: impl FnOnce(&mut AppConfig),
    middle: &str,
) {
    eprintln!(
        "{path}: {} bytes, {} lines",
        text.len(),
        text.lines().count()
    );
    let (host, tab, cx) = open_timed(cx, path, text, configure);
    key(cx, "jump to the middle", middle);
    key(cx, "insert in the middle: i x <esc>", "ix<esc>");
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
    key(cx, "insert with the last find kept: i x <esc>", "ix<esc>");

    key(cx, "save: :w", ":w<enter>");
    // ほかで頭に 1 行足されたことにして、タブに戻る（保存していない変更がないので読み直す）
    let changed = format!(
        "changed elsewhere\n{}",
        tab.read_with(cx, |tab, _| tab.text())
    );
    host.write_file(path, &changed);
    drop(changed);
    timed(cx, "reload: changed elsewhere, then return", |cx| {
        cx.update(|window, cx| tab.update(cx, |tab, cx| tab.returned(window, cx)));
        cx.run_until_parked();
    });
    key(cx, "select all: ggVG", "ggVG");
    each(cx, "move in a selection of everything", &["k", "k"]);
    key(cx, "leave visual: <esc>", "<esc>");
    key(cx, ":%s/fox/cat/g", ":%s/fox/cat/g<enter>");
    key(cx, "u (after :%s)", "u");
    key(cx, "<C-r>", "<c-r>");
    key(cx, "u (after <C-r>)", "u");
    // 行の多いテキストなら、10 行に 1 行ほど（行の番号が 9 で終わる行）に当たる
    key(cx, ":g/9: /s/quick/slow/", ":g/9: /s/quick/slow/<enter>");
    key(cx, "u (after :g)", "u");
    // 検索欄には前に打った語（fox）が残っているので、置換欄にだけ打つ
    timed(cx, "find bar: open for replace", |cx| act(cx, OpenReplace));
    timed(cx, "find bar: type the replacement", |cx| {
        click(cx, REPLACEMENT_ID);
        keys(cx, "cat");
    });
    timed(cx, "find bar: replace all", |cx| click(cx, "replace-all"));
    let replaced = tab.read_with(cx, |tab, _| tab.text().matches("cat").count());
    eprintln!("{:<52} {replaced:>10} replaced", "find bar: replace all");
    timed(cx, "find bar: close", |cx| act(cx, CloseFind));
    key(cx, "u (after replace all)", "u");
    key(cx, "delete all: ggdG", "ggdG");
    key(cx, "u (after ggdG)", "u");
    eprintln!("{}", crate::instrument::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_edits_1m(cx: &mut TestAppContext) {
    measure_edits_of(cx, "/w/large.txt", many_lines_of(MIB), |_| {}, "10000G");
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_edits_10m(cx: &mut TestAppContext) {
    measure_edits_of(
        cx,
        "/w/large.txt",
        many_lines_of(10 * MIB),
        |_| {},
        "100000G",
    );
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_edits_100m(cx: &mut TestAppContext) {
    let text = many_lines_of(100 * MIB);
    measure_edits_of(cx, "/w/large.txt", text, |_| {}, "1000000G");
}

/// 改行のない 1 行（10 MB）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_edits_single_line_10m(cx: &mut TestAppContext) {
    let text = single_line_of(10 * MIB);
    measure_edits_of(cx, "/w/large.json", text, |_| {}, "5000000|");
}

/// テキストで見せる CSV（列の色を付ける。10 MB）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_edits_csv_as_text_10m(cx: &mut TestAppContext) {
    let text = wide_csv(10 * MIB);
    let as_text = |config: &mut AppConfig| config.csv.table = false;
    measure_edits_of(cx, "/w/large.csv", text, as_text, "50000G");
}

// MARK: 表

/// 表で見せる設定
fn as_table(config: &mut AppConfig) {
    config.csv.table = true;
}

/// 表での操作（閲覧・編集・並べ替え・絞り込み・検索・テキストとの切り替え・保存）
fn measure_table_of(cx: &mut TestAppContext, size: usize) {
    let text = wide_csv(size);
    let rows = text.lines().count();
    eprintln!("csv: {} bytes, {rows} lines", text.len());
    let (_, _, cx) = open_timed(cx, "/w/large.csv", text, as_table);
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
fn measure_table_1m(cx: &mut TestAppContext) {
    measure_table_of(cx, MIB);
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_table_10m(cx: &mut TestAppContext) {
    measure_table_of(cx, 10 * MIB);
}

/// 行数に対する伸び方を見る（50 MB・100 万行ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_table_50m(cx: &mut TestAppContext) {
    measure_table_of(cx, 50 * MIB);
}

/// 並べ替えと、その取り消しだけを測る（100 MB ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_sort_100m(cx: &mut TestAppContext) {
    let text = wide_csv(100 * MIB);
    eprintln!("csv: {} bytes, {} lines", text.len(), text.lines().count());
    let (_, _, cx) = open_timed(cx, "/w/large.csv", text, as_table);
    key(cx, "table: go to a number column (gg, j, 3l)", "ggj3l");
    eprintln!("{}", crate::instrument::report());
    timed(cx, "table: sort ascending", |cx| act(cx, SortAscending));
    key(cx, "table: u (after sorting)", "u");
    key(cx, "table: redo (after sorting)", "<c-r>");
    key(cx, "table: u (again)", "u");
    eprintln!("{}", crate::instrument::report());
}
