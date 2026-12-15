//! テキストのタブの表の見出しの行の固定・絞り込み・並べ替えのアクション。
//!
//! 条件の読み方と絞り込み・並べ替えの決まりは `zz_core::sheet::filter`・`zz_core::app::table` のテストにある。
//! ここでは画面とのつなぎ込み（固定した行の配置・バーの入力欄・裏での計算・アクション）を確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::sheet::CellPos;
use zz_core::transform::edit::TextEdit;

use super::super::super::TextTab;
use super::super::text;
use super::{
    PEOPLE, TABLE, big, body, cell, cursor, draft, open_table, read_table, selection, shows,
};
use crate::actions::{ClearFilter, FilterByCellValue, OpenFilter};
use crate::table_pane::{SortAscending, TableOwner, TablePane, column_label_id, row_number_id};
use crate::test_support::{act, keys, primary};

fn filter_focused(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        tab.read(cx)
            .table()
            .is_some_and(|pane| pane.read(cx).filter_focused(window, cx))
    })
}

// MARK: 見出しの行の固定

#[gpui_kit::test]
fn header_row_stays_visible_when_scrolling(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, &big(400, 6), |_| {});
    let body = read_table(&tab, cx, TablePane::body_rows).unwrap_or_default();
    assert_eq!(body.first(), Some(&1), "1 行目は本体に並べない");
    assert_eq!(body.len(), 399);
    cx.update(|window, cx| {
        window.render_frame(cx);
        // 上から、列の名前・固定した 1 行目・2 行目
        let number = window.find(column_label_id(0)).bounds();
        let head = window.find(cell(0, 0)).bounds();
        let first = window.find(cell(1, 0)).bounds();
        assert!(number.origin.y + number.size.height <= head.origin.y);
        assert!(head.origin.y + head.size.height <= first.origin.y);
        assert_eq!(
            (number.origin.x, head.origin.x),
            (first.origin.x, first.origin.x)
        );
        assert_eq!(
            (number.size.width, head.size.width),
            (first.size.width, first.size.width),
            "見出しとセルの幅がそろう"
        );
        assert_eq!(head.size.height, first.size.height, "行の高さもそろう");
        // 行番号も同じ行に並ぶ
        let row_number = window.find(row_number_id(0)).bounds();
        assert_eq!(row_number.origin.y, head.origin.y);
        assert_eq!(row_number.origin.x + row_number.size.width, head.origin.x);
    });
    let top = cx.update(|window, _| window.find(cell(0, 0)).bounds());
    keys(cx, "G");
    assert_eq!(cursor(&tab, cx), (399, 0));
    assert!(shows(cx, 399, 0));
    assert!(shows(cx, 0, 0), "1 行目は固定したまま");
    assert!(!shows(cx, 1, 0));
    assert_eq!(cx.update(|window, _| window.find(cell(0, 0)).bounds()), top);
    // 右へスクロールすると、見出しも一緒に動く
    keys(cx, "$");
    assert!(shows(cx, 0, 5) && shows(cx, 399, 5));
}

#[gpui_kit::test]
fn sticky_header_row_is_navigable_and_editable(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.click(cell(0, 1), cx));
    assert_eq!(cursor(&tab, cx), (0, 1));
    keys(cx, "sname<esc>");
    assert_eq!(text(&tab, cx), "a,name,c\nd,e,f\ng,h,i\nj,k,l\n");
    // 下の行と行き来できる
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (1, 1));
    keys(cx, "k");
    assert_eq!(cursor(&tab, cx), (0, 1));
    cx.update(|window, cx| window.double_click(cell(0, 2), cx));
    assert_eq!(draft(&tab, cx).as_deref(), Some("c"));
    // 行番号を押すと、その行を選ぶ
    keys(cx, "<esc>");
    cx.update(|window, cx| window.click(row_number_id(0), cx));
    assert_eq!(selection(&tab, cx), Some((0, 0, 0, 2)));
}

#[gpui_kit::test]
fn single_row_table_has_only_header_row(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "a,b\n", |_| {});
    assert_eq!(
        read_table(&tab, cx, TablePane::body_rows).unwrap_or_default(),
        [0usize; 0]
    );
    assert!(shows(cx, 0, 0));
    // 行を足すと、本体に並ぶ
    keys(cx, "ox<esc>");
    assert_eq!(text(&tab, cx), "a,b\nx,\n");
    assert_eq!(
        read_table(&tab, cx, TablePane::body_rows).unwrap_or_default(),
        [1]
    );
    assert!(shows(cx, 1, 0));
}

// MARK: 絞り込み

#[gpui_kit::test]
fn filter_shows_only_matching_rows(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    cx.update(|window, cx| window.press(&primary("shift-f"), cx));
    cx.run_until_parked();
    assert!(filter_focused(&tab, cx));
    keys(cx, "tokyo");
    assert_eq!(body(&tab, cx), [1, 3, 5]);
    assert!(shows(cx, 0, 0), "見出しの行は残る");
    assert!(shows(cx, 3, 0) && !shows(cx, 2, 0));
    // 並んだ行は、すき間なく詰めて描く
    cx.update(|window, cx| {
        window.render_frame(cx);
        let first = window.find(cell(1, 0)).bounds();
        let second = window.find(cell(3, 0)).bounds();
        let gap = second.origin.y - (first.origin.y + first.size.height);
        assert!(gap <= gpui_kit::px(2.), "{gap:?}");
    });
    // Enter で表に戻る。条件はそのまま
    keys(cx, "<enter>");
    assert!(!filter_focused(&tab, cx));
    keys(cx, "jj");
    assert_eq!(cursor(&tab, cx), (3, 0), "隠れた行を飛ばす");
    keys(cx, "dd");
    assert_eq!(
        text(&tab, cx),
        "name,city\nann,tokyo\nbob,osaka\ndan,kyoto\neve,tokyo\n"
    );
    assert_eq!(body(&tab, cx), [1, 4]);
    assert_eq!(cursor(&tab, cx), (4, 0));
    // 表での Esc は、絞り込みをやめない
    keys(cx, "<esc>");
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_query()).as_deref(),
        Some("tokyo")
    );
    // 入力欄での Esc で、絞り込みをやめて表に戻る
    cx.update(|window, cx| window.press(&primary("shift-f"), cx));
    cx.run_until_parked();
    assert!(filter_focused(&tab, cx));
    keys(cx, "<esc>");
    assert!(!filter_focused(&tab, cx));
    assert_eq!(body(&tab, cx), [1, 2, 3, 4]);
    keys(cx, "k");
    assert_eq!(cursor(&tab, cx), (3, 0));
}

/// 見出しの行も絞り込みで調べる。合ったら数に入れてデータの行と同じ地の色で塗り、合わなくても上に見せる。
/// すべての行の数にも見出しの行を入れる
#[gpui_kit::test]
fn filter_checks_the_header_row_too(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "tokyo,1\nosaka,2\ntokyo,3\n", |_| {});
    let header_background = |cx: &mut VisualTestContext| {
        tab.read_with(cx, |tab, cx| {
            tab.table()?
                .read(cx)
                .header_background(CellPos::new(0, 1), cx)
        })
    };
    let counts = |cx: &mut VisualTestContext| read_table(&tab, cx, |pane, _| pane.counts());
    assert_eq!(
        header_background(cx),
        None,
        "絞り込んでいなければ見出しの地"
    );
    act(cx, OpenFilter);
    keys(cx, "tokyo");
    assert_eq!(counts(cx), Some((2, 3)));
    assert_eq!(body(&tab, cx), [2]);
    assert!(shows(cx, 0, 0));
    assert!(
        header_background(cx).is_some(),
        "合った見出しは地の色を変える"
    );
    // 見出しの行が合わなくても、上に見せる。数には入れない
    act(cx, ClearFilter);
    assert_eq!(header_background(cx), None);
    act(cx, OpenFilter);
    keys(cx, "osaka");
    assert_eq!(counts(cx), Some((1, 3)));
    assert_eq!(body(&tab, cx), [1]);
    assert!(shows(cx, 0, 0), "見出しの行はいつも見せる");
    assert_eq!(header_background(cx), None);
}

/// 絞り込みは裏で調べ、済んでから当てる。調べている間は前の条件で絞った行を見せたまま
#[gpui_kit::test]
fn filter_is_evaluated_in_the_background(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    cx.update(|window, cx| window.input("tokyo", cx));
    assert!(read_table(&tab, cx, |pane, _| pane.filter_evaluating()).unwrap_or_default());
    assert_eq!(body(&tab, cx), [1, 2, 3, 4, 5], "済むまでは前の行のまま");
    cx.run_until_parked();
    assert!(!read_table(&tab, cx, |pane, _| pane.filter_evaluating()).unwrap_or_default());
    assert_eq!(body(&tab, cx), [1, 3, 5]);
}

/// 裏で調べている間に本文が変わったら、変わった本文でその場で調べ直し、古い本文で調べた結果は当てない
#[gpui_kit::test]
fn filter_result_for_an_old_text_is_dropped(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    cx.update(|window, cx| window.input("tokyo", cx));
    // bob の osaka と cid の tokyo を入れ替える（カーソルは、変わった所の始まりの 2 行目へ付いていく）
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            let edit = TextEdit {
                range: 24..39,
                text: "tokyo\ncid,osaka".into(),
            };
            TableOwner::replace_text(tab, &edit, window, cx);
        });
    });
    assert!(!read_table(&tab, cx, |pane, _| pane.filter_evaluating()).unwrap_or_default());
    assert_eq!(
        body(&tab, cx),
        [1, 2, 5],
        "本文が変わったら、その場で調べ直す"
    );
    cx.run_until_parked();
    assert_eq!(
        body(&tab, cx),
        [1, 2, 5],
        "古い本文で調べた結果（3 行目が合う）は当てない"
    );
}

#[gpui_kit::test]
fn filter_input_keys_do_not_reach_table(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    keys(cx, "B=osaka");
    assert_eq!(text(&tab, cx), PEOPLE);
    assert_eq!(body(&tab, cx), [2]);
    // 書きかけのセルは、入力欄を開くと確定する
    keys(cx, "<enter>jsx");
    act(cx, OpenFilter);
    assert_eq!(draft(&tab, cx), None);
    assert_eq!(
        text(&tab, cx),
        "name,city\nann,tokyo\nx,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n"
    );
}

#[gpui_kit::test]
fn filter_by_cell_value(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    cx.update(|window, cx| window.click(cell(4, 1), cx));
    act(cx, FilterByCellValue);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_query()).as_deref(),
        Some("B=\"kyoto\"")
    );
    assert_eq!(body(&tab, cx), [4]);
    assert_eq!(cursor(&tab, cx), (4, 1));
    act(cx, ClearFilter);
    assert_eq!(body(&tab, cx), [1, 2, 3, 4, 5]);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_query()).as_deref(),
        Some("")
    );
}

/// 見出しに英字と同じ名前（`A`）の列がほかにあっても、セルの値で絞り込む条件はそのセルの列の英字で書き、
/// その列を指す（見出しの名前では列を指さない）
#[gpui_kit::test]
fn filter_by_cell_value_uses_the_letter_even_when_a_header_is_a_letter(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(
        cx,
        "city,A\ntokyo,osaka\nosaka,tokyo\nkyoto,osaka\n",
        |_| {},
    );
    cx.update(|window, cx| window.click(cell(2, 0), cx));
    act(cx, FilterByCellValue);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_query()).as_deref(),
        Some("A=\"osaka\"")
    );
    assert_eq!(body(&tab, cx), [2]);
}

#[gpui_kit::test]
fn scrolls_to_filtered_row(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, &big(400, 6), |_| {});
    keys(cx, "G");
    assert!(shows(cx, 399, 0));
    act(cx, OpenFilter);
    keys(cx, "r39");
    // 39 行目と 390〜399 行目が残り、カーソルのある行が見えている
    assert_eq!(body(&tab, cx).len(), 11);
    assert_eq!(cursor(&tab, cx), (399, 0));
    assert!(shows(cx, 39, 0) && shows(cx, 399, 0));
    // 条件を消すと、カーソルのある行が見えるところへ戻る
    keys(cx, "<esc>");
    assert_eq!(body(&tab, cx).len(), 399);
    assert!(shows(cx, 399, 0));
}

#[gpui_kit::test]
fn right_click_column_label_selects_column(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.right_click(column_label_id(1), cx));
    assert_eq!(selection(&tab, cx), Some((0, 1, 3, 1)));
    assert_eq!(cursor(&tab, cx), (0, 1));
}

/// すべてを選んでいるときは、行番号も列の名前も選択の色で塗っている。右クリックしても選び直さない（選択の中として扱う）
#[gpui_kit::test]
fn right_click_keeps_everything_selected(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jl");
    act(cx, gpui_kit::base::input::SelectAll);
    let all = selection(&tab, cx);
    assert_eq!(all, Some((0, 0, 3, 2)));
    cx.update(|window, cx| window.right_click(row_number_id(2), cx));
    assert_eq!(selection(&tab, cx), all, "行番号");
    cx.update(|window, cx| window.right_click(column_label_id(0), cx));
    assert_eq!(selection(&tab, cx), all, "列の名前");
    assert_eq!(cursor(&tab, cx), (1, 1), "カーソルも動かさない");
}

// MARK: 並べ替えの種類・絞り込みの OR と正規表現

#[gpui_kit::test]
fn sort_with_chosen_comparison(cx: &mut TestAppContext) {
    use crate::table_pane::{SortAToZ, SortLongestFirst, SortNewestFirst};

    let table_text = "name,day\nbb,2026-02-01\nA,2025/12/31\nccc,2026-10-01\n";
    let (_, tab, cx) = open_table(cx, table_text, |_| {});
    keys(cx, "jl");
    act(cx, SortNewestFirst);
    assert_eq!(
        text(&tab, cx),
        "name,day\nccc,2026-10-01\nbb,2026-02-01\nA,2025/12/31\n"
    );
    keys(cx, "h");
    act(cx, SortAToZ);
    assert_eq!(
        text(&tab, cx),
        "name,day\nA,2025/12/31\nbb,2026-02-01\nccc,2026-10-01\n"
    );
    act(cx, SortLongestFirst);
    assert_eq!(
        text(&tab, cx),
        "name,day\nccc,2026-10-01\nbb,2026-02-01\nA,2025/12/31\n"
    );
    act(cx, SortAscending);
    assert_eq!(
        text(&tab, cx),
        "name,day\nA,2025/12/31\nbb,2026-02-01\nccc,2026-10-01\n"
    );
}

#[gpui_kit::test]
fn filter_with_or_and_regex(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    keys(cx, "osaka OR kyoto");
    assert_eq!(body(&tab, cx), [2, 4]);
    cx.update(|window, cx| window.press(&primary("a"), cx));
    keys(cx, "A:/^[ab]/");
    assert_eq!(body(&tab, cx), [1, 2]);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_error()).flatten(),
        None
    );
    // 正しくない正規表現は、どの行にも合わず、バーに知らせる
    cx.update(|window, cx| window.press(&primary("a"), cx));
    keys(cx, "/(/");
    assert_eq!(body(&tab, cx), [0usize; 0]);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_error())
            .flatten()
            .as_deref(),
        Some("Invalid regular expression: /(/")
    );
    // 表にない列（2 列の表の C 列）も同じ
    cx.update(|window, cx| window.press(&primary("a"), cx));
    keys(cx, "C=x");
    assert_eq!(body(&tab, cx), [0usize; 0]);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_error())
            .flatten()
            .as_deref(),
        Some("No such column: C")
    );
}
