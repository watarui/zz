//! テストで使う: 描くものの列を作って読むヘルパー。位置の表は、半角を 1 マス・全角を 2 マス（1 マス 10 px）で作る

use std::ops::Range;

use super::{
    CursorDisplay, CursorShape, DrawList, IndentGuides, Invisibles, SelectionShape, ViewInput,
    plan, view,
};
use crate::config::CursorBlinking;
use crate::layout::cache::LayoutCache;
use crate::layout::cache::testing::measure_piece;
use crate::layout::outline::{Contour, Point, Segment};
use crate::layout::scroll::{Screen, Scroll};
use crate::text::history::EmptyLastLine;
use crate::text::{Selections, TextSource};

/// 選択の外は既定（塗り方は `anchor` と `head` の間だけ・縦線のカーソルを描く・点滅しない・終わりの空の行も描く・ほかは空）
/// の本文の状態
pub(crate) fn input<'a, T: TextSource + ?Sized>(
    text: &'a T,
    selections: &'a Selections,
) -> ViewInput<'a, T> {
    ViewInput {
        text,
        selections,
        shape: SelectionShape::Exclusive,
        cursor_shape: CursorShape::Bar,
        blinking: CursorBlinking::Solid,
        cursor_display: CursorDisplay::Shown,
        composition: &[],
        matches: &[],
        current_match: None,
        ruler_matches: &[],
        changes: &[],
        invisibles: Invisibles::Hidden,
        indent_guides: IndentGuides::Hidden,
        empty_last_line: EmptyLastLine::Counted,
        row_labels: None,
        fills: &[],
    }
}

/// 測ってほしい文字列がなくなるまで測る（Shell の代わり）
pub(crate) fn measure_all<T: TextSource + ?Sized>(
    input: &ViewInput<'_, T>,
    scroll: Scroll,
    screen: &Screen,
    cache: &mut LayoutCache,
) {
    for _ in 0..20 {
        for piece in &plan(input, scroll, screen, cache) {
            measure_piece(cache, piece, screen);
        }
    }
    assert_eq!(plan(input, scroll, screen, cache), [], "plan が終わらない");
}

/// 空のキャッシュから測って描く
pub(crate) fn render<T: TextSource + ?Sized>(
    input: &ViewInput<'_, T>,
    scroll: Scroll,
    screen: &Screen,
) -> DrawList {
    let mut cache = LayoutCache::default();
    measure_all(input, scroll, screen, &mut cache);
    view(input, scroll, screen, &cache, 0)
}

/// 画面の行の（行, バイトの範囲, 上端, 行番号, 文字列の左端）
pub(crate) type RowSummary = (usize, Range<usize>, f32, Option<usize>, Vec<f32>);

pub(crate) fn rows(list: &DrawList) -> Vec<RowSummary> {
    list.rows
        .iter()
        .map(|row| {
            let xs = row.pieces.iter().map(|piece| piece.x).collect();
            (row.line, row.bytes.clone(), row.y, row.number, xs)
        })
        .collect()
}

/// 輪郭の頂点を囲む四角（左, 上, 右, 下）
pub(crate) fn bounds(contours: &[Contour]) -> (f32, f32, f32, f32) {
    let points: Vec<Point> = contours
        .iter()
        .flat_map(|contour| {
            std::iter::once(contour.start).chain(contour.segments.iter().map(Segment::to))
        })
        .collect();
    let fold = |pick: fn(&Point) -> f32, min: bool| {
        points
            .iter()
            .map(pick)
            .reduce(|a, b| if min { a.min(b) } else { a.max(b) })
            .unwrap_or(f32::NAN)
    };
    (
        fold(|point| point.x, true),
        fold(|point| point.y, true),
        fold(|point| point.x, false),
        fold(|point| point.y, false),
    )
}
