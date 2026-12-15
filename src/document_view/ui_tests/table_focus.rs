//! 表表示（CSV / TSV）で、どこにフォーカスがあるかと、フォーカスがよそにあるときのアクションの届き方。
//!
//! 表を出している間も、フォーカスはタブの置き場所（表の Normal / Visual）・セルの入力欄・各バーの入力欄・
//! コマンドラインのどれかに置く（表は自分のフォーカスを持たない）。キーはタブの画面が横取りして表に回し、
//! 表のアクションはタブの根の要素で受ける。ここでは、その決まりの今の動きを固定する
//! （キーでの編集・マウスでの選択・絞り込みなどの中身は、ほかの `table_*` のテストにある）。

use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{Action, Entity, MouseButton, TestAppContext, VisualTestContext, point, px};
use zz_core::vim::ModeKind;

use super::super::{DocumentView, FocusPlace};
use super::{
    PEOPLE, TABLE, body, cell, cursor, draft, message, mode, open, plain_table, selection, table,
    text, text_cursor, text_view,
};
use crate::actions::{
    ClearFilter, CloseSort, DeleteColumns, DeleteRows, FilterByCellValue, FitColumnWidths,
    InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, NoHeaderRow, OpenFilter,
    OpenFind, OpenSort, ResetColumnWidths, ToggleTable, UseThisRowAsHeader,
};
use crate::table_pane::{
    SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst, SortNewestFirst,
    SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA, TableOwner as _, TablePane,
    column_label_id, row_number_id,
};
use crate::test_support::{act, clipboard, clipboard_key, keys, press, primary, set_clipboard};

/// 今フォーカスのある場所
fn place(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> FocusPlace {
    cx.update(|window, cx| view.read(cx).focus_place(window, cx))
}

fn shows_table(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.shows_table())
}

/// 絞り込みの条件（入力欄の文字列）
fn filter(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    super::read_table(view, cx, |pane, _| pane.filter_query())
}

/// 引用符のない CSV で、セルの先頭のバイトオフセット
fn offset_of(text: &str, row: usize, column: usize) -> usize {
    let start: usize = text.split_inclusive('\n').take(row).map(str::len).sum();
    let line = text.split_inclusive('\n').nth(row).unwrap_or_default();
    start
        + line
            .split(',')
            .take(column)
            .map(|value| value.len() + 1)
            .sum::<usize>()
}

/// マウスで押す（押したあとの後回しの処理も済ませる）
fn click(cx: &mut VisualTestContext, id: gpui_kit::ElementId) {
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
}

// MARK: 表の中

/// 1
#[gpui_kit::test]
fn opening_and_moving_keep_focus_on_the_holder(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "jl");
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
}

/// 2
#[gpui_kit::test]
fn editing_a_cell_moves_focus_to_its_input_and_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "i");
    assert_eq!(place(&view, cx), FocusPlace::CellEditor);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "s");
    assert_eq!(place(&view, cx), FocusPlace::CellEditor);
    // Enter で確定して、下のセルを開く（入力欄は同じものを使い続ける）
    keys(cx, "x<enter>");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx).as_deref(), Some("d"));
    assert_eq!(place(&view, cx), FocusPlace::CellEditor);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 3
#[gpui_kit::test]
fn filter_input_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    keys(cx, "tokyo");
    // Enter: 条件は残して、表に戻る
    keys(cx, "<enter>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(filter(&view, cx).as_deref(), Some("tokyo"));
    assert_eq!(body(&view, cx), [1, 3, 5]);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0));
    // Escape: 条件を消して、表に戻る
    act(cx, OpenFilter);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(filter(&view, cx).as_deref(), Some(""));
    assert_eq!(body(&view, cx), [1, 2, 3, 4, 5]);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (2, 0));
}

/// 4
#[gpui_kit::test]
fn sort_input_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    assert_eq!(place(&view, cx), FocusPlace::SortInput);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0));
    // Enter: 打った鍵（列の英字。もう並んでいる）で並べ替えて閉じる
    act(cx, OpenSort);
    assert_eq!(place(&view, cx), FocusPlace::SortInput);
    keys(cx, "A<enter>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(text(&view, cx), PEOPLE);
    let (row, column) = cursor(&view, cx);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (row + 1, column));
}

/// 5
#[gpui_kit::test]
fn find_bar_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    keys(cx, "h");
    assert_eq!(cursor(&view, cx), (2, 1), "一致のセルへ");
    // Enter は次の一致へ動くだけで、フォーカスは検索バーに残る
    keys(cx, "<enter>");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "/");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// 6
#[gpui_kit::test]
fn command_line_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":");
    assert_eq!(place(&view, cx), FocusPlace::CommandLine);
    assert_eq!(mode(&view, cx), ModeKind::CommandLine);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, ":2<enter>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor(&view, cx), (1, 0));
}

/// 7
#[gpui_kit::test]
fn opening_a_bar_while_editing_commits_and_focuses_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "sx");
    act(cx, OpenFind);
    assert_eq!(draft(&view, cx), None);
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "jsy");
    act(cx, OpenFilter);
    assert_eq!(draft(&view, cx), None);
    assert_eq!(text(&view, cx), "x,b,c\ny,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
}

// MARK: 表とテキストの切り替え

/// 8（Vim あり）
#[gpui_kit::test]
fn toggling_with_vim_keeps_focus_on_the_holder(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    act(cx, ToggleTable);
    assert!(!shows_table(&view, cx));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    // テキストの Vim に効く
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    act(cx, ToggleTable);
    assert!(shows_table(&view, cx));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    // 表に効く
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 8（Vim なし）
#[gpui_kit::test]
fn toggling_without_vim_puts_focus_on_the_editor_in_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, plain_table);
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    act(cx, ToggleTable);
    assert!(!shows_table(&view, cx));
    assert_eq!(place(&view, cx), FocusPlace::Editor);
    // エディタに打てる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "xa,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    act(cx, ToggleTable);
    assert!(shows_table(&view, cx));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    // 表に効く（Vim なしの表では、文字はセルを書き始めるので矢印で動かす）
    keys(cx, "<down>");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx), None);
}

/// 9
#[gpui_kit::test]
fn toggling_to_text_while_editing_commits_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jsx");
    act(cx, ToggleTable);
    assert!(!shows_table(&view, cx));
    assert_eq!(text(&view, cx), "a,b,c\nx,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    // 確定したセルの先頭から続ける
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
}

/// 9（Vim なし）
#[gpui_kit::test]
fn toggling_to_text_while_editing_without_vim_commits_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, plain_table);
    keys(cx, "<down>x");
    assert_eq!(draft(&view, cx).as_deref(), Some("x"));
    act(cx, ToggleTable);
    assert!(!shows_table(&view, cx));
    assert_eq!(text(&view, cx), "a,b,c\nx,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(place(&view, cx), FocusPlace::Editor);
}

// MARK: ほかの入力欄にフォーカスがあるとき

/// 10
#[gpui_kit::test]
fn pressing_cells_while_the_filter_input_is_focused(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    // バーの余白（閉じるボタンの右）を押すと、置き場所へ（根の要素がフォーカスを置き場所に置く）。
    // 下に隠したエディタには届かず、表のキーが効く
    let beside = cx.update(|window, _| {
        let button = window.find("filter-hide").bounds();
        point(
            button.origin.x + button.size.width + px(4.),
            button.center().y,
        )
    });
    cx.update(|window, cx| {
        window.pointer_down(beside, MouseButton::Left, cx);
        window.pointer_up(beside, MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(filter(&view, cx).as_deref(), Some("tokyo"));
    // セルを押す: 表に戻る
    act(cx, OpenFilter);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    click(cx, cell(3, 0));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(cursor(&view, cx), (3, 0));
    assert_eq!(filter(&view, cx).as_deref(), Some("tokyo"));
    // ダブルクリック: セルを書き始める
    act(cx, OpenFilter);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    cx.update(|window, cx| window.double_click(cell(5, 1), cx));
    cx.run_until_parked();
    assert_eq!(place(&view, cx), FocusPlace::CellEditor);
    assert_eq!(draft(&view, cx).as_deref(), Some("tokyo"));
    assert_eq!(filter(&view, cx).as_deref(), Some("tokyo"));
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    // 右クリック: そのセルへ動いて、表に戻る
    act(cx, OpenFilter);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(filter(&view, cx).as_deref(), Some("tokyo"));
}

/// 10 に足したもの: 表の行のない所を押しても、表の下に隠したエディタには届かない
/// （エディタのカーソルも、表のカーソルも、フォーカスも動かない）
#[gpui_kit::test]
fn pressing_below_the_rows_does_not_reach_the_hidden_editor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jl");
    let before = text_cursor(&view, cx);
    assert_eq!(before, offset_of(TABLE, 1, 1));
    let below = cx.update(|window, _| {
        let table = window.find(crate::table_pane::TABLE_ID).bounds();
        point(
            table.origin.x + table.size.width / 2.,
            table.origin.y + table.size.height - px(8.),
        )
    });
    cx.update(|window, cx| {
        window.pointer_down(below, MouseButton::Left, cx);
        window.pointer_up(below, MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert_eq!(text_cursor(&view, cx), before);
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (2, 1));
}

/// 10 に足したもの: セル・行番号・列の名前を押すと、出ている知らせを消す（次の操作を始めた）。
/// 左上の角（すべて選ぶ）と右クリックでは消さない
#[gpui_kit::test]
fn pressing_the_table_clears_the_notice(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let shown = (String::from("note"), true);
    let notify = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.update(cx, |view, _| {
            view.show_notice(super::super::notices::Shown::error(
                &zz_core::i18n::Message::from("note"),
            ));
        });
    };
    for target in [cell(2, 1), row_number_id(1), column_label_id(2)] {
        notify(&view, cx);
        assert_eq!(message(&view, cx), shown);
        click(cx, target.clone());
        assert_eq!(message(&view, cx), (String::new(), false), "{target:?}");
    }
    notify(&view, cx);
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(message(&view, cx), shown);
    // 左上の角は、行番号の列の上（列の名前の段の左端）
    let corner = cx.update(|window, _| {
        let first = window.find(column_label_id(0)).bounds();
        point(first.origin.x - px(4.), first.center().y)
    });
    cx.update(|window, cx| {
        window.pointer_down(corner, MouseButton::Left, cx);
        window.pointer_up(corner, MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)), "すべて選ぶ");
    assert_eq!(message(&view, cx), shown);
}

/// 11
#[gpui_kit::test]
fn table_action_from_the_find_bar_does_not_take_focus(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    act(cx, InsertRowBelow);
    assert_eq!(text(&view, cx), "a,b,c\n,,\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
}

/// 12
#[gpui_kit::test]
fn filter_and_sort_from_the_find_bar_focus_their_inputs(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "/");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    act(cx, OpenFilter);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    keys(cx, "<esc>");
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    keys(cx, "/");
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    act(cx, OpenSort);
    assert_eq!(place(&view, cx), FocusPlace::SortInput);
}

/// 13: テキスト表示で表のアクションを送ると、表表示でしか使えないと知らせる
/// （絞り込み・並べ替えのバーを閉じるのは黙る。切り替えは `toggle_between_table_and_text` が見る）
#[gpui_kit::test]
fn table_actions_in_the_text_view_tell_they_are_for_tables(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    let actions: Vec<(Box<dyn Action>, bool)> = vec![
        (Box::new(InsertRowAbove), true),
        (Box::new(InsertRowBelow), true),
        (Box::new(DeleteRows), true),
        (Box::new(InsertColumnLeft), true),
        (Box::new(InsertColumnRight), true),
        (Box::new(DeleteColumns), true),
        (Box::new(SortAscending), true),
        (Box::new(SortDescending), true),
        (Box::new(SortAToZ), true),
        (Box::new(SortZToA), true),
        (Box::new(SortSmallestFirst), true),
        (Box::new(SortLargestFirst), true),
        (Box::new(SortOldestFirst), true),
        (Box::new(SortNewestFirst), true),
        (Box::new(SortShortestFirst), true),
        (Box::new(SortLongestFirst), true),
        (Box::new(OpenFilter), true),
        (Box::new(ClearFilter), false),
        (Box::new(FilterByCellValue), true),
        (Box::new(OpenSort), true),
        (Box::new(CloseSort), false),
        (Box::new(UseThisRowAsHeader), true),
        (Box::new(NoHeaderRow), true),
        (Box::new(FitColumnWidths), true),
        (Box::new(ResetColumnWidths), true),
    ];
    // 表のアクションは切り替え（`ToggleTable`）を入れて 26 個
    assert_eq!(actions.len() + 1, 26);
    for (action, tells) in actions {
        let name = action.name();
        view.update(cx, |view, _| view.clear_notice());
        cx.update(|window, cx| window.dispatch_action(action, cx));
        cx.run_until_parked();
        let expected = if tells {
            ("Only available in the table view".to_string(), true)
        } else {
            (String::new(), false)
        };
        assert_eq!(message(&view, cx), expected, "{name}");
        assert_eq!(text(&view, cx), TABLE, "{name}");
        assert!(!shows_table(&view, cx), "{name}");
        assert_eq!(place(&view, cx), FocusPlace::Holder, "{name}");
    }
}

// MARK: 表とエディタのカーソル・付帯情報

/// 14
#[gpui_kit::test]
fn filtering_away_the_cursor_row_moves_both_cursors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "jjl");
    assert_eq!(cursor(&view, cx), (2, 1));
    assert_eq!(text_cursor(&view, cx), offset_of(PEOPLE, 2, 1));
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    let (row, column) = cursor(&view, cx);
    assert!([1, 3, 5].contains(&row), "見える行へ: {row}");
    assert_eq!(column, 1);
    assert_eq!(
        text_cursor(&view, cx),
        offset_of(PEOPLE, row, column),
        "エディタのカーソルも、そのセルの先頭へ"
    );
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
}

/// 15: 付帯情報の見出しの行と、固定して描いている行が一致し続ける
#[gpui_kit::test]
fn header_row_follows_through_edits_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    let header = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let drawn = view
                .table()
                .and_then(|pane| pane.read(cx).drawn_header_row(cx));
            (view.document.header_row(), drawn)
        })
    };
    assert_eq!(header(&view, cx), (Some(0), Some(0)));
    keys(cx, "jj");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&view, cx), (Some(2), Some(2)));
    // 上に行を足すと、見出しの行が付いていく
    keys(cx, "gg");
    act(cx, InsertRowAbove);
    assert_eq!(text(&view, cx), format!(",\n{PEOPLE}"));
    assert_eq!(header(&view, cx), (Some(3), Some(3)));
    // 元に戻す・やり直すでも付いていく
    keys(cx, "u");
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(header(&view, cx), (Some(2), Some(2)));
    keys(cx, "<c-r>");
    assert_eq!(header(&view, cx), (Some(3), Some(3)));
    // 見出しなし
    act(cx, NoHeaderRow);
    assert_eq!(header(&view, cx), (None, None));
}

/// 16
#[gpui_kit::test]
fn primary_a_in_the_filter_input_selects_its_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    keys(cx, "tok");
    cx.update(|window, cx| window.press(&primary("a"), cx));
    cx.run_until_parked();
    assert_eq!(selection(&view, cx), None, "表のセルは選ばない");
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    // 選んだ中身を打ち替える
    keys(cx, "osaka");
    assert_eq!(filter(&view, cx).as_deref(), Some("osaka"));
    assert_eq!(body(&view, cx), [2]);
}

// MARK: クリップボードに文字があるとき

/// 入力欄の中（閉じるボタンの左）を押す。絞り込み・並べ替えの入力欄は名前（ID）を持たないので、
/// 同じ行の閉じるボタンから位置を決める
fn press_input(cx: &mut VisualTestContext, close_button: &'static str) {
    let inside = cx.update(|window, _| {
        let button = window.find(close_button).bounds();
        point(button.origin.x - px(100.), button.center().y)
    });
    cx.update(|window, cx| {
        window.pointer_down(inside, MouseButton::Left, cx);
        window.pointer_up(inside, MouseButton::Left, cx);
    });
    cx.run_until_parked();
}

/// 17: クリップボードに文字があっても、セルを押したあとで各バーの入力欄を押すと、その入力欄にフォーカスが移り、
/// 打った文字が入る。入力欄を押し直しても（カーソルを動かす）フォーカスは残る。閉じるボタンでは表に戻る。
/// マウスを離すたびにクリップボードを読み直すが、読んだだけではフォーカスを置き直さない
/// （置き直すと、押した入力欄からフォーカスを奪う。テストのクリップボードは空から始まるので、ほかのテストでは出ない）
#[gpui_kit::test]
fn pressing_bar_inputs_focuses_them_with_text_on_the_clipboard(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    set_clipboard(cx, "copied");
    // 検索バー
    keys(cx, "/");
    click(cx, cell(1, 1));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    click(cx, "find-pattern".into());
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    click(cx, "find-pattern".into());
    assert_eq!(place(&view, cx), FocusPlace::FindInput, "押し直しても");
    keys(cx, "osa");
    assert_eq!(cursor(&view, cx), (2, 1), "打った文字で探す");
    keys(cx, "<esc>");
    // 絞り込みバー
    act(cx, OpenFilter);
    click(cx, cell(1, 1));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    press_input(cx, "filter-hide");
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    press_input(cx, "filter-hide");
    assert_eq!(place(&view, cx), FocusPlace::FilterInput, "押し直しても");
    keys(cx, "kyoto");
    assert_eq!(filter(&view, cx).as_deref(), Some("kyoto"));
    assert_eq!(body(&view, cx), [4]);
    // 閉じるボタン: 条件を消して、表に戻る
    click(cx, "filter-hide".into());
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(body(&view, cx), [1, 2, 3, 4, 5]);
    // 並べ替えバー
    act(cx, OpenSort);
    click(cx, cell(1, 1));
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    press_input(cx, "sort-hide");
    assert_eq!(place(&view, cx), FocusPlace::SortInput);
    press_input(cx, "sort-hide");
    assert_eq!(place(&view, cx), FocusPlace::SortInput, "押し直しても");
    keys(cx, "-name");
    assert_eq!(
        super::read_table(&view, cx, TablePane::sort_query).as_deref(),
        Some("-name")
    );
    assert_eq!(text(&view, cx), PEOPLE, "打った文字は表に届かない");
    assert_eq!(cursor(&view, cx), (1, 1));
    // 閉じるボタン: 何も変えずに閉じて、表に戻る
    click(cx, "sort-hide".into());
    assert!(!super::read_table(&view, cx, |pane, _| pane.sort_open()).unwrap_or_default());
    assert_eq!(place(&view, cx), FocusPlace::Holder);
    assert_eq!(text(&view, cx), PEOPLE);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (2, 1), "キーは表に届く");
}

/// 18: ウインドウに戻ってきたとき（クリップボードを読み直す）も、バーの入力欄のフォーカスはそのまま
#[gpui_kit::test]
fn returning_to_the_window_keeps_focus_on_bar_inputs(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    let returned = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        set_clipboard(cx, "copied elsewhere");
        cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
        cx.run_until_parked();
    };
    keys(cx, "/");
    returned(&view, cx);
    assert_eq!(place(&view, cx), FocusPlace::FindInput);
    keys(cx, "<esc>");
    act(cx, OpenFilter);
    returned(&view, cx);
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    keys(cx, "<esc>");
    act(cx, OpenSort);
    returned(&view, cx);
    assert_eq!(place(&view, cx), FocusPlace::SortInput);
    // 表に戻っていれば、置き場所のまま
    keys(cx, "<esc>");
    returned(&view, cx);
    assert_eq!(place(&view, cx), FocusPlace::Holder);
}

/// 19: バーの入力欄でコピーしても（書き終えたあとでクリップボードを読み直す）、フォーカスはその入力欄のまま
#[gpui_kit::test]
fn copying_in_a_bar_input_keeps_focus_there(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    keys(cx, "tok");
    press(cx, &primary("a"));
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("tok"));
    assert_eq!(place(&view, cx), FocusPlace::FilterInput);
    // 選んだままの中身を打ち替える
    keys(cx, "osaka");
    assert_eq!(filter(&view, cx).as_deref(), Some("osaka"));
    assert_eq!(text(&view, cx), PEOPLE, "打った文字は表に届かない");
}
