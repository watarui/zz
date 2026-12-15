//! テキストのタブの表の、最後の行より下に伸ばす列の縦線。
//!
//! 位置の決め方は `table::column_lines` の単体テストで確かめる。ここでは、引く線が描いたセルの右の線と同じ位置に
//! あり、最後の行の下端から表の場所の下端まで伸びることを、表の配置（列の幅・横のスクロール・固定した見出しの行・
//! 絞り込み）を変えて確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px};

use super::super::super::TextTab;
use super::{TABLE, big, cell, open_table};
use crate::actions::OpenFilter;
use crate::table_pane::{TABLE_ID, TableOwner as _, row_number_id};
use crate::test_support::{act, keys};

/// 最後の行より下に引く線と、表の場所
fn lines(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> (Vec<Bounds<Pixels>>, Bounds<Pixels>) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let (lines, area) = tab.read(cx).table().map_or_else(Default::default, |pane| {
            pane.read(cx).drawn_column_lines(window, cx)
        });
        // 線を描く `canvas` は、表の場所にちょうど重なる（ずれると、線が見える所の外に出る）
        assert_eq!(area, window.find(TABLE_ID).bounds());
        (lines, area)
    })
}

/// 線の左端（線の幅は 1）
fn xs(lines: &[Bounds<Pixels>]) -> Vec<Pixels> {
    lines.iter().map(|line| line.origin.x).collect()
}

/// `row` 行に描いた行番号とセルの、右の線の左端。行番号の列に隠れたセルと、表の場所の右より先のセルは除く
fn edges(cx: &mut VisualTestContext, row: usize, columns: usize) -> Vec<Pixels> {
    cx.update(|window, _| {
        let area = window.find(TABLE_ID).bounds();
        let number = window.find(row_number_id(row)).bounds().right();
        let mut edges = vec![number - px(1.)];
        for column in 0..columns {
            if let Some(found) = window.try_find(cell(row, column)) {
                let right = found.bounds().right();
                if right > number && right - px(1.) < area.right() {
                    edges.push(right - px(1.));
                }
            }
        }
        edges
    })
}

/// 行が少ない表: 行番号の列の右と各列の右に、最後の行の下端から表の場所の下端まで線を引く
#[gpui_kit::test]
fn lines_continue_the_cell_borders_below_the_last_row(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    let (lines, area) = lines(&tab, cx);
    assert_eq!(xs(&lines), edges(cx, 3, 3));
    let last = cx.update(|window, _| window.find(cell(3, 0)).bounds());
    for line in &lines {
        // セルの下に、行の下の線（1 ピクセル）がある
        assert_eq!(line.origin.y, last.bottom() + px(1.));
        assert_eq!(line.bottom(), area.bottom());
        assert_eq!(line.size.width, px(1.));
    }
}

/// 横にスクロールしても、描いたセルの右の線にそろう（行番号の列に隠れた列の線は引かない）
#[gpui_kit::test]
fn lines_follow_the_horizontal_scroll(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, &big(3, 40), |_| {});
    let (before, _) = lines(&tab, cx);
    keys(cx, "$");
    let (after, _) = lines(&tab, cx);
    assert_ne!(xs(&before), xs(&after), "スクロールした");
    assert_eq!(xs(&after), edges(cx, 2, 40));
    assert!(after.len() > 2, "{after:?}");
}

/// 行が表の場所を埋めていれば引かない
#[gpui_kit::test]
fn rows_filling_the_table_leave_no_lines(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, &big(200, 3), |_| {});
    assert_eq!(lines(&tab, cx).0, []);
    keys(cx, "G");
    assert_eq!(lines(&tab, cx).0, []);
}

/// 絞り込みで本体の行がなくなっても、見出し（固定した見出しの行の下の線）の下から引く
#[gpui_kit::test]
fn lines_start_below_the_header_without_rows(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    act(cx, OpenFilter);
    keys(cx, "nothing matches");
    let (lines, area) = lines(&tab, cx);
    let header = cx.update(|window, _| window.find(cell(0, 0)).bounds());
    assert_eq!(lines.len(), 4);
    for line in &lines {
        assert_eq!(line.origin.y, header.bottom() + px(1.));
        assert_eq!(line.bottom(), area.bottom());
    }
}
