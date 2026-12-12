//! プレビューのラベルジャンプ（`gs`）: 見えている描いた文字を集め、キーを Core（[`PreviewJump`]）に渡し、一致とラベルを
//! プレビューに重ねて描き、跳んだらその所を画面の上の端へ送る。
//!
//! - 見えている所: `gs` を打ったときに、見えている所の上と下の端の位置（`TextViewState::source_offset_for_point`）から
//!   Markdown の元の文字の範囲を決め、その中の 1 文字ずつ、描いた文字の位置（`RenderedText::range_for_source`）と、
//!   描いた所（`TextViewState::bounds_for_source_offset`）を求める。描いた所が見えている所に収まる文字だけを、
//!   探す相手にする（上流は描いた文字の位置から元の文字の位置へ戻す API を持たないので、元の文字の側から対応を作る）
//! - 描く: 一致を検索の印と同じ色（テーマの `warning` を薄くしたもの）で塗り、ラベルを一致のすぐ後ろに、テキストの `gs` と
//!   同じラベルの色の地で重ねる
//! - 跳ぶ: 一致の頭の描いた所が見えている所の上の端に来るまで、一覧をスクロールする
//! - やめる: 跳ぶ途中に入ったあとで見えている所が動いた（ホイール）か、描いた文字が変わったら、次のキーでやめて知らせる
//!   （テキストの `gs` と同じ。新しく見えた所にはラベルがない）

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::{CaretAffinity, RenderedText};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::TextViewState;
use gpui_kit::{
    AnyElement, App, Bounds, Corners, Entity, IntoElement as _, ListOffset, Pixels, ShapedLine,
    Styled as _, TextAlign, Window, canvas, fill, point, px, rgb, size,
};
use zz_core::app::preview::jump::{JumpEffect, PreviewJump};
use zz_core::key::{KeyInput, Reaction};
use zz_core::text::StringText;
use zz_core::vim::{JumpTarget, Notice};

use super::super::cursor::shape;
use super::super::match_marks::FOUND_ALPHA;
use super::PreviewPane;

/// ラベルの角の丸み（テキストの `gs` と同じ）
const LABEL_RADIUS: Pixels = px(2.);

/// 跳ぶ途中
pub(super) struct Jumping {
    jump: PreviewJump,
    /// 跳ぶ途中に入ったときの描いた文字（変わったらやめる）と、その写し（Core が探す相手）
    rendered: RenderedText,
    text: Arc<StringText>,
    /// 見えている所の描いた文字の位置（文字の頭）から、その文字の元の文字の位置へ
    spots: Arc<BTreeMap<usize, usize>>,
    /// 跳ぶ途中に入ったときのスクロールの位置（動いたらやめる）
    scroll_top: ListOffset,
}

/// 跳ぶ途中のキーを受けたあとに、文書の画面がすること
pub(in super::super) enum JumpOutcome {
    /// 何もしない（描き直すだけ）
    Redraw,
    /// 知らせを出す
    Notify(Notice),
}

impl PreviewPane {
    /// 跳ぶ途中か
    pub(in super::super) const fn is_jumping(&self) -> bool {
        self.jump.is_some()
    }

    /// `gs`: 見えている描いた文字を集めて、跳ぶ途中に入る。描く前で見えている所が分からなければ、知らせを返す
    pub(in super::super) fn start_jump(&mut self, cx: &App) -> Option<Notice> {
        let state = self.state.read(cx);
        let rendered = state.rendered_text();
        let Some((seen, spots)) = seen_text(state, &rendered) else {
            log::debug!("preview.label_jump_refused reason=not_drawn");
            return Some(Notice::ScreenNotDrawn);
        };
        log::debug!(
            "preview.label_jump_started ranges={} chars={}",
            seen.len(),
            spots.len()
        );
        let text = Arc::new(StringText::new(rendered.as_str().to_string()));
        self.jump = Some(Jumping {
            jump: PreviewJump::new(seen),
            rendered,
            text,
            spots: Arc::new(spots),
            scroll_top: state.list_state().logical_scroll_top(),
        });
        None
    }

    /// 跳ぶ途中のキー。受け取らないキー（アプリのショートカット）は [`Reaction::PassThrough`]
    pub(in super::super) fn jump_key(
        &mut self,
        input: KeyInput,
        cx: &App,
    ) -> Reaction<JumpOutcome> {
        let Some(jumping) = self.jump.as_mut() else {
            return Reaction::PassThrough;
        };
        let state = self.state.read(cx);
        if jumping.rendered != state.rendered_text()
            || jumping.scroll_top != state.list_state().logical_scroll_top()
        {
            self.jump = None;
            log::debug!("preview.label_jump_stopped reason=view_moved");
            return Reaction::Handled(vec![JumpOutcome::Notify(Notice::ViewMoved)]);
        }
        let effects = match jumping.jump.handle(input, jumping.text.as_ref()) {
            Reaction::Handled(effects) => effects,
            Reaction::PassThrough => return Reaction::PassThrough,
        };
        let spots = jumping.spots.clone();
        let mut outcomes = Vec::new();
        for effect in effects {
            match effect {
                JumpEffect::Redraw => outcomes.push(JumpOutcome::Redraw),
                JumpEffect::NotFound(typed) => {
                    outcomes.push(JumpOutcome::Notify(Notice::PatternNotFound(typed)));
                }
                JumpEffect::Stop => {
                    self.jump = None;
                    log::debug!("preview.label_jump_stopped reason=key");
                    outcomes.push(JumpOutcome::Redraw);
                }
                JumpEffect::Jump(at) => {
                    self.jump = None;
                    self.scroll_to_top(&spots, at, cx);
                    outcomes.push(JumpOutcome::Redraw);
                }
            }
        }
        Reaction::Handled(outcomes)
    }

    /// 描いた文字の位置 `at` の描いた所が、見えている所の上の端に来るまでスクロールする
    fn scroll_to_top(&self, spots: &BTreeMap<usize, usize>, at: usize, cx: &App) {
        let state = self.state.read(cx);
        let Some(bounds) = caret(state, spots, at, CaretAffinity::Downstream) else {
            log::warn!("preview.label_jump_lost at={at}");
            return;
        };
        let list = state.list_state();
        let distance = bounds.top() - list.viewport_bounds().top();
        list.scroll_by(distance);
        log::debug!("preview.label_jumped at={at} by={}", f32::from(distance));
    }

    /// 跳ぶ途中なら、一致とラベルをプレビューに重ねて描く
    pub(super) fn render_jump(&self, window: &mut Window, cx: &App) -> Option<AnyElement> {
        let jumping = self.jump.as_ref()?;
        let shown = jumping.jump.shown();
        if shown.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let found = theme.warning.opacity(FOUND_ALPHA);
        let (ground, ink) = crate::theme::label_badge(cx).map_or(
            (theme.primary, theme.primary_foreground),
            |badge| {
                (
                    rgb(badge.background.to_u32()).into(),
                    rgb(badge.text.to_u32()).into(),
                )
            },
        );
        let labels: Vec<(JumpTarget, Option<ShapedLine>)> = shown
            .into_iter()
            .map(|target| {
                let glyph = target
                    .label
                    .map(|label| shape(window, &label.to_string(), ink, cx));
                (target, glyph)
            })
            .collect();
        let (state, spots) = (self.state.clone(), jumping.spots.clone());
        Some(
            canvas(
                move |_, _, cx| places(&state, &spots, labels, cx),
                move |_, places, window, cx| {
                    for (matched, label) in places {
                        window.paint_quad(fill(matched, found));
                        let Some((bounds, glyph)) = label else {
                            continue;
                        };
                        window.paint_quad(
                            fill(bounds, ground).corner_radii(Corners::all(LABEL_RADIUS)),
                        );
                        glyph
                            .paint(
                                point(bounds.left(), bounds.top()),
                                bounds.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            )
                            .ok();
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// 描くラベルと、その枠（ウインドウの座標。テスト用）。描いたあとに読むこと
    #[cfg(test)]
    pub(in super::super) fn jump_labels(
        &self,
        window: &mut Window,
        cx: &App,
    ) -> Vec<(String, Bounds<Pixels>)> {
        let Some(jumping) = self.jump.as_ref() else {
            return Vec::new();
        };
        let ink = cx.theme().primary_foreground;
        let labels = jumping
            .jump
            .shown()
            .into_iter()
            .map(|target| {
                let glyph = target
                    .label
                    .map(|label| shape(window, &label.to_string(), ink, cx));
                (target, glyph)
            })
            .collect();
        places(&self.state, &jumping.spots, labels, cx)
            .into_iter()
            .filter_map(|(_, label)| {
                let (bounds, glyph) = label?;
                Some((glyph.text.to_string(), bounds))
            })
            .collect()
    }
}

/// 一致の枠と、ラベルの枠と字（ウインドウの座標）。描いた所が分からない候補は除く
type Place = (Bounds<Pixels>, Option<(Bounds<Pixels>, ShapedLine)>);

/// 候補ごとの、一致の枠とラベルの枠（ラベルは一致のすぐ後ろ。ラベルの字の幅）
fn places(
    state: &Entity<TextViewState>,
    spots: &BTreeMap<usize, usize>,
    labels: Vec<(JumpTarget, Option<ShapedLine>)>,
    cx: &App,
) -> Vec<Place> {
    let state = state.read(cx);
    labels
        .into_iter()
        .filter_map(|(target, glyph)| {
            let start = caret(state, spots, target.range.start, CaretAffinity::Downstream)?;
            let end = match_end(state, spots, &target.range)?;
            let matched = Bounds::new(
                start.origin,
                size((end.left() - start.left()).max(px(1.)), start.size.height),
            );
            let label = glyph.map(|glyph| {
                let bounds = Bounds::new(
                    point(end.left(), start.top()),
                    size(glyph.width, start.size.height),
                );
                (bounds, glyph)
            });
            Some((matched, label))
        })
        .collect()
}

/// 一致 `range` の終わり（最後の文字の後ろ）の描いた所
fn match_end(
    state: &TextViewState,
    spots: &BTreeMap<usize, usize>,
    range: &Range<usize>,
) -> Option<Bounds<Pixels>> {
    // 最後の文字の頭の元の文字の位置から、その元の文字の終わりへ
    let (&last, &source) = spots.range(range.start..range.end).next_back()?;
    let rendered = state.rendered_text();
    let length = rendered.source()[source..].chars().next()?.len_utf8();
    debug_assert!(last < range.end);
    state.bounds_for_source_offset(source + length, CaretAffinity::Upstream)
}

/// 描いた文字の位置 `at`（見えている所の文字の頭）の、カーソルの枠（ウインドウの座標）
fn caret(
    state: &TextViewState,
    spots: &BTreeMap<usize, usize>,
    at: usize,
    affinity: CaretAffinity,
) -> Option<Bounds<Pixels>> {
    state.bounds_for_source_offset(*spots.get(&at)?, affinity)
}

/// 見えている描いた文字の範囲（頭の順）と、その文字ごとの元の文字の位置（描いた文字の位置から）
type SeenText = (Vec<Range<usize>>, BTreeMap<usize, usize>);

/// 見えている描いた文字を集める。描く前なら `None`
fn seen_text(state: &TextViewState, rendered: &RenderedText) -> Option<SeenText> {
    let viewport = state.list_state().viewport_bounds();
    let middle = viewport.center().x;
    let top = state.source_offset_for_point(point(middle, viewport.top() + px(1.)))?;
    let bottom = state.source_offset_for_point(point(middle, viewport.bottom() - px(1.)))?;
    let source = rendered.source();
    // 上と下の端の行の頭から終わりまで（見えている所の左右の端の文字も入れる）
    let start = source[..top.offset().min(source.len())]
        .rfind('\n')
        .map_or(0, |at| at + 1);
    let end = source[bottom.offset().min(source.len())..]
        .find('\n')
        .map_or(source.len(), |at| bottom.offset() + at);
    let mut seen: Vec<Range<usize>> = Vec::new();
    let mut spots = BTreeMap::new();
    for (at, ch) in source.get(start..end)?.char_indices() {
        let at = start + at;
        let Some(range) = rendered.range_for_source(at..at + ch.len_utf8()) else {
            continue;
        };
        let shown = state
            .bounds_for_source_offset(at, CaretAffinity::Downstream)
            .is_some_and(|bounds| {
                bounds.top() >= viewport.top()
                    && bounds.bottom() <= viewport.bottom()
                    && bounds.left() >= viewport.left()
                    && bounds.left() <= viewport.right()
            });
        if !shown {
            continue;
        }
        spots.entry(range.start).or_insert(at);
        match seen.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => seen.push(range),
        }
    }
    Some((seen, spots))
}
