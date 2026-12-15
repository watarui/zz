//! テキストのタブの表の見出しの行を決める: 「この行を見出しにする」と「見出しの行なし」（パレットと右クリック
//! メニューのアクション）。
//!
//! 見出しの行は、列の英字（A, B, C …）の下に固定して描き、並べ替えで動かさない。見出しなしにすると、どの行も
//! 本文として並び、並べ替えも絞り込みもすべての行に当たる。テキストは変えないので、読み取り専用のタブでも使え、
//! 保存の印も付かない。テキスト表示で送ったときの知らせは `focus` のアクションごとのテストにある。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::super::TextTab;
use super::super::{message, text};
use super::{PEOPLE, body, cell, cursor, open_table};
use crate::actions::{
    FilterByCellValue, InsertRowAbove, InsertRowBelow, NoHeaderRow, ToggleReadOnly, ToggleTable,
    UseThisRowAsHeader,
};
use crate::table_pane::SortAscending;
use crate::test_support::{act, keys};

/// 表の上に題の行がある（表計算ソフトから書き出した表によくある形）
const TITLED: &str = "report,2026\nname,n\nb,2\na,10\nc,1\n";

fn header(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<usize> {
    tab.read_with(cx, |tab, _| tab.document.header_row())
}

fn unsaved(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    tab.read_with(cx, |tab, _| tab.has_unsaved_changes())
}

/// セルの上の端（見えていなければ `None`）
fn top(cx: &mut VisualTestContext, row: usize) -> Option<gpui_kit::Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .try_find(cell(row, 0))
            .map(|cell| cell.bounds().origin.y)
    })
}

#[gpui_kit::test]
fn first_row_is_the_header_until_told_otherwise(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    assert_eq!(header(&tab, cx), Some(0));
    assert_eq!(body(&tab, cx), [1, 2, 3, 4, 5]);
}

#[gpui_kit::test]
fn no_header_row_puts_every_row_in_the_body_and_sorts_them_all(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "b,2\na,10\nc,1\n", |_| {});
    let header_row = top(cx, 0);
    act(cx, NoHeaderRow);
    assert_eq!(header(&tab, cx), None);
    assert_eq!(body(&tab, cx), [0, 1, 2], "1 行目も本体に並ぶ");
    // 固定していた段がなくなり、その場所が本体の 1 行目になる（見た目の位置は同じで、スクロールすると流れる）
    assert_eq!(top(cx, 0), header_row);
    assert!(top(cx, 0) < top(cx, 1));
    // テキストは変えていない
    assert_eq!(text(&tab, cx), "b,2\na,10\nc,1\n");
    assert!(!unsaved(&tab, cx));
    assert_eq!(message(&tab, cx), None);
    // 並べ替えは 1 行目も動かす
    act(cx, SortAscending);
    assert_eq!(text(&tab, cx), "a,10\nb,2\nc,1\n");
    // もう一度送っても同じ（冪等）
    act(cx, NoHeaderRow);
    assert_eq!(header(&tab, cx), None);
    assert_eq!(body(&tab, cx), [0, 1, 2]);
}

#[gpui_kit::test]
fn no_header_row_filters_the_first_row_like_any_other(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    keys(cx, "jl");
    act(cx, FilterByCellValue);
    assert_eq!(body(&tab, cx), [1, 3, 5], "見出しの行は固定したまま");
    act(cx, NoHeaderRow);
    assert_eq!(
        body(&tab, cx),
        [1, 3, 5],
        "条件（2 列目が tokyo）に合わない 1 行目は隠れる"
    );
    assert_eq!(cursor(&tab, cx), (1, 1));
}

#[gpui_kit::test]
fn use_this_row_as_header_pins_the_cursor_row_and_keeps_rows_above_in_place(
    cx: &mut TestAppContext,
) {
    let (_, tab, cx) = open_table(cx, TITLED, |_| {});
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&tab, cx), Some(1));
    assert_eq!(
        body(&tab, cx),
        [0, 2, 3, 4],
        "2 行目を固定し、ほかは本体に並ぶ"
    );
    assert_eq!(cursor(&tab, cx), (1, 0), "カーソルは見出しの行のまま");
    assert!(top(cx, 1) < top(cx, 0), "見出しの行は、題の行より上に固定");
    // 並べ替えは見出しの行までを動かさない
    keys(cx, "jl");
    act(cx, SortAscending);
    assert_eq!(text(&tab, cx), "report,2026\nname,n\nc,1\nb,2\na,10\n");
    // 1 行目に戻して、もう一度選ぶと元どおり
    keys(cx, "gg");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&tab, cx), Some(0));
    assert_eq!(body(&tab, cx), [1, 2, 3, 4]);
}

#[gpui_kit::test]
fn a_header_row_past_the_last_row_does_not_stop_sorting(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "c,3\nb,2\na,1\nz,9\ny,8\nname,n\n", |_| {});
    keys(cx, "G");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&tab, cx), Some(5));
    // 見出しの行ごと下の 3 行を消すと、見出しにする行が表の外になる（固定する行がなくなる）
    keys(cx, "dddddd");
    assert_eq!(text(&tab, cx), "c,3\nb,2\na,1\n");
    assert_eq!(header(&tab, cx), Some(5));
    assert_eq!(body(&tab, cx), [0, 1, 2], "どの行も本体に並ぶ");
    // 並べ替えも、固定している行（ない）までを動かさないだけ。すべての行を並べ替える
    keys(cx, "gg");
    act(cx, SortAscending);
    assert_eq!(text(&tab, cx), "a,1\nb,2\nc,3\n");
}

#[gpui_kit::test]
fn header_row_follows_rows_inserted_and_deleted_above_it(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TITLED, |_| {});
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    // 見出しより上に行を足すと、見出しは同じ行のまま（行番号が 1 つ増える）
    keys(cx, "gg");
    act(cx, InsertRowAbove);
    assert_eq!(text(&tab, cx), ",\nreport,2026\nname,n\nb,2\na,10\nc,1\n");
    assert_eq!(header(&tab, cx), Some(2));
    assert_eq!(body(&tab, cx), [0, 1, 3, 4, 5]);
    // 元に戻す・やり直すでも合う
    keys(cx, "u");
    assert_eq!(text(&tab, cx), TITLED);
    assert_eq!(header(&tab, cx), Some(1));
    keys(cx, "<c-r>");
    assert_eq!(header(&tab, cx), Some(2));
    // 上の行を消す
    keys(cx, "ggdd");
    assert_eq!(text(&tab, cx), TITLED);
    assert_eq!(header(&tab, cx), Some(1));
    keys(cx, "dd");
    assert_eq!(text(&tab, cx), "name,n\nb,2\na,10\nc,1\n");
    assert_eq!(header(&tab, cx), Some(0));
    assert_eq!(body(&tab, cx), [1, 2, 3]);
    // 上に貼る（消した行が戻る）
    keys(cx, "P");
    assert_eq!(text(&tab, cx), TITLED);
    assert_eq!(header(&tab, cx), Some(1));
    // 並べ替えは、付いていった見出しの行までを動かさない
    keys(cx, "jjl");
    act(cx, SortAscending);
    assert_eq!(text(&tab, cx), "report,2026\nname,n\nc,1\nb,2\na,10\n");
}

#[gpui_kit::test]
fn first_row_header_follows_a_row_inserted_above_it(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "name,n\nb,2\n", |_| {});
    act(cx, InsertRowAbove);
    assert_eq!(text(&tab, cx), ",\nname,n\nb,2\n");
    assert_eq!(header(&tab, cx), Some(1), "見出しは同じ行のまま");
    assert_eq!(cursor(&tab, cx), (0, 0), "カーソルは足した行");
    keys(cx, "u");
    assert_eq!(header(&tab, cx), Some(0));
    assert_eq!(body(&tab, cx), [1]);
}

#[gpui_kit::test]
fn header_row_stays_when_rows_at_or_below_it_change(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TITLED, |_| {});
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    // 見出しより下に足す・消す
    act(cx, InsertRowBelow);
    assert_eq!(header(&tab, cx), Some(1));
    keys(cx, "u");
    keys(cx, "Gdd");
    assert_eq!(header(&tab, cx), Some(1));
    // 見出しの行のセルを書き換える
    keys(cx, "ggjccheading");
    keys(cx, "<esc>");
    assert_eq!(text(&tab, cx), "report,2026\nheading,n\nb,2\na,10\n");
    assert_eq!(header(&tab, cx), Some(1));
    // 見出しの行そのものを消すと、同じ番号の行が見出しになる
    keys(cx, "dd");
    assert_eq!(text(&tab, cx), "report,2026\nb,2\na,10\n");
    assert_eq!(header(&tab, cx), Some(1));
}

#[gpui_kit::test]
fn header_row_survives_switching_to_text_and_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TITLED, |_| {});
    act(cx, NoHeaderRow);
    act(cx, ToggleTable);
    act(cx, ToggleTable);
    assert_eq!(header(&tab, cx), None);
    assert_eq!(body(&tab, cx), [0, 1, 2, 3, 4]);
}

#[gpui_kit::test]
fn header_row_can_be_chosen_in_a_read_only_tab(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TITLED, |_| {});
    act(cx, ToggleReadOnly);
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&tab, cx), Some(1));
    act(cx, NoHeaderRow);
    assert_eq!(header(&tab, cx), None);
    assert_eq!(text(&tab, cx), TITLED);
}
