//! 表の並べ替えバー: 開く → 鍵を打つ（見出しに順番と向きの印。テキストは変わらない）→ Enter で 1 回で並べ替えて
//! 知らせる（元に戻すも 1 回）。Esc では何も変えない。読めない語はバーに出して当てない。前に並べ替えた書き方を
//! 覚えている。読み取り専用のタブでは開かない。絞り込みバーと同時に使える。
//!
//! 書き方の読み方と並べ替えの決まりは `zz_core::sheet::sort`・`zz_core::sheet::edit` のテストで確かめている。
//! ここでは画面とのつなぎ込みを確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::grid::{HideSort, ShowSort};
use super::super::{DocumentView, ShowFilter, ToggleReadOnly, ToggleTable};
use super::{PEOPLE, act, body, cell, colored, cursor, keys, message, open, table, text};
use crate::test_support::summary;

/// `city` の昇順、同じなら `name` の降順に並べた [`PEOPLE`]
const BY_CITY_THEN_NAME_DOWN: &str =
    "name,city\ndan,kyoto\nbob,osaka\neve,tokyo\ncid,tokyo\nann,tokyo\n";

fn is_open(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.grid_sort_open())
}

fn is_focused(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).grid_sort_focused(window, cx))
}

/// 入力欄の中身
fn query(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::grid_sort_query)
        .unwrap_or_default()
}

/// 見出しに出している印（列と印）
fn marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(usize, String)> {
    view.read_with(cx, DocumentView::grid_sort_marks)
}

/// バーに出している誤り
fn error(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |view, _| view.grid_sort_error())
}

fn mark(column: usize, mark: &str) -> (usize, String) {
    (column, mark.to_string())
}

#[gpui_kit::test]
fn opens_with_the_cursor_column_and_marks_headers_while_typing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    assert!(!is_open(&view, cx));
    assert_eq!(marks(&view, cx), []);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    act(cx, ShowSort);
    assert!(is_open(&view, cx) && is_focused(&view, cx));
    assert_eq!(
        query(&view, cx),
        "city",
        "カーソルのある列の名前を入れておく"
    );
    assert_eq!(marks(&view, cx), [mark(1, "①↑")]);
    // 続けて次の鍵を打てる（カーソルは末尾）。打っている間、テキストも並びも変わらない
    keys(cx, " -name");
    assert_eq!(query(&view, cx), "city -name");
    assert_eq!(marks(&view, cx), [mark(0, "②↓"), mark(1, "①↑")]);
    assert_eq!(error(&view, cx), None);
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(body(&view, cx), [1, 2, 3, 4, 5]);
    assert_eq!(cursor(&view, cx), (2, 1), "打ったキーは表に届かない");
}

#[gpui_kit::test]
fn enter_sorts_by_all_keys_in_one_undoable_edit_and_reports(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    act(cx, ShowSort);
    keys(cx, " -name<enter>");
    assert_eq!(
        text(&view, cx),
        BY_CITY_THEN_NAME_DOWN,
        "{}",
        summary(&view, cx)
    );
    assert_eq!(
        message(&view, cx),
        ("Sorted by city, then name (Descending)".to_string(), false)
    );
    // バーを閉じて表に戻る。見出しの印も消える
    assert!(!is_open(&view, cx) && !is_focused(&view, cx));
    assert_eq!(marks(&view, cx), []);
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (3, 1), "キーは表に届く");
    // 元に戻すは 1 回
    keys(cx, "u");
    assert_eq!(text(&view, cx), PEOPLE);
}

#[gpui_kit::test]
fn escape_closes_without_changing_anything(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ShowSort);
    assert_eq!(query(&view, cx), "name");
    keys(cx, " -city<esc>");
    assert!(!is_open(&view, cx) && !is_focused(&view, cx));
    assert_eq!(marks(&view, cx), []);
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(message(&view, cx).0, "");
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0), "キーは表に届く");
    // やめた書き方は覚えない（次に開くと、カーソルのある列）
    act(cx, ShowSort);
    assert_eq!(query(&view, cx), "name");
    act(cx, HideSort);
    assert!(!is_open(&view, cx));
}

#[gpui_kit::test]
fn unreadable_word_is_shown_and_enter_does_not_apply(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    act(cx, ShowSort);
    keys(cx, " nope");
    assert_eq!(error(&view, cx).as_deref(), Some("No such column: nope"));
    assert_eq!(marks(&view, cx), [mark(1, "①↑")], "読めた鍵の印は出す");
    keys(cx, "<enter>");
    assert!(is_open(&view, cx) && is_focused(&view, cx), "開いたまま");
    assert_eq!(text(&view, cx), PEOPLE, "当てない");
    assert_eq!(message(&view, cx).0, "");
    // 知らない比べ方・同じ列の 2 度目も同じ
    keys(cx, "<bs><bs><bs><bs>name:abc");
    assert_eq!(
        error(&view, cx).as_deref(),
        Some("Unknown comparison: abc (use az, num, date or len)")
    );
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), PEOPLE);
    keys(cx, "<bs><bs><bs><bs><bs><bs><bs><bs>2");
    assert_eq!(error(&view, cx).as_deref(), Some("Column given twice: 2"));
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), PEOPLE);
    // 直せば当たる
    keys(cx, "<bs>-name:az");
    assert_eq!(error(&view, cx), None);
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), BY_CITY_THEN_NAME_DOWN);
    assert_eq!(message(&view, cx).0, "Sorted by city, then name (Z to A)");
}

#[gpui_kit::test]
fn reopening_starts_from_the_previous_sort(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    act(cx, ShowSort);
    keys(cx, " -name<enter>");
    cx.update(|window, cx| window.click(cell(3, 0), cx));
    act(cx, ShowSort);
    assert_eq!(query(&view, cx), "city -name", "前に並べ替えた書き方");
    assert_eq!(marks(&view, cx), [mark(0, "②↓"), mark(1, "①↑")]);
    // 鍵を消して Enter: 何も変えずに閉じる
    for _ in 0.."city -name".len() {
        keys(cx, "<bs>");
    }
    assert_eq!(marks(&view, cx), []);
    keys(cx, "<enter>");
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), BY_CITY_THEN_NAME_DOWN);
}

#[gpui_kit::test]
fn selected_rows_are_the_only_rows_sorted(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "jVj");
    act(cx, ShowSort);
    keys(cx, "<bs><bs><bs><bs>-1<enter>");
    assert_eq!(
        text(&view, cx),
        "name,city\nbob,osaka\nann,tokyo\ncid,tokyo\ndan,kyoto\neve,tokyo\n"
    );
}

#[gpui_kit::test]
fn works_together_with_the_filter_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ShowFilter);
    keys(cx, "tokyo");
    assert_eq!(body(&view, cx), [1, 3, 5]);
    // 絞り込みの入力欄を開いたまま、並べ替えバーを開ける
    act(cx, ShowSort);
    assert!(is_open(&view, cx) && is_focused(&view, cx));
    keys(cx, "<bs><bs><bs><bs>-city name<enter>");
    assert_eq!(
        text(&view, cx),
        "name,city\nann,tokyo\ncid,tokyo\neve,tokyo\nbob,osaka\ndan,kyoto\n",
        "隠れた行も並べ替える"
    );
    assert_eq!(
        view.read_with(cx, |view, _| view.grid_filter()).as_deref(),
        Some("tokyo"),
        "絞り込みはそのまま"
    );
    assert_eq!(body(&view, cx), [1, 2, 3]);
}

#[gpui_kit::test]
fn read_only_tab_does_not_open_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ToggleReadOnly);
    act(cx, ShowSort);
    assert!(!is_open(&view, cx) && !is_focused(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    // 編集できるようにすれば開ける
    act(cx, ToggleReadOnly);
    act(cx, ShowSort);
    assert!(is_open(&view, cx));
}

#[gpui_kit::test]
fn text_view_has_no_sort_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, colored);
    act(cx, ShowSort);
    assert!(!is_open(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Only available in the table view".to_string(), true)
    );
    // 表にしてから開き、テキスト表示に戻すとバーも消える（書きかけは当てない）
    act(cx, ToggleTable);
    act(cx, ShowSort);
    keys(cx, " -city");
    act(cx, ToggleTable);
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), PEOPLE);
}

/// 見出しの名前を書き換えたら、開いているバーの読み方もついていく（古い名前は読めなくなる）
#[gpui_kit::test]
fn marks_follow_the_header_when_the_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    act(cx, ShowSort);
    assert_eq!(marks(&view, cx), [mark(1, "①↑")]);
    // バーを開いたまま、表の見出しのセルを書き換える
    cx.update(|window, cx| window.click(cell(0, 1), cx));
    keys(cx, "stown<enter>");
    assert_eq!(text(&view, cx).lines().next(), Some("name,town"));
    assert!(is_open(&view, cx));
    assert_eq!(marks(&view, cx), []);
    assert_eq!(error(&view, cx).as_deref(), Some("No such column: city"));
}
