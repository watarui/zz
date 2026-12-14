//! キーを入れたあとの本文の型から、描くものの列（[`crate::layout::view`]）を作る。
//!
//! 位置の表は、半角を 1 マス・全角を 2 マス（1 マス 10 px、行の高さ 20 px）で作る
//! （[`crate::layout::view::testing`]）。

use super::Harness;
use crate::layout::cache::LayoutCache;
use crate::layout::scroll::testing::screen;
use crate::layout::scroll::{Scroll, SoftWrap, follow};
use crate::layout::view::testing::{bounds, input, measure_all, render, rows};
use crate::layout::view::{CursorShape, DrawList, Rect, SelectionShape, ViewInput, view};
use crate::text::{RopeText, Selections};

/// Normal モードの本文の状態: 選択は空のカーソルなので塗らず、カーソルはブロック
fn normal<'a>(text: &'a RopeText, selections: &'a Selections) -> ViewInput<'a, RopeText> {
    ViewInput {
        cursor_shape: CursorShape::Block,
        ..input(text, selections)
    }
}

/// 高さ `rows` 行の画面で、カーソルが見えるようにスクロール位置を動かして描く（Shell の代わり）
fn follow_and_render(vim: &Harness, rows: u16) -> (Scroll, DrawList) {
    let buffer = vim.buffer();
    let input = normal(buffer.text(), buffer.selections());
    let screen = screen(rows, SoftWrap::On);
    let mut cache = LayoutCache::default();
    measure_all(&input, Scroll::default(), &screen, &mut cache);
    let cursor = buffer.selections().primary().head();
    let scroll = follow(Scroll::default(), cursor, buffer.text(), &screen, &cache);
    measure_all(&input, scroll, &screen, &mut cache);
    (scroll, view(&input, scroll, &screen, &cache, 0))
}

/// `jl` で動いたカーソルは、全角の字の上に 2 マスの幅で描く。現在行もその行
#[test]
fn a_motion_moves_the_drawn_cursor() {
    let mut vim = Harness::new("|abc\nあいう");
    vim.keys("jl");
    let buffer = vim.buffer();
    let list = render(
        &normal(buffer.text(), buffer.selections()),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    let cursor = list.cursors[0];
    assert_eq!(
        (cursor.offset, cursor.rect),
        (
            7,
            Rect {
                x: 20.0,
                y: 20.0,
                width: 20.0,
                height: 20.0
            }
        )
    );
    assert_eq!(list.current_line.map(|rect| rect.y), Some(20.0));
    assert_eq!(list.selections, []);
}

/// 下へ動いたら、カーソルの下に余白（5 行の画面では 2 行）を空けて見える所を描く
#[test]
fn moving_down_scrolls_the_drawn_lines() {
    let mut vim = Harness::new(&format!("|{}", "x\n".repeat(30)));
    vim.keys("20j");
    let (scroll, list) = follow_and_render(&vim, 5);
    assert_eq!(scroll.top.line, 18);
    let lines: Vec<(usize, Option<usize>)> = rows(&list)
        .into_iter()
        .map(|(line, _, _, number, _)| (line, number))
        .collect();
    assert_eq!(
        lines,
        [
            (18, Some(19)),
            (19, Some(20)),
            (20, Some(21)),
            (21, Some(22)),
            (22, Some(23))
        ]
    );
    assert_eq!(list.cursors[0].rect.y, 40.0);
}

/// `gj` は描いた折り返しの画面の行で動き、カーソルは続きの画面の行の頭に描く
#[test]
fn gj_moves_over_the_drawn_rows() {
    let mut vim = Harness::new(&format!("a|{}\nb", "a".repeat(44)));
    let screen = screen(3, SoftWrap::On);
    let mut cache = LayoutCache::default();
    {
        let buffer = vim.buffer();
        measure_all(
            &normal(buffer.text(), buffer.selections()),
            Scroll::default(),
            &screen,
            &mut cache,
        );
    }
    vim.wrap = Some(Box::new(cache.clone()));
    vim.keys("gj");
    let buffer = vim.buffer();
    let list = view(
        &normal(buffer.text(), buffer.selections()),
        Scroll::default(),
        &screen,
        &cache,
        0,
    );
    let cursor = list.cursors[0];
    assert_eq!(
        (cursor.offset, cursor.rect.x, cursor.rect.y),
        (21, 10.0, 20.0)
    );
    assert_eq!(rows(&list).len(), 3);
}

/// Visual モードの選択は、本文の型の選択の範囲（カーソルの字まで入った範囲）をそのまま塗る。ここで確かめるのは
/// 選択の形だけ（Visual モードのカーソルは、本文の型の選択の端でなく、Vim の `visual_head` の所にある）
#[test]
fn a_visual_selection_is_drawn_from_the_buffer() {
    let mut vim = Harness::new("a|bc\nあいう");
    vim.keys("vj");
    let buffer = vim.buffer();
    let list = render(
        &ViewInput {
            shape: SelectionShape::Exclusive,
            ..normal(buffer.text(), buffer.selections())
        },
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(vim.selection(), 1..7);
    assert_eq!(list.selections.len(), 1);
    assert_eq!(bounds(&list.selections), (0.0, 0.0, 35.0, 40.0));
}
