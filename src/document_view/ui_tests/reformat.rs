//! JSON の整形（Format JSON）と詰め（Compact JSON）: パレットから呼ぶと、テキストの全体を置き直し、元に戻す
//! 1 回で戻る。読み取り専用のタブとプレビューでは変えない。置き直しても同じなら、変えずに知らせる。
//! カーソルは置き直す前と同じ字の上に置き、そこが見えるようにスクロールする。
//!
//! 置き直しの形（字下げ・コメント・JSON Lines・壊れた入力）は `zz_core::transform::json` のテストで確かめている。
//! ここでは画面とのつなぎ込みを確かめる。
//!
//! 大きいテキストでの時間は `measure_*` で測る（落とさない。release で 1 つずつ動かす）:
//!
//! ```sh
//! cargo test --release -p zz -- --ignored --nocapture --exact \
//!     document_view::ui_tests::reformat::measure_format_json_10_mb
//! ```

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::TabWidth;
use zz_core::transform::json::{JsonLayout, reformat, same_char};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{act, keys, message, mode, open, open_in, press, text, text_cursor, without_vim};
use crate::actions::{CompactJson, FormatJson, TogglePreview, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::palette_entries::{PaletteGroupScope, Run, entries};
use crate::test_support::{render, settle_frames};

/// 1 行の JSON
const ONE_LINE: &str = "{\"a\":[1,2],\"b\":{\"c\":\"x y\"}}\n";

/// [`ONE_LINE`] を整形したもの（既定のタブの幅 4）
const FORMATTED: &str = "\
{
    \"a\": [
        1,
        2
    ],
    \"b\": {
        \"c\": \"x y\"
    }
}
";

/// [`ONE_LINE`] を詰めたもの（同じ）
const COMPACTED: &str = ONE_LINE;

/// コマンドパレットの項目を選ぶ（パレットは、選んでいるタブにフォーカスを戻してからアクションを送る）
fn run_palette(cx: &mut VisualTestContext, english: &str) {
    let action = entries(PaletteGroupScope::Document { others: &[] })
        .into_iter()
        .filter(|entry| entry.name == english)
        .find_map(|entry| match entry.run {
            Run::Action(action) => Some(action),
            _ => None,
        })
        .expect("the palette has the action");
    cx.update(|window, cx| window.dispatch_action(action, cx));
    cx.run_until_parked();
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

/// Vim の外でカーソルを置く（マウスで置いたのと同じく、エディタコンポーネントの選択を変える）
fn place_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext, offset: usize) {
    cx.update(|_, cx| view.update(cx, |view, cx| view.select(offset..offset, cx)));
    cx.run_until_parked();
}

/// カーソルの上の字（終わりなら `None`）
fn char_at_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<char> {
    let at = text_cursor(view, cx);
    text(view, cx)[at..].chars().next()
}

// MARK: 置き直して元に戻す

/// パレットの「Format JSON」で 1 行を行に分け、`u` で元の 1 行に戻る。保存していない変更になり、戻すと消える
#[gpui_kit::test]
fn format_json_from_the_palette_breaks_one_line_into_lines_and_u_brings_it_back(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.json", ONE_LINE, |_| {});
    run_palette(cx, "edit: format json");
    assert_eq!(text(&view, cx), FORMATTED);
    assert!(unsaved(&view, cx));
    keys(cx, "u");
    assert_eq!(text(&view, cx), ONE_LINE);
    assert!(!unsaved(&view, cx));
    press(cx, "ctrl-r");
    assert_eq!(text(&view, cx), FORMATTED);
}

/// パレットの「Compact JSON」で行を 1 行に詰め、`u` で戻る
#[gpui_kit::test]
fn compact_json_from_the_palette_joins_the_lines_and_u_brings_them_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", FORMATTED, |_| {});
    run_palette(cx, "edit: compact json");
    assert_eq!(text(&view, cx), COMPACTED);
    assert!(unsaved(&view, cx));
    keys(cx, "u");
    assert_eq!(text(&view, cx), FORMATTED);
    assert!(!unsaved(&view, cx));
}

/// 置き直しても同じなら、テキストに触れずに知らせる（変更にならず、元に戻す段も増えない）
#[gpui_kit::test]
fn text_already_in_shape_is_left_alone_with_a_notice(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", FORMATTED, without_vim);
    act(cx, FormatJson);
    assert_eq!(message(&view, cx), ("Already formatted".to_string(), false));
    assert_eq!(text(&view, cx), FORMATTED);
    assert!(!unsaved(&view, cx));
    let (view, cx) = open(cx, "a.json", ONE_LINE, |_| {});
    act(cx, CompactJson);
    assert_eq!(message(&view, cx), ("Already compact".to_string(), false));
    keys(cx, "u");
    assert_eq!(text(&view, cx), ONE_LINE);
    assert!(!unsaved(&view, cx));
}

/// Insert モードで打った分と、整形は別の段（打つのは続けられ、`u` 1 回で整形だけを戻す）
#[gpui_kit::test]
fn typing_in_insert_mode_and_formatting_are_separate_undo_steps(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", "[1,2]\n", |_| {});
    keys(cx, "li0,");
    act(cx, FormatJson);
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(text(&view, cx), "[\n    0,\n    1,\n    2\n]\n");
    keys(cx, "<esc>u");
    assert_eq!(text(&view, cx), "[0,1,2]\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "[1,2]\n");
}

/// 字下げはこのタブのタブの幅（`:set ts` で変えていれば、その幅）
#[gpui_kit::test]
fn indent_follows_the_tab_width_of_the_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", "[1]\n", |_| {});
    keys(cx, ":set ts=2<enter>");
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), "[\n  1\n]\n");
}

/// タブの言語は見ない（JSON と分かっていないタブでも、頼まれたら置き直す）
#[gpui_kit::test]
fn tabs_of_any_language_are_reformatted(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "[1,2]\n", |_| {});
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), "[\n    1,\n    2\n]\n");
}

// MARK: 止める

/// 読み取り専用のタブでは変えず、止めたと知らせる
#[gpui_kit::test]
fn read_only_tab_is_not_reformatted(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", ONE_LINE, |_| {});
    act(cx, ToggleReadOnly);
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), ONE_LINE);
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    let (view, cx) = open(cx, "a.json", FORMATTED, without_vim);
    act(cx, ToggleReadOnly);
    act(cx, CompactJson);
    assert_eq!(text(&view, cx), FORMATTED);
    assert!(!unsaved(&view, cx));
}

/// Markdown のプレビューの間も変えない（ほかの編集と同じ）。プレビューの中を検索バーで探している間も同じ
#[gpui_kit::test]
fn preview_does_not_reformat(cx: &mut TestAppContext) {
    let blocked = ("The preview does not change the text".to_string(), true);
    let (view, cx) = open(cx, "a.md", "[1,2]\n", |_| {});
    act(cx, TogglePreview);
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), "[1,2]\n");
    assert_eq!(message(&view, cx), blocked);
    keys(cx, "/2");
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    act(cx, CompactJson);
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), "[1,2]\n");
    assert_eq!(message(&view, cx), blocked);
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
}

// MARK: カーソルと表示

/// カーソルは置き直す前と同じ字の上（Normal モードのまま）
#[gpui_kit::test]
fn cursor_stays_on_the_same_character(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", ONE_LINE, |_| {});
    keys(cx, "f2");
    let before = text_cursor(&view, cx);
    act(cx, FormatJson);
    assert_eq!(char_at_cursor(&view, cx), Some('2'));
    assert_ne!(text_cursor(&view, cx), before);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    act(cx, CompactJson);
    assert_eq!(text_cursor(&view, cx), before);
    // 動いたあとの所から Vim のキーが続く
    keys(cx, "x");
    assert_eq!(text(&view, cx), "{\"a\":[1,],\"b\":{\"c\":\"x y\"}}\n");
}

/// 終わりの空の行にあったカーソルは、置き直して空の行がなくなれば最後の行へ（Vim は終わりの改行の後ろを行に
/// 数えないので、そこには置かない）
#[gpui_kit::test]
fn cursor_on_a_last_empty_line_goes_to_the_last_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", "[1,2]\n\n", |_| {});
    keys(cx, "G");
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), "[\n    1,\n    2\n]\n");
    assert_eq!(char_at_cursor(&view, cx), Some(']'));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "[\n    1,\n    2\n\n");
}

/// Vim を使わないときも同じ字の上。終わりにあったカーソルは終わりへ
#[gpui_kit::test]
fn cursor_stays_on_the_same_character_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", ONE_LINE, without_vim);
    let on_c = ONE_LINE.find("\"c\"").expect("the key c is in the text");
    place_cursor(&view, cx, on_c);
    act(cx, FormatJson);
    assert_eq!(text_cursor(&view, cx), FORMATTED.find("\"c\"").unwrap());
    place_cursor(&view, cx, FORMATTED.len());
    act(cx, CompactJson);
    assert_eq!(text_cursor(&view, cx), COMPACTED.len());
}

/// 選択があっても全体を置き直し、Visual モードは抜ける。カーソルは選択の動く側の端にあった字の上
#[gpui_kit::test]
fn visual_mode_ends_and_the_whole_text_is_reformatted(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.json", ONE_LINE, |_| {});
    keys(cx, "f1vf2");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    act(cx, FormatJson);
    assert_eq!(text(&view, cx), FORMATTED);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(char_at_cursor(&view, cx), Some('2'));
    let selection = view.read_with(cx, |view, cx| view.editor.read(cx).selected_range());
    assert!(selection.is_empty(), "{selection:?}");
}

/// 1 行の終わりにあったカーソルは、整形したあとの最後の行の字の上で、そこが見えている（下へスクロールする）
#[gpui_kit::test]
fn cursor_far_down_after_formatting_is_scrolled_into_view(cx: &mut TestAppContext) {
    let numbers: Vec<String> = (0..300).map(|n| n.to_string()).collect();
    let one_line = format!("[{}]\n", numbers.join(","));
    let (view, cx) = open(cx, "a.json", &one_line, |_| {});
    keys(cx, "$");
    act(cx, FormatJson);
    assert_eq!(char_at_cursor(&view, cx), Some(']'));
    let line = text(&view, cx)[..text_cursor(&view, cx)]
        .matches('\n')
        .count();
    assert_eq!(line, 301);
    render(cx);
    let shown = view
        .read_with(cx, |view, cx| view.editor.read(cx).visible_row_range())
        .expect("the editor has been laid out");
    assert!(shown.contains(&line), "{shown:?} {line}");
}

/// 折り返さずに長い 1 行の終わりへ横にスクロールしていても、整形したあとのカーソルは横にも見えている
#[gpui_kit::test]
fn cursor_after_a_long_line_is_scrolled_into_view_sideways(cx: &mut TestAppContext) {
    let numbers: Vec<String> = (0..300).map(|n| n.to_string()).collect();
    let one_line = format!("[{}]\n", numbers.join(","));
    let (view, cx) = open(cx, "a.json", &one_line, |config| {
        config.editor.soft_wrap = false;
    });
    keys(cx, "$");
    render(cx);
    act(cx, FormatJson);
    render(cx);
    let (cursor, text_bounds) = cx.update(|window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).editor.read(cx);
        let at = state.cursor();
        (
            state
                .range_to_bounds(&(at..at))
                .expect("the cursor is laid out"),
            state.text_bounds().expect("the editor is laid out"),
        )
    });
    assert!(
        text_bounds.left() <= cursor.left() && cursor.left() < text_bounds.right(),
        "{cursor:?} {text_bounds:?}"
    );
}

// MARK: 大きいテキストの計測（落とさない。release で 1 つずつ）

/// 改行のない `size` バイトほどの JSON の配列（ミニファイされたもの）
fn one_line_json(size: usize) -> String {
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

/// 操作 1 回（送ってから描き終えるまで）の時間を出す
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

/// 画面を通さない純粋な部分（Core の置き直しと、カーソルを移す数え）の時間
fn measure_pure_parts(one_line: &str) {
    let pretty = JsonLayout::Pretty(TabWidth::DEFAULT);
    let started = Instant::now();
    let formatted = reformat(one_line, pretty);
    let format = started.elapsed();
    let started = Instant::now();
    let compacted = reformat(&formatted, JsonLayout::Compact);
    let compact = started.elapsed();
    let started = Instant::now();
    let moved = same_char(one_line, one_line.len() / 2, &formatted);
    let moved_in = started.elapsed();
    assert_eq!(compacted, one_line);
    assert!(moved < formatted.len());
    for (label, elapsed) in [
        ("pure: reformat to pretty", format),
        ("pure: reformat to compact", compact),
        ("pure: same_char from the middle", moved_in),
    ] {
        eprintln!("{label:<58} {:>10.2} ms", elapsed.as_secs_f64() * 1000.);
    }
    eprintln!(
        "{:<58} {:>10} KiB",
        "formatted size",
        formatted.len() / 1024
    );
}

/// `size` バイトの 1 行の JSON を開いて、整形・元に戻す・やり直す・詰めるを 1 回ずつ測る
fn measure_reformat(cx: &mut TestAppContext, size: usize) {
    let one_line = one_line_json(size);
    measure_pure_parts(&one_line);
    let path = "/nonexistent/zz/large.json";
    let host = Arc::new(MemoryHost::default().with_file(path, &one_line));
    cx.update(|cx| cx.set_reduce_motion(true));
    let started = Instant::now();
    let (view, cx) = open_in(cx, &host, path, |_| {});
    eprintln!(
        "{:<58} {:>10.2} ms",
        "open",
        started.elapsed().as_secs_f64() * 1000.
    );
    keys(cx, "50%");
    timed(cx, "Format JSON (cursor in the middle)", |cx| {
        act(cx, FormatJson);
    });
    timed(cx, "move after formatting: j", |cx| keys(cx, "j"));
    timed(cx, "u (after Format JSON)", |cx| keys(cx, "u"));
    timed(cx, "ctrl-r (formats again)", |cx| press(cx, "ctrl-r"));
    timed(cx, "Format JSON again (already formatted)", |cx| {
        act(cx, FormatJson);
    });
    timed(cx, "Compact JSON (back to one line)", |cx| {
        act(cx, CompactJson);
    });
    timed(cx, "u (after Compact JSON)", |cx| keys(cx, "u"));
    drop(view);
    eprintln!("{}", crate::instrument::report());
}

#[gpui_kit::test]
#[ignore = "計測（release で 1 つずつ動かす）"]
fn measure_format_json_10_mb(cx: &mut TestAppContext) {
    measure_reformat(cx, 10 * 1024 * 1024);
}

#[gpui_kit::test]
#[ignore = "計測（release で 1 つずつ動かす）"]
fn measure_format_json_100_mb(cx: &mut TestAppContext) {
    measure_reformat(cx, 100 * 1024 * 1024);
}
