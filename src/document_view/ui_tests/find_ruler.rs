//! ルーラー（スクロールバーの溝）の検索バーの一致のマーク: 数えた一致を出す・数え直したら合わせる・バーを閉じたら
//! 放す・Vim の検索とプレビューの一致は出さない・色は本文の一致の塗りと同じ。

use std::ops::Range;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::FindEvent;

use super::super::DocumentView;
use super::super::match_marks::FOUND_ALPHA;
use super::{act, keys, open, text, without_vim};
use crate::actions::{OpenFind, TogglePreview};

/// ルーラーに出している一致のマークの範囲（出していなければ `None`。上流が編集に追従させた今の範囲）
fn ruler(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<Vec<Range<usize>>> {
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        view.find.ruler().map(|ruler| ruler.get_ranges(cx))
    })
}

/// 検索バーが数えた一致
fn matches(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    view.read_with(cx, |view, _| view.find.machine().matches().to_vec())
}

/// 検索バーを開いて、検索語を打つ
fn find(cx: &mut VisualTestContext, pattern: &str) {
    act(cx, OpenFind);
    keys(cx, pattern);
}

#[gpui_kit::test]
fn the_ruler_shows_the_matches_the_bar_counted(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nab ab\n", without_vim);
    assert_eq!(ruler(&view, cx), None);
    find(cx, "ab");
    assert_eq!(matches(&view, cx), vec![0..2, 6..8, 9..11]);
    assert_eq!(ruler(&view, cx), Some(matches(&view, cx)));
}

/// 検索語を打ち直せば、数え直した一致に合わせる（見つからなければ空にする）
#[gpui_kit::test]
fn the_ruler_follows_the_pattern_as_it_is_typed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ac ab\n", without_vim);
    find(cx, "a");
    assert_eq!(ruler(&view, cx), Some(vec![0..1, 3..4, 6..7]));
    keys(cx, "b");
    assert_eq!(ruler(&view, cx), Some(vec![0..2, 6..8]));
    keys(cx, "z");
    assert_eq!(ruler(&view, cx), Some(Vec::new()));
}

/// 開いたまま本文を書き換えれば、数え直した一致に合わせる
#[gpui_kit::test]
fn the_ruler_follows_a_recount_after_the_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab\n", without_vim);
    find(cx, "ab");
    assert_eq!(ruler(&view, cx), Some(vec![0..2, 3..5]));
    // バーを開いたまま、本文の行の頭を押して打つ
    let line_start = cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(0..0))
            .expect("the line is laid out")
            .center()
    });
    cx.simulate_click(line_start, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    keys(cx, "ab ");
    assert_eq!(text(&view, cx), "ab ab ab\n");
    assert_eq!(matches(&view, cx), vec![0..2, 3..5, 6..8]);
    assert_eq!(ruler(&view, cx), Some(matches(&view, cx)));
}

/// バーを閉じたら、ルーラーの一致のマークも消す（上流にも残らない）
#[gpui_kit::test]
fn closing_the_bar_removes_the_matches_from_the_ruler(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab\n", |_| {});
    find(cx, "ab");
    let shown = view
        .read_with(cx, |view, _| view.find.ruler())
        .expect("the matches are on the ruler");
    keys(cx, "<esc>");
    assert_eq!(ruler(&view, cx), None);
    assert_eq!(
        view.read_with(cx, |_, cx| shown.get_ranges(cx)),
        Vec::<Range<usize>>::new()
    );
}

/// Vim の検索（`/`・`*`）の一致は、ルーラーに出さない
#[gpui_kit::test]
fn a_vim_search_puts_nothing_on_the_ruler(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab\n", |_| {});
    keys(cx, "/ab<enter>");
    assert_eq!(ruler(&view, cx), None);
    keys(cx, "*");
    assert_eq!(ruler(&view, cx), None);
}

/// マークの色は、本文の一致の塗り（テーマの `warning` を薄めた色）と同じ
#[gpui_kit::test]
fn the_ruler_marks_have_the_color_of_the_match_fill(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab\n", without_vim);
    find(cx, "ab");
    let (color, fill) = view.read_with(cx, |view, cx| {
        (
            view.find.ruler_color(),
            cx.theme().warning.opacity(FOUND_ALPHA),
        )
    });
    assert_eq!(color, Some(fill));
}

/// プレビューで探した一致（描いた文字の位置）は、テキストのルーラーに出さない。プレビューでバーを閉じたら、
/// テキストのルーラーのマークも消す
#[gpui_kit::test]
fn the_preview_matches_stay_off_the_ruler(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "# Title\n\nSome *text* text.\n", |_| {});
    find(cx, "text");
    let in_text = matches(&view, cx);
    assert_eq!(ruler(&view, cx), Some(in_text.clone()));
    act(cx, TogglePreview);
    cx.run_until_parked();
    assert_ne!(matches(&view, cx), in_text);
    assert_eq!(ruler(&view, cx), Some(in_text));
    view.update_in(cx, |view, window, cx| {
        view.send_find(FindEvent::Hide, window, cx);
    });
    assert_eq!(ruler(&view, cx), None);
}
