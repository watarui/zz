//! 次の同じ語を選ぶ（Cmd-D。Linux は Ctrl-D）: 1 回目はカーソルの語を選び、2 回目からは同じ文字列の選択を足していき、
//! 打つとまとめて書き換える。
//!
//! 語の範囲と次の出現の探し方（回り込み・選んである範囲を飛ばす）は Core のテスト（`pattern/occurrence.rs`）、
//! 複数のカーソルでの打鍵（Tab・Backspace・Enter・`jk`）は Core の画面のないエディタのテストが確かめる。Insert
//! モードで使えることと Normal モードで止めることは `ui_tests.rs`。ここでは、テキストのタブが今の選択から何を
//! 探して足すか（Vim を切ってショートカットで）を確かめる。

use std::ops::Range;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::TextTab;
use super::super::testing::summary;
use super::{message, open_plain, text};
use crate::test_support::{keys, press, primary};

/// 次の同じ語を選ぶ（ショートカット）
fn select_next(cx: &mut VisualTestContext) {
    press(cx, &primary("d"));
}

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Range<usize> {
    tab.read_with(cx, |tab, _| tab.selected())
}

/// 選択の一覧（主の選択が先頭）
fn selections(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    tab.read_with(cx, |tab, _| {
        let selections = tab.editor.buffer().selections();
        let primary = selections.primary().range();
        let others = selections
            .as_slice()
            .iter()
            .map(|selection| selection.range())
            .filter(|range| *range != primary);
        std::iter::once(primary.clone()).chain(others).collect()
    })
}

#[gpui_kit::test]
fn first_press_selects_the_word_at_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "let total = total + 1\n");
    keys(cx, "<right><right><right><right><right>");
    select_next(cx);
    assert_eq!(selected(&tab, cx), 4..9, "{}", summary(&tab, cx));
}

/// 足した出現は、主の選択の後ろに前から順に並び、打つとどれも書き換える
#[gpui_kit::test]
fn later_presses_add_the_next_occurrences_and_typing_rewrites_them_all(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "foo bar foo baz foo\n");
    select_next(cx);
    select_next(cx);
    select_next(cx);
    assert_eq!(selections(&tab, cx), [0..3, 8..11, 16..19]);
    keys(cx, "qux");
    assert_eq!(
        text(&tab, cx),
        "qux bar qux baz qux\n",
        "{}",
        summary(&tab, cx)
    );
}

#[gpui_kit::test]
fn the_search_wraps_around_to_the_start_of_the_text(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "foo x foo x foo\n");
    // 2 つ目の foo から始めて、3 つ目、先頭の foo の順に足す
    keys(cx, "<right><right><right><right><right><right>");
    select_next(cx);
    assert_eq!(selected(&tab, cx), 6..9);
    select_next(cx);
    select_next(cx);
    keys(cx, "y");
    assert_eq!(text(&tab, cx), "y x y x y\n", "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn tells_when_no_other_occurrence_is_left(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "foo bar\n");
    select_next(cx);
    select_next(cx);
    assert_eq!(message(&tab, cx).as_deref(), Some("No other occurrences"));
    assert_eq!(selected(&tab, cx), 0..3);
}

#[gpui_kit::test]
fn a_selection_that_is_not_a_word_looks_for_the_same_text(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "a-b a-b\n");
    keys(cx, "<s-right><s-right><s-right>");
    assert_eq!(selected(&tab, cx), 0..3);
    select_next(cx);
    keys(cx, "z");
    assert_eq!(text(&tab, cx), "z z\n", "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn moving_the_cursor_starts_over_from_the_word_there(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "foo bar foo bar\n");
    select_next(cx);
    assert_eq!(selected(&tab, cx), 0..3);
    // Esc で選択を外して（カーソルは選択の動く側の端）、bar へ動く
    keys(cx, "<esc><right>");
    select_next(cx);
    assert_eq!(selected(&tab, cx), 4..7, "{}", summary(&tab, cx));
    select_next(cx);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "foo x foo x\n", "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn a_cursor_away_from_any_word_selects_nothing(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "foo  bar\n");
    keys(cx, "<right><right><right><right>");
    select_next(cx);
    assert_eq!(selected(&tab, cx), 4..4, "{}", summary(&tab, cx));
}
