//! 不可視文字の記号を描く。どの文字をどこに描くか（`InvisibleDraw` の列）は Core の `view` が決め、ここは記号を
//! 配置して描く。
//!
//! - 半角スペースは中点 `·` を文字の場所の真ん中に、タブは `→` を文字の場所の左端に置く（はみ出す所は切る）。色は
//!   テーマの不可視文字の色（なければ薄い文字の色）
//! - 改行は `↵` を行の終わりに置く（薄い文字の色をさらに薄く）
//! - 全角スペースと制御文字は、文字の場所を枠で囲む（薄い文字の色）
//!
//! 記号は Core の [`Invisible::symbol`] と同じ。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, Hsla, Pixels, Point, ShapedLine, SharedString,
    TextAlign, TextRun, Window, outline, point, px, size,
};
use zz_core::layout::invisibles::Invisible;
use zz_core::layout::view::{InvisibleDraw, Rect};

use super::shape::Typeface;

/// 改行の記号の濃さ（薄い文字の色に掛ける）
const NEWLINE_OPACITY: f32 = 0.6;

/// 枠の内側に入れる幅（px。上下に並んだ枠どうしが重ならないように）
const FRAME_INSET: f32 = 1.0;

/// 配置した記号（不可視文字を描くフレームだけが作る）
pub(super) struct InvisibleMarks {
    space: ShapedLine,
    tab: ShapedLine,
    newline: ShapedLine,
    /// 全角スペースと制御文字の枠の色
    frame: Hsla,
}

impl InvisibleMarks {
    pub(super) fn shape(window: &Window, typeface: &Typeface, cx: &App) -> Self {
        let theme = cx.theme();
        let blank = theme
            .highlight_theme
            .style
            .editor_invisible
            .unwrap_or(theme.muted_foreground);
        let newline = theme.muted_foreground.opacity(NEWLINE_OPACITY);
        let shape = |kind: Invisible, color: Hsla| {
            let symbol = SharedString::from(kind.symbol().to_string());
            let run = TextRun {
                len: symbol.len(),
                font: typeface.font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(symbol, typeface.size, &[run], None)
        };
        Self {
            space: shape(Invisible::Space, blank),
            tab: shape(Invisible::Tab, blank),
            newline: shape(Invisible::Newline, newline),
            frame: theme.muted_foreground,
        }
    }
}

/// 不可視文字の記号を描く（`origin` は本文の左上）
pub(super) fn paint_invisibles(
    window: &mut Window,
    origin: Point<Pixels>,
    marks: &InvisibleMarks,
    invisibles: &[InvisibleDraw],
    line_height: Pixels,
    cx: &mut App,
) {
    for found in invisibles {
        let cell = bounds_of(origin, found.rect);
        let (mark, at) = match found.kind {
            Invisible::Space => (
                &marks.space,
                point(cell.center().x - marks.space.width / 2.0, cell.top()),
            ),
            Invisible::Tab => (&marks.tab, cell.origin),
            Invisible::Newline => (&marks.newline, cell.origin),
            Invisible::FullWidthSpace | Invisible::Control(_) => {
                let inset = px(FRAME_INSET);
                let framed = Bounds::new(
                    point(cell.left(), cell.top() + inset),
                    size(cell.size.width, cell.size.height - inset * 2.0),
                );
                window.paint_quad(outline(framed, marks.frame, BorderStyle::Solid));
                continue;
            }
        };
        // 改行の記号は行の終わりの空きに置く。スペースとタブは、その文字の場所からはみ出さない
        let clip = match found.kind {
            Invisible::Newline => None,
            _ => Some(ContentMask { bounds: cell }),
        };
        window.with_content_mask(clip, |window| {
            // 描けなかった記号（グリフを読めない）は飛ばす
            let _ = mark.paint(at, line_height, TextAlign::Left, None, window, cx);
        });
    }
}

/// Core の四角（本文の左上から）を、画面の座標の四角にする
fn bounds_of(origin: Point<Pixels>, rect: Rect) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x + px(rect.x), origin.y + px(rect.y)),
        size(px(rect.width), px(rect.height)),
    )
}
