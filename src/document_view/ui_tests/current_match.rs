//! 検索の一致の塗り分け。
//!
//! - Vim の検索: 今いる一致を濃くする（打っている間は飛ぶ先、それ以外はカーソルのある一致。Neovim の
//!   `IncSearch`・`CurSearch` と同じ）。濃さは表の検索と同じ定数
//! - 検索・置換バー: 開いて語があれば、見えている行の一致を塗り、選んでいる一致を濃くする。開いている間は
//!   Vim の検索の塗りより優先し、閉じたら消す（Vim の検索の塗りに戻る）。大文字小文字・正規表現の切り替えに従う
#![expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::search::marks::MarkKind::{self, Current, Match};

use super::super::search_marks::{CURRENT_FOUND_ALPHA, FOUND_ALPHA};
use super::super::{DocumentView, ShowFind};
use super::{act, keys, open, selected, summary, text, without_vim};
use crate::test_support::render;

/// 描いてから、塗っている一致と種類を読む
fn marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(Range<usize>, MarkKind)> {
    render(cx);
    view.read_with(cx, |view, _| view.search_mark_kinds())
}

/// 範囲に種類を付ける
fn kinds<const N: usize>(
    ranges: [Range<usize>; N],
    kinds: [MarkKind; N],
) -> Vec<(Range<usize>, MarkKind)> {
    ranges.into_iter().zip(kinds).collect()
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, id, cx));
    cx.run_until_parked();
}

const TEXT: &str = "foo bar foo\nbaz foo\n";
const FOOS: [Range<usize>; 3] = [0..3, 8..11, 16..19];

// MARK: Vim の検索

/// Enter・`n` のあとはカーソルのある一致（途中でもよい）を濃くし、離れたらどれも同じ色。`:noh` で消す
#[gpui_kit::test]
fn the_match_under_the_cursor_is_darker(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), kinds(FOOS, [Match, Current, Match]));
    keys(cx, "n");
    assert_eq!(marks(&view, cx), kinds(FOOS, [Match, Match, Current]));
    keys(cx, "ll");
    assert_eq!(
        marks(&view, cx),
        kinds(FOOS, [Match, Match, Current]),
        "一致の途中: {}",
        summary(&view, cx)
    );
    keys(cx, "0");
    assert_eq!(marks(&view, cx), kinds(FOOS, [Match, Match, Match]));
    keys(cx, "vw");
    assert_eq!(
        marks(&view, cx),
        kinds(FOOS, [Match, Match, Current]),
        "Visual は選択の動く側の端"
    );
    keys(cx, "<esc>:noh<enter>");
    assert_eq!(marks(&view, cx), []);
}

/// 打っている間は飛ぶ先を濃くする（カーソルのある一致ではない）。取り消したら、カーソルのある一致に戻る
#[gpui_kit::test]
fn while_typing_the_match_to_jump_to_is_darker(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "/foo<enter>");
    keys(cx, "/fo");
    assert_eq!(
        marks(&view, cx),
        kinds([0..2, 8..10, 16..18], [Match, Match, Current])
    );
    keys(cx, "<esc>");
    assert_eq!(marks(&view, cx), kinds(FOOS, [Match, Current, Match]));
}

/// 今いる一致は `warning` を `CURRENT_FOUND_ALPHA`、ほかは `FOUND_ALPHA` で塗る（表の検索と同じ濃さ）
#[gpui_kit::test]
fn the_current_match_uses_the_same_alpha_as_the_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "/foo<enter>");
    render(cx);
    let (colors, warning) = view.read_with(cx, |view, cx| {
        (view.search_mark_colors(), cx.theme().warning)
    });
    let (found, current) = (
        warning.opacity(FOUND_ALPHA),
        warning.opacity(CURRENT_FOUND_ALPHA),
    );
    assert_eq!(colors, [found, current, found]);
}

// MARK: 検索・置換バー

/// バーを開いて語を打てば、一致をすべて塗って選んだ一致を濃くする。次へ進めば濃い一致も動く。閉じたら消す
#[gpui_kit::test]
fn the_find_bar_marks_its_matches_and_the_selected_one(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    assert_eq!(marks(&view, cx), []);
    act(cx, ShowFind);
    assert_eq!(marks(&view, cx), [], "語がない");
    keys(cx, "foo");
    assert_eq!(marks(&view, cx), kinds(FOOS, [Current, Match, Match]));
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 8..11);
    assert_eq!(marks(&view, cx), kinds(FOOS, [Match, Current, Match]));
    keys(cx, "<esc>");
    assert_eq!(marks(&view, cx), [], "閉じた");
    assert_eq!(text(&view, cx), TEXT);
}

/// 大文字小文字・正規表現の切り替えに従う
#[gpui_kit::test]
fn the_find_bar_marks_follow_the_toggles(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "Foo foo f.o\n", without_vim);
    act(cx, ShowFind);
    keys(cx, "f.o");
    assert_eq!(marks(&view, cx), kinds([8..11], [Current]), "文字どおり");
    click(cx, "regex");
    assert_eq!(
        marks(&view, cx),
        kinds([0..3, 4..7, 8..11], [Match, Match, Current]),
        "正規表現・大文字小文字を区別しない"
    );
    click(cx, "case");
    assert_eq!(
        marks(&view, cx),
        kinds([4..7, 8..11], [Match, Current]),
        "大文字小文字を区別する"
    );
}

/// 開いている間はバーの一致だけを塗り（Vim の検索の塗りより優先）、閉じたら Vim の検索の塗りに戻る
#[gpui_kit::test]
fn the_find_bar_marks_win_over_the_vim_search(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "/ba<enter>");
    assert_eq!(marks(&view, cx), kinds([4..6, 12..14], [Current, Match]));
    act(cx, ShowFind);
    assert_eq!(marks(&view, cx), [], "語がなければ何も塗らない");
    keys(cx, "foo");
    assert_eq!(marks(&view, cx), kinds(FOOS, [Match, Current, Match]));
    keys(cx, "<esc>");
    assert_eq!(
        marks(&view, cx),
        kinds([4..6, 12..14], [Match, Match]),
        "Vim の検索の塗りに戻る（カーソルはバーで選んだ所）: {}",
        summary(&view, cx)
    );
}

/// 一致がとても多い大きなファイルでも、塗るのは見えている行の前後 1 画面分だけ
#[gpui_kit::test]
fn the_find_bar_marks_only_lines_near_the_screen(cx: &mut TestAppContext) {
    let line = "a".repeat(40);
    let big = format!("{line}\n").repeat(5_000);
    let (view, cx) = open(cx, "big.txt", &big, without_vim);
    act(cx, ShowFind);
    keys(cx, "a");
    let marked = marks(&view, cx);
    let shown = view
        .read_with(cx, |view, cx| view.state.read(cx).visible_row_range())
        .expect("the editor has been laid out");
    let page = shown.len();
    assert!(marked.len() >= page * line.len(), "{}", marked.len());
    assert!(marked.len() <= 3 * page * line.len(), "{}", marked.len());
    // バーを開くと本文が少し狭くなるので、求めた行は今の見えている行より少し広いことがある
    let line_len = line.len() + 1;
    assert!(
        marked
            .iter()
            .all(|(range, _)| range.start / line_len < shown.end + 2 * page),
        "{shown:?}"
    );
}
