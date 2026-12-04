//! 不可視文字のうち、エディタコンポーネントが描かないものを重ねて描く。
//!
//! スペースとタブはエディタコンポーネントが描く。全角スペースと制御文字は範囲の装飾（枠）で示し、
//! 改行の記号は見えている行の行末に重ねて描く。

use std::ops::Range;
use std::time::Duration;

use gpui_kit::base::input::{
    RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, RopeExt as _,
};
use gpui_kit::component::{ActiveTheme, input::EditorState};
use gpui_kit::{
    AnyElement, App, Entity, Hsla, IntoElement as _, SharedString, Styled as _, Task, TextAlign,
    TextRun, Window, canvas, font, rgb,
};
use zz_core::config::InvisiblesConfig;
use zz_core::layout::invisibles::{self, Invisible};

/// 不可視文字の枠を調べ直すまでの待ち時間（打ち続けている間は調べない）
const MARK_DELAY: Duration = Duration::from_millis(150);

/// 改行の記号
const NEWLINE_MARK: &str = "↵";

/// 枠で囲む不可視文字（全角スペース・制御文字）の範囲。スペースとタブはエディタコンポーネントが描く
fn framed_ranges(text: &str, config: &InvisiblesConfig) -> Vec<Range<usize>> {
    invisibles::ranges(text, config)
        .filter(|(_, kind)| matches!(kind, Invisible::FullWidthSpace | Invisible::Control(_)))
        .map(|(range, _)| range)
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

    /// 不可視文字を表示するかが変わっていたら、枠を調べ直す（か消す）
    pub(super) fn set_shown(
        &mut self,
        shown: bool,
        editor: &Entity<EditorState>,
        config: &InvisiblesConfig,
        cx: &mut App,
    ) {
        if shown != self.shown {
            self.shown = shown;
            self.mark(editor, config, cx);
        }
    }

    /// エディタコンポーネントが描かない不可視文字（全角スペース・制御文字）を枠で囲む。
    /// テキストを変えるたびに全体を調べ直すので、少し待ってから裏で調べる
    pub(super) fn mark(
        &mut self,
        editor: &Entity<EditorState>,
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
        let editor = editor.clone();
        let marks = self.marks.clone();
        self.marking = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(MARK_DELAY).await;
            let text = cx.update(|cx| editor.read(cx).text().to_string());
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
            font: font(theme.mono_font_family.clone()),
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
                    let text = state.text();
                    let rows = state.visible_row_range()?;
                    // 改行で終わる行だけ（最後の行の後ろには改行がない）
                    let ends: Vec<_> = rows
                        .map(|row| text.line_end_offset(row))
                        .filter(|end| *end < text.len())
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_width_spaces_and_controls_are_framed() {
        let config = InvisiblesConfig::default();
        // 半角スペース・タブ・改行はエディタコンポーネントか改行の記号が描くので、枠にしない
        let text = "a b\tc\u{3000}d\u{7}\n";
        assert_eq!(framed_ranges(text, &config), [5..8, 9..10]);
    }
}
