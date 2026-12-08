//! 不可視文字のうち、エディタコンポーネントが描かないものを重ねて描く。
//!
//! スペースとタブは、両方を描くときはエディタコンポーネントが描く（片方だけは選べない）。片方だけのときは、
//! エディタコンポーネントと同じ記号を、見えている所のその文字に重ねて描く。全角スペースと制御文字は範囲の
//! 装飾（枠）で示し、改行の記号は見えている行の行末に重ねて描く。

use std::ops::Range;
use std::time::Duration;

use gpui_kit::base::input::{
    RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt as _,
};
use gpui_kit::component::{ActiveTheme, input::EditorState};
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Entity, Hsla, IntoElement as _, Pixels, SharedString,
    Styled as _, Task, TextAlign, TextRun, WeakEntity, Window, canvas, point, rgb, size,
};
use zz_core::config::InvisiblesConfig;
use zz_core::layout::invisibles::{self, Blank, Blanks, Invisible};
use zz_core::text::TextSource as _;

use super::DocumentView;
use super::cursor::shape;
use super::match_marks::{text_left, visible_bytes};
use crate::rope_text::RopeText;

/// 不可視文字の枠を調べ直すまでの待ち時間（打ち続けている間は調べない）
const MARK_DELAY: Duration = Duration::from_millis(150);

/// 改行の記号
const NEWLINE_MARK: &str = "↵";

/// 半角スペースの記号（エディタコンポーネントと同じ。字の半分の大きさで、スペースの幅の真ん中に置く）
const SPACE_MARK: &str = "•";
/// タブの記号（エディタコンポーネントと同じ。字の大きさで、タブの幅の左端に置き、はみ出す所は切る）
const TAB_MARK: &str = "→";

/// 枠で囲む不可視文字（全角スペース・制御文字）の範囲。スペースとタブはエディタコンポーネントが描く
fn framed_ranges(text: &str, config: &InvisiblesConfig) -> Vec<Range<usize>> {
    invisibles::ranges(text, config)
        .filter(|(_, kind)| matches!(kind, Invisible::FullWidthSpace | Invisible::Control(_)))
        .map(|(range, _)| range)
        .collect()
}

/// `text`（`start` から始まる所）の中の、`blank` の文字の位置
fn blank_offsets(text: &str, start: usize, blank: Blank) -> impl Iterator<Item = usize> + '_ {
    text.match_indices(blank.char())
        .map(move |(offset, _)| start + offset)
}

/// スペースかタブ 1 つの、記号を重ねる場所
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BlankCell {
    /// 文字が占める場所
    pub(super) cell: Bounds<Pixels>,
    /// そのうち見えている所（本文の枠の中。上下の端で欠けて見えている行・横にスクロールして行番号の欄の下に
    /// 隠れた所は除く）。記号はここからはみ出さない
    pub(super) shown: Bounds<Pixels>,
}

/// 見えている所の `blank` の文字が占める場所（エディタコンポーネントが最後に配置したもの）。描く前なら `None`。
///
/// 文字の場所は、文字の頭から同じ段の次の文字の頭まで。折り返した段の末尾に残る文字は、次の文字が次の段の
/// 頭にあるので、幅を `space`（本文のスペース 1 つの幅。タブも記号 1 つ分）にする
pub(super) fn blank_cells(
    state: &EditorState,
    blank: Blank,
    space: Pixels,
) -> Option<Vec<BlankCell>> {
    let text = RopeText(state.text());
    let input = state.input_bounds();
    // 左端は本文の左端（行番号の欄の右）
    let left = text_left(state, state.visible_row_range()?.start)?;
    let clip = Bounds::from_corners(point(left, input.top()), input.bottom_right());
    let cells = visible_bytes(state)?
        .into_iter()
        .flat_map(|(_, bytes)| {
            let start = bytes.start;
            blank_offsets(&text.slice(bytes), start, blank).collect::<Vec<_>>()
        })
        .filter_map(|offset| {
            let start = state.range_to_bounds(&(offset..offset))?;
            let next = state.range_to_bounds(&(offset + 1..offset + 1))?;
            let width = if next.top() == start.top() {
                next.left() - start.left()
            } else {
                space
            };
            let cell = Bounds::new(start.origin, size(width, start.size.height));
            Some(BlankCell {
                cell,
                shown: cell.intersect(&clip),
            })
        })
        .collect();
    Some(cells)
}

/// 改行の記号を置く位置: 見えている行（`rows`。折り返す前の行の番号）のうち、改行で終わる行の行末。
/// 最後の行の後ろには改行がないので置かない
fn newline_mark_offsets(text: &Rope, rows: Range<usize>) -> Vec<usize> {
    rows.map(|row| text.line_end_offset(row))
        .filter(|end| *end < text.len())
        .collect()
}

/// 重ねて描く不可視文字の状態
pub(super) struct InvisibleMarks {
    /// エディタコンポーネントが描かない不可視文字（全角スペース・制御文字）の枠
    marks: RangeDecorationCollection,
    /// 不可視文字を表示しているか（エディタコンポーネントに最後に設定した値）
    shown: bool,
    /// 枠を調べ直す処理（新しく始めたら古いものは捨てる）
    marking: Option<Task<()>>,
}

impl InvisibleMarks {
    pub(super) fn new(state: &Entity<EditorState>, cx: &mut App) -> Self {
        let marks = state.update(cx, |state, cx| {
            state.create_range_decorations_collection(Vec::new(), cx)
        });
        Self {
            marks,
            shown: false,
            marking: None,
        }
    }

    pub(super) fn is_shown(&self) -> bool {
        self.shown
    }

    /// 枠で囲んでいる範囲（テストで確かめる）
    #[cfg(test)]
    pub(super) fn framed(&self, cx: &App) -> Vec<Range<usize>> {
        self.marks.get_ranges(cx)
    }

    /// 不可視文字を表示するかが変わっていたら、枠を調べ直す（か消す）
    pub(super) fn set_shown(
        &mut self,
        shown: bool,
        view: WeakEntity<DocumentView>,
        config: &InvisiblesConfig,
        cx: &mut App,
    ) {
        if shown != self.shown {
            self.shown = shown;
            self.mark(view, config, cx);
        }
    }

    /// エディタコンポーネントが描かない不可視文字（全角スペース・制御文字）を枠で囲む。
    /// テキストを変えるたびに全体を調べ直すので、少し待ってから裏で調べる。全文はタブの版の写しを借りる
    pub(super) fn mark(
        &mut self,
        view: WeakEntity<DocumentView>,
        config: &InvisiblesConfig,
        cx: &mut App,
    ) {
        if !self.shown {
            self.marking = None;
            self.marks.set(Vec::new(), cx);
            return;
        }
        let config = config.clone();
        let color = config.color.map_or_else(
            || cx.theme().muted_foreground,
            |color| Hsla::from(rgb(color.to_u32())),
        );
        let marks = self.marks.clone();
        self.marking = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(MARK_DELAY).await;
            let Some(text) = cx.update(|cx| view.upgrade().map(|view| view.read(cx).text(cx)))
            else {
                return;
            };
            let ranges = cx
                .background_executor()
                .spawn(async move { framed_ranges(&text, &config) })
                .await;
            cx.update(|cx| {
                let decorations = ranges
                    .into_iter()
                    .map(|range| {
                        RangeDecoration::new(range)
                            .with_style(RangeDecorationStyle::Frame)
                            .with_color(color)
                    })
                    .collect();
                marks.set(decorations, cx);
            });
        }));
    }

    /// 不可視文字を出しているときの、改行の記号。
    ///
    /// エディタコンポーネントが描くのはスペースとタブだけで、行末の後ろには装飾も置けない。行末のブロックカーソルと同じく、
    /// エディタコンポーネントが配置した行末の位置（`range_to_bounds`）を読んで、見えている行の行末に記号を重ねる
    pub(super) fn render_newline_marks(
        &self,
        editor: &Entity<EditorState>,
        config: &InvisiblesConfig,
        window: &mut Window,
        cx: &App,
    ) -> Option<AnyElement> {
        if !self.shown || !config.newline {
            return None;
        }
        let theme = cx.theme();
        let color = config.color.map_or_else(
            || theme.muted_foreground.opacity(0.6),
            |color| Hsla::from(rgb(color.to_u32())),
        );
        let run = TextRun {
            len: NEWLINE_MARK.len(),
            font: crate::theme::mono_font(cx),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mark = window.text_system().shape_line(
            SharedString::new_static(NEWLINE_MARK),
            theme.mono_font_size,
            &[run],
            None,
        );
        let state = editor.clone();
        Some(
            canvas(
                move |_, _, cx| {
                    let state = state.read(cx);
                    let rows = state.visible_row_range()?;
                    let ends: Vec<_> = newline_mark_offsets(state.text(), rows)
                        .into_iter()
                        .filter_map(|end| state.range_to_bounds(&(end..end)))
                        .collect();
                    Some((ends, state.input_bounds()))
                },
                move |_, marks, window, cx| {
                    let Some((ends, input)) = marks else {
                        return;
                    };
                    for end in ends {
                        if input.contains(&end.origin) {
                            let _ = mark.paint(
                                end.origin,
                                end.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// 不可視文字を出していて、スペースとタブの片方だけを描くときの、その記号。
    ///
    /// エディタコンポーネントは両方を一緒にしか描かないので、片方だけのときは任せずに、見えている所のその文字の
    /// 場所（`range_to_bounds`）を読んで、エディタコンポーネントと同じ記号・色・置き方で重ねる
    pub(super) fn render_blank_marks(
        &self,
        editor: &Entity<EditorState>,
        config: &InvisiblesConfig,
        window: &mut Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let Blanks::Only(blank) = Blanks::of(config) else {
            return None;
        };
        if !self.shown {
            return None;
        }
        let theme = cx.theme();
        let color = theme
            .highlight_theme
            .style
            .editor_invisible
            .unwrap_or(theme.muted_foreground);
        let (text, size) = match blank {
            Blank::Space => (SPACE_MARK, theme.mono_font_size / 2.),
            Blank::Tab => (TAB_MARK, theme.mono_font_size),
        };
        let run = TextRun {
            len: text.len(),
            font: crate::theme::mono_font(cx),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mark =
            window
                .text_system()
                .shape_line(SharedString::new_static(text), size, &[run], None);
        let space = shape(window, " ", color, cx).width;
        let state = editor.clone();
        Some(
            canvas(
                move |_, _, cx| blank_cells(state.read(cx), blank, space),
                move |_, cells, window, cx| {
                    for BlankCell { cell, shown } in cells.into_iter().flatten() {
                        let origin = match blank {
                            Blank::Space => point(cell.center().x - mark.width / 2., cell.origin.y),
                            Blank::Tab => cell.origin,
                        };
                        // 見えていない所と、タブの幅からはみ出す所は描かない
                        let shown = ContentMask { bounds: shown };
                        window.with_content_mask(Some(shown), |window| {
                            let _ = mark.paint(
                                origin,
                                cell.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "枠が 1 つだけの期待値をそのまま書く"
)]
mod tests {
    use super::*;

    #[test]
    fn only_full_width_spaces_and_controls_are_framed() {
        let config = InvisiblesConfig::default();
        // 半角スペース・タブ・改行はエディタコンポーネントか改行の記号が描くので、枠にしない
        let text = "a b\tc\u{3000}d\u{7}\n";
        assert_eq!(framed_ranges(text, &config), [5..8, 9..10]);
    }

    #[test]
    fn kinds_turned_off_in_the_settings_are_not_framed() {
        let config = InvisiblesConfig {
            full_width_space: false,
            ..InvisiblesConfig::default()
        };
        assert_eq!(framed_ranges("\u{3000}\u{1b}", &config), [3..4]);
        let config = InvisiblesConfig {
            control: false,
            ..InvisiblesConfig::default()
        };
        assert_eq!(framed_ranges("\u{3000}\u{1b}", &config), [0..3]);
    }

    #[test]
    fn blank_offsets_are_in_the_whole_text() {
        let text = "a b\tc  \t";
        assert_eq!(
            blank_offsets(text, 10, Blank::Space).collect::<Vec<_>>(),
            [11, 15, 16]
        );
        assert_eq!(
            blank_offsets(text, 10, Blank::Tab).collect::<Vec<_>>(),
            [13, 17]
        );
    }

    #[test]
    fn newline_marks_go_after_lines_that_end_with_a_newline() {
        let text = Rope::from("ab\n\ncd");
        // 空の行にも置き、改行のない最後の行には置かない
        assert_eq!(newline_mark_offsets(&text, 0..3), [2, 3]);
        // 見えている行だけ
        assert_eq!(newline_mark_offsets(&text, 1..3), [3]);
        // 改行で終わるテキストの、そのあとの空の行にも置かない
        let text = Rope::from("ab\n");
        assert_eq!(newline_mark_offsets(&text, 0..2), [2]);
    }
}
