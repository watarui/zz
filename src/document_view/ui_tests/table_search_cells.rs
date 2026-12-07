//! 表の検索の色付け: 検索バーが開いていて語があるとき、一致を含むセルを塗り、選んでいる一致のセルは濃く塗る。
//! 閉じたら消す。テキストの変更・語の変更・絞り込み・スクロール・表とテキストの切り替えについていく。
//! 絞り込みで隠した行は塗らない。大きい表では、見えている所（の前後 1 画面分）だけを求める。
//!
//! どのセルが一致を含むかの決まりは `zz_core::sheet::found` のテストで確かめている。ここでは画面とのつなぎ込みを確かめる。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Hsla, ScrollDelta, TestAppContext, VisualTestContext, point};
use zz_core::sheet::CellPos;
use zz_core::sheet::found::Hit;

use super::super::DocumentView;
use super::super::table::TABLE_ID;
use super::{PEOPLE, act, big, cell, cursor, keys, open, shows, table, text};
use crate::actions::{ClearFilter, CloseFind, FindPrevious, OpenFilter, ShowFind, ToggleTable};
use crate::test_support::render;

const NONE: [(usize, usize, Hit); 0] = [];

/// 描いてから、検索の一致で塗るセルを読む（行・列と、選んでいる一致か。行と列の順）
fn found(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(usize, usize, Hit)> {
    render(cx);
    view.read_with(cx, DocumentView::table_found_cells)
}

/// 一致を含むセルの行（重なりなし・昇順）
fn found_rows(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<usize> {
    let mut rows: Vec<usize> = found(view, cx).into_iter().map(|(row, ..)| row).collect();
    rows.dedup();
    rows
}

/// セルに重ねて塗る色
fn color(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    row: usize,
    column: usize,
) -> Option<Hsla> {
    view.read_with(cx, |view, cx| {
        view.table_found_color(CellPos::new(row, column), cx)
    })
}

/// テーマの `warning`（テキスト表示の検索の強調と同じ色のもと）
fn warning(cx: &mut VisualTestContext) -> Hsla {
    cx.update(|_, cx| cx.theme().warning)
}

/// 表が最後に配置した、本体の見えている行（固定した行を除いて数えた番号）と列
fn visible(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    view.read_with(cx, DocumentView::table_visible)
}

/// 検索バーを開いて、検索語を打つ
fn find(cx: &mut VisualTestContext, pattern: &str) {
    act(cx, ShowFind);
    keys(cx, pattern);
}

#[gpui_kit::test]
fn matching_cells_are_colored_and_the_current_one_more_strongly(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    assert_eq!(found(&view, cx), NONE, "まだ探していない");
    act(cx, ShowFind);
    assert_eq!(found(&view, cx), NONE, "語がなければ塗らない");
    keys(cx, "tokyo");
    assert_eq!(
        found(&view, cx),
        [(1, 1, Hit::Current), (3, 1, Hit::Match), (5, 1, Hit::Match)]
    );
    assert_eq!(cursor(&view, cx), (1, 1), "選んだ一致のセルへ動く");
    // 一致は検索の強調と同じ色、選んでいる一致はそれより濃く、一致のないセルは塗らない
    let warning = warning(cx);
    assert_eq!(color(&view, cx, 3, 1), Some(warning.opacity(0.35)));
    let current = color(&view, cx, 1, 1).expect("the current match is colored");
    assert_eq!(current.h, warning.h);
    assert!(current.a > warning.opacity(0.35).a, "{current:?}");
    assert_eq!(color(&view, cx, 2, 1), None);
    assert_eq!(color(&view, cx, 1, 0), None);
    // 次へ（Enter）で、選んでいる一致が動く
    keys(cx, "<enter>");
    assert_eq!(cursor(&view, cx), (3, 1));
    assert_eq!(
        found(&view, cx),
        [(1, 1, Hit::Match), (3, 1, Hit::Current), (5, 1, Hit::Match)]
    );
    // 語を変えるとついていく。固定した見出しの行も塗る
    keys(cx, "<bs><bs><bs><bs><bs>n");
    assert_eq!(
        found(&view, cx)
            .into_iter()
            .map(|(row, column, _)| (row, column))
            .collect::<Vec<_>>(),
        [(0, 0), (1, 0), (4, 0)]
    );
    // 語を消したら塗らない
    keys(cx, "<bs>");
    assert_eq!(found(&view, cx), NONE);
}

#[gpui_kit::test]
fn closing_the_bar_clears_the_colors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    find(cx, "tokyo");
    assert_eq!(found_rows(&view, cx), [1, 3, 5]);
    act(cx, CloseFind);
    assert_eq!(found(&view, cx), NONE);
    assert_eq!(color(&view, cx, 1, 1), None);
    // 開き直すと、同じ語でまた塗る
    act(cx, ShowFind);
    assert_eq!(found_rows(&view, cx), [1, 3, 5]);
    // テキスト表示にしている間は表がない。表に戻すと、また塗る
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(found(&view, cx), NONE);
    act(cx, ToggleTable);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(found_rows(&view, cx), [1, 3, 5]);
}

#[gpui_kit::test]
fn colors_follow_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    find(cx, "tokyo");
    assert_eq!(found_rows(&view, cx), [1, 3, 5]);
    // 表に戻って、3 行目の都市を書き換える
    cx.update(|window, cx| window.click(cell(3, 1), cx));
    cx.run_until_parked();
    keys(cx, "skobe<esc>");
    assert!(
        text(&view, cx).contains("cid,kobe\n"),
        "{}",
        text(&view, cx)
    );
    assert_eq!(found_rows(&view, cx), [1, 5]);
    // 元に戻すと、また塗る
    keys(cx, "u");
    assert_eq!(found_rows(&view, cx), [1, 3, 5]);
}

#[gpui_kit::test]
fn rows_hidden_by_the_filter_are_not_colored(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenFilter);
    keys(cx, "osaka<enter>");
    assert_eq!(view.read_with(cx, DocumentView::table_body_rows), [2]);
    // a は name（固定した見出しの行）・ann・osaka・dan にある。隠した ann と dan の行は塗らない
    find(cx, "a");
    assert_eq!(found(&view, cx), [(0, 0, Hit::Current), (2, 1, Hit::Match)]);
    assert!(!shows(cx, 1, 0) && !shows(cx, 4, 0));
    // 絞り込みをやめると、出てきた行も塗る
    act(cx, ClearFilter);
    assert_eq!(
        found(&view, cx),
        [
            (0, 0, Hit::Current),
            (1, 0, Hit::Match),
            (2, 1, Hit::Match),
            (4, 0, Hit::Match)
        ]
    );
}

/// どのセルにも一致する大きな表でも、求めるのは見えている所の前後 1 画面分だけ。スクロールするとついていく
#[gpui_kit::test]
fn a_large_table_searches_only_cells_in_view(cx: &mut TestAppContext) {
    let (rows, columns) = (400, 60);
    let (view, cx) = open(cx, "big.csv", &big(rows, columns), table);
    // どのセルも r{行}-c{列}
    find(cx, "-c");
    let cells = found(&view, cx);
    let (body, shown_columns) = visible(&view, cx);
    let (page, width) = (body.len(), shown_columns.len());
    assert!(page > 3 && width > 1, "{body:?} {shown_columns:?}");
    // 見えているセルは全部塗る（本体の n 番目は n + 1 行目。0 行目は固定した見出しの行）
    for index in body.clone() {
        for column in shown_columns.clone() {
            assert!(
                cells.iter().any(|&(r, c, _)| (r, c) == (index + 1, column)),
                "{index} {column}"
            );
        }
    }
    assert!(color(&view, cx, body.start + 1, shown_columns.start).is_some());
    // 前後 1 画面分より先は求めない
    assert!(
        cells
            .iter()
            .all(|&(row, column, _)| row <= body.end + page && column < shown_columns.end + width),
        "{body:?} {shown_columns:?}"
    );
    assert!(cells.len() <= (3 * page + 1) * 3 * width, "{}", cells.len());
    assert!(cells.len() < rows * columns / 4, "{}", cells.len());

    // 前へ（端から反対側へ回って最後の一致）で、右下の端までスクロールする
    act(cx, FindPrevious);
    assert_eq!(cursor(&view, cx), (rows - 1, columns - 1));
    // スクロールしたこの 1 回の描画で、表が配置したあとに求め直している（もう 1 度描く前に読む）
    let cells = found(&view, cx);
    let (body, shown_columns) = visible(&view, cx);
    assert!(shows(cx, rows - 1, columns - 1));
    assert!(body.contains(&(rows - 2)), "{body:?}");
    assert!(shown_columns.contains(&(columns - 1)), "{shown_columns:?}");
    assert!(cells.contains(&(rows - 1, columns - 1, Hit::Current)));
    assert!(cells.contains(&(rows - 2, columns - 1, Hit::Match)));
    // 先頭のほうは、固定した見出しの行だけ
    assert!(
        cells.iter().all(
            |&(row, column, _)| (row == 0 || row + page + 1 >= body.start)
                && column + width >= shown_columns.start
        ),
        "{body:?} {shown_columns:?}"
    );
    assert!(cells.iter().any(|&(row, ..)| row == 0), "見出しの行も塗る");
    assert!(cells.len() < rows * columns / 4, "{}", cells.len());
}

/// マウスのホイールで表だけがスクロールしても（画面の状態は変わらない）、その描画のうちに見えてきたセルを求める
#[gpui_kit::test]
fn scrolling_the_table_searches_the_cells_coming_into_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 6), table);
    find(cx, "-c");
    let (before, _) = visible(&view, cx);
    // ホイールで下へ（送ったあとに 1 回だけ描く。もう 1 度は描かずに読む）
    cx.update(|window, cx| {
        window.scroll(TABLE_ID, ScrollDelta::Lines(point(0., -60.)), cx);
    });
    let (body, columns) = visible(&view, cx);
    assert!(body.start > before.end, "{before:?} -> {body:?}");
    let cells = view.read_with(cx, DocumentView::table_found_cells);
    for index in body {
        for column in columns.clone() {
            assert!(
                cells.iter().any(|&(r, c, _)| (r, c) == (index + 1, column)),
                "{index} {column}"
            );
        }
    }
}
