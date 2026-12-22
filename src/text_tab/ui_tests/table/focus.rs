//! テキストのタブの表で、どこにフォーカスがあるかと、フォーカスがよそにあるときのアクションの届き方。
//!
//! 表を出している間も、フォーカスはタブの置き場所（表の Normal / Visual）・セルの入力欄・各バーの入力欄・
//! 検索バーのどれかに置く（`:` で打つコマンドラインは、タブの外の Ex のパレット）。キーはタブが横取りして
//! 表に回し、表のアクションはタブの根の要素で受ける。ここでは、その決まりの今の動きを固定する
//! （タブを替える・パレットを閉じるときのフォーカスは `workspace` の `table_focus_tests` にある）。

use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{Entity, MouseButton, TestAppContext, VisualTestContext, point, px};
use zz_core::app::status_notice::Severity;
use zz_core::i18n::Message;
use zz_core::next::ModeKind;

use super::super::super::TextTab;
use super::super::{message, mode, text};
use super::{
    PEOPLE, TABLE, body, cell, cursor, draft, open_table, plain, read_table, selection,
    shows_table, text_cursor,
};
use crate::actions::{
    InsertRowAbove, InsertRowBelow, NoHeaderRow, OpenFilter, OpenFind, OpenSort, ToggleTable,
    UseThisRowAsHeader,
};
use crate::table_pane::{TABLE_ID, TableOwner, TablePane, column_label_id, row_number_id};
use crate::test_support::{act, clipboard, clipboard_key, keys, press, primary, set_clipboard};

/// 表のタブのどこにフォーカスがあるか（コマンドラインを打つ Ex のパレットは、タブの外）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// 置き場所（タブの根の要素）か `DataTable`
    Holder,
    /// 表のセルの入力欄
    CellEditor,
    /// 表の絞り込みの入力欄
    FilterInput,
    /// 表の並べ替えの入力欄
    SortInput,
    /// 検索バーの入力欄（検索語か置換文字列）
    FindInput,
    /// このタブの外か、上のどれでもない所
    Elsewhere,
}

/// 今フォーカスのある場所
fn place(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Place {
    cx.update(|window, cx| {
        let tab = tab.read(cx);
        if tab.find().has_focus(window, cx) {
            return Place::FindInput;
        }
        if let Some(pane) = tab.table().map(|pane| pane.read(cx)) {
            if pane.cell_editor_focus(cx).is_focused(window) {
                return Place::CellEditor;
            }
            if pane.filter_focused(window, cx) {
                return Place::FilterInput;
            }
            if pane.sort_focused(window, cx) {
                return Place::SortInput;
            }
            if pane.data_table_focused(window, cx) {
                return Place::Holder;
            }
        }
        let holder = tab.pane().read(cx).focus_handle().cloned();
        if holder.is_some_and(|holder| holder.is_focused(window)) {
            Place::Holder
        } else {
            Place::Elsewhere
        }
    })
}

/// 絞り込みの条件（入力欄の文字列）
fn filter(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    read_table(tab, cx, |pane, _| pane.filter_query())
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

/// 位置 `at` を押して離す
fn press_at(cx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) {
    cx.update(|window, cx| {
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    });
    cx.run_until_parked();
}

// MARK: 表の中

#[gpui_kit::test]
fn opening_and_moving_keep_focus_on_the_holder(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "jl");
    assert_eq!(cursor(&tab, cx), (1, 1));
    assert_eq!(place(&tab, cx), Place::Holder);
}

#[gpui_kit::test]
fn editing_a_cell_moves_focus_to_its_input_and_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "i");
    assert_eq!(place(&tab, cx), Place::CellEditor);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "s");
    assert_eq!(place(&tab, cx), Place::CellEditor);
    // Enter で確定して、下のセルを開く（入力欄は同じものを使い続ける）
    keys(cx, "x<enter>");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(draft(&tab, cx).as_deref(), Some("d"));
    assert_eq!(place(&tab, cx), Place::CellEditor);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(text(&tab, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn filter_input_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    keys(cx, "tokyo");
    // Enter: 条件は残して、表に戻る
    keys(cx, "<enter>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(filter(&tab, cx).as_deref(), Some("tokyo"));
    assert_eq!(body(&tab, cx), [1, 3, 5]);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (1, 0));
    // Escape: 条件を消して、表に戻る
    act(cx, OpenFilter);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(filter(&tab, cx).as_deref(), Some(""));
    assert_eq!(body(&tab, cx), [1, 2, 3, 4, 5]);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (2, 0));
}

#[gpui_kit::test]
fn sort_input_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenSort);
    assert_eq!(place(&tab, cx), Place::SortInput);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (1, 0));
    // Enter: 打った鍵（列の英字。もう並んでいる）で並べ替えて閉じる
    act(cx, OpenSort);
    assert_eq!(place(&tab, cx), Place::SortInput);
    keys(cx, "A<enter>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(text(&tab, cx), PEOPLE);
    let (row, column) = cursor(&tab, cx);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (row + 1, column));
}

#[gpui_kit::test]
fn find_bar_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "/");
    assert_eq!(place(&tab, cx), Place::FindInput);
    keys(cx, "h");
    assert_eq!(cursor(&tab, cx), (2, 1), "一致のセルへ");
    // Enter は次の一致へ動くだけで、フォーカスは検索バーに残る
    keys(cx, "<enter>");
    assert_eq!(place(&tab, cx), Place::FindInput);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(cursor(&tab, cx), (2, 1));
    keys(cx, "/");
    assert_eq!(place(&tab, cx), Place::FindInput);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// `:` はフォーカスを Ex のパレット（タブの外）へ移し、閉じたら（Esc でも、決めても）置き場所へ戻す
#[gpui_kit::test]
fn the_ex_palette_takes_focus_and_gives_it_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, ":");
    assert_eq!(place(&tab, cx), Place::Elsewhere);
    assert_eq!(mode(&tab, cx), ModeKind::CommandLine);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, ":2<enter>");
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), (1, 0));
}

#[gpui_kit::test]
fn opening_a_bar_while_editing_commits_and_focuses_the_bar(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "sx");
    act(cx, OpenFind);
    assert_eq!(draft(&tab, cx), None);
    assert_eq!(text(&tab, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(place(&tab, cx), Place::FindInput);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "jsy");
    act(cx, OpenFilter);
    assert_eq!(draft(&tab, cx), None);
    assert_eq!(text(&tab, cx), "x,b,c\ny,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(place(&tab, cx), Place::FilterInput);
}

// MARK: 表とテキストの切り替え

#[gpui_kit::test]
fn toggling_with_vim_keeps_focus_on_the_holder(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    assert_eq!(place(&tab, cx), Place::Holder);
    // テキストの Vim に効く
    keys(cx, "x");
    assert_eq!(text(&tab, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    act(cx, ToggleTable);
    assert!(shows_table(&tab, cx));
    assert_eq!(place(&tab, cx), Place::Holder);
    // 表に効く
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(text(&tab, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// Vim を使わなくても、テキストに戻したフォーカスは置き場所（テキストのタブには別のエディタの要素がない）
#[gpui_kit::test]
fn toggling_without_vim_keeps_focus_on_the_holder(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, plain);
    assert_eq!(place(&tab, cx), Place::Holder);
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    assert_eq!(place(&tab, cx), Place::Holder);
    // テキストに打てる
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "xa,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    act(cx, ToggleTable);
    assert!(shows_table(&tab, cx));
    assert_eq!(place(&tab, cx), Place::Holder);
    // 表に効く（Vim なしの表では、文字はセルを書き始めるので矢印で動かす）
    keys(cx, "<down>");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(draft(&tab, cx), None);
}

#[gpui_kit::test]
fn toggling_to_text_while_editing_commits_the_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jsx");
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    assert_eq!(text(&tab, cx), "a,b,c\nx,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(place(&tab, cx), Place::Holder);
    // 確定したセルの先頭から続ける
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn toggling_to_text_while_editing_without_vim_commits_the_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, plain);
    keys(cx, "<down>x");
    assert_eq!(draft(&tab, cx).as_deref(), Some("x"));
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    assert_eq!(text(&tab, cx), "a,b,c\nx,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(place(&tab, cx), Place::Holder);
}

// MARK: ほかの入力欄にフォーカスがあるとき

#[gpui_kit::test]
fn pressing_cells_while_the_filter_input_is_focused(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    assert_eq!(place(&tab, cx), Place::FilterInput);
    // バーの余白（閉じるボタンの右）を押すと、置き場所へ。表のキーが効く
    let beside = cx.update(|window, _| {
        let button = window.find("filter-hide").bounds();
        point(
            button.origin.x + button.size.width + px(4.),
            button.center().y,
        )
    });
    press_at(cx, beside);
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(filter(&tab, cx).as_deref(), Some("tokyo"));
    // セルを押す: 表に戻る
    act(cx, OpenFilter);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    click(cx, cell(3, 0));
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(cursor(&tab, cx), (3, 0));
    assert_eq!(filter(&tab, cx).as_deref(), Some("tokyo"));
    // ダブルクリック: セルを書き始める
    act(cx, OpenFilter);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    cx.update(|window, cx| window.double_click(cell(5, 1), cx));
    cx.run_until_parked();
    assert_eq!(place(&tab, cx), Place::CellEditor);
    assert_eq!(draft(&tab, cx).as_deref(), Some("tokyo"));
    assert_eq!(filter(&tab, cx).as_deref(), Some("tokyo"));
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    // 右クリック: そのセルへ動いて、表に戻る
    act(cx, OpenFilter);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(cursor(&tab, cx), (1, 1));
    assert_eq!(filter(&tab, cx).as_deref(), Some("tokyo"));
}

/// 表の行のない所を押しても、テキストのカーソルも、表のカーソルも、フォーカスも動かない
#[gpui_kit::test]
fn pressing_below_the_rows_moves_nothing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jl");
    let before = text_cursor(&tab, cx);
    assert_eq!(before, offset_of(TABLE, 1, 1));
    let below = cx.update(|window, _| {
        let table = window.find(TABLE_ID).bounds();
        point(
            table.origin.x + table.size.width / 2.,
            table.origin.y + table.size.height - px(8.),
        )
    });
    press_at(cx, below);
    assert_eq!(text_cursor(&tab, cx), before);
    assert_eq!(cursor(&tab, cx), (1, 1));
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (2, 1));
}

/// セル・行番号・列の名前を押すと、出ている知らせを消す（次の操作を始めた）。左上の角（すべて選ぶ）と右クリック
/// では消さない
#[gpui_kit::test]
fn pressing_the_table_clears_the_notice(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    let shown = Some(String::from("note"));
    let notify = |tab: &Entity<TextTab>, cx: &mut VisualTestContext| {
        tab.update(cx, |tab, _| {
            TableOwner::show_notice(tab, &Message::from("note"), Severity::Error);
        });
    };
    for target in [cell(2, 1), row_number_id(1), column_label_id(2)] {
        notify(&tab, cx);
        assert_eq!(message(&tab, cx), shown);
        click(cx, target.clone());
        assert_eq!(message(&tab, cx), None, "{target:?}");
    }
    notify(&tab, cx);
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(cursor(&tab, cx), (1, 1));
    assert_eq!(message(&tab, cx), shown);
    // 左上の角は、行番号の列の上（列の名前の段の左端）
    let corner = cx.update(|window, _| {
        let first = window.find(column_label_id(0)).bounds();
        point(first.origin.x - px(4.), first.center().y)
    });
    press_at(cx, corner);
    assert_eq!(selection(&tab, cx), Some((0, 0, 3, 2)), "すべて選ぶ");
    assert_eq!(message(&tab, cx), shown);
}

#[gpui_kit::test]
fn table_action_from_the_find_bar_does_not_take_focus(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "/");
    assert_eq!(place(&tab, cx), Place::FindInput);
    act(cx, InsertRowBelow);
    assert_eq!(text(&tab, cx), "a,b,c\n,,\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(place(&tab, cx), Place::FindInput);
}

#[gpui_kit::test]
fn filter_and_sort_from_the_find_bar_focus_their_inputs(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    keys(cx, "/");
    assert_eq!(place(&tab, cx), Place::FindInput);
    act(cx, OpenFilter);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    keys(cx, "<esc>");
    assert_eq!(place(&tab, cx), Place::Holder);
    keys(cx, "/");
    assert_eq!(place(&tab, cx), Place::FindInput);
    act(cx, OpenSort);
    assert_eq!(place(&tab, cx), Place::SortInput);
}

// MARK: テキスト表示で表のアクションを送ったとき

/// テキスト表示で表のアクション `$action` を送ると、表表示でしか使えないと知らせる（`$tells` が false なら黙る）。
/// テキストもフォーカスも変えない
macro_rules! table_action_in_the_text_view {
    ($($name:ident: $action:expr, $tells:expr;)*) => {
        $(
            #[gpui_kit::test]
            fn $name(cx: &mut TestAppContext) {
                let (_, tab, cx) = open_csv(cx, TABLE, |_| {});
                act(cx, $action);
                let expected = $tells.then(|| "Only available in the table view".to_string());
                assert_eq!(message(&tab, cx), expected);
                assert_eq!(text(&tab, cx), TABLE);
                assert!(!shows_table(&tab, cx));
                assert_eq!(place(&tab, cx), Place::Holder);
            }
        )*
    };
}

mod table_actions_in_the_text_view {
    use gpui_kit::TestAppContext;

    use super::super::super::message;
    use super::super::super::text;
    use super::super::{TABLE, open_csv, shows_table};
    use super::{Place, place};
    use crate::actions::{
        ClearFilter, CloseSort, DeleteColumns, DeleteRows, FilterByCellValue, FitColumnWidths,
        FreezeColumns, InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow,
        NoHeaderRow, OpenFilter, OpenSort, ResetColumnWidths, UnfreezeColumns, UseThisRowAsHeader,
    };
    use crate::table_pane::{
        SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst,
        SortNewestFirst, SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA,
    };
    use crate::test_support::act;

    table_action_in_the_text_view! {
        insert_row_above: InsertRowAbove, true;
        insert_row_below: InsertRowBelow, true;
        delete_rows: DeleteRows, true;
        insert_column_left: InsertColumnLeft, true;
        insert_column_right: InsertColumnRight, true;
        delete_columns: DeleteColumns, true;
        sort_ascending: SortAscending, true;
        sort_descending: SortDescending, true;
        sort_a_to_z: SortAToZ, true;
        sort_z_to_a: SortZToA, true;
        sort_smallest_first: SortSmallestFirst, true;
        sort_largest_first: SortLargestFirst, true;
        sort_oldest_first: SortOldestFirst, true;
        sort_newest_first: SortNewestFirst, true;
        sort_shortest_first: SortShortestFirst, true;
        sort_longest_first: SortLongestFirst, true;
        open_filter: OpenFilter, true;
        clear_filter: ClearFilter, false;
        filter_by_cell_value: FilterByCellValue, true;
        open_sort: OpenSort, true;
        close_sort: CloseSort, false;
        use_this_row_as_header: UseThisRowAsHeader, true;
        no_header_row: NoHeaderRow, true;
        fit_column_widths: FitColumnWidths, true;
        reset_column_widths: ResetColumnWidths, true;
        freeze_columns: FreezeColumns, true;
        unfreeze_columns: UnfreezeColumns, true;
    }
}

// MARK: 表とテキストのカーソル・付帯情報

#[gpui_kit::test]
fn filtering_away_the_cursor_row_moves_both_cursors(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    keys(cx, "jjl");
    assert_eq!(cursor(&tab, cx), (2, 1));
    assert_eq!(text_cursor(&tab, cx), offset_of(PEOPLE, 2, 1));
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    let (row, column) = cursor(&tab, cx);
    assert!([1, 3, 5].contains(&row), "見える行へ: {row}");
    assert_eq!(column, 1);
    assert_eq!(
        text_cursor(&tab, cx),
        offset_of(PEOPLE, row, column),
        "テキストのカーソルも、そのセルの先頭へ"
    );
    assert_eq!(place(&tab, cx), Place::FilterInput);
}

/// 付帯情報の見出しの行と、固定して描いている行が一致し続ける
#[gpui_kit::test]
fn header_row_follows_through_edits_and_undo(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    let header = |tab: &Entity<TextTab>, cx: &mut VisualTestContext| {
        tab.read_with(cx, |tab, cx| {
            let drawn = tab
                .table()
                .and_then(|pane| pane.read(cx).drawn_header_row(cx));
            (tab.document.header_row(), drawn)
        })
    };
    assert_eq!(header(&tab, cx), (Some(0), Some(0)));
    keys(cx, "jj");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&tab, cx), (Some(2), Some(2)));
    // 上に行を足すと、見出しの行が付いていく
    keys(cx, "gg");
    act(cx, InsertRowAbove);
    assert_eq!(text(&tab, cx), format!(",\n{PEOPLE}"));
    assert_eq!(header(&tab, cx), (Some(3), Some(3)));
    // 元に戻す・やり直すでも付いていく
    keys(cx, "u");
    assert_eq!(text(&tab, cx), PEOPLE);
    assert_eq!(header(&tab, cx), (Some(2), Some(2)));
    keys(cx, "<c-r>");
    assert_eq!(header(&tab, cx), (Some(3), Some(3)));
    // 見出しなし
    act(cx, NoHeaderRow);
    assert_eq!(header(&tab, cx), (None, None));
}

#[gpui_kit::test]
fn primary_a_in_the_filter_input_selects_its_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    keys(cx, "tok");
    cx.update(|window, cx| window.press(&primary("a"), cx));
    cx.run_until_parked();
    assert_eq!(selection(&tab, cx), None, "表のセルは選ばない");
    assert_eq!(place(&tab, cx), Place::FilterInput);
    // 選んだ中身を打ち替える
    keys(cx, "osaka");
    assert_eq!(filter(&tab, cx).as_deref(), Some("osaka"));
    assert_eq!(body(&tab, cx), [2]);
}

// MARK: クリップボードに文字があるとき

/// 入力欄の中（閉じるボタンの左）を押す。絞り込み・並べ替えの入力欄は名前（ID）を持たないので、
/// 同じ行の閉じるボタンから位置を決める
fn press_input(cx: &mut VisualTestContext, close_button: &'static str) {
    let inside = cx.update(|window, _| {
        let button = window.find(close_button).bounds();
        point(button.origin.x - px(100.), button.center().y)
    });
    press_at(cx, inside);
}

/// クリップボードに文字があっても、セルを押したあとで各バーの入力欄を押すと、その入力欄にフォーカスが移り、
/// 打った文字が入る。入力欄を押し直しても（カーソルを動かす）フォーカスは残る。閉じるボタンでは表に戻る
#[gpui_kit::test]
fn pressing_bar_inputs_focuses_them_with_text_on_the_clipboard(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    set_clipboard(cx, "copied");
    // 検索バー
    keys(cx, "/");
    click(cx, cell(1, 1));
    assert_eq!(place(&tab, cx), Place::Holder);
    click(cx, "find-pattern".into());
    assert_eq!(place(&tab, cx), Place::FindInput);
    click(cx, "find-pattern".into());
    assert_eq!(place(&tab, cx), Place::FindInput, "押し直しても");
    keys(cx, "osa");
    assert_eq!(cursor(&tab, cx), (2, 1), "打った文字で探す");
    keys(cx, "<esc>");
    // 絞り込みバー
    act(cx, OpenFilter);
    click(cx, cell(1, 1));
    assert_eq!(place(&tab, cx), Place::Holder);
    press_input(cx, "filter-hide");
    assert_eq!(place(&tab, cx), Place::FilterInput);
    press_input(cx, "filter-hide");
    assert_eq!(place(&tab, cx), Place::FilterInput, "押し直しても");
    keys(cx, "kyoto");
    assert_eq!(filter(&tab, cx).as_deref(), Some("kyoto"));
    assert_eq!(body(&tab, cx), [4]);
    // 閉じるボタン: 条件を消して、表に戻る
    click(cx, "filter-hide".into());
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(body(&tab, cx), [1, 2, 3, 4, 5]);
    // 並べ替えバー
    act(cx, OpenSort);
    click(cx, cell(1, 1));
    assert_eq!(place(&tab, cx), Place::Holder);
    press_input(cx, "sort-hide");
    assert_eq!(place(&tab, cx), Place::SortInput);
    press_input(cx, "sort-hide");
    assert_eq!(place(&tab, cx), Place::SortInput, "押し直しても");
    keys(cx, "-name");
    assert_eq!(
        read_table(&tab, cx, TablePane::sort_query).as_deref(),
        Some("-name")
    );
    assert_eq!(text(&tab, cx), PEOPLE, "打った文字は表に届かない");
    assert_eq!(cursor(&tab, cx), (1, 1));
    // 閉じるボタン: 何も変えずに閉じて、表に戻る
    click(cx, "sort-hide".into());
    assert!(!read_table(&tab, cx, |pane, _| pane.sort_open()).unwrap_or_default());
    assert_eq!(place(&tab, cx), Place::Holder);
    assert_eq!(text(&tab, cx), PEOPLE);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (2, 1), "キーは表に届く");
}

/// タブに戻ってきたとき（ほかで書き換えたファイルとクリップボードを読み直す）も、バーの入力欄のフォーカスはそのまま
#[gpui_kit::test]
fn returning_to_the_tab_keeps_focus_on_bar_inputs(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    let returned = |tab: &Entity<TextTab>, cx: &mut VisualTestContext| {
        set_clipboard(cx, "copied elsewhere");
        cx.update(|window, cx| tab.update(cx, |tab, cx| tab.returned(window, cx)));
        cx.run_until_parked();
    };
    keys(cx, "/");
    returned(&tab, cx);
    assert_eq!(place(&tab, cx), Place::FindInput);
    keys(cx, "<esc>");
    act(cx, OpenFilter);
    returned(&tab, cx);
    assert_eq!(place(&tab, cx), Place::FilterInput);
    keys(cx, "<esc>");
    act(cx, OpenSort);
    returned(&tab, cx);
    assert_eq!(place(&tab, cx), Place::SortInput);
    // 表に戻っていれば、置き場所のまま
    keys(cx, "<esc>");
    returned(&tab, cx);
    assert_eq!(place(&tab, cx), Place::Holder);
}

/// バーの入力欄でコピーしても、フォーカスはその入力欄のまま
#[gpui_kit::test]
fn copying_in_a_bar_input_keeps_focus_there(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    keys(cx, "tok");
    press(cx, &primary("a"));
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("tok"));
    assert_eq!(place(&tab, cx), Place::FilterInput);
    // 選んだままの中身を打ち替える
    keys(cx, "osaka");
    assert_eq!(filter(&tab, cx).as_deref(), Some("osaka"));
    assert_eq!(text(&tab, cx), PEOPLE, "打った文字は表に届かない");
}
