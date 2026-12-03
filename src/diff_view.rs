//! 差分ビューア（タブの 1 つ）。
//!
//! 状態は `zz-core` の [`Diff`]。ここは上のバー（並べ方・変更箇所だけの切り替え、行数）と、
//! 行の一覧を描く。行は多いことがあるので、見えている行だけを描く（`uniform_list`）。
//! 長い行は折り返さず、横にスクロールして見る（行番号は動かさず、本文だけをずらす）。

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, Focusable, HighlightStyle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Render, ScrollEvent, SharedString,
    Styled, StyledText, TextRun, Window, div, font, px, uniform_list,
};
use zz_core::app::diff::{Diff, Direction, Layout, Lines, Scope};
use zz_core::transform::line_diff::{Row, Side, UnifiedLine};

gpui_kit::actions!(
    zz,
    [
        /// 差分の並べ方（上下 / 左右）を切り替える
        ToggleDiffLayout,
        /// 差分を変更箇所だけにするか全行にするかを切り替える
        ToggleDiffScope,
    ]
);

/// 差分ビューアのキーの文脈
pub const CONTEXT: &str = "DiffView";

/// タブ 1 つ分の幅（タブ文字を空白にするとき）
const TAB_WIDTH: usize = 4;

/// 横スクロールで、一番長い行の末尾を左端からこの桁数だけ残して止める
const SCROLL_MARGIN_COLUMNS: usize = 20;

pub struct DiffView {
    diff: Diff,
    focus: FocusHandle,
    /// 本文を左へずらしている量
    scroll_x: Pixels,
    /// 横スクロールの上限（描くときに文字の幅から決める）
    max_scroll_x: Pixels,
    /// 一番長い行の桁数
    max_columns: usize,
}

impl DiffView {
    pub fn new(diff: Diff, cx: &mut Context<Self>) -> Self {
        let max_columns = [&diff.old().text, &diff.new_side().text]
            .into_iter()
            .flat_map(|text| text.lines())
            .map(columns)
            .max()
            .unwrap_or(0);
        Self {
            diff,
            focus: cx.focus_handle(),
            scroll_x: px(0.),
            max_scroll_x: px(0.),
            max_columns,
        }
    }

    pub fn title(&self) -> String {
        self.diff.title()
    }

    pub fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn toggle_layout(&mut self, _: &ToggleDiffLayout, _: &mut Window, cx: &mut Context<Self>) {
        self.diff.toggle_layout();
        self.scroll_x = px(0.);
        cx.notify();
    }

    fn toggle_scope(&mut self, _: &ToggleDiffScope, _: &mut Window, cx: &mut Context<Self>) {
        self.diff.toggle_scope();
        cx.notify();
    }

    /// 比べる向きを逆にする（名前の並びはそのままで、矢印が逆を向く）
    fn reverse(&mut self, cx: &mut Context<Self>) {
        self.diff.reverse();
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let counts = self.diff.counts();
        let summary = if self.diff.is_identical() {
            "違いはありません".to_string()
        } else {
            format!("+{} −{}", counts.added, counts.removed)
        };
        let (arrow, hint) = match self.diff.direction() {
            Direction::LeftToRight => (IconName::ArrowRight, "左が変更前。押すと向きを逆にする"),
            Direction::RightToLeft => (IconName::ArrowLeft, "右が変更前。押すと向きを逆にする"),
        };
        let name = |title: &str| {
            div()
                .flex_shrink(1.)
                .min_w_0()
                .truncate()
                .child(title.to_string())
        };
        h_flex()
            .px_2()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .text_size(px(12.5))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .text_color(theme.muted_foreground)
                    .child(name(&self.diff.left().title))
                    .child(
                        Button::new("diff-reverse")
                            .ghost()
                            .xsmall()
                            .icon(arrow)
                            .tooltip(hint)
                            .on_click(cx.listener(|this, _, _, cx| this.reverse(cx))),
                    )
                    .child(name(&self.diff.right().title)),
            )
            .child(div().text_color(theme.muted_foreground).child(summary))
            .child(
                Button::new("diff-unified")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Rows2)
                    .tooltip("上下に並べる")
                    .selected(self.diff.layout() == Layout::Unified)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.diff.layout() != Layout::Unified {
                            this.toggle_layout(&ToggleDiffLayout, window, cx);
                        }
                    })),
            )
            .child(
                Button::new("diff-split")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Columns2)
                    .tooltip("左右に並べる")
                    .selected(self.diff.layout() == Layout::Split)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.diff.layout() != Layout::Split {
                            this.toggle_layout(&ToggleDiffLayout, window, cx);
                        }
                    })),
            )
            .child(
                Button::new("diff-scope")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ListFilter)
                    .tooltip("変更箇所だけを出す")
                    .selected(self.diff.scope() == Scope::Changes)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_scope(&ToggleDiffScope, window, cx);
                    })),
            )
    }

    /// 見えている行（`range`）を描く
    /// 横向きのスクロール（トラックパッドの横の動き・Shift とホイール）で本文をずらす
    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(window.line_height());
        if delta.x.abs() <= delta.y.abs() {
            return;
        }
        let scrolled = (self.scroll_x - delta.x).clamp(px(0.), self.max_scroll_x);
        if scrolled != self.scroll_x {
            self.scroll_x = scrolled;
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn render_rows(&self, range: Range<usize>, cx: &App) -> Vec<AnyElement> {
        let swap_columns = self.diff.direction() == Direction::RightToLeft;
        let colors = Colors::new(cx, self.scroll_x, swap_columns);
        let digits = self.number_digits();
        match self.diff.lines() {
            Lines::Unified(lines) => lines
                .get(range)
                .unwrap_or_default()
                .iter()
                .map(|line| unified_row(line, digits, &colors))
                .collect(),
            Lines::Split(rows) => rows
                .get(range)
                .unwrap_or_default()
                .iter()
                .map(|row| split_row(row, digits, &colors))
                .collect(),
        }
    }

    /// 一番長い行を、末尾の少し手前まで左へ送れる量（半角 1 文字の幅 × 桁数）
    fn max_scroll(&self, window: &mut Window, theme: &gpui_kit::component::Theme) -> Pixels {
        let run = TextRun {
            len: 1,
            font: font(theme.mono_font_family.clone()),
            color: theme.foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = window
            .text_system()
            .shape_line(
                SharedString::new_static("0"),
                theme.mono_font_size,
                &[run],
                None,
            )
            .width;
        // 桁数は画面に収まる程度の数なので f32 で足りる
        #[expect(clippy::cast_precision_loss, reason = "桁数は小さい")]
        let columns = self.max_columns.saturating_sub(SCROLL_MARGIN_COLUMNS) as f32;
        width * columns
    }

    /// 行番号の桁数（大きいほうのテキストの行数から）
    fn number_digits(&self) -> usize {
        let lines = |text: &str| text.lines().count();
        let most = lines(&self.diff.old().text).max(lines(&self.diff.new_side().text));
        most.max(1).to_string().len()
    }
}

impl Focusable for DiffView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        self.max_scroll_x = self.max_scroll(window, &theme);
        self.scroll_x = self.scroll_x.min(self.max_scroll_x);
        let count = self.diff.lines().len();
        let body: AnyElement = if count == 0 {
            div()
                .p_4()
                .text_color(theme.muted_foreground)
                .child("違いはありません")
                .into_any_element()
        } else {
            uniform_list(
                "diff-rows",
                count,
                cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
            )
            .size_full()
            .into_any_element()
        };
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(Self::toggle_layout))
            .on_action(cx.listener(Self::toggle_scope))
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .on_scroll(cx.listener(Self::scroll))
                    .child(body),
            )
    }
}

/// 差分の色（テーマの成功 / 危険の色を薄くしたもの）
struct Colors {
    added: Hsla,
    added_strong: Hsla,
    removed: Hsla,
    removed_strong: Hsla,
    muted: Hsla,
    skipped: Hsla,
    /// 本文を左へずらす量（色と一緒に行の描画へ渡す）
    scroll_x: Pixels,
    /// 左右に並べるとき、変更後を左に置く（向きを逆にしていても、名前の並びと列をそろえる）
    swap_columns: bool,
}

impl Colors {
    fn new(cx: &App, scroll_x: Pixels, swap_columns: bool) -> Self {
        let theme = cx.theme();
        Self {
            scroll_x,
            swap_columns,
            added: theme.success.opacity(0.2),
            added_strong: theme.success.opacity(0.45),
            removed: theme.danger.opacity(0.2),
            removed_strong: theme.danger.opacity(0.45),
            muted: theme.muted_foreground,
            skipped: theme.muted.opacity(0.5),
        }
    }
}

/// 行の種類（色と記号を決める）
#[derive(Clone, Copy)]
enum Kind {
    Same,
    Added,
    Removed,
}

impl Kind {
    fn sign(self) -> &'static str {
        match self {
            Self::Same => " ",
            Self::Added => "+",
            Self::Removed => "-",
        }
    }

    fn background(self, colors: &Colors) -> Option<Hsla> {
        match self {
            Self::Same => None,
            Self::Added => Some(colors.added),
            Self::Removed => Some(colors.removed),
        }
    }

    fn strong(self, colors: &Colors) -> Option<Hsla> {
        match self {
            Self::Same => None,
            Self::Added => Some(colors.added_strong),
            Self::Removed => Some(colors.removed_strong),
        }
    }
}

fn unified_row(line: &UnifiedLine, digits: usize, colors: &Colors) -> AnyElement {
    match line {
        UnifiedLine::Same { old, new, text } => line_row(
            [Some(*old), Some(*new)],
            Kind::Same,
            text,
            &[],
            digits,
            colors,
        ),
        UnifiedLine::Removed(side) => line_row(
            [Some(side.number), None],
            Kind::Removed,
            &side.text,
            &side.highlights,
            digits,
            colors,
        ),
        UnifiedLine::Added(side) => line_row(
            [None, Some(side.number)],
            Kind::Added,
            &side.text,
            &side.highlights,
            digits,
            colors,
        ),
        UnifiedLine::Skipped(count) => skipped_row(*count, colors),
    }
}

/// 上下に並べたときの 1 行（変更前と変更後の行番号・記号・本文）
fn line_row(
    numbers: [Option<usize>; 2],
    kind: Kind,
    text: &str,
    highlights: &[Range<usize>],
    digits: usize,
    colors: &Colors,
) -> AnyElement {
    let gutter = numbers
        .iter()
        .map(|number| number_text(*number, digits))
        .collect::<Vec<_>>()
        .join(" ");
    h_flex()
        .w_full()
        .whitespace_nowrap()
        .overflow_hidden()
        .when_some(kind.background(colors), Styled::bg)
        .child(div().px_2().text_color(colors.muted).child(gutter))
        .child(div().pr_1().text_color(colors.muted).child(kind.sign()))
        .child(body(text, highlights, kind, colors))
        .into_any_element()
}

fn split_row(row: &Row, digits: usize, colors: &Colors) -> AnyElement {
    let (left, right) = match row {
        Row::Same { old, new, text } => (
            half(
                Some((*old, text.as_str(), &[][..])),
                Kind::Same,
                digits,
                colors,
            ),
            half(
                Some((*new, text.as_str(), &[][..])),
                Kind::Same,
                digits,
                colors,
            ),
        ),
        Row::Changed(pair) => {
            fn side(side: Option<&Side>) -> Option<(usize, &str, &[Range<usize>])> {
                side.map(|side| (side.number, side.text.as_str(), side.highlights.as_slice()))
            }
            (
                half(side(pair.left()), Kind::Removed, digits, colors),
                half(side(pair.right()), Kind::Added, digits, colors),
            )
        }
        Row::Skipped(count) => return skipped_row(*count, colors),
    };
    let (left, right) = if colors.swap_columns {
        (right, left)
    } else {
        (left, right)
    };
    h_flex()
        .w_full()
        .child(left)
        .child(right)
        .into_any_element()
}

/// 左右に並べたときの片側。`None` なら空欄（相手側だけにある行）
fn half(
    side: Option<(usize, &str, &[Range<usize>])>,
    kind: Kind,
    digits: usize,
    colors: &Colors,
) -> AnyElement {
    let cell = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .whitespace_nowrap()
        .overflow_hidden();
    let Some((number, text, highlights)) = side else {
        return cell.bg(colors.skipped).into_any_element();
    };
    cell.flex()
        .when_some(kind.background(colors), Styled::bg)
        .child(
            div()
                .px_2()
                .text_color(colors.muted)
                .child(number_text(Some(number), digits)),
        )
        .child(body(text, highlights, kind, colors))
        .into_any_element()
}

fn skipped_row(count: usize, colors: &Colors) -> AnyElement {
    div()
        .w_full()
        .px_2()
        .bg(colors.skipped)
        .text_color(colors.muted)
        .child(format!("⋯ {count} 行"))
        .into_any_element()
}

/// 行の本文。変わった文字は濃い色で塗る
fn body(text: &str, highlights: &[Range<usize>], kind: Kind, colors: &Colors) -> AnyElement {
    let (text, highlights) = expand_tabs(text, highlights);
    // 空の行でも高さが揃うように、空白を 1 つ置く
    let text = if text.is_empty() {
        " ".to_string()
    } else {
        text
    };
    let styled = match kind.strong(colors) {
        Some(color) if !highlights.is_empty() => StyledText::new(SharedString::from(text))
            .with_highlights(highlights.into_iter().map(|range| {
                (
                    range,
                    HighlightStyle {
                        background_color: Some(color),
                        ..HighlightStyle::default()
                    },
                )
            })),
        _ => StyledText::new(SharedString::from(text)),
    };
    // 外側で切り、内側を左へずらす（横スクロール）
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(div().ml(-colors.scroll_x).child(styled))
        .into_any_element()
}

/// 行の表示上の桁数（半角を 1、それ以外を 2 と数える。タブは [`TAB_WIDTH`] 桁ごとにそろえる）
fn columns(line: &str) -> usize {
    line.chars().fold(0, |column, ch| match ch {
        '\t' => column + TAB_WIDTH - column % TAB_WIDTH,
        ch if ch.is_ascii() => column + 1,
        _ => column + 2,
    })
}

fn number_text(number: Option<usize>, digits: usize) -> String {
    match number {
        Some(number) => format!("{number:>digits$}"),
        None => " ".repeat(digits),
    }
}

/// タブ文字を空白にする（[`TAB_WIDTH`] 桁ごとにそろえる）。変わった文字の範囲もずらす
fn expand_tabs(text: &str, highlights: &[Range<usize>]) -> (String, Vec<Range<usize>>) {
    if !text.contains('\t') {
        return (text.to_string(), highlights.to_vec());
    }
    let mut expanded = String::with_capacity(text.len() + TAB_WIDTH);
    // 元のバイトオフセットごとの、空白にした後のオフセット（末尾の 1 つ先も入れる）
    let mut map = Vec::with_capacity(text.len() + 1);
    let mut column = 0;
    for (offset, ch) in text.char_indices() {
        while map.len() <= offset {
            map.push(expanded.len());
        }
        if ch == '\t' {
            let spaces = TAB_WIDTH - column % TAB_WIDTH;
            expanded.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            expanded.push(ch);
            column += 1;
        }
    }
    while map.len() <= text.len() {
        map.push(expanded.len());
    }
    let at = |offset: usize| map.get(offset).copied().unwrap_or(expanded.len());
    let highlights = highlights
        .iter()
        .map(|range| at(range.start)..at(range.end))
        .collect();
    (expanded, highlights)
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "範囲が 1 つの期待値をそのまま書く"
)]
mod tests {
    use super::*;

    #[test]
    fn 桁数は全角を2と数えタブをそろえる() {
        assert_eq!(columns("abc"), 3);
        assert_eq!(columns("aあ"), 3);
        assert_eq!(columns("a\tb"), 5);
        assert_eq!(columns(""), 0);
    }

    #[test]
    fn タブを空白にして範囲をずらす() {
        assert_eq!(
            expand_tabs("a\tbc", &[2..4]),
            ("a   bc".to_string(), vec![4..6])
        );
        assert_eq!(
            expand_tabs("\tx", &[0..1]),
            ("    x".to_string(), vec![0..4])
        );
        assert_eq!(expand_tabs("ab", &[0..1]), ("ab".to_string(), vec![0..1]));
    }
}
