//! 置いたカーソル（Vim の `Q` で置いた、主のカーソルのほかの編集の場所）を本文に重ねて描く。ログと、Normal モードの
//! Alt-クリックで押した所の読み取りもここ（受けるのは `focus.rs` の `mouse_down`）。
//!
//! 位置は Core が持つ（[`Vim::placed_cursors`]。Shell は状態を持たない）。ここは見えている行にあるものだけを、
//! Normal モードのブロックカーソルの色を薄めた四角で描く（点滅させない。下の字は透けて見える）。主のカーソルと
//! 同じ所のものは、主のカーソルの下に描く（主のカーソルが消える点滅の間だけ見える）。
//!
//! 長い行（[`zz_core::layout::LONG_LINE_BYTES`] より長い行）の上のものは描かない（位置を尋ねる手間が行頭からの長さに比例し、
//! カーソルの数だけ尋ねると、描くたびに止まる）。

use gpui_kit::base::input::{EditorState, InputHitArea};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Entity, IntoElement as _, MouseButton, MouseDownEvent,
    Pixels, Point, Styled as _, Window, canvas, fill, size,
};
use zz_core::layout::has_long_line;
use zz_core::text::{TextSource as _, floor_char_boundary, next_char};
use zz_core::vim::{CursorsEvent, PlacedBy, Refusal, Vim};

use super::cursor::{cursor_box, shape};
use crate::rope_text::RopeText;

/// 置いたカーソルの四角の濃さ（主のカーソルの色に掛ける）
const PLACED_ALPHA: f32 = 0.45;

/// 置いたカーソルを本文に重ねて描く `canvas`。置いていなければ `None`
pub(super) fn render(
    vim: Option<&Vim>,
    editor: &Entity<EditorState>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let placed = vim
        .map(Vim::placed_cursors)
        .filter(|placed| !placed.is_empty())?;
    let placed = placed.to_vec();
    let color = cx.theme().caret.opacity(PLACED_ALPHA);
    let space = shape(window, " ", color, cx).width;
    let editor = editor.clone();
    Some(
        canvas(
            move |_, _, cx| {
                let _span = crate::instrument::span("placed_cursors.prepaint");
                let state = editor.read(cx);
                let lines = state.visible_row_range()?;
                let text = RopeText(state.text());
                let line_count = text.line_count();
                let start = text.line_start(lines.start.min(line_count.saturating_sub(1)));
                let end = if lines.end < line_count {
                    text.line_start(lines.end)
                } else {
                    text.len() + 1
                };
                let shown = &placed[placed.partition_point(|&at| at < start)
                    ..placed.partition_point(|&at| at < end)];
                // 同じ行のものが続くので、最後に見た行が長いかを覚えておく
                let mut seen: Option<(usize, bool)> = None;
                let mut on_long_line = |at: usize| {
                    let line = text.line_of(at);
                    match seen {
                        Some((last, long)) if last == line => long,
                        _ => {
                            let long = has_long_line(&text, line..line + 1);
                            seen = Some((line, long));
                            long
                        }
                    }
                };
                // 編集の知らせより先に描くと、位置がテキストの外・字の途中のことがある（描く所だけ丸める）
                let blocks: Vec<Bounds<_>> = shown
                    .iter()
                    .map(|&at| floor_char_boundary(&text, at))
                    .filter(|&at| !on_long_line(at))
                    .filter_map(|at| {
                        let (caret, width) = cursor_box(state, at..next_char(&text, at), space)?;
                        Some(Bounds::new(caret.origin, size(width, caret.size.height)))
                    })
                    .collect();
                Some((blocks, state.input_bounds()))
            },
            move |_, layout, window, _| {
                let Some((blocks, input)) = layout else {
                    return;
                };
                window.with_content_mask(Some(ContentMask { bounds: input }), |window| {
                    for block in blocks {
                        window.paint_quad(fill(block, color));
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element(),
    )
}

/// Alt-クリック（macOS は Option-クリック）で押した所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClickedAt {
    /// 本文の文字の上（押すとカーソルが来るバイト位置）
    Text(usize),
    /// エディタコンポーネントの中の、本文の文字でない所（行番号・ガター・行の間の空き）
    Margin,
}

/// カーソルを置く・外すクリックか: 左ボタンを、修飾キーは Alt（macOS は Option）だけで押した。Alt と Shift
/// （Linux は Ctrl と Alt も）は、エディタコンポーネントの矩形の選択なので含めない
pub(super) fn toggles_a_cursor(event: &MouseDownEvent) -> bool {
    let modifiers = event.modifiers;
    event.button == MouseButton::Left
        && modifiers.alt
        && !modifiers.shift
        && !modifiers.control
        && !modifiers.platform
        && !modifiers.function
}

/// `at`（ウインドウの座標）がエディタコンポーネントのどこか（エディタの外・まだ描いていなければ `None`）
pub(super) fn clicked_at(state: &EditorState, at: Point<Pixels>) -> Option<ClickedAt> {
    let hit = state.hit_test(at)?;
    Some(match hit.area {
        InputHitArea::Text { offset, .. } if !hit.spacer => ClickedAt::Text(offset),
        _ => ClickedAt::Margin,
    })
}

/// 置いたカーソルに起きたことを debug に書く（数と決まった語だけ。位置もテキストも書かない）
pub(super) fn log_event(event: CursorsEvent) {
    match event {
        CursorsEvent::Placed { count, by } => {
            let by = match by {
                PlacedBy::Key => "key",
                PlacedBy::Lines => "lines",
                PlacedBy::Matches => "matches",
                PlacedBy::Click => "click",
            };
            log::debug!("cursors.placed count={count} by={by}");
        }
        CursorsEvent::Removed { count } => log::debug!("cursors.removed count={count}"),
        CursorsEvent::Cleared { count } => log::debug!("cursors.cleared count={count}"),
        CursorsEvent::Restored { count } => log::debug!("cursors.restored count={count}"),
        CursorsEvent::Cascaded { count, dropped } => {
            log::debug!("cursors.cascaded count={count} dropped={dropped}");
        }
        CursorsEvent::Refused(reason) => {
            let reason = match reason {
                Refusal::Macro => "macro",
                Refusal::Limit => "limit",
                Refusal::Active => "active",
            };
            log::debug!("cursors.refused reason={reason}");
        }
    }
}
