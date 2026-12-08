//! 表の並べ替えバー: 開く → 鍵を打つ（見出しに順番と向きの印。テキストは変わらない）→ Enter で 1 回で並べ替えて
//! 知らせる（元に戻すも 1 回）。Esc では何も変えない。読めない語はバーに出して当てない。いつも空で開く
//! （案内に書き方の例が見える）。読み取り専用のタブでは開かない。絞り込みバーと同時に使える。
//!
//! 書き方の読み方と並べ替えの決まりは `zz_core::sheet::sort_query`・`zz_core::sheet::edit` のテストで確かめている。
//! ここでは画面とのつなぎ込みを確かめる。

use gpui_kit::base::input::Undo;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{
    PEOPLE, act, body, cell, cursor, keys, message, open, table, text, text_cursor, text_view,
};
use crate::actions::{CloseSort, OpenFilter, OpenSort, ToggleReadOnly, ToggleTable};
use crate::test_support::summary;

/// `city` の昇順、同じなら `name` の降順に並べた [`PEOPLE`]
const BY_CITY_THEN_NAME_DOWN: &str =
    "name,city\ndan,kyoto\nbob,osaka\neve,tokyo\ncid,tokyo\nann,tokyo\n";

fn is_open(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, DocumentView::table_sort_open)
}

fn is_focused(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).table_sort_focused(window, cx))
}

/// 入力欄の中身
fn query(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::table_sort_query)
        .unwrap_or_default()
}

/// 見出しに出している印（列と印）
fn marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(usize, String)> {
    view.read_with(cx, DocumentView::table_sort_marks)
}

/// バーに出している誤り
fn error(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, DocumentView::table_sort_error)
}

fn mark(column: usize, mark: &str) -> (usize, String) {
    (column, mark.to_string())
}

#[gpui_kit::test]
fn opens_empty_and_marks_headers_while_typing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    assert!(!is_open(&view, cx));
    assert_eq!(marks(&view, cx), []);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    act(cx, OpenSort);
    assert!(is_open(&view, cx) && is_focused(&view, cx));
    assert_eq!(
        query(&view, cx),
        "",
        "空で開く（カーソルのある列の名前も入れない）"
    );
    let placeholders = view.read_with(cx, DocumentView::placeholders);
    assert!(
        placeholders
            .iter()
            .any(|placeholder| placeholder.as_ref() == "Sort (e.g. Age  -Date  Name:az  C:num)"),
        "空なので案内（書き方の例）が見える: {placeholders:?}"
    );
    assert_eq!(marks(&view, cx), []);
    // 打っている間、見出しに印を出す。テキストも並びも変わらない
    keys(cx, "city -name");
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
    act(cx, OpenSort);
    keys(cx, "city -name<enter>");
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

/// 並べ替えて元に戻すと、並べ替える前に選んでいたセル（同じ行の同じ列）へ戻る。並べ替えたあとで動いていても、
/// `u` でも、メニュー・ショートカットの元に戻す（エディタコンポーネントに回す）でも同じ。
/// 元に戻しても編集済みのまま（テキスト表示と同じ。開いたときの中身に戻っても、編集済みの印は消えない）
#[gpui_kit::test]
fn undo_returns_to_the_cell_selected_before_sorting(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    cx.run_until_parked();
    act(cx, OpenSort);
    keys(cx, "city<enter>");
    assert_eq!(
        text(&view, cx),
        "name,city\ndan,kyoto\nbob,osaka\nann,tokyo\ncid,tokyo\neve,tokyo\n"
    );
    assert_eq!(cursor(&view, cx), (1, 1), "並べ替えてもカーソルは同じ場所");
    keys(cx, "jj");
    keys(cx, "u");
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(
        cursor(&view, cx),
        (1, 1),
        "ann の city（変わり始めた (1, 0) ではない）"
    );
    let ann_city = "name,city\nann,".len();
    assert_eq!(
        text_cursor(&view, cx),
        ann_city,
        "エディタのカーソルも同じセル"
    );
    // やり直して、別のセルを押してから、メニュー・ショートカットの元に戻す
    keys(cx, "<c-r>");
    assert_ne!(text(&view, cx), PEOPLE);
    cx.update(|window, cx| window.click(cell(4, 0), cx));
    cx.run_until_parked();
    act(cx, Undo);
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(text_cursor(&view, cx), ann_city);
    assert!(
        !view.read_with(cx, |view, _| view.has_unsaved_changes()),
        "開いたときの版に戻ったので、保存していない変更はない"
    );
}

#[gpui_kit::test]
fn escape_closes_without_changing_anything(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    keys(cx, "name -city<esc>");
    assert!(!is_open(&view, cx) && !is_focused(&view, cx));
    assert_eq!(marks(&view, cx), []);
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(message(&view, cx).0, "");
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0), "キーは表に届く");
    // やめた書き方は残さない（次に開くと空）
    act(cx, OpenSort);
    assert_eq!(query(&view, cx), "");
    act(cx, CloseSort);
    assert!(!is_open(&view, cx));
}

#[gpui_kit::test]
fn unreadable_word_is_shown_and_enter_does_not_apply(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    act(cx, OpenSort);
    keys(cx, "city nope");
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
    keys(cx, "<bs><bs><bs><bs><bs><bs><bs><bs>B");
    assert_eq!(error(&view, cx).as_deref(), Some("Column given twice: B"));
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
fn reopening_after_sorting_starts_empty(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    act(cx, OpenSort);
    keys(cx, "city -name<enter>");
    cx.update(|window, cx| window.click(cell(3, 0), cx));
    act(cx, OpenSort);
    assert_eq!(query(&view, cx), "", "前に並べ替えた書き方も入れない");
    assert_eq!(marks(&view, cx), []);
    // 空のまま Enter: 何も変えずに閉じる
    keys(cx, "<enter>");
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), BY_CITY_THEN_NAME_DOWN);
}

#[gpui_kit::test]
fn selected_rows_are_the_only_rows_sorted(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "jVj");
    act(cx, OpenSort);
    keys(cx, "-A<enter>");
    assert_eq!(
        text(&view, cx),
        "name,city\nbob,osaka\nann,tokyo\ncid,tokyo\ndan,kyoto\neve,tokyo\n"
    );
}

#[gpui_kit::test]
fn works_together_with_the_filter_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    assert_eq!(body(&view, cx), [1, 3, 5]);
    // 絞り込みの入力欄を開いたまま、並べ替えバーを開ける
    act(cx, OpenSort);
    assert!(is_open(&view, cx) && is_focused(&view, cx));
    keys(cx, "-city name<enter>");
    assert_eq!(
        text(&view, cx),
        "name,city\nann,tokyo\ncid,tokyo\neve,tokyo\nbob,osaka\ndan,kyoto\n",
        "隠れた行も並べ替える"
    );
    assert_eq!(
        view.read_with(cx, DocumentView::table_filter).as_deref(),
        Some("tokyo"),
        "絞り込みはそのまま"
    );
    assert_eq!(body(&view, cx), [1, 2, 3]);
}

#[gpui_kit::test]
fn read_only_tab_does_not_open_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ToggleReadOnly);
    act(cx, OpenSort);
    assert!(!is_open(&view, cx) && !is_focused(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    // 編集できるようにすれば開ける
    act(cx, ToggleReadOnly);
    act(cx, OpenSort);
    assert!(is_open(&view, cx));
}

#[gpui_kit::test]
fn text_view_has_no_sort_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, text_view);
    act(cx, OpenSort);
    assert!(!is_open(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Only available in the table view".to_string(), true)
    );
    // 表にしてから開き、テキスト表示に戻すとバーも消える（書きかけは当てない）
    act(cx, ToggleTable);
    act(cx, OpenSort);
    keys(cx, "-city");
    act(cx, ToggleTable);
    assert!(!is_open(&view, cx));
    assert_eq!(text(&view, cx), PEOPLE);
}

/// 見出しの名前を書き換えたら、開いているバーの読み方もついていく（古い名前は読めなくなる）
#[gpui_kit::test]
fn marks_follow_the_header_when_the_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    keys(cx, "city");
    assert_eq!(marks(&view, cx), [mark(1, "①↑")]);
    // バーを開いたまま、表の見出しのセルを書き換える
    cx.update(|window, cx| window.click(cell(0, 1), cx));
    keys(cx, "stown<enter>");
    assert_eq!(text(&view, cx).lines().next(), Some("name,town"));
    assert!(is_open(&view, cx));
    assert_eq!(marks(&view, cx), []);
    assert_eq!(error(&view, cx).as_deref(), Some("No such column: city"));
}

/// もう開いているバーをもう一度開いても、打ちかけの中身は消えない（フォーカスを置くだけ。絞り込みバーと同じ）
#[gpui_kit::test]
fn showing_again_keeps_the_draft_and_only_focuses(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    keys(cx, "name -city");
    act(cx, OpenSort);
    assert_eq!(query(&view, cx), "name -city");
    assert!(is_open(&view, cx) && is_focused(&view, cx));
    // 表をクリックしてフォーカスが外れたあとでも、中身はそのままでフォーカスが戻る
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    cx.run_until_parked();
    assert!(is_open(&view, cx) && !is_focused(&view, cx));
    act(cx, OpenSort);
    assert_eq!(query(&view, cx), "name -city", "空で開き直さない");
    assert!(is_focused(&view, cx));
    assert_eq!(marks(&view, cx), [mark(0, "①↑"), mark(1, "②↓")]);
}

/// バーを開いたあとで読み取り専用になったら、Enter でも並べ替えず、止めたことを知らせる
#[gpui_kit::test]
fn sort_blocked_by_read_only_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    keys(cx, "name -city");
    act(cx, ToggleReadOnly);
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    // 編集できるようにして開き直すと、空から打って並べ替えられる
    act(cx, ToggleReadOnly);
    act(cx, OpenSort);
    assert_eq!(query(&view, cx), "");
    keys(cx, "name -city<enter>");
    assert_eq!(
        message(&view, cx).0,
        "Sorted by name, then city (Descending)"
    );
}

/// 絞り込みバーと並べ替えバーの両方を開いているときの Esc は、並べ替えバーだけを閉じる
#[gpui_kit::test]
fn escape_closes_only_the_sort_bar_when_the_filter_bar_is_also_open(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    act(cx, OpenSort);
    assert!(is_open(&view, cx) && is_focused(&view, cx));
    keys(cx, "-city<esc>");
    assert!(!is_open(&view, cx) && !is_focused(&view, cx));
    assert_eq!(
        view.read_with(cx, DocumentView::table_filter).as_deref(),
        Some("tokyo"),
        "絞り込みはやめない"
    );
    assert_eq!(body(&view, cx), [1, 3, 5]);
    assert_eq!(text(&view, cx), PEOPLE);
    // フォーカスは表に戻る（絞り込みの入力欄ではない）
    assert!(!super::table_filter::filter_focused(&view, cx));
    keys(cx, "jj");
    assert_eq!(cursor(&view, cx), (3, 0), "隠れた行を飛ばして動く");
}

/// 見出しの行が 1 行目でないとき: 列の名前はその行から読み、その行までは並べ替えで動かさない
#[gpui_kit::test]
fn header_row_below_the_first_names_columns_and_stays_in_place(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::config::AppConfig;
    use zz_core::vim::{Toggle, VimOption};

    let config = AppConfig::default();
    let mut document = Document::untitled();
    let csv = crate::languages::current().by_name("CSV").unwrap();
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    document.handle(DocumentEvent::SetHeaderRow(Some(1)), &config);
    let csv = "exported,2026\nname,n\nb,2\na,10\nc,1\n";
    let (view, cx) = super::open_restored(cx, Document::restore(document.snapshot()), csv, 0);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    cx.run_until_parked();
    act(cx, OpenSort);
    keys(cx, "n");
    assert_eq!(
        marks(&view, cx),
        [mark(1, "①↑")],
        "見出しの行（2 行目）の名前で指せる"
    );
    keys(cx, ":num -name<enter>");
    assert_eq!(
        text(&view, cx),
        "exported,2026\nname,n\nc,1\nb,2\na,10\n",
        "{}",
        summary(&view, cx)
    );
    assert_eq!(
        message(&view, cx).0,
        "Sorted by n (Smallest First), then name (Descending)"
    );
    // 1 行目の名前では指せない
    act(cx, OpenSort);
    keys(cx, "exported");
    assert_eq!(
        error(&view, cx).as_deref(),
        Some("No such column: exported")
    );
}
