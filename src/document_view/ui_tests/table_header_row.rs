//! 表の見出しの行を決める: 「この行を見出しにする」と「見出しの行なし」（パレットと右クリックメニューのアクション）。
//!
//! 見出しの行は、列の英字（A, B, C …）の下に固定して描き、並べ替えで動かさない（絞り込みと並べ替えの列は英字で指す）。
//! 見出しなしにすると、どの行も本文として並び、並べ替えも絞り込みもすべての行に当たる。テキストは変えないので、
//! 読み取り専用のタブでも使え、保存の印も付かない。
//!
//! 右クリックメニューは OS のもので、画面を出さないテストでは開けない。選んだ項目のアクションはフォーカスの
//! ある所へ送られるので、同じアクションを送って確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::super::table::SortAscending;
use super::{PEOPLE, body, cell, cursor, message, open, table, text, text_view};
use crate::actions::{
    FilterByCellValue, InsertRowAbove, InsertRowBelow, NoHeaderRow, ToggleReadOnly, ToggleTable,
    UseThisRowAsHeader,
};
use crate::palette_entries::{PaletteGroupScope, entries};
use crate::test_support::{act, keys};

/// 表の上に題の行がある（表計算ソフトから書き出した表によくある形）
const TITLED: &str = "report,2026\nname,n\nb,2\na,10\nc,1\n";

fn header(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, |view, _| view.document.header_row())
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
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
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    assert_eq!(header(&view, cx), Some(0));
    assert_eq!(body(&view, cx), [1, 2, 3, 4, 5]);
}

#[gpui_kit::test]
fn no_header_row_puts_every_row_in_the_body_and_sorts_them_all(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "n.csv", "b,2\na,10\nc,1\n", table);
    let header_row = top(cx, 0);
    act(cx, NoHeaderRow);
    assert_eq!(header(&view, cx), None);
    assert_eq!(body(&view, cx), [0, 1, 2], "1 行目も本体に並ぶ");
    // 固定していた段がなくなり、その場所が本体の 1 行目になる（見た目の位置は同じで、スクロールすると流れる）
    assert_eq!(top(cx, 0), header_row);
    assert!(top(cx, 0) < top(cx, 1));
    // テキストは変えていない
    assert_eq!(text(&view, cx), "b,2\na,10\nc,1\n");
    assert!(!unsaved(&view, cx));
    assert_eq!(message(&view, cx).0, "");
    // 並べ替えは 1 行目も動かす
    act(cx, SortAscending);
    assert_eq!(text(&view, cx), "a,10\nb,2\nc,1\n");
    // もう一度送っても同じ（冪等）
    act(cx, NoHeaderRow);
    assert_eq!(header(&view, cx), None);
    assert_eq!(body(&view, cx), [0, 1, 2]);
}

#[gpui_kit::test]
fn no_header_row_filters_the_first_row_like_any_other(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    keys(cx, "jl");
    act(cx, FilterByCellValue);
    assert_eq!(body(&view, cx), [1, 3, 5], "見出しの行は固定したまま");
    act(cx, NoHeaderRow);
    assert_eq!(
        body(&view, cx),
        [1, 3, 5],
        "条件（2 列目が tokyo）に合わない 1 行目は隠れる"
    );
    assert_eq!(cursor(&view, cx), (1, 1));
}

#[gpui_kit::test]
fn use_this_row_as_header_pins_the_cursor_row_and_keeps_rows_above_in_place(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "t.csv", TITLED, table);
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&view, cx), Some(1));
    assert_eq!(
        body(&view, cx),
        [0, 2, 3, 4],
        "2 行目を固定し、ほかは本体に並ぶ"
    );
    assert_eq!(cursor(&view, cx), (1, 0), "カーソルは見出しの行のまま");
    assert!(top(cx, 1) < top(cx, 0), "見出しの行は、題の行より上に固定");
    // 並べ替えは見出しの行までを動かさない
    keys(cx, "jl");
    act(cx, SortAscending);
    assert_eq!(text(&view, cx), "report,2026\nname,n\nc,1\nb,2\na,10\n");
    // 1 行目に戻して、もう一度選ぶと元どおり
    keys(cx, "gg");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&view, cx), Some(0));
    assert_eq!(body(&view, cx), [1, 2, 3, 4]);
}

#[gpui_kit::test]
fn a_header_row_past_the_last_row_does_not_stop_sorting(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "s.csv", "c,3\nb,2\na,1\nz,9\ny,8\nname,n\n", table);
    keys(cx, "G");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&view, cx), Some(5));
    // 見出しの行ごと下の 3 行を消すと、見出しにする行が表の外になる（固定する行がなくなる）
    keys(cx, "dddddd");
    assert_eq!(text(&view, cx), "c,3\nb,2\na,1\n");
    assert_eq!(header(&view, cx), Some(5));
    assert_eq!(body(&view, cx), [0, 1, 2], "どの行も本体に並ぶ");
    // 並べ替えも、固定している行（ない）までを動かさないだけ。すべての行を並べ替える
    keys(cx, "gg");
    act(cx, SortAscending);
    assert_eq!(text(&view, cx), "a,1\nb,2\nc,3\n");
}

#[gpui_kit::test]
fn header_row_follows_rows_inserted_and_deleted_above_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "t.csv", TITLED, table);
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    // 見出しより上に行を足すと、見出しは同じ行のまま（行番号が 1 つ増える）
    keys(cx, "gg");
    act(cx, InsertRowAbove);
    assert_eq!(text(&view, cx), ",\nreport,2026\nname,n\nb,2\na,10\nc,1\n");
    assert_eq!(header(&view, cx), Some(2));
    assert_eq!(body(&view, cx), [0, 1, 3, 4, 5]);
    // 元に戻す・やり直すでも合う
    keys(cx, "u");
    assert_eq!(text(&view, cx), TITLED);
    assert_eq!(header(&view, cx), Some(1));
    keys(cx, "<c-r>");
    assert_eq!(header(&view, cx), Some(2));
    // 上の行を消す
    keys(cx, "ggdd");
    assert_eq!(text(&view, cx), TITLED);
    assert_eq!(header(&view, cx), Some(1));
    keys(cx, "dd");
    assert_eq!(text(&view, cx), "name,n\nb,2\na,10\nc,1\n");
    assert_eq!(header(&view, cx), Some(0));
    assert_eq!(body(&view, cx), [1, 2, 3]);
    // 上に貼る（消した行が戻る）
    keys(cx, "P");
    assert_eq!(text(&view, cx), TITLED);
    assert_eq!(header(&view, cx), Some(1));
    // 並べ替えは、付いていった見出しの行までを動かさない
    keys(cx, "jjl");
    act(cx, SortAscending);
    assert_eq!(text(&view, cx), "report,2026\nname,n\nc,1\nb,2\na,10\n");
}

#[gpui_kit::test]
fn first_row_header_follows_a_row_inserted_above_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", "name,n\nb,2\n", table);
    act(cx, InsertRowAbove);
    assert_eq!(text(&view, cx), ",\nname,n\nb,2\n");
    assert_eq!(header(&view, cx), Some(1), "見出しは同じ行のまま");
    assert_eq!(cursor(&view, cx), (0, 0), "カーソルは足した行");
    keys(cx, "u");
    assert_eq!(header(&view, cx), Some(0));
    assert_eq!(body(&view, cx), [1]);
}

#[gpui_kit::test]
fn header_row_stays_when_rows_at_or_below_it_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "t.csv", TITLED, table);
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    // 見出しより下に足す・消す
    act(cx, InsertRowBelow);
    assert_eq!(header(&view, cx), Some(1));
    keys(cx, "u");
    keys(cx, "Gdd");
    assert_eq!(header(&view, cx), Some(1));
    // 見出しの行のセルを書き換える
    keys(cx, "ggjccheading");
    keys(cx, "<esc>");
    assert_eq!(text(&view, cx), "report,2026\nheading,n\nb,2\na,10\n");
    assert_eq!(header(&view, cx), Some(1));
    // 見出しの行そのものを消すと、同じ番号の行が見出しになる
    keys(cx, "dd");
    assert_eq!(text(&view, cx), "report,2026\nb,2\na,10\n");
    assert_eq!(header(&view, cx), Some(1));
}

#[gpui_kit::test]
fn header_row_survives_switching_to_text_and_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "t.csv", TITLED, table);
    act(cx, NoHeaderRow);
    act(cx, ToggleTable);
    act(cx, ToggleTable);
    assert_eq!(header(&view, cx), None);
    assert_eq!(body(&view, cx), [0, 1, 2, 3, 4]);
}

#[gpui_kit::test]
fn header_row_can_be_chosen_in_a_read_only_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "t.csv", TITLED, table);
    act(cx, ToggleReadOnly);
    keys(cx, "j");
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&view, cx), Some(1));
    act(cx, NoHeaderRow);
    assert_eq!(header(&view, cx), None);
    assert_eq!(text(&view, cx), TITLED);
}

#[gpui_kit::test]
fn header_row_actions_are_only_for_the_table_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "t.csv", TITLED, text_view);
    act(cx, NoHeaderRow);
    assert_eq!(message(&view, cx).0, "Only available in the table view");
    assert_eq!(header(&view, cx), Some(0));
    act(cx, UseThisRowAsHeader);
    assert_eq!(header(&view, cx), Some(0));
}

#[gpui_kit::test]
fn palette_has_the_header_row_entries_in_both_languages(cx: &mut TestAppContext) {
    let (_view, _cx) = open(cx, "t.csv", TITLED, table);
    let all = entries(PaletteGroupScope::Document { others: &[] });
    for (english, label, japanese) in [
        (
            "table: use this row as header",
            "Table: Use This Row as Header",
            "表: この行を見出しにする",
        ),
        (
            "table: no header row",
            "Table: No Header Row",
            "表: 見出しの行なし",
        ),
    ] {
        let entry = all
            .iter()
            .find(|entry| entry.name == english)
            .expect("the palette has the entry");
        assert_eq!(entry.label, label);
        assert!(
            entry.search_terms().any(|term| term == japanese),
            "日本語の名前でも探せる: {japanese}"
        );
    }
}
