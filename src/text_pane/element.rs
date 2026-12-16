//! 描画: 本文の画面の `Element`。Core の描くものの列（`DrawList`）を、下から次の順に GPUI の描画の API に渡す。
//!
//! 1. 背景・ガターの背景・現在行の背景・行の飾りの背景（`paint_quad`。行の飾りの背景は薄いので、現在行の上に
//!    重ねても現在行が透けて見える）
//! 2. 変わった文字の塗り（`paint_quad`）・検索の一致の輪郭・選択の輪郭（`paint_path`。一致は選択の下）と、
//!    字下げの線（`paint_quad`）
//! 3. 文字（配置した行の `paint`。画面の行の左右の端の外は切る）と、IME の変換中の文字の下線（`paint_quad`）
//! 4. 不可視文字の記号（[`super::invisibles`]）
//! 5. 行番号か行の飾りの欄（配置した行の `paint`。番号は右にそろえ、記号は左にそろえる）と、変更箇所の印
//!    （`paint_quad`。四角は Core が決める）
//! 6. カーソル（`paint_quad`。ブロックカーソルは、四角の上に書記素を背景の色で描く。編集するタブの画面だけ）
//! 7. ルーラー（縦のスクロールバーの溝の変更箇所のマーク）と、縦と横のスクロールバーのつまみ（`paint_quad`。
//!    スクロールを受ける画面だけ。ルーラーはいつも描き、つまみは出しているときだけ、その濃さで描く）
//!
//! 色は描くたびにテーマから読む。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, ContentMask, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, LayoutId, PathBuilder, Pixels, Point, Style, TextAlign, Window, fill,
    point, px, relative, size,
};
use zz_core::layout::cursor::CursorFrame;
use zz_core::layout::outline::{Contour, Segment, Sweep};
use zz_core::layout::view::{ChangeKind, GuideRole, MarkKind, MatchKind, Rect};

use super::input::{self, Reach, TRACK_WIDTH};
use super::invisibles::paint_invisibles;
use super::{Frame, Look, RIGHT_PADDING, TOP_PADDING, TextPane};
use crate::diff_colors::DiffColors;

/// つまみの幅（px。溝の真ん中に置く）
const THUMB_WIDTH: f32 = 6.0;

/// 本文の画面を描く要素
pub(super) struct TextElement {
    pane: Entity<TextPane>,
}

impl TextElement {
    pub(super) fn new(pane: Entity<TextPane>) -> Self {
        Self { pane }
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = (Frame, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let look = Look::current(window, cx);
        let frame = self
            .pane
            .update(cx, |pane, cx| pane.frame(bounds, &look, window, cx));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        (frame, hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        (frame, hitbox): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let colors = Colors::current(cx);
        let origin = point(
            bounds.left() + px(frame.gutter.width),
            bounds.top() + px(TOP_PADDING),
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_backgrounds(window, bounds, origin, frame, &colors);
            let text_area =
                Bounds::from_corners(point(origin.x, bounds.top()), bounds.bottom_right());
            window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
                for fill in &frame.list.fills {
                    paint_rect(window, origin, fill.rect, colors.diff.fill(fill.kind));
                }
                for found in &frame.list.matches {
                    let color = match found.kind {
                        MatchKind::Current => colors.current_match,
                        MatchKind::Other => colors.other_match,
                    };
                    paint_contours(window, origin, &found.contours, color);
                }
                paint_contours(window, origin, &frame.list.selections, colors.selection);
                paint_guides(window, origin, frame, &colors);
                paint_text(window, bounds, origin, frame, cx);
                paint_composition(window, origin, frame, colors.text);
                if let Some(marks) = &frame.marks {
                    paint_invisibles(
                        window,
                        origin,
                        marks,
                        &frame.list.invisibles,
                        frame.line_height,
                        cx,
                    );
                }
            });
            paint_numbers(window, bounds, origin, frame, cx);
            paint_labels(window, bounds, origin, frame, cx);
            paint_change_marks(window, bounds, origin, frame, &colors);
            if frame.reach == Reach::Editing {
                window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
                    paint_cursors(window, origin, frame, colors.caret, cx);
                });
            }
            if frame.reach != Reach::Wheel {
                paint_ruler(window, bounds, frame, &colors);
                paint_thumbs(window, bounds, origin.x, frame, colors.thumb);
            }
        });
        input::listen(&self.pane, hitbox, frame.reach, window);
    }
}

/// テーマから読む色
struct Colors {
    background: Hsla,
    gutter: Option<Hsla>,
    current_line: Option<Hsla>,
    selection: Hsla,
    /// 検索の一致（今いる一致は `current_match`）
    current_match: Hsla,
    other_match: Hsla,
    thumb: Hsla,
    caret: Hsla,
    /// 文字の色（IME の変換中の文字の下線）
    text: Hsla,
    /// 字下げの線（カーソルのある塊の線は `active_guide`）
    guide: Hsla,
    active_guide: Hsla,
    /// 変更箇所の印（足した・変えた・消した）
    added: Hsla,
    modified: Hsla,
    removed: Hsla,
    /// 差分の一覧の行の背景と変わった文字の塗り
    diff: DiffColors,
}

impl Colors {
    /// 変更の種類の色
    const fn change(&self, kind: ChangeKind) -> Hsla {
        match kind {
            ChangeKind::Added => self.added,
            ChangeKind::Modified => self.modified,
            ChangeKind::Removed => self.removed,
        }
    }
}

impl Colors {
    fn current(cx: &App) -> Self {
        let theme = cx.theme();
        let style = &theme.highlight_theme.style;
        Self {
            background: crate::highlight::editor_background(cx),
            gutter: style.editor_gutter_background,
            current_line: style.editor_active_line,
            selection: theme.selection,
            current_match: theme.warning.opacity(CURRENT_MATCH_OPACITY),
            other_match: theme.warning.opacity(MATCH_OPACITY),
            thumb: theme.scrollbar_thumb,
            caret: theme.caret,
            text: theme.foreground,
            guide: theme.border.opacity(GUIDE_OPACITY),
            active_guide: theme.muted_foreground.opacity(ACTIVE_GUIDE_OPACITY),
            added: theme.success,
            modified: theme.warning,
            removed: theme.danger,
            diff: DiffColors::current(cx),
        }
    }
}

/// 背景・ガターの背景・現在行の背景・行の飾りの背景（現在行と行の飾りの背景は、ガターから右の空きの手前まで）
fn paint_backgrounds(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    frame: &Frame,
    colors: &Colors,
) {
    window.paint_quad(fill(bounds, colors.background));
    if let Some(gutter) = colors.gutter {
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin,
                size(px(frame.gutter.width), bounds.size.height),
            ),
            gutter,
        ));
    }
    let band = |y: f32, height: f32| {
        Bounds::new(
            point(bounds.left(), origin.y + px(y)),
            size(bounds.size.width - px(RIGHT_PADDING), px(height)),
        )
    };
    if let (Some(rect), Some(color)) = (frame.list.current_line, colors.current_line) {
        window.paint_quad(fill(band(rect.y, rect.height), color));
    }
    let height = f32::from(frame.line_height);
    for row in &frame.list.rows {
        if let Some(color) = row
            .label
            .and_then(|label| colors.diff.row(label.background))
        {
            window.paint_quad(fill(band(row.y, height), color));
        }
    }
}

/// 本文の左上 `origin` からの四角 `rect` を塗る
fn paint_rect(window: &mut Window, origin: Point<Pixels>, rect: Rect, color: Hsla) {
    window.paint_quad(fill(
        Bounds::new(
            point(origin.x + px(rect.x), origin.y + px(rect.y)),
            size(px(rect.width), px(rect.height)),
        ),
        color,
    ));
}

/// 輪郭の列を 1 つの `Path` にして、1 回塗る（輪郭どうしは重ならないので、塗りの規則によらない）
fn paint_contours(window: &mut Window, origin: Point<Pixels>, contours: &[Contour], color: Hsla) {
    if contours.is_empty() {
        return;
    }
    let at = |p: zz_core::layout::outline::Point| point(origin.x + px(p.x), origin.y + px(p.y));
    let mut builder = PathBuilder::fill();
    for contour in contours {
        builder.move_to(at(contour.start));
        for segment in &contour.segments {
            match *segment {
                Segment::Line { to } => builder.line_to(at(to)),
                Segment::Arc { to, radius, sweep } => builder.arc_to(
                    point(px(radius), px(radius)),
                    px(0.),
                    false,
                    // y が下へ増える画面では、向きの旗が立った円弧は時計回り（SVG と同じ）
                    sweep == Sweep::Clockwise,
                    at(to),
                ),
            }
        }
        builder.close();
    }
    // 道筋を作れない（点が数でない）ときは塗らない
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// 検索の一致に重ねる色（テーマの注意の色）の濃さ
const MATCH_OPACITY: f32 = 0.35;

/// 今いる一致に重ねる色の濃さ（ほかの一致より濃くする）
const CURRENT_MATCH_OPACITY: f32 = 0.6;

/// 字下げの線の濃さ（枠の色に掛ける）
const GUIDE_OPACITY: f32 = 0.85;

/// カーソルのある塊の字下げの線の濃さ（薄い文字の色に掛ける）
const ACTIVE_GUIDE_OPACITY: f32 = 0.6;

/// 字下げの線（四角は Core が決める）
fn paint_guides(window: &mut Window, origin: Point<Pixels>, frame: &Frame, colors: &Colors) {
    for guide in &frame.list.indent_guides {
        let color = match guide.role {
            GuideRole::Active => colors.active_guide,
            GuideRole::Other => colors.guide,
        };
        let rect = guide.rect;
        window.paint_quad(fill(
            Bounds::new(
                point(origin.x + px(rect.x), origin.y + px(rect.y)),
                size(px(rect.width), px(rect.height)),
            ),
            color,
        ));
    }
}

/// 文字。画面の行ごとに、行の左右の端の外を切って描く（折り返した続きの画面の行は、行の全体をずらして描く）
fn paint_text(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    frame: &Frame,
    cx: &mut App,
) {
    for (row, shapes) in frame.list.rows.iter().zip(&frame.rows) {
        let y = origin.y + px(row.y);
        let clip = Bounds::from_corners(
            point(origin.x + px(row.left), bounds.top()),
            point(origin.x + px(row.right), bounds.bottom()),
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for (x, line) in &shapes.pieces {
                // 描けなかった文字列（グリフを読めない）は飛ばす
                let _ = line.paint(
                    point(origin.x + px(*x), y),
                    frame.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        });
    }
}

/// 行番号（行番号の列の右端にそろえる）
fn paint_numbers(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    frame: &Frame,
    cx: &mut App,
) {
    let right = bounds.left() + px(frame.gutter.numbers_right);
    for (row, shapes) in frame.list.rows.iter().zip(&frame.rows) {
        if let Some(number) = &shapes.number {
            let _ = number.paint(
                point(right - number.width, origin.y + px(row.y)),
                frame.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

/// 行の飾りの欄（変更前・変更後の行番号は欄の右端にそろえ、記号は欄の左端から）。位置はガターが決める
fn paint_labels(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    frame: &Frame,
    cx: &mut App,
) {
    let Some(edges) = frame.gutter.labels else {
        return;
    };
    let left = bounds.left();
    for (row, shapes) in frame.list.rows.iter().zip(&frame.rows) {
        let y = origin.y + px(row.y);
        let labels = &shapes.labels;
        let placed = [
            (&labels.old, Edge::Right(edges.old_right)),
            (&labels.new, Edge::Right(edges.new_right)),
            (&labels.sign, Edge::Left(edges.sign_left)),
        ];
        for (shaped, edge) in placed {
            let Some(shaped) = shaped else {
                continue;
            };
            let x = match edge {
                Edge::Right(right) => left + px(right) - shaped.width,
                Edge::Left(at) => left + px(at),
            };
            let _ = shaped.paint(
                point(x, y),
                frame.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

/// 欄の文字列をそろえる端（画面の左端からの px）
#[derive(Clone, Copy)]
enum Edge {
    Right(f32),
    Left(f32),
}

/// 変更箇所の印（行番号の左の帯。四角は Core が決める）。消した所の印は角を丸める
fn paint_change_marks(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    frame: &Frame,
    colors: &Colors,
) {
    for mark in &frame.list.gutter {
        let Some(rect) = frame.gutter.mark(mark) else {
            continue;
        };
        let quad = fill(
            Bounds::new(
                point(bounds.left() + px(rect.x), origin.y + px(rect.y)),
                size(px(rect.width), px(rect.height)),
            ),
            colors.change(mark.kind),
        );
        window.paint_quad(match mark.kind {
            ChangeKind::Removed => quad.corner_radii(px(rect.width / 2.0)),
            ChangeKind::Added | ChangeKind::Modified => quad,
        });
    }
}

/// ルーラー: スクロールバーの溝の変更箇所のマーク（変更の種類の色）と、検索バーの一致のマーク（本文の一致の塗りと
/// 同じ色）。四角は Core が決める（不透明な色の種類は、重なるマークを 1 つの四角にまとめて描く）
fn paint_ruler(window: &mut Window, bounds: Bounds<Pixels>, frame: &Frame, colors: &Colors) {
    let track = input::track(bounds);
    let color = |kind| match kind {
        MarkKind::Change(kind) => colors.change(kind),
        MarkKind::Match => colors.other_match,
    };
    let marks = frame.list.scrollbar.ruler(
        f32::from(track.size.width),
        f32::from(track.size.height),
        |kind| color(kind).a >= 1.0,
    );
    for mark in marks {
        let color = color(mark.kind);
        let rect = mark.rect;
        window.paint_quad(fill(
            Bounds::new(
                point(track.left() + px(rect.x), track.top() + px(rect.y)),
                size(px(rect.width), px(rect.height)),
            ),
            color,
        ));
    }
}

/// カーソル。四角（ブロック・縦線・下線）は Core が決め、そのとおりに塗る。ブロックは書記素を背景の色で上に描く。点滅の見え方
/// （Core の `CursorFrame`）の濃さは色の濃さに掛け、高さの割合は四角の高さに掛けて上下の真ん中にそろえる。消えて
/// いれば描かない。見え方が変わっている間（薄い・縮んでいる）は、ブロックの上の書記素を描かない（下の文字が透けて
/// 見える）
fn paint_cursors(
    window: &mut Window,
    origin: Point<Pixels>,
    frame: &Frame,
    color: Hsla,
    cx: &mut App,
) {
    for (cursor, glyph) in frame.list.cursors.iter().zip(&frame.glyphs) {
        let look = cursor.frame;
        if look.is_hidden() {
            continue;
        }
        let rect = cursor.rect;
        let (x, y) = (origin.x + px(rect.x), origin.y + px(rect.y));
        let scaled = rect.height * look.scale;
        let top = (rect.height - scaled) / 2.0;
        window.paint_quad(fill(
            Bounds::new(point(x, y + px(top)), size(px(rect.width), px(scaled))),
            color.opacity(look.opacity),
        ));
        if look != CursorFrame::VISIBLE {
            continue;
        }
        if let Some(glyph) = glyph {
            let _ = glyph.paint(
                point(x, y),
                frame.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

/// IME の変換中の文字の下線（四角は Core が決める）
fn paint_composition(window: &mut Window, origin: Point<Pixels>, frame: &Frame, color: Hsla) {
    for rect in &frame.list.composition {
        window.paint_quad(fill(
            Bounds::new(
                point(origin.x + px(rect.x), origin.y + px(rect.y)),
                size(px(rect.width), px(rect.height)),
            ),
            color,
        ));
    }
}

/// スクロールバーのつまみ（溝に収まらない分があり、消えきっていないときだけ。濃さは色の濃さに掛ける）。縦の
/// つまみは右の溝の真ん中に縦に、横のつまみは下の溝（本文の左端 `text_left` から）の真ん中に横に置く
fn paint_thumbs(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    text_left: Pixels,
    frame: &Frame,
    color: Hsla,
) {
    let inset = px((TRACK_WIDTH - THUMB_WIDTH) / 2.0);
    let vertical = frame.list.scrollbar.thumb;
    if frame.thumbs.vertical > 0.0 && !vertical.fills_track() {
        let track = input::track(bounds);
        let span = vertical.span(f32::from(track.size.height));
        paint_thumb(
            window,
            Bounds::new(
                point(track.left() + inset, track.top() + px(span.start)),
                size(px(THUMB_WIDTH), px(span.end - span.start)),
            ),
            color.opacity(frame.thumbs.vertical),
        );
    }
    if let Some(sideways) = frame.list.sideways
        && frame.thumbs.sideways > 0.0
    {
        let track = input::sideways_track(bounds, text_left);
        let span = sideways.thumb.span(f32::from(track.size.width));
        paint_thumb(
            window,
            Bounds::new(
                point(track.left() + px(span.start), track.top() + inset),
                size(px(span.end - span.start), px(THUMB_WIDTH)),
            ),
            color.opacity(frame.thumbs.sideways),
        );
    }
}

/// つまみ 1 本（角を丸めた四角）
fn paint_thumb(window: &mut Window, thumb: Bounds<Pixels>, color: Hsla) {
    window.paint_quad(fill(thumb, color).corner_radii(px(THUMB_WIDTH / 2.0)));
}
