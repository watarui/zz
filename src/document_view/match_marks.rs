//! 検索の一致の塗り: Vim の検索の強調表示（'hlsearch'）と、検索・置換バーの一致。
//!
//! 何を塗るかと、どれを今いる一致として濃くするかは Core が決める（Vim は `Vim::search_highlight` と
//! `SearchHighlight::marks`、バーは `FindBar::marks`）。バーを開いている間はバーの一致を塗り、Vim の検索は
//! 塗らない。ここでは見えている行の前後 1 画面分だけの一致を求め、範囲の装飾で塗る。大きなファイルで一致が
//! 多くても（`/a`）、手間は見えている行の長さで決まる。Vim の検索の一致を求め直すのは、強調するパターンか
//! テキストの版が変わったときと、見えている行が求めた行から出たとき（スクロール）だけ。カーソルが動いたときは、
//! 求めた一致から今いる一致を決め直すだけ。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{RangeDecoration, RangeDecorationCollection, RangeDecorationStyle};
use gpui_kit::component::{ActiveTheme as _, input::EditorState};
use gpui_kit::{
    AnyElement, App, Context, Entity, Hsla, IntoElement as _, Styled as _, WeakEntity, canvas,
};
use zz_core::pattern::match_marks::{MatchMark, MatchMarkKind, padded};
use zz_core::vim::SearchHighlight;

use super::DocumentView;
use super::find_bar::FindBarView;
use crate::rope_text::RopeText;

/// 検索の一致に重ねる色（テーマの `warning`）の濃さ。テキストの検索（Vim の検索・検索バー）・表の検索・
/// プレビューの検索で共通
pub(super) const FOUND_ALPHA: f32 = 0.35;
/// 今いる一致に重ねる色の濃さ（ほかの一致より濃くする）
pub(super) const CURRENT_FOUND_ALPHA: f32 = 0.6;

/// 1 度に塗る一致の数の上限（見えている行の前後 1 画面分なので、ふつうは届かない）
const LIMIT: usize = 10_000;

/// 一致を塗る色
#[derive(Debug, Clone, Copy, PartialEq)]
struct Colors {
    found: Hsla,
    current: Hsla,
}

impl Colors {
    fn new(cx: &App) -> Self {
        let warning = cx.theme().warning;
        Self {
            found: warning.opacity(FOUND_ALPHA),
            current: warning.opacity(CURRENT_FOUND_ALPHA),
        }
    }

    fn of(self, kind: MatchMarkKind) -> Hsla {
        match kind {
            MatchMarkKind::Match => self.found,
            MatchMarkKind::Current => self.current,
        }
    }
}

/// 何を塗るか（描くたびにタブの画面が決める）
#[derive(Clone)]
enum Source {
    /// Vim の検索と、カーソルのある文字（Visual モードなら選択の動く側の端）
    Vim {
        highlight: SearchHighlight,
        cursor: usize,
    },
    /// 開いている検索・置換バーの一致（一致の一覧はバーの状態機械にあるので、描くときにタブの画面から読む）
    Bar,
}

/// 塗った一致の装飾と、何を塗ったか
#[derive(Clone)]
pub(super) struct MatchMarks {
    marks: RangeDecorationCollection,
    drawn: Rc<RefCell<Option<Drawn>>>,
}

/// 塗ったもの
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    /// 一致を求めた行（見えている行の前後 1 画面分）
    lines: Range<usize>,
    /// Vim の検索なら、求めた一致とそのときのパターン・テキストの版（カーソルが動いても求め直さない）
    vim: Option<(SearchHighlight, u64, Vec<Range<usize>>)>,
    marks: Vec<MatchMark>,
    colors: Colors,
}

impl MatchMarks {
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

    /// 塗っている一致と、塗っている色（テストで確かめる）
    #[cfg(test)]
    pub(super) fn drawn_marks(&self) -> Vec<(MatchMark, Hsla)> {
        self.drawn.borrow().as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .marks
                .iter()
                .map(|mark| (mark.clone(), drawn.colors.of(mark.kind)))
                .collect()
        })
    }

    /// 塗らない: 塗っていれば消す
    fn clear(&self, cx: &mut App) {
        if self.drawn.borrow_mut().take().is_some() {
            self.marks.clear(cx);
        }
    }

    /// エディタコンポーネントが最後に配置した見えている行で、塗るものを求める。塗り直す必要がなければ `None`
    fn plan(
        &self,
        state: &EditorState,
        source: &Source,
        bar: &FindBarView,
        generation: u64,
        colors: Colors,
    ) -> Option<Drawn> {
        let _span = crate::instrument::span("match_marks.plan");
        let rows = state.visible_row_range()?;
        let drawn = self.drawn.borrow();
        let lines = drawn
            .as_ref()
            .map(|drawn| drawn.lines.clone())
            .filter(|lines| lines.start <= rows.start && rows.end <= lines.end)
            .unwrap_or_else(|| padded(&rows));
        let text = RopeText(state.text());
        let (vim, marks) = match source {
            Source::Vim { highlight, cursor } => {
                let drawn_vim = drawn.as_ref().and_then(|drawn| drawn.vim.as_ref());
                // 前に塗ったときと同じ強調表示なら、そちらで求める（組み立てた正規表現を控えている）
                let highlight = drawn_vim
                    .map(|(drawn_highlight, _, _)| drawn_highlight)
                    .filter(|drawn_highlight| *drawn_highlight == highlight)
                    .unwrap_or(highlight);
                let cached = drawn_vim
                    .filter(|(drawn_highlight, drawn_generation, _)| {
                        drawn_highlight == highlight && *drawn_generation == generation
                    })
                    .filter(|_| drawn.as_ref().is_some_and(|drawn| drawn.lines == lines));
                let ranges = if let Some((_, _, ranges)) = cached {
                    ranges.clone()
                } else {
                    let _span = crate::instrument::span("vim.match_marks");
                    highlight.ranges(&text, lines.clone(), LIMIT)
                };
                let marks = highlight.marks(&ranges, *cursor);
                (Some((highlight.clone(), generation, ranges)), marks)
            }
            Source::Bar => (None, bar.marks(&text, lines.clone(), LIMIT)),
        };
        let next = Drawn {
            lines,
            vim,
            marks,
            colors,
        };
        (drawn.as_ref() != Some(&next)).then_some(next)
    }

    /// 求めたものを塗る。塗っている一致か色が変わったときだけ、装飾を置き直す
    fn apply(&self, next: Drawn, cx: &mut App) {
        let same = self
            .drawn
            .borrow()
            .as_ref()
            .is_some_and(|drawn| drawn.marks == next.marks && drawn.colors == next.colors);
        if !same {
            let colors = next.colors;
            let decorations = next
                .marks
                .iter()
                .map(|mark| {
                    RangeDecoration::new(mark.range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(colors.of(mark.kind))
                })
                .collect();
            self.marks.set(decorations, cx);
        }
        *self.drawn.borrow_mut() = Some(next);
    }
}

impl DocumentView {
    /// 何を塗るか: バーを開いていればバーの一致、閉じていれば Vim の検索（Vim OFF・`:noh` のあと・
    /// まだ探していないなら何も塗らない）。プレビューの間は何も塗らない（エディタは下に隠していて、バーの一致は
    /// 描いた文字の範囲）
    fn match_mark_source(&self, cx: &App) -> Option<Source> {
        if self.shows_preview() {
            return None;
        }
        if self.find.is_open() {
            return Some(Source::Bar);
        }
        let highlight = self.active_vim()?.search_highlight()?;
        Some(Source::Vim {
            highlight,
            cursor: self.shown_cursor(cx),
        })
    }

    /// 検索の一致を塗る。塗るものがなければ消す。
    ///
    /// 描く前に、前の配置の見えている行で塗る（パターンやテキストが変わったら、この描画から塗った所を出す）。
    /// エディタコンポーネントがこの描画で配置したあと（`canvas` の prepaint）にもう 1 度確かめ、スクロールで
    /// 求めた行から出ていたら塗り直して、もう 1 度描く
    pub(super) fn render_match_marks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(source) = self.match_mark_source(cx) else {
            self.match_marks.clear(cx);
            return None;
        };
        let generation = self.document.generation();
        let colors = Colors::new(cx);
        let plan = self.match_marks.plan(
            self.editor.read(cx),
            &source,
            &self.find,
            generation,
            colors,
        );
        if let Some(next) = plan {
            self.match_marks.apply(next, cx);
        }
        let (marks, editor, view) = (
            self.match_marks.clone(),
            self.editor.clone(),
            cx.entity().downgrade(),
        );
        Some(
            canvas(
                move |_, window, cx| {
                    if refresh_after_layout(&marks, &editor, &view, &source, generation, colors, cx)
                    {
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
    pub(crate) fn match_mark_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.match_marks.ranges(cx)
    }

    /// 検索の一致を塗っている範囲と、今いる一致か（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn match_mark_kinds(&self) -> Vec<(Range<usize>, MatchMarkKind)> {
        self.match_marks
            .drawn_marks()
            .into_iter()
            .map(|(mark, _)| (mark.range, mark.kind))
            .collect()
    }

    /// 検索の一致を塗っている色（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn match_mark_colors(&self) -> Vec<Hsla> {
        self.match_marks
            .drawn_marks()
            .into_iter()
            .map(|(_, color)| color)
            .collect()
    }
}

/// エディタコンポーネントがこの描画で配置したあと、見えている行が求めた行から出ていたら塗り直す。塗り直したら true
fn refresh_after_layout(
    marks: &MatchMarks,
    editor: &Entity<EditorState>,
    view: &WeakEntity<DocumentView>,
    source: &Source,
    generation: u64,
    colors: Colors,
    cx: &mut App,
) -> bool {
    let Some(view) = view.upgrade() else {
        return false;
    };
    let next = marks.plan(
        editor.read(cx),
        source,
        &view.read(cx).find,
        generation,
        colors,
    );
    let Some(next) = next else {
        return false;
    };
    marks.apply(next, cx);
    true
}
