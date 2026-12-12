//! 選択の角を丸く見せる。
//!
//! エディタコンポーネントは選択を角ばった形で文字の下に塗り、形を変える口を持たない。そこでエディタコンポーネントが塗ったあとに、角の外側へ
//! 小さな扇形を重ねる（形は `zz-core` の [`selection::corners`]）。凸の角は背景の色で削り、凹の角は選択の色で
//! 埋める。扇形は行の高さの 15% ほどなので、重ねても文字にはまずかからない。
//!
//! 行ごとの選択の左右の端は、エディタコンポーネントが配置した位置（`range_to_bounds`）を読んで求める。折り返した行は、
//! 表示行が変わる位置を二分探索で探す。位置を尋ねる手間は行頭からの長さに比例するので、長い行が見えている間は
//! 丸めない（[`shows_long_line`]）。

use std::ops::Range;

use gpui_kit::base::input::{EditorState, RopeExt as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, Bounds, ContentMask, Context, Hsla, IntoElement as _, PathBuilder, Pixels, Point,
    Styled as _, Window, canvas, point, px,
};
use zz_core::layout::selection::{self, Edge, Paint, Span, Toward};
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::cursor::shape;
use super::layout_memo::shows_long_line;
use crate::highlight::editor_background;

/// 角の半径（行の高さに対する割合）。Zed と同じくらい
pub(super) const RADIUS_RATIO: f32 = 0.15;

/// 選択（や検索の一致）の 1 つの表示行
pub(super) struct Row {
    pub(super) span: Span,
    /// 表示行の上端（ウインドウの座標）
    pub(super) top: Pixels,
    /// エディタコンポーネントが今の行として背景を塗っている行か
    pub(super) current: bool,
    /// この表示行の文字（選んだ改行も含む）
    pub(super) cells: Range<usize>,
}

impl Row {
    /// 凸の角（[`Paint::Background`]）が重なる文字: 左の角なら最初の文字、右の角なら最後の文字の位置
    pub(super) fn corner_cell(&self, toward: Toward) -> usize {
        match toward {
            Toward::Right => self.cells.start,
            Toward::Left => self.cells.end.saturating_sub(1).max(self.cells.start),
        }
    }
}

/// 凸の角を削る地の色（エディタの背景と、今の行の背景）
#[derive(Clone, Copy)]
pub(super) struct Ground {
    pub(super) plain: Hsla,
    pub(super) current: Hsla,
}

impl Ground {
    pub(super) fn of(&self, row: &Row) -> Hsla {
        if row.current {
            self.current
        } else {
            self.plain
        }
    }
}

impl DocumentView {
    /// 選択の角に重ねる扇形を描く。選択がない・エディタコンポーネントが選択を描かないときは `None`。
    /// 表表示では呼ばない（[`DocumentView::render_body`]）
    pub(super) fn render_selection_corners(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !window.is_window_active() {
            return None;
        }
        let state = self.editor.read(cx);
        if !state.has_selection_focus(window, cx) {
            return None;
        }
        // 形ごとの範囲。矩形選択は行ごとの範囲を 1 つの形にする。複数の選択（次の同じ語など）は丸めない
        let ranges = if self.active_vim_mode() == Some(ModeKind::VisualBlock) {
            self.vim.block.clone()
        } else if state.selections().len() <= 1 {
            let range = state.selected_range();
            if range.is_empty() {
                return None;
            }
            vec![range]
        } else {
            return None;
        };
        if ranges.iter().all(Range::is_empty) {
            return None;
        }
        let block = ranges.len() > 1;

        let ground = self.corner_ground(cx);
        let selection_color = cx.theme().selection;
        let space = shape(window, " ", editor_background(cx), cx).width;
        let state = self.editor.clone();
        Some(
            canvas(
                move |_, window, cx| {
                    let _span = crate::instrument::span("selection.corners");
                    let state = state.read(cx);
                    if shows_long_line(state) {
                        return None;
                    }
                    layout_shapes(state, &ranges, block, space, window, cx)
                },
                move |_, layout, window, _| {
                    let Some((shapes, line_height, input)) = layout else {
                        return;
                    };
                    let radius = line_height * RADIUS_RATIO;
                    window.with_content_mask(Some(ContentMask { bounds: input }), |window| {
                        for rows in &shapes {
                            let spans: Vec<Span> = rows.iter().map(|row| row.span).collect();
                            for corner in selection::corners(&spans, radius.into()) {
                                let row = &rows[corner.row];
                                let color = match corner.paint {
                                    Paint::Selection => selection_color,
                                    Paint::Background => ground.of(row),
                                };
                                paint_corner(window, row, line_height, corner, color);
                            }
                        }
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }
}

impl DocumentView {
    /// 凸の角を削る地の色。エディタコンポーネントは行番号を出しているときだけ今の行に背景を塗る（Visual の間は
    /// 塗らない。[`DocumentView::current_line_mark`]）
    pub(super) fn corner_ground(&self, cx: &gpui_kit::App) -> Ground {
        let background = editor_background(cx);
        let current_line = self
            .current_line_mark(cx)
            .background
            .filter(|_| !self.is_diff_listing() && self.document.shows_line_numbers(&self.config));
        Ground {
            plain: background,
            current: current_line.map_or(background, |line| background.blend(line)),
        }
    }

    /// エディタコンポーネントが選択の色で塗っている範囲（塗っていなければ空）。矩形選択は行ごとの範囲、
    /// 複数の選択（次の同じ語など）はそのすべて
    pub(super) fn painted_selections(
        &self,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> Vec<Range<usize>> {
        let state = self.editor.read(cx);
        if !window.is_window_active() || !state.has_selection_focus(window, cx) {
            return Vec::new();
        }
        if self.active_vim_mode() == Some(ModeKind::VisualBlock) {
            self.vim.block.clone()
        } else {
            state
                .selections()
                .into_iter()
                .map(|(range, _)| range)
                .collect()
        }
    }
}

/// エディタコンポーネントが配置した位置から、形ごとの表示行と行の高さ・本文の枠を求める。
/// `block` なら `ranges` は矩形選択の行ごとの範囲で、まとめて 1 つの形にする
pub(super) fn layout_shapes(
    state: &EditorState,
    ranges: &[Range<usize>],
    block: bool,
    space: Pixels,
    window: &Window,
    cx: &gpui_kit::App,
) -> Option<(Vec<Vec<Row>>, Pixels, Bounds<Pixels>)> {
    let input = state.input_bounds();
    // 行の高さはエディタコンポーネントが配置したときのもの（行頭の位置を尋ねなくても読める）
    let line_height = state.line_height()?;
    let current_row = state.text().offset_to_point(state.cursor()).row;
    let layout = Layout {
        state,
        window,
        cx,
        space,
        line_height,
        visible: (input.top() - line_height)..input.bottom(),
    };
    let shapes = if block {
        vec![
            ranges
                .iter()
                .filter(|range| !range.is_empty())
                .flat_map(|range| layout.rows(range.clone(), current_row))
                .collect(),
        ]
    } else {
        ranges
            .iter()
            .map(|range| layout.rows(range.clone(), current_row))
            .collect()
    };
    Some((shapes, line_height, input))
}

/// 今の選択の表示行ごとの左右の端（テスト用）。角を描けないときは `None`
#[cfg(test)]
pub(super) fn selection_spans(
    state: &EditorState,
    window: &Window,
    cx: &gpui_kit::App,
) -> Option<Vec<Span>> {
    let (shapes, _, _) =
        layout_shapes(state, &[state.selected_range()], false, px(5.), window, cx)?;
    Some(shapes.into_iter().flatten().map(|row| row.span).collect())
}

/// 扇形を 1 つ塗る
fn paint_corner(
    window: &mut Window,
    row: &Row,
    line_height: Pixels,
    corner: selection::Corner,
    color: Hsla,
) {
    let mut path = PathBuilder::fill();
    add_corner(&mut path, row, line_height, corner);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// 扇形を 1 つ、形に足す（重ならない扇形は、同じ色ならまとめて 1 つの形で塗れる）
pub(super) fn add_corner(
    path: &mut PathBuilder,
    row: &Row,
    line_height: Pixels,
    corner: selection::Corner,
) {
    let radius = px(corner.radius);
    let (y, dy) = match corner.edge {
        Edge::Top => (row.top, radius),
        Edge::Bottom => (row.top + line_height, -radius),
    };
    let dx = match corner.toward {
        Toward::Right => radius,
        Toward::Left => -radius,
    };
    let at = point(px(corner.x), y);
    path.move_to(at);
    path.line_to(point(at.x + dx, at.y));
    path.curve_to(point(at.x, at.y + dy), at);
    path.close();
}

/// エディタコンポーネントが配置した位置を読む
struct Layout<'a> {
    state: &'a EditorState,
    window: &'a Window,
    cx: &'a gpui_kit::App,
    /// 選んだ改行にエディタコンポーネントが取る幅
    space: Pixels,
    line_height: Pixels,
    /// 描く表示行の上端の範囲（見えているところと、その 1 行上）
    visible: Range<Pixels>,
}

impl Layout<'_> {
    /// 位置の左上。折り返しの境目では次の表示行の頭
    fn at(&self, offset: usize) -> Option<Point<Pixels>> {
        self.state
            .range_to_bounds(&(offset..offset))
            .map(|bounds| bounds.origin)
    }

    /// `range` が見えている表示行ごとに、エディタコンポーネントが塗る選択の左右の端
    fn rows(&self, range: Range<usize>, current_row: usize) -> Vec<Row> {
        if let Some(rows) = self.single_row(&range, current_row) {
            return rows;
        }
        let text = self.state.text();
        let Some(lines) = self.state.visible_row_range() else {
            return Vec::new();
        };
        let first = text.offset_to_point(range.start).row.max(lines.start);
        let last = text
            .offset_to_point(range.end)
            .row
            .min(lines.end.saturating_sub(1));
        let mut rows = Vec::new();
        for line in first..=last {
            let (start, end) = (text.line_start_offset(line), text.line_end_offset(line));
            // エディタコンポーネントは選んだ改行に空白 1 つ分の幅を取る（空の行も）
            let newline = range.start <= end && range.end > end;
            let (from, to) = (range.start.max(start), range.end.min(end));
            if from > to || (from == to && !newline) {
                continue;
            }
            self.line_rows(from, to, newline, line == current_row, &mut rows);
        }
        rows
    }

    /// 空でなく 1 つの表示行に収まる範囲なら、その表示行（見えていなければ空）。収まらなければ `None`。
    ///
    /// 位置を読むのは 1 度だけ（両端を 1 度に読む）。エディタコンポーネントは位置を読むたびに見えている行を
    /// 頭から数えるので、見えている検索の一致が多いときに、表示行に分ける道（端ごとに読む）より速い
    fn single_row(&self, range: &Range<usize>, current_row: usize) -> Option<Vec<Row>> {
        if range.is_empty() {
            return None;
        }
        let bounds = self.state.range_to_bounds(range)?;
        // 終わりが次の表示行にあれば、高さが 2 行分以上になる（改行を含む範囲も）
        if bounds.size.height > self.line_height * 1.5 || bounds.size.width < px(0.) {
            return None;
        }
        let top = bounds.top();
        if top < self.visible.start || top > self.visible.end {
            return Some(Vec::new());
        }
        let current = self.state.text().offset_to_point(range.start).row == current_row;
        Some(vec![row(
            bounds.origin,
            bounds.right(),
            current,
            range.clone(),
        )])
    }

    /// 1 つの行（`from..to`）を折り返しの表示行に分ける
    fn line_rows(&self, from: usize, to: usize, newline: bool, current: bool, rows: &mut Vec<Row>) {
        let Some(end) = self.at(to) else {
            return;
        };
        let mut cursor = from;
        // 見えているところより上の表示行は飛ばす
        if self.at(cursor).is_some_and(|at| at.y < self.visible.start) {
            if end.y < self.visible.start {
                return;
            }
            cursor = self.first(cursor, to, |at| at.y >= self.visible.start);
        }
        while let Some(start) = self.at(cursor) {
            if start.y > self.visible.end {
                return;
            }
            if end.y <= start.y {
                let right = if newline { end.x + self.space } else { end.x };
                let last = if newline { to + 1 } else { to };
                rows.push(row(start, right, current, cursor..last));
                return;
            }
            // 次の表示行の頭と、この表示行の最後の文字
            let next = self.first(cursor, to, |at| at.y > start.y);
            let text = self.state.text();
            let last = text.floor_char_boundary(next.saturating_sub(1)).max(cursor);
            let width = text.char_at(last).map_or(px(0.), |ch| {
                shape(self.window, &ch.to_string(), Hsla::default(), self.cx).width
            });
            let right = self.at(last).map_or(start.x, |at| at.x + width);
            rows.push(row(start, right, current, cursor..next));
            cursor = next;
        }
    }

    /// `lo` より後ろ `hi` まで（文字の境目）で、`found` を満たす最初の位置。
    /// `found` は位置について単調で、`lo` では満たさず `hi` では満たすこと
    fn first(&self, mut lo: usize, mut hi: usize, found: impl Fn(Point<Pixels>) -> bool) -> usize {
        let text = self.state.text();
        loop {
            let after = lo + text.char_at(lo).map_or(1, char::len_utf8);
            if after >= hi {
                return hi;
            }
            let mid = text.floor_char_boundary(lo + (hi - lo) / 2).max(after);
            if self.at(mid).is_some_and(&found) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
    }
}

fn row(start: Point<Pixels>, right: Pixels, current: bool, cells: Range<usize>) -> Row {
    Row {
        span: Span {
            left: start.x.into(),
            right: right.into(),
        },
        top: start.y,
        current,
        cells,
    }
}
