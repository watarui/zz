//! 表の検索の色付け: 検索バーが開いていて語があるとき、一致を含むセルを塗り、選んでいる一致のセルは濃く塗る。
//! 閉じたら消す。テキストの変更・語の変更・絞り込み・スクロール・表とテキストの切り替えについていく。
//! 絞り込みで隠した行は塗らない。大きい表では、見えている所（の前後 1 画面分）だけを求める。
//! 一致が数える上限より多い表では、上限までの一致のセルだけを塗る（仮の既定）。
//!
//! どのセルが一致を含むかの決まりは `zz_core::sheet::found` のテストで確かめている。ここでは画面とのつなぎ込みを確かめる。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Hsla, ScrollDelta, TestAppContext, VisualTestContext, point};
use zz_core::app::find::COUNT_LIMIT;
use zz_core::sheet::CellPos;
use zz_core::sheet::found::Hit;

use super::super::DocumentView;
use super::{PEOPLE, act, big, cell, cursor, keys, open, shows, table, text};
use crate::actions::{ClearFilter, CloseFind, FindPrevious, OpenFilter, OpenFind, ToggleTable};
use crate::table_pane::{TABLE_ID, TableOwner as _, TablePane};
use crate::test_support::render;

const NONE: [(usize, usize, Hit); 0] = [];

/// 描いてから、検索の一致で塗るセルを読む（行・列と、選んでいる一致か。行と列の順）
fn found(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(usize, usize, Hit)> {
    render(cx);
    super::read_table(view, cx, TablePane::found_cells).unwrap_or_default()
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
        view.table()?
            .read(cx)
            .found_color(CellPos::new(row, column), cx)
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
    super::read_table(view, cx, TablePane::visible).unwrap_or_default()
}

/// 検索バーを開いて、検索語を打つ
fn find(cx: &mut VisualTestContext, pattern: &str) {
    act(cx, OpenFind);
    keys(cx, pattern);
}

/// 検索語の入力欄の右端に出している一致の数（`1/3`・`3 matches`）
fn shown_count(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, _| view.find.shown_count())
}

#[gpui_kit::test]
fn matching_cells_are_colored_and_the_current_one_more_strongly(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    assert_eq!(found(&view, cx), NONE, "まだ探していない");
    act(cx, OpenFind);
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
    act(cx, OpenFind);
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
    assert_eq!(
        super::read_table(&view, cx, TablePane::body_rows).unwrap_or_default(),
        [2]
    );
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
/// （一致は 18,000 で、数える上限より少ない）
#[gpui_kit::test]
fn a_large_table_searches_only_cells_in_view(cx: &mut TestAppContext) {
    let (rows, columns) = (300, 60);
    assert!(rows * columns <= COUNT_LIMIT);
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

/// 一致が数える上限より多い表（24,000）: 数えた一致（前から 20,000 個）のセルまで塗り、その先は塗らない
/// （仮の既定）。上限より後ろの一致も選べて、表はそこへ動く。数の表示は `20000+`
#[gpui_kit::test]
fn a_table_with_more_matches_than_the_limit_colors_up_to_the_limit(cx: &mut TestAppContext) {
    let (rows, columns) = (400, 60);
    assert!(rows * columns > COUNT_LIMIT);
    let (view, cx) = open(cx, "big.csv", &big(rows, columns), table);
    // 数えた最後の一致（1 行に 60 なので 333 行目の 19 列目）。塗るのはそこまで
    let (last_row, last_column) = ((COUNT_LIMIT - 1) / columns, (COUNT_LIMIT - 1) % columns);
    let within_limit = |cells: &[(usize, usize, Hit)]| {
        cells
            .iter()
            .all(|&(row, column, _)| (row, column) <= (last_row, last_column))
    };
    find(cx, "-c");
    assert_eq!(shown_count(&view, cx), "1/20000+");
    // 前へ（端から反対側へ回って最後の一致）: 表は右下の端へ動くが、そこは上限より後ろなので塗らない。
    // 上限の内にある固定した見出しの行は塗る
    act(cx, FindPrevious);
    assert_eq!(cursor(&view, cx), (rows - 1, columns - 1));
    assert!(shows(cx, rows - 1, columns - 1));
    let cells = found(&view, cx);
    assert!(cells.iter().any(|&(row, ..)| row == 0), "見出しの行は塗る");
    assert!(within_limit(&cells), "{cells:?}");
    assert_eq!(shown_count(&view, cx), "20000+ matches");
    // 数えた最後の一致を選んでから、どのセルにもある語に打ち直す（打ち直すと、選んでいる所から探す）
    let last = format!("r{last_row}-c{last_column}");
    keys(cx, &format!("<bs><bs>{last}"));
    keys(cx, &format!("{}-c", "<bs>".repeat(last.len())));
    assert_eq!(cursor(&view, cx), (last_row, last_column));
    assert_eq!(shown_count(&view, cx), "20000/20000+");
    assert!(shows(cx, last_row, last_column + 1));
    let cells = found(&view, cx);
    assert!(cells.contains(&(last_row, last_column, Hit::Current)));
    assert!(cells.contains(&(last_row, last_column - 1, Hit::Match)));
    // 上限は一致の順で決まる（1 つ上の行は、列が後ろでも上限の内）
    assert!(cells.contains(&(last_row - 1, last_column + 1, Hit::Match)));
    assert!(within_limit(&cells), "上限より後ろは塗らない: {cells:?}");
    // 次へ: 上限より後ろの一致へ動く。選んでいる一致のセルは塗らない
    keys(cx, "<enter>");
    assert_eq!(cursor(&view, cx), (last_row, last_column + 1));
    assert_eq!(shown_count(&view, cx), "20000+ matches");
    let cells = found(&view, cx);
    assert!(cells.contains(&(last_row, last_column, Hit::Match)));
    assert!(
        cells.iter().all(|&(.., hit)| hit == Hit::Match),
        "{cells:?}"
    );
    assert!(within_limit(&cells), "{cells:?}");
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
    let cells = super::read_table(&view, cx, TablePane::found_cells).unwrap_or_default();
    for index in body {
        for column in columns.clone() {
            assert!(
                cells.iter().any(|&(r, c, _)| (r, c) == (index + 1, column)),
                "{index} {column}"
            );
        }
    }
}
