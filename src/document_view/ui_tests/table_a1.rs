//! 表のセルの名前（A1 の書き方）: 列の見出しは A, B, C …（ステータスバーの位置 `B3` は `status_position`）。
//!
//! 名前の読み書きは `zz_core::sheet::a1` のテストで確かめている。ここでは画面に出す文字を確かめる。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{PEOPLE, big, keys, open, table};
use crate::actions::OpenSort;
use crate::test_support::act;

fn heads(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, DocumentView::table_column_heads)
}

#[gpui_kit::test]
fn column_heads_are_letters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "wide.csv", &big(3, 30), table);
    let expected: Vec<String> = ('A'..='Z')
        .map(String::from)
        .chain(["AA", "AB", "AC", "AD"].map(String::from))
        .collect();
    assert_eq!(heads(&view, cx), expected);
}

/// 並べ替えバーでは列を英字でも指せ、打っている鍵の印は列の名前のあとに付く
#[gpui_kit::test]
fn sort_marks_follow_the_letters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    keys(cx, "-B a");
    assert_eq!(heads(&view, cx), ["A ②↑", "B ①↓"]);
}
