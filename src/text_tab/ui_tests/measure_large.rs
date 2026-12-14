//! テキストのタブで、大きいファイル（1 MB・10 MB・100 MB）の操作 1 回が画面のスレッドをどれだけ止めるかを測る。
//! 大きさの段階（大きいテキストで切る機能）を決めるための数字。落とすのは、開いてから最初の画面までが
//! [`FIRST_SCREEN`] を超えたときだけで、ほかは時間を並べるだけ。
//!
//! - `measure_text_*`: 開く（読んでから最初の画面を描くまで）・動く・スクロール・1 文字打つ・保存。そのあと、大きい
//!   テキストで切っている折り返しと不可視文字を入れて、同じ操作を測る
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
use gpui_kit::{TestAppContext, VisualTestContext};

use super::super::testing::{open_window, selected_tab, text_pane_config};
use crate::actions::{ToggleInvisibles, ToggleSoftWrap};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, settle_frames};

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
