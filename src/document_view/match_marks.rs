//! 検索の一致の塗り: Vim の検索の強調表示（'hlsearch'）と、検索・置換バーの一致。
//!
//! 何を塗るかと、どれを今いる一致として濃くするかは Core が決める（Vim は `Vim::search_highlight` と
//! `SearchHighlight::marks`、バーは `FindBar::marks`）。バーを開いている間はバーの一致を塗り、Vim の検索は
//! 塗らない。ここでは見えている行の前後 1 画面分だけの一致を求め、範囲の装飾で塗る。大きなファイルで一致が
//! 多くても（`/a`）、手間は見えている行の長さで決まる。Vim の検索の一致を求め直すのは、強調するパターンか
//! テキストの版が変わったときと、見えている行が求めた行から出たとき（スクロール）だけ。カーソルが動いたときは、
//! 求めた一致から今いる一致を決め直すだけ。
//!
//! 1 行がとても長いテキスト（改行のない JSON など）では、見えている行 = ほぼ全文になり、一致が上限まで増える。
//! エディタコンポーネントは塗る範囲 1 つごとに見えている行の折り返しの段をすべてなめるので、10 MB の 1 行では
//! 1 回の描画が秒の単位になる。求める行に長い行（[`zz_core::layout::LONG_LINE_BYTES`] より長い行）があるときは、
//! 見えている行ごとに、見えているバイトの範囲にかかる一致だけを塗る（[`LongLine`]。一致を求めるのは、その前後
//! 1 画面分まで）。折り返さずに横へスクロールしているときは、見えている桁の一致になる。見えているバイトの範囲は、
//! 配置が変わらない間は覚えたものを使う（[`LayoutMemo`]）。
//!
//! 範囲の装飾は四角くしか塗れないので、選択の角（`selection_corners`）と同じく、塗ったあとに角へ小さな扇形を
//! 重ねて丸く見せる。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{
    InputHitArea, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
};
use gpui_kit::component::{ActiveTheme as _, input::EditorState};
use gpui_kit::{
    AnyElement, App, ContentMask, Context, Entity, Hsla, IntoElement as _, PathBuilder, Pixels,
    Styled as _, WeakEntity, Window, canvas, point, px,
};
use zz_core::layout::selection::{self, Paint, Span};
use zz_core::pattern::match_marks::{MatchMark, MatchMarkKind, padded};
use zz_core::vim::SearchHighlight;

use super::DocumentView;
use super::editor::editor_background;
use super::find_bar::FindBarView;
use super::layout_memo::{LayoutMemo, LayoutPhase};
use super::selection_corners::{Ground, RADIUS_RATIO, Row, add_corner, layout_shapes};
use crate::rope_text::RopeText;

/// 検索の一致に重ねる色（テーマの `warning`）の濃さ。テキストの検索（Vim の検索・検索バー）と表の検索で共通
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
    /// エディタコンポーネントの配置から求めた値の覚え。カーソルと選択の角も読む
    layout: LayoutMemo,
}

/// 塗ったもの
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    /// 一致を求めた行（見えている行の前後 1 画面分）
    lines: Range<usize>,
    /// 求めた行に長い行があるとき、一致を求めた行と、その中のバイトの範囲（見えている所の前後 1 画面分）
    sought: Option<Vec<(usize, Range<usize>)>>,
    /// Vim の検索なら、求めた一致とそのときのパターン・テキストの版（カーソルが動いても求め直さない）
    vim: Option<(SearchHighlight, u64, Vec<Range<usize>>)>,
    marks: Vec<MatchMark>,
    colors: Colors,
}

/// 本文の左端の x（行番号の欄の右）。エディタコンポーネントが最後に配置したもので、配置の前は `None`。
///
/// 枠の左端に、行番号の欄の幅（本文の原点までの距離）を足した所。横にスクロールしていても変わらない
/// （行頭の位置から求めると、長い行の終わりの方では位置を読む手間が行頭からの長さに比例する）
pub(super) fn text_left(state: &EditorState) -> Option<Pixels> {
    Some(state.input_bounds().left() + state.text_origin_offset()?)
}

/// 本文の左端の x の、前の求め方（テストで [`text_left`] の式と比べる）。
///
/// 横にスクロールしていなければ、見えている最初の行（`row`）の行頭の x。スクロールしていると行頭は枠の外なので、
/// 枠の左端から右へ、行番号の欄を抜ける所を 0.5 px まで二分して探す
#[cfg(test)]
pub(super) fn text_left_by_search(state: &EditorState, row: usize) -> Option<Pixels> {
    use gpui_kit::base::input::RopeExt as _;
    if state.scroll_offset().x == px(0.) {
        let first = state.text().line_start_offset(row);
        return Some(state.range_to_bounds(&(first..first))?.left());
    }
    let input = state.input_bounds();
    let in_gutter = |x| {
        state
            .hit_test(point(x, input.top()))
            .is_some_and(|hit| matches!(hit.area, InputHitArea::Gutter { .. }))
    };
    let (mut gutter, mut text) = (input.left(), input.right());
    if !in_gutter(gutter) {
        return Some(gutter);
    }
    while text - gutter > px(0.5) {
        let middle = gutter + (text - gutter) * 0.5;
        if in_gutter(middle) {
            gutter = middle;
        } else {
            text = middle;
        }
    }
    Some(text)
}

/// 見えている行ごとの、行の番号と見えているバイトの範囲
pub(super) type VisibleBytes = Vec<(usize, Range<usize>)>;

/// 見えている行ごとの、見えているバイトの範囲（エディタコンポーネントが最後に配置したもの）。
///
/// 行の見えている所の左上の文字から、右下の文字の次まで。折り返していれば見えている段の先頭から末尾まで、
/// 折り返していなければ（横にスクロールしていても）見えている桁の範囲になる。左端は本文の左端（行番号の欄の右）で
/// 読む（[`text_left`]）。左端で半分より多く隠れた文字は入らない（その文字だけが見えている一致は塗らない）。
///
/// 位置を読む手間は、行ごとに行頭からの長さに比例する（折り返さない長い行の終わりの方では重い）
pub(super) fn visible_bytes(state: &EditorState) -> Option<VisibleBytes> {
    visible_bytes_where(state, |_| true)
}

/// [`visible_bytes`] のうち、`wanted` の行（折り返す前の行の番号）だけ。ほかの行の位置は尋ねない
pub(super) fn visible_bytes_where(
    state: &EditorState,
    wanted: impl Fn(usize) -> bool,
) -> Option<VisibleBytes> {
    let rows = state.visible_row_range()?.filter(|row| wanted(*row));
    let left = text_left(state)?;
    let input = state.input_bounds();
    let at = |x, y| match state.hit_test(point(x, y))?.area {
        InputHitArea::Text { offset, .. } => Some(offset),
        _ => None,
    };
    let right = input.right() - px(1.);
    let bytes = rows
        .filter_map(|row| {
            let bounds = state.row_bounds(row)?;
            let top = bounds.top().max(input.top());
            let bottom = bounds.bottom().min(input.bottom()) - px(1.);
            if bottom < top {
                return None;
            }
            let (start, end) = (at(left, top)?, at(right, bottom)?);
            (start <= end).then_some((row, start..end.saturating_add(1)))
        })
        .collect();
    Some(bytes)
}

/// エディタコンポーネントが最後に配置した見えている行に、長い行（[`zz_core::layout::LONG_LINE_BYTES`] より
/// 長い行）があるか。配置の前は `false`。
///
/// 長い行が見えている間は、行頭からの長さに比例して重くなるもの（角を丸める・カーソルの点滅で描き直し続ける）を
/// しない
pub(super) fn shows_long_line(state: &EditorState) -> bool {
    state
        .visible_row_range()
        .is_some_and(|rows| zz_core::layout::has_long_line(&RopeText(state.text()), rows))
}

/// 1 行がとても長いテキストでの、一致を求める範囲と塗る範囲（見えている行ごと）
struct LongLine {
    /// 一致を求める範囲: 行と、その中のバイトの範囲（見えている所の前後に 1 画面分ずつ足したもの。
    /// 少しのスクロールでは求め直さない）
    sought: Vec<(usize, Range<usize>)>,
    /// 塗る範囲: 見えている所（`sought` と同じ並び）
    shown: Vec<Range<usize>>,
}

impl LongLine {
    /// 求める行（`lines`）に長い行があるときの範囲。見えているバイトの範囲（[`visible_bytes`]）は、長い行が
    /// あるときだけ `visible` で読む。見えている所が `drawn`（前に一致を求めた範囲）の中にあれば、求める範囲はそれを
    /// そのまま使う。どの行もふつうの長さなら `None`（行の中の一致をすべて塗る）。見えている位置を読めないときも `None`
    fn new(
        text: &RopeText,
        lines: &Range<usize>,
        drawn: Option<&[(usize, Range<usize>)]>,
        visible: impl FnOnce() -> Option<VisibleBytes>,
    ) -> Option<Self> {
        if !zz_core::layout::has_long_line(text, lines.clone()) {
            return None;
        }
        let line =
            |row: usize| zz_core::pattern::match_marks::line_span(text, row..row.saturating_add(1));
        let visible = visible()?;
        let kept = drawn.filter(|drawn| {
            drawn.len() == visible.len()
                && drawn.iter().zip(&visible).all(|(drawn, shown)| {
                    drawn.0 == shown.0
                        && drawn.1.start <= shown.1.start
                        && shown.1.end <= drawn.1.end
                })
        });
        let sought = kept.map_or_else(
            || {
                let padded = |(row, shown): &(usize, Range<usize>)| {
                    let page = shown.len().max(1);
                    let span = line(*row)?;
                    let start = shown.start.saturating_sub(page).max(span.start);
                    let end = shown.end.saturating_add(page).min(span.end);
                    Some((*row, start..end))
                };
                visible.iter().filter_map(padded).collect()
            },
            <[_]>::to_vec,
        );
        let shown = visible.into_iter().map(|(_, shown)| shown).collect();
        Some(Self { sought, shown })
    }
}

/// 行ごとに求めた一致をつなぐ: 前の一致に重なるもの（行をまたぐ一致を、次の行でも見つけたとき）を除き、
/// 多くても `limit` 個
fn joined<T>(
    found: impl IntoIterator<Item = T>,
    range: impl Fn(&T) -> &Range<usize>,
    limit: usize,
) -> Vec<T> {
    let mut joined: Vec<T> = Vec::new();
    for item in found {
        if joined.len() >= limit {
            break;
        }
        if joined
            .last()
            .is_none_or(|last| range(last).end <= range(&item).start)
        {
            joined.push(item);
        }
    }
    joined
}

/// 一致（重ならず昇順。重なっていても、頭と終わりがどちらも昇順ならよい）のうち、`bytes` にかかるもの
pub(super) fn touching<'a>(ranges: &'a [Range<usize>], bytes: &Range<usize>) -> &'a [Range<usize>] {
    let first = ranges.partition_point(|range| range.end <= bytes.start);
    let end = ranges
        .partition_point(|range| range.start < bytes.end)
        .max(first);
    ranges.get(first..end).unwrap_or_default()
}

impl MatchMarks {
    pub(super) fn new(state: &Entity<EditorState>, cx: &mut App) -> Self {
        let marks = state.update(cx, |state, cx| {
            state.create_range_decorations_collection(Vec::new(), cx)
        });
        Self {
            marks,
            drawn: Rc::default(),
            layout: LayoutMemo::default(),
        }
    }

    /// エディタコンポーネントの配置から求めた値の覚え
    pub(super) fn layout(&self) -> &LayoutMemo {
        &self.layout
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

    /// エディタコンポーネントが最後に配置した見えている行で、塗るものを求める。塗り直す必要がなければ `None`。
    /// `phase` は読む時（描く前か、エディタコンポーネントがこのフレームを配置したあとか）
    fn plan(
        &self,
        state: &EditorState,
        source: &Source,
        bar: &FindBarView,
        generation: u64,
        phase: LayoutPhase,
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
        let long = LongLine::new(
            &text,
            &lines,
            drawn.as_ref().and_then(|drawn| drawn.sought.as_deref()),
            || self.layout.visible_bytes(state, phase),
        );
        let (sought, shown) = match long {
            Some(long) => (Some(long.sought), long.shown),
            None => (None, std::iter::once(0..usize::MAX).collect()),
        };
        let (vim, marks) = match source {
            Source::Vim { highlight, cursor } => {
                let cached = drawn
                    .as_ref()
                    .and_then(|drawn| drawn.vim.as_ref())
                    .filter(|(drawn_highlight, drawn_generation, _)| {
                        drawn_highlight == highlight && *drawn_generation == generation
                    })
                    .filter(|_| {
                        drawn
                            .as_ref()
                            .is_some_and(|drawn| drawn.lines == lines && drawn.sought == sought)
                    });
                let ranges = if let Some((_, _, ranges)) = cached {
                    ranges.clone()
                } else {
                    let _span = crate::instrument::span("vim.match_marks");
                    match &sought {
                        // 行ごとに、行の先頭から探す。次の行まで読むので、行をまたぐ一致も見つかる
                        Some(sought) => joined(
                            sought.iter().flat_map(|(row, bytes)| {
                                let rows = *row..row.saturating_add(2);
                                highlight.ranges_within(&text, rows, bytes, LIMIT)
                            }),
                            |range| range,
                            LIMIT,
                        ),
                        None => highlight.ranges(&text, lines.clone(), LIMIT),
                    }
                };
                let marks = if sought.is_some() {
                    let painted = joined(
                        shown
                            .iter()
                            .flat_map(|bytes| touching(&ranges, bytes).iter().cloned()),
                        |range| range,
                        LIMIT,
                    );
                    highlight.marks(&painted, *cursor)
                } else {
                    // ふつうの長さの行では、求めた一致をすべて塗る（描くたびに一致を写さない）
                    highlight.marks(&ranges, *cursor)
                };
                (Some((highlight.clone(), generation, ranges)), marks)
            }
            Source::Bar => {
                let found = shown
                    .iter()
                    .flat_map(|bytes| bar.marks(&text, lines.clone(), bytes, LIMIT));
                (None, joined(found, |mark| &mark.range, LIMIT))
            }
        };
        let next = Drawn {
            lines,
            sought,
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

    /// 塗っている一致のうち、見えている行にかかるもの
    fn visible(&self, state: &EditorState) -> Vec<MatchMark> {
        let Some(span) = state.visible_row_range().and_then(|rows| {
            zz_core::pattern::match_marks::line_span(&RopeText(state.text()), rows)
        }) else {
            return Vec::new();
        };
        let drawn = self.drawn.borrow();
        let Some(drawn) = drawn.as_ref() else {
            return Vec::new();
        };
        let first = drawn
            .marks
            .partition_point(|mark| mark.range.end <= span.start);
        drawn.marks[first..]
            .iter()
            .take_while(|mark| mark.range.start < span.end)
            .cloned()
            .collect()
    }
}

impl DocumentView {
    /// 何を塗るか: バーを開いていればバーの一致、閉じていれば Vim の検索（Vim OFF・`:noh` のあと・
    /// まだ探していないなら何も塗らない）
    fn match_mark_source(&self, cx: &App) -> Option<Source> {
        if self.find.is_open() {
            return Some(Source::Bar);
        }
        let highlight = self.active_vim()?.search_highlight()?;
        Some(Source::Vim {
            highlight,
            cursor: self.shown_cursor(cx),
        })
    }

    /// 検索の一致を塗り、角に扇形を重ねて丸く見せる。塗るものがなければ消す。
    ///
    /// 描く前に、前の配置の見えている行で塗る（パターンやテキストが変わったら、この描画から塗った所を出す）。
    /// エディタコンポーネントがこの描画で配置したあと（`canvas` の prepaint）にもう 1 度確かめ、スクロールで
    /// 求めた行から出ていたら塗り直して、もう 1 度描く。長い行が見えている間は角を丸めない
    pub(super) fn render_match_marks(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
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
            LayoutPhase::Before,
            colors,
        );
        if let Some(next) = plan {
            self.match_marks.apply(next, cx);
        }
        let ground = self.corner_ground(cx);
        let selected = self.painted_selections(window, cx);
        let selection_color = cx.theme().selection;
        let space = super::cursor::shape(window, " ", editor_background(cx), cx).width;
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
                    let _span = crate::instrument::span("match_marks.corners");
                    let state = editor.read(cx);
                    // 長い行が見えている間は丸めない（角の位置を尋ねる手間が行頭からの長さに比例する）
                    if shows_long_line(state) {
                        return None;
                    }
                    let shown = marks.visible(state);
                    let ranges: Vec<Range<usize>> =
                        shown.iter().map(|mark| mark.range.clone()).collect();
                    let (shapes, line_height, input) =
                        layout_shapes(state, &ranges, false, space, window, cx)?;
                    Some((shown, shapes, line_height, input))
                },
                move |_, layout, window, _| {
                    let Some((shown, shapes, line_height, input)) = layout else {
                        return;
                    };
                    let radius = line_height * RADIUS_RATIO;
                    // 一致が多いと扇形も多いので、同じ色の扇形をまとめて 1 つの形で塗る（形ごとに塗ると重い）
                    let mut paths: Vec<(Hsla, PathBuilder)> = Vec::new();
                    for (mark, rows) in shown.iter().zip(&shapes) {
                        let spans: Vec<Span> = rows.iter().map(|row| row.span).collect();
                        for corner in selection::corners(&spans, radius.into()) {
                            let row = &rows[corner.row];
                            let color = match corner.paint {
                                // 凹の角: 角の外側を一致の色で埋める
                                Paint::Selection => colors.of(mark.kind),
                                // 凸の角: 一致の色の下にある色で削る（選択の中なら選択の色を重ねた地の色）
                                Paint::Background => ground_under(
                                    row,
                                    corner.toward,
                                    ground,
                                    &selected,
                                    selection_color,
                                ),
                            };
                            let index = paths
                                .iter()
                                .position(|(same, _)| *same == color)
                                .unwrap_or_else(|| {
                                    paths.push((color, PathBuilder::fill()));
                                    paths.len() - 1
                                });
                            add_corner(&mut paths[index].1, row, line_height, corner);
                        }
                    }
                    window.with_content_mask(Some(ContentMask { bounds: input }), |window| {
                        for (color, path) in paths {
                            if let Ok(path) = path.build() {
                                window.paint_path(path, color);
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

    /// 配置の覚えが、値ごとに求めた回数（テストで確かめる）
    #[cfg(test)]
    pub(super) fn layout_computed(&self) -> super::layout_memo::Computed {
        self.match_marks.layout.computed()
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
        LayoutPhase::After,
        colors,
    );
    let Some(next) = next else {
        return false;
    };
    marks.apply(next, cx);
    true
}

/// 凸の角に重ねる色: 一致の色を塗る前にそこにあった色（地の色。選択の中なら選択の色を重ねたもの）
fn ground_under(
    row: &Row,
    toward: selection::Toward,
    ground: Ground,
    selected: &[Range<usize>],
    selection_color: Hsla,
) -> Hsla {
    let base = ground.of(row);
    let cell = row.corner_cell(toward);
    if selected.iter().any(|range| range.contains(&cell)) {
        base.blend(selection_color)
    } else {
        base
    }
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "選択が 1 つだけの期待値をそのまま書く"
)]
mod tests {
    use gpui_kit::{hsla, px};
    use zz_core::layout::selection::Toward;

    use super::*;

    /// 行ごとに求めた一致をつなぐと、前の一致に重なるもの（次の行でもう 1 度見つけた、行をまたぐ一致）は入れず、
    /// 上限の数で止める
    #[test]
    fn joining_drops_overlapping_ranges_and_stops_at_the_limit() {
        fn same(range: &Range<usize>) -> &Range<usize> {
            range
        }
        let found = [0..3, 5..9, 8..10, 9..12, 12..12, 20..21];
        assert_eq!(
            joined(found.clone(), same, 10),
            [0..3, 5..9, 9..12, 12..12, 20..21]
        );
        assert_eq!(joined(found, same, 2), [0..3, 5..9]);
        assert_eq!(joined(Vec::new(), same, 2), Vec::<Range<usize>>::new());
    }

    fn row(cells: Range<usize>, active: bool) -> Row {
        Row {
            span: Span {
                left: 0.,
                right: 10.,
            },
            top: px(0.),
            active,
            cells,
        }
    }

    /// 凸の角は、一致の色を塗る前の色で削る: 地の色（今の行なら今の行の背景）。角の文字が選択の中なら、
    /// 選択の色を重ねた地の色（Visual で選んだ中の一致の角が、選択の色ごと欠けないように）
    #[test]
    fn convex_corners_are_cut_with_the_color_under_the_mark() {
        let ground = Ground {
            plain: hsla(0., 0., 0.1, 1.),
            active: hsla(0., 0., 0.2, 1.),
        };
        let selection = hsla(0.5, 0.5, 0.5, 0.3);
        let (left, right) = (Toward::Right, Toward::Left);
        let plain = row(4..7, false);
        assert_eq!(
            ground_under(&plain, left, ground, &[], selection),
            ground.plain
        );
        let active = row(4..7, true);
        assert_eq!(
            ground_under(&active, right, ground, &[], selection),
            ground.active
        );
        // 選択 0..5 は左の角の文字（4）を含み、右の角の文字（6）を含まない
        let selected = [0..5];
        let blended = ground.plain.blend(selection);
        assert_eq!(
            ground_under(&plain, left, ground, &selected, selection),
            blended
        );
        assert_eq!(
            ground_under(&plain, right, ground, &selected, selection),
            ground.plain
        );
        assert_eq!(
            ground_under(&plain, right, ground, &[6..7], selection),
            blended,
            "右の角は最後の文字"
        );
        assert_eq!(
            ground_under(&plain, right, ground, &[7..8], selection),
            ground.plain
        );
    }

    #[test]
    fn corner_cells_are_the_first_and_last_characters_of_the_row() {
        assert_eq!(row(4..7, false).corner_cell(Toward::Right), 4);
        assert_eq!(row(4..7, false).corner_cell(Toward::Left), 6);
        assert_eq!(row(4..4, false).corner_cell(Toward::Left), 4);
    }
}
