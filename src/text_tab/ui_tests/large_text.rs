//! 開いたときのテキストが大きい（[`LARGE_TEXT_BYTES`] を超える）か長い行のあるタブは、折り返さず（大きければ色も
//! 付けず）に開き、そう知らせる。読み直す（`:e!`・タブに戻ったらほかで書き換えられていた）たびに、読んだテキストで
//! 決め直す。
//!
//! 決めるのは Core（`Document`。上限ちょうどの境目と、設定・このタブの切り替えとの優先は Core のテスト）。ここでは、
//! 読み直す道がそれを通り、本文の画面の折り返しと色付けが本当に替わることを確かめる。開いたときの決まりと
//! `:set wrap`・`:set syntax` で戻すことは `ex_commands/set.rs`。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::app::status_notice::Severity;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::open_path;
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, render};

/// 大きいテキストを開いたときの知らせ（英語の文。Vim を使うとき。色のある言語）
const LARGE_TEXT: &str = "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: :set wrap, :set list, :set syntax";

/// 長い行のあるテキストを開いたときの知らせ（英語の文。Vim を使うとき）
const LONG_LINE: &str = "Long lines: soft wrap is off. To wrap: :set wrap";

/// `:e!` で読み直したときの知らせ
const REOPENED: &str = "Reopened with UTF-8";

/// 長い 1 行目（折り返せば何段にもなる）と短い 2 行目
fn long_first_line() -> String {
    format!("{}\nend\n", "word ".repeat(400))
}

/// 長い 1 行目で始まり、全体で [`LARGE_TEXT_BYTES`] を超えるテキスト
fn large_text() -> String {
    let mut text = long_first_line();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("line of text\n");
    }
    text
}

/// 1 行目から 3 行目が Rust の関数で、全体で [`LARGE_TEXT_BYTES`] を超えるテキスト
fn large_rust() -> String {
    let mut text = SMALL_RUST.to_string();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("// a line of a comment\n");
    }
    text
}

/// [`large_rust`] の頭だけ（普通の大きさ）
const SMALL_RUST: &str = "fn f() {\n    g();\n}\n";

/// [`zz_core::layout::LONG_LINE_BYTES`] を超える 1 行目（語の並び）と短い 2 行目。全体は [`LARGE_TEXT_BYTES`] より
/// ずっと小さい
fn long_line() -> String {
    let line = "word ".repeat(zz_core::layout::LONG_LINE_BYTES / 5 + 1);
    format!("{line}\nend\n")
}

/// 中身 `text` の `path` だけがある外界で、`path` をテキストのタブで開く
fn open_with_host<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (host, tab, cx)
}

/// タブに戻った（ほかで書き換えられたかを確かめる）
fn return_to(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.returned(window, cx)));
    cx.run_until_parked();
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

/// ステータスバーの知らせ（[`Severity::Info`] のものだけ）
fn info(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    tab.read_with(cx, |tab, _| {
        tab.message_text()
            .filter(|(_, severity)| *severity == Severity::Info)
            .map(|(text, _)| text)
    })
}

/// 付帯情報が折り返すとしているか
fn soft_wraps(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    tab.read_with(cx, |tab, _| tab.document.soft_wraps(&tab.config))
}

/// 描き直したあとの、1 行目を描く画面の行の数（折り返していなければ 1）
fn first_line_rows(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| {
        let rows = tab.read(cx).pane().read(cx).shown_rows();
        rows.iter().filter(|row| row.line == 0).count()
    })
}

/// 本文の画面が 1 行目に付けている色の数（裏の解析を済ませてから数える）
fn colored(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).line_colors(0, cx).len())
}

/// 読み直す（`:e!`）たびに、読んだテキストの大きさで決め直す。大きくなったら折り返しを切り、小さくなったら戻す
#[gpui_kit::test]
fn reading_the_file_again_decides_again(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", &long_first_line());
    assert!(first_line_rows(&tab, cx) > 1);

    let large = large_text();
    host.write_file("/w/a.txt", &large);
    keys(cx, ":e!<enter>");
    assert_eq!(text(&tab, cx).len(), large.len());
    assert!(!soft_wraps(&tab, cx));
    assert_eq!(first_line_rows(&tab, cx), 1);

    host.write_file("/w/a.txt", &long_first_line());
    keys(cx, ":e!<enter>");
    assert!(soft_wraps(&tab, cx));
    assert!(first_line_rows(&tab, cx) > 1);
}

/// タブに戻ったときに、ほかで大きく書き換えられていたので読み直したときも、読んだテキストの大きさで決め直す。
/// また小さくなれば戻す
#[gpui_kit::test]
fn reading_again_on_return_decides_again(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", &long_first_line());
    assert!(first_line_rows(&tab, cx) > 1);

    let large = large_text();
    host.write_file("/w/a.txt", &large);
    return_to(&tab, cx);
    assert_eq!(text(&tab, cx).len(), large.len());
    assert!(!soft_wraps(&tab, cx));
    assert_eq!(first_line_rows(&tab, cx), 1);

    host.write_file("/w/a.txt", &long_first_line());
    return_to(&tab, cx);
    assert!(soft_wraps(&tab, cx));
    assert!(first_line_rows(&tab, cx) > 1);
}

/// 読み直す（`:e!`・タブに戻ったらほかで書き換えられていた）たびに、読んだテキストの大きさで色付けを決め直す。
/// タブに戻って読み直し、大きくなったら知らせる（`:e!` は、頼まれたとおり開き直したという知らせを残す）
#[gpui_kit::test]
fn reading_the_file_again_decides_the_highlighting_again(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.rs", SMALL_RUST);
    assert_ne!(colored(&tab, cx), 0);

    host.write_file("/w/a.rs", &large_rust());
    keys(cx, ":e!<enter>");
    assert_eq!(colored(&tab, cx), 0);
    assert_eq!(info(&tab, cx).as_deref(), Some(REOPENED));

    host.write_file("/w/a.rs", SMALL_RUST);
    keys(cx, ":e!<enter>");
    assert_ne!(colored(&tab, cx), 0);

    host.write_file("/w/a.rs", &large_rust());
    return_to(&tab, cx);
    assert_eq!(colored(&tab, cx), 0);
    assert_eq!(
        info(&tab, cx).as_deref(),
        Some(LARGE_TEXT),
        "重くなったので知らせる"
    );
}

/// 読み直して（`:e!`・タブに戻ったらほかで書き換えられていた）長い行ができたら、折り返しを切る。タブに戻って
/// 読み直したときは知らせる。長い行がなくなれば戻す
#[gpui_kit::test]
fn reading_a_long_line_again_turns_off_wrapping(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", &long_first_line());
    assert!(first_line_rows(&tab, cx) > 1);

    host.write_file("/w/a.txt", &long_line());
    keys(cx, ":e!<enter>");
    assert!(!soft_wraps(&tab, cx));
    assert_eq!(first_line_rows(&tab, cx), 1);

    host.write_file("/w/a.txt", &long_first_line());
    keys(cx, ":e!<enter>");
    assert!(first_line_rows(&tab, cx) > 1);

    host.write_file("/w/a.txt", &long_line());
    return_to(&tab, cx);
    assert_eq!(first_line_rows(&tab, cx), 1);
    assert_eq!(info(&tab, cx).as_deref(), Some(LONG_LINE));
}
