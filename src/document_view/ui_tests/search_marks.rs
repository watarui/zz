//! Vim の検索の強調表示（'hlsearch'）: 見えている行の一致を範囲の装飾で塗り、`:noh` で消し、
//! スクロール・テキストの変更・検索の状態についていく。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{keys, open, text};
use crate::test_support::render;

const NONE: [Range<usize>; 0] = [];

/// 描いてから、塗っている範囲を読む
fn marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    render(cx);
    view.read_with(cx, DocumentView::search_mark_ranges)
}

/// エディタコンポーネントが最後に配置した、少しでも見えている行（0 始まり。終わりを含まない）
fn visible(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Range<usize> {
    view.read_with(cx, |view, cx| view.state.read(cx).visible_row_range())
        .expect("the editor has been laid out")
}

#[gpui_kit::test]
fn searching_marks_the_matches_and_nohlsearch_clears_them(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\nbaz Foo\n", |_| {});
    assert_eq!(marks(&view, cx), NONE, "まだ探していない");
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), [0..3, 8..11, 16..19]);
    keys(cx, ":nohl<enter>");
    assert_eq!(marks(&view, cx), NONE);
    // 探し直したらまた出す
    keys(cx, "n");
    assert_eq!(marks(&view, cx), [0..3, 8..11, 16..19]);
    // 大文字があれば区別する（smartcase）
    keys(cx, "/Foo<enter>");
    assert_eq!(marks(&view, cx), [16..19]);
}

/// 打っている間は入力中のパターン。取り消したら元に戻す
#[gpui_kit::test]
fn typing_a_search_marks_the_typed_pattern(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\nbaz\n", |_| {});
    keys(cx, "/foo<enter>");
    keys(cx, "/");
    assert_eq!(
        marks(&view, cx),
        [0..3, 8..11],
        "開いただけなら直前の検索のまま"
    );
    keys(cx, "ba");
    assert_eq!(marks(&view, cx), [4..6, 12..14]);
    keys(cx, "<esc>");
    assert_eq!(marks(&view, cx), [0..3, 8..11]);
}

#[gpui_kit::test]
fn marks_follow_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo foo\n", |_| {});
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), [0..3, 4..7]);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "foo oo\n");
    assert_eq!(marks(&view, cx), [0..3]);
    keys(cx, "u");
    assert_eq!(marks(&view, cx), [0..3, 4..7]);
}

/// 空の所にも一致するパターン（`^` `a*`）で落ちず、空の一致は塗らない
#[gpui_kit::test]
fn patterns_matching_the_empty_string_do_not_break(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "baa\nab\n", |_| {});
    keys(cx, "/^<enter>");
    assert_eq!(marks(&view, cx), NONE);
    keys(cx, "/a*<enter>");
    assert_eq!(marks(&view, cx), [1..3, 4..5]);
    keys(cx, "/(<enter>");
    assert_eq!(marks(&view, cx), NONE, "読めないパターン");
}

/// 一致がとても多い大きなファイルでも、塗るのは見えている行の前後 1 画面分だけ。スクロールするとついていく
#[gpui_kit::test]
fn only_lines_near_the_screen_are_marked(cx: &mut TestAppContext) {
    let line = "a".repeat(40);
    let big = format!("{line}\n").repeat(5_000);
    let (view, cx) = open(cx, "big.txt", &big, |_| {});
    keys(cx, "/a<enter>");
    let first = marks(&view, cx);
    let shown = visible(&view, cx);
    let page = shown.len();
    let line_len = line.len() + 1;
    let lines: Vec<usize> = first.iter().map(|range| range.start / line_len).collect();
    assert!(lines.iter().all(|&at| at < shown.end + page), "{shown:?}");
    // 見えている行は全部塗り、前後 1 画面分より先は塗らない
    assert!(first.len() >= page * line.len(), "{}", first.len());
    assert!(first.len() <= 3 * page * line.len(), "{}", first.len());

    keys(cx, "G");
    let last = marks(&view, cx);
    let shown = visible(&view, cx);
    assert!(shown.contains(&4_999), "{shown:?}");
    let lines: Vec<usize> = last.iter().map(|range| range.start / line_len).collect();
    assert!(lines.contains(&4_999), "最後の行も塗る");
    assert!(
        lines.iter().all(|&at| at + page >= shown.start),
        "{shown:?}"
    );
}

#[gpui_kit::test]
fn turning_vim_off_clears_the_marks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo\n", |_| {});
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), [0..3]);
    let mut config = AppConfig::default();
    config.vim.enabled = false;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    assert_eq!(marks(&view, cx), NONE);
}

/// 1 行がとても長いテキスト（改行のない JSON など）では、行の中の一致をすべては塗らず、見えている所の近くの
/// 一致だけを塗る。行の途中へ飛んだら、そこの一致を塗る（行の先頭から上限の数までしか塗らない、にはしない）
#[gpui_kit::test]
fn a_very_long_line_marks_only_the_matches_near_the_visible_bytes(cx: &mut TestAppContext) {
    const UNIT: usize = 8;
    const COUNT: usize = 40_000;
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), |_| {});
    let matched = |index: usize| index * UNIT..index * UNIT + 3;
    // 塗っている一致は、行の中の一致の、続いた一部
    let in_a_row = |painted: &[Range<usize>]| {
        let first = painted.first().map_or(0, |range| range.start / UNIT);
        painted
            .iter()
            .enumerate()
            .all(|(index, range)| *range == matched(first + index))
    };

    keys(cx, "/fox<enter>");
    let start = marks(&view, cx);
    assert!(start.contains(&matched(0)) && start.contains(&matched(1)));
    assert!(start.len() < COUNT / 8, "{}", start.len());
    assert!(in_a_row(&start));

    // 行の途中（先頭から数えて上限の数を超えた、一致 10,001 個目）へ
    keys(cx, "80001|");
    let middle = marks(&view, cx);
    assert!(middle.contains(&matched(10_000)), "カーソルのある一致");
    assert!(!middle.contains(&matched(0)), "見えていない先頭は塗らない");
    assert!(middle.len() < COUNT / 8, "{}", middle.len());
    assert!(in_a_row(&middle));

    keys(cx, "$");
    let end = marks(&view, cx);
    assert!(end.contains(&matched(COUNT - 1)), "行の最後の一致");
    assert!(in_a_row(&end));

    keys(cx, "0");
    assert_eq!(marks(&view, cx), start, "先頭に戻れば、また先頭の近く");
}
