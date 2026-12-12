//! 不可視文字を本文に重ねて描く。
//!
//! スペースとタブは、記号（スペースは中点 `·`、タブは `→`）を、見えている所のその文字に重ねて描く（エディタ
//! コンポーネントにも描く API があるが、行の全部の空白の場所を毎回求めるので、折り返さない長い行で固まる。片方だけも
//! 選べない）。記号は、Core の [`zz_core::layout::invisibles`] と設定のひな形の説明と同じにする。
//! 全角スペースと制御文字は範囲の装飾（枠）で示し、改行の記号は見えている行の行末に重ねて描く。
//!
//! 記号を置く位置を尋ねる手間は行頭からの長さに比例するので、長い行（[`zz_core::layout::LONG_LINE_BYTES`] より長い行）には
//! スペース・タブ・改行の記号を描かない（行ごとに長さを見て飛ばす）。
//!
//! 項目を伏せているタブでは、伏せている所（伏せる項目と読めない行）のスペース・タブの記号と枠を描かない（値の中の
//! 語の切れ目が見えないように）。改行の記号は行末（項目の外）なので、そのまま描く。

use std::ops::Range;
use std::rc::Rc;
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
use zz_core::layout::has_long_line;
use zz_core::layout::invisibles::{self, Blank, Invisible};
use zz_core::records::RecordLayout;
use zz_core::text::TextSource as _;

use super::DocumentView;
use super::cursor::shape;
use super::layout_memo::{text_left, visible_bytes_where};
use super::records::{covers, masked_ranges, masked_rows};
use crate::rope_text::RopeText;

/// 不可視文字の枠を調べ直すまでの待ち時間（打ち続けている間は調べない）
const MARK_DELAY: Duration = Duration::from_millis(150);

/// 改行の記号
const NEWLINE_MARK: &str = "↵";

/// 半角スペースの記号（中点。字の大きさで、スペースの幅の真ん中に置く）
const SPACE_MARK: &str = "·";
/// タブの記号（エディタコンポーネントと同じ。字の大きさで、タブの幅の左端に置き、はみ出す所は切る）
const TAB_MARK: &str = "→";

/// 枠で囲む不可視文字（全角スペース・制御文字）の範囲。スペースとタブは記号を重ねて描く。`masks` は伏せている
/// タブのレコードの形で、伏せている所の文字は囲まない（走査するのは、囲む文字のある行だけ）
fn framed_ranges(
    text: &str,
    config: &InvisiblesConfig,
    masks: Option<&RecordLayout>,
) -> Vec<Range<usize>> {
    let ranges = invisibles::ranges(text, config)
        .filter(|(_, kind)| matches!(kind, Invisible::FullWidthSpace | Invisible::Control(_)))
        .map(|(range, _)| range);
    let Some(layout) = masks else {
        return ranges.collect();
    };
    // 最後に走査した行（バイトの範囲）と、その行の伏せる範囲
    let mut line: Option<(Range<usize>, Vec<Range<usize>>)> = None;
    ranges
        .filter(|range| {
            let at = range.start;
            if !line
                .as_ref()
                .is_some_and(|(bytes, _)| bytes.start <= at && at <= bytes.end)
            {
                let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
                let end = text[at..]
                    .find('\n')
                    .map_or(text.len(), |newline| at + newline);
                line = Some((start..end, masked_ranges(layout, &text[start..end], start)));
            }
            line.as_ref().is_none_or(|(_, masked)| !covers(masked, at))
        })
        .collect()
}

/// `text`（`start` から始まる所）の中の、`blanks` のどれかの文字の位置と種類
fn blank_offsets<'a>(
    text: &'a str,
    start: usize,
    blanks: &'a [Blank],
) -> impl Iterator<Item = (usize, Blank)> + 'a {
    text.char_indices().filter_map(move |(offset, ch)| {
        blanks
            .iter()
            .find(|blank| blank.char() == ch)
            .map(|blank| (start + offset, *blank))
    })
}

/// スペースかタブ 1 つの、記号を重ねる場所
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BlankCell {
    /// 文字の種類
    pub(super) blank: Blank,
    /// 文字が占める場所
    pub(super) cell: Bounds<Pixels>,
    /// そのうち見えている所（本文の枠の中。上下の端で欠けて見えている行・横にスクロールして行番号の欄の下に
    /// 隠れた所は除く）。記号はここからはみ出さない
    pub(super) shown: Bounds<Pixels>,
}

/// 見えている所の `blanks` の文字が占める場所（エディタコンポーネントが最後に配置したもの）。描く前なら `None`。
/// 長い行の文字は入らない。
///
/// 文字の場所は、文字の頭から同じ段の次の文字の頭まで。折り返した段の末尾に残る文字は、次の文字が次の段の
/// 頭にあるので、幅を `space`（本文のスペース 1 つの幅。タブも記号 1 つ分）にする。
///
/// 位置を読む手間は行の頭からの長さに比例する（折り返さない長い行の終わりの方では重い）ので、1 文字に 1 回だけ、
/// 文字の頭から次の文字の頭までの範囲で読む
pub(super) fn blank_cells(
    state: &EditorState,
    blanks: &[Blank],
    space: Pixels,
    masked: impl Fn(usize) -> bool,
) -> Option<Vec<BlankCell>> {
    let _span = crate::instrument::span("invisibles.cells");
    let text = RopeText(state.text());
    let input = state.input_bounds();
    let line_height = state.line_height()?;
    // 左端は本文の左端（行番号の欄の右）
    let left = text_left(state)?;
    let clip = Bounds::from_corners(point(left, input.top()), input.bottom_right());
    let cells = visible_bytes_where(state, |row| !has_long_line(&text, row..row + 1))?
        .into_iter()
        .flat_map(|(_, bytes)| {
            let start = bytes.start;
            blank_offsets(&text.slice(bytes), start, blanks).collect::<Vec<_>>()
        })
        // 伏せている所の記号は描かない（位置を尋ねる前に落とす）
        .filter(|(offset, _)| !masked(*offset))
        .filter_map(|(offset, blank)| {
            // 頭から次の文字の頭までの範囲。同じ段なら高さは 1 行分、次の文字が次の段にあれば 2 行分以上
            let range = state.range_to_bounds(&(offset..offset + 1))?;
            let width = if range.size.height < line_height * 1.5 {
                range.size.width
            } else {
                space
            };
            let cell = Bounds::new(range.origin, size(width, line_height));
            Some(BlankCell {
                blank,
                cell,
                shown: cell.intersect(&clip),
            })
        })
        .collect();
    Some(cells)
}

/// 見えている所の `blanks` の文字の場所のうち、伏せている所（`masks` は伏せているタブのレコードの形）でないもの
fn shown_blank_cells(
    state: &EditorState,
    blanks: &[Blank],
    space: Pixels,
    masks: Option<&RecordLayout>,
) -> Option<Vec<BlankCell>> {
    // 見えている行の、伏せている所（伏せていなければ空）
    let masked = match masks {
        Some(layout) => masked_rows(layout, state.text(), state.visible_row_range()?),
        None => Vec::new(),
    };
    blank_cells(state, blanks, space, |offset| covers(&masked, offset))
}

/// 改行の記号を置く位置: 見えている行（`rows`。折り返す前の行の番号）のうち、改行で終わる行の行末。
/// 最後の行の後ろには改行がないので置かない。長い行の後ろにも置かない
fn newline_mark_offsets(text: &Rope, rows: Range<usize>) -> Vec<usize> {
    rows.filter(|row| !has_long_line(&RopeText(text), *row..row + 1))
        .map(|row| text.line_end_offset(row))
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
    /// 最後に描いたスペース・タブの記号の場所（テストで見る）
    #[cfg(test)]
    drawn_blanks: std::rc::Rc<std::cell::RefCell<Vec<BlankCell>>>,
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
            #[cfg(test)]
            drawn_blanks: std::rc::Rc::default(),
        }
    }

    /// 最後に描いたスペース・タブの記号の場所（テストが読む）
    #[cfg(test)]
    pub(super) fn drawn_blanks(&self) -> Vec<BlankCell> {
        self.drawn_blanks.borrow().clone()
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
            // 調べる時の、伏せている所も一緒に読む
            let Some((text, layout)) = cx.update(|cx| {
                view.upgrade().map(|view| {
                    let view = view.read(cx);
                    let layout = super::records::masking_layout(&view.document).cloned();
                    (view.text(cx), layout)
                })
            }) else {
                return;
            };
            let ranges = cx
                .background_executor()
                .spawn(async move { framed_ranges(&text, &config, layout.as_ref()) })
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

    /// 伏せている所が変わったかもしれない（言語・定義・項目の伏せ字）。枠を調べ直す。伏せるなら、前の枠を
    /// 待たずに消してから（調べ終わるまで、伏せる所に古い枠を残さない）
    pub(super) fn masks_changed(
        &mut self,
        masks: bool,
        view: WeakEntity<DocumentView>,
        config: &InvisiblesConfig,
        cx: &mut App,
    ) {
        if !self.shown {
            return;
        }
        if masks {
            self.marks.set(Vec::new(), cx);
        }
        self.mark(view, config, cx);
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

    /// 不可視文字を出しているときの、スペースとタブの記号。
    ///
    /// 見えている所のその文字の場所（`range_to_bounds`）を読んで、エディタコンポーネントと同じ記号・色・置き方で
    /// 重ねる（描く手間は見えている所の大きさで決まる）
    pub(super) fn render_blank_marks(
        &self,
        editor: &Entity<EditorState>,
        config: &InvisiblesConfig,
        masks: Option<Rc<RecordLayout>>,
        window: &mut Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let blanks: Vec<Blank> = Blank::shown_in(config).collect();
        if !self.shown || blanks.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let color = theme
            .highlight_theme
            .style
            .editor_invisible
            .unwrap_or(theme.muted_foreground);
        let font = crate::theme::mono_font(cx);
        let shape_mark = |text: &'static str, size: Pixels| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(SharedString::new_static(text), size, &[run], None)
        };
        let space_mark = shape_mark(SPACE_MARK, theme.mono_font_size);
        let tab_mark = shape_mark(TAB_MARK, theme.mono_font_size);
        let space = shape(window, " ", color, cx).width;
        let state = editor.clone();
        #[cfg(test)]
        let drawn = self.drawn_blanks.clone();
        Some(
            canvas(
                move |_, _, cx| {
                    let cells = shown_blank_cells(state.read(cx), &blanks, space, masks.as_deref());
                    #[cfg(test)]
                    drawn.replace(cells.clone().unwrap_or_default());
                    cells
                },
                move |_, cells, window, cx| {
                    for BlankCell { blank, cell, shown } in cells.into_iter().flatten() {
                        let (mark, origin) = match blank {
                            Blank::Space => (
                                &space_mark,
                                point(cell.center().x - space_mark.width / 2., cell.origin.y),
                            ),
                            Blank::Tab => (&tab_mark, cell.origin),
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
        assert_eq!(framed_ranges(text, &config, None), [5..8, 9..10]);
    }

    #[test]
    fn kinds_turned_off_in_the_settings_are_not_framed() {
        let config = InvisiblesConfig {
            full_width_space: false,
            ..InvisiblesConfig::default()
        };
        assert_eq!(framed_ranges("\u{3000}\u{1b}", &config, None), [3..4]);
        let config = InvisiblesConfig {
            control: false,
            ..InvisiblesConfig::default()
        };
        assert_eq!(framed_ranges("\u{3000}\u{1b}", &config, None), [0..3]);
    }

    #[test]
    fn blank_offsets_are_in_the_whole_text() {
        let text = "a b\tc  \t";
        let offsets = |blanks: &[Blank]| blank_offsets(text, 10, blanks).collect::<Vec<_>>();
        assert_eq!(
            offsets(&[Blank::Space]),
            [(11, Blank::Space), (15, Blank::Space), (16, Blank::Space)]
        );
        assert_eq!(offsets(&[Blank::Tab]), [(13, Blank::Tab), (17, Blank::Tab)]);
        assert_eq!(
            offsets(&[Blank::Space, Blank::Tab]),
            [
                (11, Blank::Space),
                (13, Blank::Tab),
                (15, Blank::Space),
                (16, Blank::Space),
                (17, Blank::Tab)
            ]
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

    /// 長い行（上限より 1 バイト長い行）の後ろには置かない。上限ちょうどの行と、長い行の前後の行には置く
    #[test]
    fn newline_marks_skip_long_lines() {
        use zz_core::layout::LONG_LINE_BYTES;
        let long = LONG_LINE_BYTES + 1;
        let text = Rope::from(
            format!(
                "ab\n{}\n{}\ncd\n",
                "x".repeat(long),
                "y".repeat(LONG_LINE_BYTES)
            )
            .as_str(),
        );
        let limit = 3 + long + 1 + LONG_LINE_BYTES;
        assert_eq!(newline_mark_offsets(&text, 0..4), [2, limit, limit + 3]);
    }
}
