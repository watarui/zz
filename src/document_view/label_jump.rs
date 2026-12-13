//! ラベルジャンプ（`gs`）の一致とラベルを、本文に重ねて描く。
//!
//! 候補とラベルは Vim が決める（[`Vim::label_jump_targets`]）。ここは描くだけ: ラベルを一致のすぐ後ろの文字（2 文字の
//! ラベルなら 2 文字）の上に、ラベルの色（[`crate::theme::label_badge`]。カーソルとも検索の印とも見分けられる濃い桃色）の
//! 地で重ね（一致の文字は隠さない）、一致をその地の色を薄めた色で塗る（検索の一致の色と見分けられ、テーマに色を
//! 足さない）。本文の上に重ねて塗るので、一致の文字には少し色が付く。2 文字のラベルの枠が本文の右の端にかかるときだけは、
//! 1 字左へずらして一致の最後の文字に重ねる（[`label_place`]）。2 文字のラベルの頭を打ったあとは、残った候補だけを塗り、
//! ラベルは 2 文字目だけを描く（Vim が見せる候補と、あと打つラベルをそう渡す）。
//!
//! 位置はエディタコンポーネントが配置したあと（`canvas` の prepaint）に読む（改行の記号・カーソルと同じやり方）。
//! 候補は Vim が見えている所から選ぶ（`vim_effects::viewport` が渡す、全部見えている段の見えている文字）。
//! 跳ぶ途中にスクロールしたときも、見えていない所の一致は位置を求めない（次のキーで Vim がやめる）。
//!
//! 跳ぶ途中をやめさせるのもここの入口から: テキストが変わった（選択が動かない変更では Vim は気づかない）・
//! タブがフォーカスを失った（ほかのタブを選んだ・パレットを開いた）とき。

use std::ops::Range;

use gpui_kit::base::input::EditorState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Corners, FocusHandle, IntoElement as _, Pixels,
    ShapedLine, Styled as _, Subscription, TextAlign, Window, canvas, fill, point, px, rgb, size,
};
use zz_core::pattern::match_marks::touching;
use zz_core::text::{TextSource as _, next_char, previous_char};
use zz_core::vim::{Label, ModeKind, Vim};

use super::DocumentView;
use super::cursor::shape;
use super::layout_memo::visible_bytes;
use super::selection_corners::layout_shapes;
use crate::rope_text::RopeText;

/// ラベルの角の丸み
const LABEL_RADIUS: Pixels = px(2.);

/// 一致を塗る、ラベルの地の色の濃さ
pub(super) const MATCH_ALPHA: f32 = 0.25;

impl DocumentView {
    /// タブがフォーカスを失ったら（ほかのタブを選んだ・パレットを開いた）、跳ぶ途中をやめる。戻ってきたときにラベルが
    /// 残ったまま、次の 1 打で跳ばないように。フォーカスがタブの中で動く（検索バー・Insert モードのエディタ）
    /// ときはやめない
    pub(super) fn stop_jumping_on_focus_out(
        holder: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.on_focus_out(holder, window, |this, _, _, cx| {
            this.vim.machine.stop_label_jump();
            cx.notify();
        })
    }

    /// 跳ぶ途中なら、一致とラベルを描く。Vim を使わない設定と、Normal・Visual 以外のモードでは描かない
    pub(super) fn render_label_jump(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let vim = self.jumping_vim()?;
        let theme = cx.theme();
        // 配色を当てる前（テストのウインドウなど）は、テーマの `primary` の地に `primary_foreground` で書く
        let (ground, ink) = crate::theme::label_badge(cx).map_or(
            (theme.primary, theme.primary_foreground),
            |badge| {
                (
                    rgb(badge.background.to_u32()).into(),
                    rgb(badge.text.to_u32()).into(),
                )
            },
        );
        let found = ground.opacity(MATCH_ALPHA);
        let space = shape(window, " ", ink, cx).width;
        let (matches, spots) = spots(vim, &RopeText(self.editor.read(cx).text()));
        let labels: Vec<(LabelSpot, ShapedLine)> = spots
            .into_iter()
            .map(|spot| {
                let glyph = shape(window, &spot.label.to_string(), ink, cx);
                (spot, glyph)
            })
            .collect();
        let editor = self.editor.clone();
        Some(
            canvas(
                move |_, window, cx| {
                    let state = editor.read(cx);
                    // 見えている所にかかる一致だけ位置を求める（読めなければ全部）
                    let shown = visible_bytes(state).map_or_else(
                        || matches.clone(),
                        |visible| {
                            let mut shown: Vec<_> = visible
                                .iter()
                                .flat_map(|(_, bytes)| touching(&matches, bytes))
                                .cloned()
                                .collect();
                            // 折り返した段をまたぐ一致は、どちらの段からも入る（重なる一致は隣に並ばない）
                            shown.sort_by_key(|range| (range.start, range.end));
                            shown.dedup();
                            shown
                        },
                    );
                    let (rows, line_height, input) =
                        layout_shapes(state, &shown, false, space, window, cx)?;
                    let places: Vec<(Bounds<Pixels>, ShapedLine)> = labels
                        .into_iter()
                        .filter_map(|(spot, glyph)| {
                            Some((label_place(state, &spot, space)?, glyph))
                        })
                        .collect();
                    Some((rows, line_height, input, places))
                },
                move |_, layout, window, cx| {
                    let Some((rows, line_height, input, places)) = layout else {
                        return;
                    };
                    window.with_content_mask(Some(ContentMask { bounds: input }), |window| {
                        for row in rows.iter().flatten() {
                            let width = px(row.span.right - row.span.left);
                            let bounds = Bounds::new(
                                point(px(row.span.left), row.top),
                                size(width, line_height),
                            );
                            window.paint_quad(fill(bounds, found));
                        }
                        for (bounds, glyph) in places {
                            window.paint_quad(
                                fill(bounds, ground).corner_radii(Corners::all(LABEL_RADIUS)),
                            );
                            // ラベルの文字は枠の真ん中に（全角の文字の上なら枠が広い。2 文字のラベルは 2 文字ぶんの枠）
                            let left = bounds.left() + (bounds.size.width - glyph.width) / 2.;
                            glyph
                                .paint(
                                    point(left, bounds.top()),
                                    bounds.size.height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                )
                                .ok();
                        }
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// 跳ぶ途中で、描く候補がある Vim（Vim を使わない設定・Normal と Visual 以外のモード・候補がないなら `None`）
    fn jumping_vim(&self) -> Option<&Vim> {
        let vim = self.active_vim()?;
        let shown_mode = matches!(
            vim.mode(),
            ModeKind::Normal | ModeKind::Visual | ModeKind::VisualLine | ModeKind::VisualBlock
        );
        (shown_mode && !vim.label_jump_targets().is_empty()).then_some(vim)
    }

    /// 描くラベルとその枠（ウインドウの座標。テスト用）。描く前に配置しておくこと
    #[cfg(test)]
    pub(super) fn label_places(
        &self,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> Vec<(String, Bounds<Pixels>)> {
        let Some(vim) = self.jumping_vim() else {
            return Vec::new();
        };
        let space = shape(window, " ", cx.theme().primary_foreground, cx).width;
        let state = self.editor.read(cx);
        let (_, spots) = spots(vim, &RopeText(state.text()));
        spots
            .into_iter()
            .filter_map(|spot| Some((spot.label.to_string(), label_place(state, &spot, space)?)))
            .collect()
    }
}

/// 本文の半角の幅（行末とテキストの終わりに重ねるラベルの幅。候補を探す所を求めるときに、行末が右の端にかかるかを見る）。
/// フォントを読めなければ 0
pub(super) fn half_width(cx: &App) -> Pixels {
    let text_system = cx.text_system();
    let font = text_system.resolve_font(&crate::theme::mono_font(cx));
    text_system
        .advance(font, cx.theme().mono_font_size, ' ')
        .map_or(px(0.), |advance| advance.width)
}

/// ラベルと、それを重ねる文字
struct LabelSpot {
    label: Label,
    /// 一致のすぐ後ろからラベルの字の数だけの文字（行末なら改行、テキストの終わりなら空）
    under: Vec<Range<usize>>,
    /// 一致の最後の文字（ラベルの枠が右の端にかかるときに、1 字左へずらして重ねる）
    last: Range<usize>,
}

/// 塗る一致と、ラベルとそれを重ねる文字。テキストが変わったら跳ぶ途中はやめるが、やめる前に描くことがあっても
/// 読み出しを越えないよう、テキストの外の候補は除く
fn spots(vim: &Vim, text: &RopeText<'_>) -> (Vec<Range<usize>>, Vec<LabelSpot>) {
    let length = text.len();
    let shown: Vec<_> = vim
        .label_jump_targets()
        .into_iter()
        .filter(|target| target.range.end <= length)
        .collect();
    let matches = shown.iter().map(|target| target.range.clone()).collect();
    let labels = shown
        .iter()
        .filter_map(|target| {
            let label = target.label?;
            let end = target.range.end;
            let mut at = end;
            let under = (0..label.char_count())
                .map(|_| {
                    let next = next_char(text, at);
                    let under = at..next;
                    at = next;
                    under
                })
                .collect();
            let last = previous_char(text, end).max(target.range.start)..end;
            Some(LabelSpot { label, under, last })
        })
        .collect();
    (matches, labels)
}

/// ラベルの枠（ウインドウの座標）。ふだんは一致のすぐ後ろの文字の上（[`label_bounds`]）。枠が本文の右の端にかかるときは、
/// 枠を 1 字左へずらす: 1 文字目を一致の最後の文字の上に、2 文字目を一致のすぐ後ろの文字の上に重ねる。
///
/// 端にかかるのは、2 文字のラベルの 2 文字目だけ。Vim は、すぐ後ろの文字が端の中に見えている一致だけを候補にし、
/// 候補を決めたあとでラベルの字の数を決めるため。ずらした枠はすぐ後ろの文字の右で終わるので、端の中に収まる。頭の字を
/// 打ったあとの 2 文字目は、すぐ後ろの文字の上に出る（ずらした枠で 2 文字目を描いていた所と同じ）。配置されていなければ
/// `None`
fn label_place(state: &EditorState, spot: &LabelSpot, space: Pixels) -> Option<Bounds<Pixels>> {
    // 描いた位置を 1 画素より細かく丸めたずれは、端にかかったとみなさない（候補を決めるときと同じ）
    let slack = px(0.5);
    let bounds = label_bounds(state, &spot.under, space)?;
    if bounds.right() <= state.input_bounds().right() + slack {
        return Some(bounds);
    }
    let (_, kept) = spot.under.split_last()?;
    let moved: Vec<Range<usize>> = std::iter::once(spot.last.clone())
        .chain(kept.iter().cloned())
        .collect();
    label_bounds(state, &moved, space)
}

/// 文字の並び（`under`）の上の枠。頭の文字の所から、文字ごとの幅を足した幅。
/// 2 つ目からは、前の文字と同じ段の右に続くときだけその文字の幅で、前の文字が行末（改行）・テキストの終わり・
/// 折り返しの境目なら半角の幅（`space`）。配置されていなければ `None`
fn label_bounds(
    state: &EditorState,
    under: &[Range<usize>],
    space: Pixels,
) -> Option<Bounds<Pixels>> {
    let (first, rest) = under.split_first()?;
    let head = cell_bounds(state, first, space)?;
    let mut right = head.right();
    for under in rest {
        let width = cell_bounds(state, under, space)
            .filter(|cell| cell.top() == head.top() && cell.left() >= right)
            .map_or(space, |cell| cell.size.width);
        right += width;
    }
    Some(Bounds::new(
        head.origin,
        size(right - head.left(), head.size.height),
    ))
}

/// 1 文字（`under`）の上の枠。文字の幅（全角・タブ）で、行末（改行の上）・テキストの終わり・折り返しの境目では
/// 半角の幅（`space`）。配置されていなければ `None`
fn cell_bounds(state: &EditorState, under: &Range<usize>, space: Pixels) -> Option<Bounds<Pixels>> {
    let caret = state.range_to_bounds(&(under.start..under.start))?;
    let width = state
        .range_to_bounds(under)
        .filter(|bounds| bounds.top() == caret.top() && bounds.size.width > px(0.))
        .map_or(space, |bounds| bounds.size.width);
    Some(Bounds::new(caret.origin, size(width, caret.size.height)))
}
