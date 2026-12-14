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

/// Vim のモードから決まる塗り方とカーソルの形で、本文の型の選択を描く（Shell の代わり）
fn shown(vim: &Harness) -> DrawList {
    let buffer = vim.buffer();
    render(
        &ViewInput {
            shape: vim.selection_shape(),
            cursor_shape: vim.cursor_shape(),
            ..input(buffer.text(), buffer.selections())
        },
        Scroll::default(),
        &screen(4, SoftWrap::On),
    )
}

/// 描いたカーソルの位置と四角（矩形選択でも 1 つだけ。Visual モードはブロック）
fn drawn_cursor(list: &DrawList) -> (usize, Rect) {
    assert_eq!(list.cursors.len(), 1, "{:?}", list.cursors);
    let cursor = list.cursors[0];
    assert_eq!(cursor.shape, CursorShape::Block);
    (cursor.offset, cursor.rect)
}

/// 左上と幅（高さは行の高さ）の四角
fn cell(x: f32, y: f32, width: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height: 20.0,
    }
}

/// 輪郭ごとの、頂点を囲む四角（左, 上, 右, 下）
fn each_bounds(list: &DrawList) -> Vec<(f32, f32, f32, f32)> {
    list.selections
        .iter()
        .map(|contour| bounds(std::slice::from_ref(contour)))
        .collect()
}

/// `v` で選んだ選択は、カーソルの文字（全角は 2 マス）まで塗り、カーソルをその文字の上に描く。改行をまたぐ行は、
/// 改行の分（空白の半分）まで塗る。読む関数が返す範囲は、エディタの形（カーソルの文字の後ろまで）
#[test]
fn v_paints_through_the_cursor_character() {
    let mut vim = Harness::new("a|bc\nあいう");
    vim.keys("vj");
    let list = shown(&vim);
    assert_eq!(vim.selection_shape(), SelectionShape::Inclusive);
    assert_eq!(drawn_cursor(&list), (4, cell(0.0, 20.0, 20.0)));
    assert_eq!(each_bounds(&list), [(0.0, 0.0, 35.0, 40.0)]);
    assert_eq!(vim.selection(), 1..7);
    assert_eq!(vim.shown_cursor(), 4);
}

/// `vk` で上へ選ぶと、カーソルは上の行の文字にあり、選び始めた文字まで塗る
#[test]
fn vk_puts_the_cursor_on_the_upper_character() {
    let mut vim = Harness::new("abc\nd|ef");
    vim.keys("vk");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (1, cell(10.0, 0.0, 10.0)));
    assert_eq!(each_bounds(&list), [(0.0, 0.0, 35.0, 40.0)]);
    assert_eq!(vim.selection(), 1..6);
}

/// `vh` で左へ選ぶと、カーソルは左の文字にあり、選び始めた文字まで塗る
#[test]
fn vh_puts_the_cursor_on_the_left_character() {
    let mut vim = Harness::new("ab|cd");
    vim.keys("vh");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (1, cell(10.0, 0.0, 10.0)));
    assert_eq!(each_bounds(&list), [(10.0, 0.0, 30.0, 20.0)]);
    assert_eq!(vim.selection(), 1..3);
}

/// `v$` は行の終わりの改行まで選び、カーソルを改行の所（空白 1 つ分）に描く
#[test]
fn v_to_the_line_end_paints_the_newline() {
    let mut vim = Harness::new("a|bc\nd");
    vim.keys("v$");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (3, cell(30.0, 0.0, 10.0)));
    assert_eq!(each_bounds(&list), [(10.0, 0.0, 35.0, 20.0)]);
    assert_eq!(vim.selection(), 1..4);
}

/// 空の行へ選ぶと、その行の改行を塗り、カーソルを行の頭に描く
#[test]
fn v_onto_an_empty_line_paints_its_newline() {
    let mut vim = Harness::new("a|b\n\ncd");
    vim.keys("vj");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (3, cell(0.0, 20.0, 10.0)));
    // 2 行の塗る所は横に重ならないので、輪郭は行ごと
    assert_eq!(
        each_bounds(&list),
        [(10.0, 0.0, 25.0, 20.0), (0.0, 20.0, 5.0, 40.0)]
    );
    assert_eq!(vim.selection(), 1..4);
}

/// 全角の文字は、文字ごと塗り、カーソルも 2 マスで描く
#[test]
fn v_over_wide_characters_paints_whole_characters() {
    let mut vim = Harness::new("|あいう");
    vim.keys("vl");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (3, cell(20.0, 0.0, 20.0)));
    assert_eq!(each_bounds(&list), [(0.0, 0.0, 40.0, 20.0)]);
    assert_eq!(vim.selection(), 0..6);
}

/// `V` で選んだ選択は、両端の行の全部（改行まで）を塗り、その次の行は塗らない。カーソルは Vim のカーソルの文字
#[test]
fn big_v_paints_whole_lines_without_the_next_one() {
    let mut vim = Harness::new("ab\n|cd\nef\ngh");
    vim.keys("Vj");
    let list = shown(&vim);
    assert_eq!(vim.selection_shape(), SelectionShape::Lines);
    assert_eq!(drawn_cursor(&list), (6, cell(0.0, 40.0, 10.0)));
    assert_eq!(each_bounds(&list), [(0.0, 20.0, 25.0, 60.0)]);
    assert_eq!(vim.selection(), 3..9);
}

/// `Vk` で上へ選ぶと、カーソルは上の行の Vim のカーソルの文字にある
#[test]
fn big_vk_puts_the_cursor_on_the_upper_line() {
    let mut vim = Harness::new("ab\ncd\ne|f");
    vim.keys("Vk");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (4, cell(10.0, 20.0, 10.0)));
    assert_eq!(each_bounds(&list), [(0.0, 20.0, 25.0, 60.0)]);
    assert_eq!(vim.selection(), 3..8);
}

/// 矩形選択は、行ごとに矩形の左右の端の文字まで塗る。カーソルは 1 つで、Vim のカーソルの行の文字の上
#[test]
fn ctrl_v_paints_each_line_with_one_cursor() {
    let mut vim = Harness::new("a|bc\nabc\nabc");
    vim.keys("<C-v>jl");
    let list = shown(&vim);
    assert_eq!(vim.selection_shape(), SelectionShape::Block);
    assert_eq!(drawn_cursor(&list), (6, cell(20.0, 20.0, 10.0)));
    assert_eq!(
        each_bounds(&list),
        [(10.0, 0.0, 30.0, 20.0), (10.0, 20.0, 30.0, 40.0)]
    );
    assert_eq!(vim.block_selections(), [1..3, 5..7]);
    assert_eq!(vim.selection(), 1..3, "Vim に渡すのは上の行の範囲");
}

/// 左上へ広げた矩形選択は、カーソルを上の行の左端の文字に描く
#[test]
fn ctrl_v_up_and_left_puts_the_cursor_on_the_upper_left() {
    let mut vim = Harness::new("abc\nab|c");
    vim.keys("<C-v>kh");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (1, cell(10.0, 0.0, 10.0)));
    assert_eq!(
        each_bounds(&list),
        [(10.0, 0.0, 30.0, 20.0), (10.0, 20.0, 30.0, 40.0)]
    );
    assert_eq!(vim.block_selections(), [1..3, 5..7]);
}

/// 矩形選択の左右の端は、行ごとに Vim の決まりの列（書記素の数）で決まる。`j` で全角の文字に入ったカーソルは
/// その文字の列（0）になり、矩形は列 0 から 1。全角の行は文字を丸ごと塗るので、画面の上で端がそろわない
#[test]
fn ctrl_v_over_wide_characters_paints_whole_characters() {
    let mut vim = Harness::new("a|bc\nあいう");
    vim.keys("<C-v>j");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (4, cell(0.0, 20.0, 20.0)));
    assert_eq!(
        each_bounds(&list),
        [(0.0, 0.0, 20.0, 20.0), (0.0, 20.0, 40.0, 40.0)]
    );
    assert_eq!(vim.block_selections(), [0..2, 4..10]);
}

/// 矩形に届かない短い行（空の行）は塗らない。カーソルの行は塗る
#[test]
fn ctrl_v_skips_lines_that_do_not_reach_the_block() {
    let mut vim = Harness::new("a|bc\n\nabc");
    vim.keys("<C-v>jj");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (6, cell(10.0, 40.0, 10.0)));
    assert_eq!(
        each_bounds(&list),
        [(10.0, 0.0, 20.0, 20.0), (10.0, 40.0, 20.0, 60.0)]
    );
    assert_eq!(vim.block_selections(), [1..2, 6..7]);
}

/// カーソルが空の行にある矩形選択も、カーソルはその行に描く（その行の選択はカーソルの所だけで、改行の分を塗る）。
/// Vim に渡す範囲は、矩形に届く行だけ
#[test]
fn ctrl_v_with_the_cursor_on_an_empty_line_draws_the_cursor_there() {
    let mut vim = Harness::new("a|bc\n\nabc");
    vim.keys("<C-v>j");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (4, cell(0.0, 20.0, 10.0)));
    assert_eq!(
        each_bounds(&list),
        [(0.0, 0.0, 20.0, 20.0), (0.0, 20.0, 5.0, 40.0)]
    );
    assert_eq!(vim.selection(), 0..2);
    assert_eq!(vim.block_selections(), [vim.selection()]);
}

/// 行末まで（`$`）の矩形選択は、どの行も行の終わりまで塗る。カーソルは、Vim のカーソルのある行の終わり
#[test]
fn ctrl_v_to_the_line_ends_paints_each_line_to_its_end() {
    let mut vim = Harness::new("a|bc\nabcd");
    vim.keys("<C-v>j$");
    let list = shown(&vim);
    assert_eq!(drawn_cursor(&list), (8, cell(40.0, 20.0, 10.0)));
    assert_eq!(
        each_bounds(&list),
        [(10.0, 0.0, 30.0, 20.0), (10.0, 20.0, 40.0, 40.0)]
    );
    assert_eq!(vim.block_selections(), [1..3, 5..8]);
}
