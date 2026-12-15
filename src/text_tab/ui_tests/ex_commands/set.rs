//! `:set`: 付帯情報に渡して、本文の画面の見せ方（折り返し・行番号・不可視文字・タブの幅）・表・色付けと、Vim の
//! 設定（`:set ts` の字下げの幅）を替える

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::app::status_notice::Severity;
use zz_core::config::AppConfig;
use zz_core::layout::gutter::LineNumbers;
use zz_core::layout::scroll::SoftWrap;
use zz_core::layout::view::Invisibles;

use super::super::super::TextTab;
use super::super::super::testing::{summary, text_pane_config};
use super::super::text;
use super::{info, notice, open, open_in};
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, render};

/// 本文の画面の今の見せ方
fn options(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> crate::text_pane::PaneOptions {
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        super::super::super::pane_options(&tab.document, &tab.config)
    })
}

/// 描き直したあとの、1 行目を描く画面の行の数（折り返していなければ 1）
fn first_line_rows(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| {
        let rows = tab.read(cx).pane().read(cx).shown_rows();
        rows.iter().filter(|row| row.line == 0).count()
    })
}

/// 描き直したあとのガターの幅（行番号を出すと広がる）
fn gutter_width(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).gutter_width())
        .unwrap_or_default()
}

/// 設定を読み直す（テキストのタブで開く既定の設定）
fn reload_settings(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| tab.set_config(text_pane_config(), window, cx));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn set_tabstop_changes_how_far_tab_indents_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "a\n");
    keys(cx, ":set ts=2<enter>");
    keys(cx, "i<tab><esc>");
    assert_eq!(text(&tab, cx), "  a\n");
    assert_eq!(options(&tab, cx).tab_width.get(), 2);
}

#[gpui_kit::test]
fn set_tabstop_also_changes_the_shift_width(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "a\n");
    keys(cx, ":set ts=2<enter>>>");
    assert_eq!(text(&tab, cx), "  a\n");
}

/// このタブで決めたタブの幅は、設定ファイルを読み直しても保つ（折り返しなどの切り替えと同じ）
#[gpui_kit::test]
fn set_tabstop_survives_a_settings_reload(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "a\nb\n");
    keys(cx, ":set ts=2<enter>");
    reload_settings(&tab, cx);
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&tab, cx), "  a\n  b\n");
}

#[gpui_kit::test]
fn set_nowrap_and_set_wrap_choose_wrapping(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc\n");
    keys(cx, ":set nowrap<enter>");
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::Off);
    keys(cx, ":set wrap<enter>");
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::On);
}

#[gpui_kit::test]
fn set_wrap_with_bang_or_inv_flips_wrapping(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc\n");
    keys(cx, ":set wrap!<enter>");
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::Off);
    keys(cx, ":set invwrap<enter>");
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::On);
}

#[gpui_kit::test]
fn set_nonu_and_set_number_choose_line_numbers(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc\n");
    let with_numbers = gutter_width(&tab, cx);
    keys(cx, ":set nonu<enter>");
    assert_eq!(options(&tab, cx).line_numbers, LineNumbers::Hidden);
    assert!(gutter_width(&tab, cx) < with_numbers);
    keys(cx, ":set number<enter>");
    assert_eq!(options(&tab, cx).line_numbers, LineNumbers::Shown);
    assert_eq!(gutter_width(&tab, cx), with_numbers);
}

#[gpui_kit::test]
fn set_list_and_set_nolist_choose_invisibles(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc\n");
    keys(cx, ":set nolist<enter>");
    assert_eq!(options(&tab, cx).invisibles, Invisibles::Hidden);
    keys(cx, ":set list<enter>");
    assert_eq!(options(&tab, cx).invisibles, Invisibles::Shown);
}

#[gpui_kit::test]
fn set_with_an_unknown_option_is_reported(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc\n");
    keys(cx, ":set nowrapx<enter>");
    let (shown, severity) = notice(&tab, cx).expect("a notice");
    assert_eq!(severity, Severity::Error, "{shown}");
    assert!(shown.contains("set nowrapx"), "{shown}");
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::On);
}

/// このタブで切り替えたものは、設定ファイルを読み直しても保つ
#[gpui_kit::test]
fn options_switched_in_the_tab_survive_a_settings_reload(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "abc\n");
    keys(cx, ":set nowrap<enter>:set nonu<enter>:set nolist<enter>");
    let hidden = gutter_width(&tab, cx);
    reload_settings(&tab, cx);
    let shown = options(&tab, cx);
    assert_eq!(shown.soft_wrap, SoftWrap::Off);
    assert_eq!(shown.line_numbers, LineNumbers::Hidden);
    assert_eq!(shown.invisibles, Invisibles::Hidden);
    assert_eq!(gutter_width(&tab, cx), hidden);
}

/// `:set table` で CSV を表で見せ、`:set notable` でテキストに戻す
#[gpui_kit::test]
fn set_table_and_set_notable_choose_the_table(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", "a,b,c\nd,e,f\n"));
    let (tab, cx) = open_in(cx, &host, "/w/a.csv", |config| config.csv.table = false);
    let shows_table = |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).shows_table());
    assert!(!shows_table(cx));
    keys(cx, ":set table<enter>");
    assert!(shows_table(cx), "{}", summary(&tab, cx));
    keys(cx, ":set notable<enter>");
    assert!(!shows_table(cx), "{}", summary(&tab, cx));
}

// MARK: 大きいテキストと `:set`

/// 大きいプレーンテキストを開いたときの知らせ
const LARGE_PLAIN_TEXT: &str =
    "Large text: soft wrap and invisibles are off. To turn on: :set wrap, :set list";

/// 同じ（色のある言語）
const LARGE_TEXT: &str = "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: :set wrap, :set list, :set syntax";

/// 長い行のあるテキストを開いたときの知らせ
const LONG_LINE: &str = "Long lines: soft wrap is off. To wrap: :set wrap";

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
    let mut text = "fn f() {\n    g();\n}\n".to_string();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("// a line of a comment\n");
    }
    text
}

/// ファイル `path`（中身 `text`）をテキストのタブで開く
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    config: impl FnOnce(&mut AppConfig),
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    open_in(cx, &host, path, config)
}

/// 本文の画面が 1 行目に付けている色の数（裏の解析を済ませてから数える）
fn colored(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).line_colors(0, cx).len())
}

/// 大きいファイルは、設定が折り返す（既定）でも折り返さずに開く。`:set wrap` で、その場で折り返す。
/// 小さいファイルは今までどおり折り返す
#[gpui_kit::test]
fn a_large_file_opens_without_wrapping_until_set_wrap(cx: &mut TestAppContext) {
    {
        let (small, cx) = open_file(cx, "/w/small.txt", &long_first_line(), |_| {});
        assert_eq!(options(&small, cx).soft_wrap, SoftWrap::On);
        assert!(first_line_rows(&small, cx) > 1);
    }
    let (tab, cx) = open_file(cx, "/w/large.txt", &large_text(), |config| {
        assert!(config.editor.soft_wrap);
    });
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::Off);
    assert_eq!(first_line_rows(&tab, cx), 1);
    assert_eq!(
        notice(&tab, cx),
        Some(info(LARGE_PLAIN_TEXT)),
        "切ったものと戻し方を知らせる"
    );
    keys(cx, ":set wrap<enter>");
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::On);
    assert!(first_line_rows(&tab, cx) > 1);
}

/// 普通の大きさのテキストは、知らせを出さずにその場で折り返す
#[gpui_kit::test]
fn an_ordinary_text_wraps_at_once_without_a_notice(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/small.txt", &long_first_line(), |config| {
        config.editor.soft_wrap = false;
    });
    assert_eq!(first_line_rows(&tab, cx), 1);
    keys(cx, ":set wrap<enter>");
    assert!(first_line_rows(&tab, cx) > 1);
    assert_eq!(notice(&tab, cx), None);
}

/// 大きいファイルは、言語の色を付けずに開く。`:set syntax` で色を付け、`:set nosyntax` でまた切る。普通の大きさの
/// ファイルは今までどおり色を付け、知らせない
#[gpui_kit::test]
fn a_large_file_opens_without_highlighting_until_set_syntax(cx: &mut TestAppContext) {
    {
        let (small, cx) = open_file(cx, "/w/small.rs", "fn f() {\n    g();\n}\n", |_| {});
        assert_ne!(colored(&small, cx), 0);
        assert_eq!(notice(&small, cx), None);
    }
    let (tab, cx) = open_file(cx, "/w/large.rs", &large_rust(), |_| {});
    assert_eq!(colored(&tab, cx), 0);
    assert_eq!(notice(&tab, cx), Some(info(LARGE_TEXT)));
    keys(cx, ":set syntax<enter>");
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
    keys(cx, ":set nosyntax<enter>");
    assert_eq!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// 正規表現のルールで色を付ける言語も、大きければ色を付けずに開き、`:set syntax` で付ける
#[gpui_kit::test]
fn a_large_file_of_a_rule_language_opens_without_rules(cx: &mut TestAppContext) {
    let mut text = String::new();
    while text.len() <= LARGE_TEXT_BYTES {
        text.push_str("# comment\nport = 1\n");
    }
    let (tab, cx) = open_file(cx, "/w/large.conf", &text, |_| {});
    assert_eq!(colored(&tab, cx), 0);
    keys(cx, ":set syntax<enter>");
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// 設定を読み直しても（言語の定義も読み直す）、大きさで切った色付けは戻らない。`:set syntax` で選んだものも保つ
#[gpui_kit::test]
fn reloading_the_settings_keeps_the_highlighting(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/large.rs", &large_rust(), |_| {});
    let reload = |cx: &mut VisualTestContext| {
        crate::languages::install(zz_core::syntax::Languages::builtin());
        reload_settings(&tab, cx);
    };
    reload(cx);
    assert_eq!(colored(&tab, cx), 0);
    keys(cx, ":set syntax<enter>");
    reload(cx);
    assert_ne!(colored(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// [`zz_core::layout::LONG_LINE_BYTES`] を超える 1 行目（語の並び）と短い 2 行目。全体は [`LARGE_TEXT_BYTES`] より
/// ずっと小さい
fn long_line() -> String {
    let line = "word ".repeat(zz_core::layout::LONG_LINE_BYTES / 5 + 1);
    format!("{line}\nend\n")
}

/// 長い行のあるファイルは、1 MiB 未満でも、設定が折り返す（既定）でも折り返さずに開き、そう知らせる。不可視文字は
/// 切らない。`:set wrap` で、その場で折り返す
#[gpui_kit::test]
fn a_file_with_a_long_line_opens_without_wrapping_until_set_wrap(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "/w/a.txt", &long_line(), |config| {
        assert!(config.editor.soft_wrap);
    });
    assert_eq!(options(&tab, cx).soft_wrap, SoftWrap::Off);
    assert_eq!(first_line_rows(&tab, cx), 1);
    assert_eq!(notice(&tab, cx), Some(info(LONG_LINE)));
    assert_eq!(options(&tab, cx).invisibles, Invisibles::Shown);
    keys(cx, ":set wrap<enter>");
    assert!(first_line_rows(&tab, cx) > 1, "その場で折り返す");
    assert_eq!(notice(&tab, cx), None);
}
