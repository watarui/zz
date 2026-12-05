//! Vim の検索の強調表示（'hlsearch'）。
//!
//! どのパターンを強調するかは Core（`Vim::search_highlight`）が決める。ここでは見えている行の前後 1 画面分
//! だけの一致を求め、範囲の装飾で塗る。大きなファイルで一致が多くても（`/a`）、手間は見えている行の長さで
//! 決まる。求め直すのは、強調するパターンかテキストの版が変わったときと、見えている行が求めた行から出たとき
//! （スクロール）だけ。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{RangeDecoration, RangeDecorationCollection, RangeDecorationStyle};
use gpui_kit::component::{ActiveTheme as _, input::EditorState};
use gpui_kit::{AnyElement, App, Context, Entity, Hsla, IntoElement as _, Styled as _, canvas};
use zz_core::vim::SearchHighlight;

use super::DocumentView;
use crate::rope_text::RopeText;

/// 1 度に塗る一致の数の上限（見えている行の前後 1 画面分なので、ふつうは届かない）
const LIMIT: usize = 10_000;

/// 塗った一致の装飾と、何を塗ったか
#[derive(Clone)]
pub(super) struct SearchMarks {
    marks: RangeDecorationCollection,
    drawn: Rc<RefCell<Option<Drawn>>>,
}

/// 塗ったときのパターン・テキストの版・求めた行
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drawn {
    highlight: SearchHighlight,
    version: u64,
    lines: Range<usize>,
}

impl Drawn {
    /// 同じパターンと版で、見えている行（`rows`）を求めた行が覆っているか
    fn covers(&self, highlight: &SearchHighlight, version: u64, rows: &Range<usize>) -> bool {
        self.highlight == *highlight
            && self.version == version
            && self.lines.start <= rows.start
            && rows.end <= self.lines.end
    }
}

/// 見えている行の前後に 1 画面分ずつ足した行（少しのスクロールでは求め直さない）
fn padded(rows: &Range<usize>) -> Range<usize> {
    let page = rows.len().max(1);
    rows.start.saturating_sub(page)..rows.end.saturating_add(page)
}

impl SearchMarks {
    pub(super) fn new(state: &Entity<EditorState>, cx: &mut App) -> Self {
        let marks = state.update(cx, |state, cx| {
            state.create_range_decorations_collection(Vec::new(), cx)
        });
        Self {
            marks,
            drawn: Rc::default(),
        }
    }

    /// 塗っている範囲（テストで確かめる）
    #[cfg(test)]
    pub(super) fn ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.marks.get_ranges(cx)
    }

    /// 強調しない: 塗っていれば消す
    fn clear(&self, cx: &mut App) {
        if self.drawn.borrow_mut().take().is_some() {
            self.marks.clear(cx);
        }
    }

    /// エディタコンポーネントが最後に配置した見えている行で、塗り直す必要があれば塗り直す。塗り直したら true
    fn refresh(
        &self,
        editor: &Entity<EditorState>,
        highlight: &SearchHighlight,
        version: u64,
        color: Hsla,
        cx: &mut App,
    ) -> bool {
        let state = editor.read(cx);
        let Some(rows) = state.visible_row_range() else {
            return false;
        };
        if self
            .drawn
            .borrow()
            .as_ref()
            .is_some_and(|drawn| drawn.covers(highlight, version, &rows))
        {
            return false;
        }
        let lines = padded(&rows);
        let ranges = {
            let _span = crate::telemetry::span("vim.search_marks");
            highlight.ranges(&RopeText(state.text()), lines.clone(), LIMIT)
        };
        let decorations = ranges
            .into_iter()
            .map(|range| {
                RangeDecoration::new(range)
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(color)
            })
            .collect();
        self.marks.set(decorations, cx);
        *self.drawn.borrow_mut() = Some(Drawn {
            highlight: highlight.clone(),
            version,
            lines,
        });
        true
    }
}

impl DocumentView {
    /// 検索の一致を塗る。強調するものがなければ（Vim OFF・`:noh` のあと・まだ探していない）消す。
    ///
    /// 描く前に、前の配置の見えている行で塗る（パターンやテキストが変わったら、この描画から塗った所を出す）。
    /// エディタコンポーネントがこの描画で配置したあと（`canvas` の prepaint）にもう 1 度確かめ、スクロールで
    /// 求めた行から出ていたら塗り直して、もう 1 度描く
    pub(super) fn render_search_marks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let highlight = if self.vim_enabled() {
            self.vim.search_highlight()
        } else {
            None
        };
        let Some(highlight) = highlight else {
            self.search_marks.clear(cx);
            return None;
        };
        let version = self.document.version();
        let color = cx.theme().warning.opacity(0.35);
        self.search_marks
            .refresh(&self.state, &highlight, version, color, cx);
        let (marks, editor) = (self.search_marks.clone(), self.state.clone());
        Some(
            canvas(
                move |_, window, cx| {
                    if marks.refresh(&editor, &highlight, version, color, cx) {
                        window.request_animation_frame();
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// 検索の一致を塗っている範囲（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn search_mark_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.search_marks.ranges(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_adds_a_page_on_each_side() {
        assert_eq!(padded(&(10..30)), 0..50);
        assert_eq!(padded(&(30..50)), 10..70);
        assert_eq!(padded(&(0..0)), 0..1);
    }
}
