//! 差分を色付きの行の一覧で見せる小さなビュー（バーの中で、テキストを書き換える前に差分を見せる）。
//!
//! タブで開く差分ビューアは [`crate::diff_view`]（カーソルや選択が使える）。こちらはバーの中に埋め込む軽い表示で、
//! 行は多いことがあるので見えている行だけを描く（`uniform_list`）。長い行は横にスクロールして見る。

use crate::i18n::{t, tf};
use std::ops::Range;
use std::time::Instant;

use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FocusHandle, Focusable, HighlightStyle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Render, ScrollEvent, SharedString,
    Stateful, Styled, StyledText, TestSupportExt as _, TextRun, Window, div, font, px,
    uniform_list,
};
use zz_core::app::diff::{self, Diff, CompareDirection, Job, Lines};
use zz_core::transform::line_diff::{Row, SplitHalf, UnifiedLine, DiffSide, line_text};

use crate::actions::{ToggleDiffLayout, ToggleDiffScope};
use crate::diff_toolbar::{DiffToolbar, Wrap, toolbar};

/// 差分のプレビュー（バーの中の差分）のキーの文脈
pub const CONTEXT: &str = "DiffPreview";

/// タブ 1 つ分の幅（タブ文字を空白にするとき）
const TAB_WIDTH: usize = 4;

/// 横スクロールで、一番長い行の末尾を左端からこの桁数だけ残して止める
const SCROLL_MARGIN_COLUMNS: usize = 20;

pub struct DiffPreview {
    diff: Diff,
    focus: FocusHandle,
    /// 本文を左へずらしている量
    scroll_x: Pixels,
    /// 横スクロールの上限（描くときに文字の幅から決める）
    max_scroll_x: Pixels,
    /// 一番長い行の桁数
    max_columns: usize,
    /// 行番号の桁数（大きいほうのテキストの行数から。作るときに 1 回だけ数える。向きを逆にしても変わらない）
    digits: usize,
}

/// その場で計算する（バーの差分は選んだ範囲の書き換えで小さいので、裏へは回さない。上限の時刻は付ける）
fn compute(diff: &mut Diff, job: Job) {
    let _span = crate::instrument::span("diff_preview.compute");
    diff.finish(job.run(Some(Instant::now() + diff::TIME_LIMIT)));
}

impl DiffPreview {
    /// `old`（変更前）と `new`（変更後）を比べて見せる
    pub fn new(old: diff::DiffInput, new: diff::DiffInput, cx: &mut Context<Self>) -> Self {
        let (mut diff, job) = Diff::new(old, new);
        compute(&mut diff, job);
        let max_columns = [&diff.old().text, &diff.new_side().text]
            .into_iter()
            .flat_map(|text| text.lines())
            .map(columns)
            .max()
            .unwrap_or(0);
        let digits = number_digits(&diff);
        Self {
            diff,
            digits,
            focus: cx.focus_handle(),
            scroll_x: px(0.),
            max_scroll_x: px(0.),
            max_columns,
        }
    }

    fn toggle_layout(&mut self, _: &ToggleDiffLayout, _: &mut Window, cx: &mut Context<Self>) {
        self.diff.toggle_layout();
        self.scroll_x = px(0.);
        cx.notify();
    }

    fn toggle_scope(&mut self, _: &ToggleDiffScope, _: &mut Window, cx: &mut Context<Self>) {
        let job = self.diff.toggle_scope();
        compute(&mut self.diff, job);
        cx.notify();
    }

    /// 比べる向きを逆にする（名前の並びはそのままで、矢印が逆を向く）
    fn reverse(&mut self, cx: &mut Context<Self>) {
        let job = self.diff.reverse();
        compute(&mut self.diff, job);
        cx.notify();
    }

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

    /// 見えている行（`range`）を描く
    fn render_rows(&self, range: Range<usize>, cx: &App) -> Vec<AnyElement> {
        let swap_columns = self.diff.direction() == CompareDirection::RightToLeft;
        let colors = Colors::new(cx, self.scroll_x, swap_columns);
        let digits = self.digits;
        let sources = Sources {
            old: &self.diff.old().text,
            new: &self.diff.new_side().text,
        };
        match self.diff.lines() {
            Lines::Unified(lines) => lines
                .get(range)
                .unwrap_or_default()
                .iter()
                .map(|line| unified_row(line, sources, digits, &colors))
                .collect(),
            Lines::Split(rows) => rows
                .get(range)
                .unwrap_or_default()
                .iter()
                .map(|row| split_row(row, sources, digits, &colors))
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
}

/// 行番号の桁数（大きいほうのテキストの行数から）
fn number_digits(diff: &Diff) -> usize {
    let lines = |text: &str| text.lines().count();
    let most = lines(&diff.old().text).max(lines(&diff.new_side().text));
    most.max(1).to_string().len()
}

impl DiffToolbar for DiffPreview {
    fn diff(&self) -> &Diff {
        &self.diff
    }

    fn on_reverse(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.reverse(cx);
    }

    fn on_toggle_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_layout(&ToggleDiffLayout, window, cx);
    }

    fn on_toggle_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_scope(&ToggleDiffScope, window, cx);
    }
}

impl Focusable for DiffPreview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DiffPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        self.max_scroll_x = self.max_scroll(window, &theme);
        self.scroll_x = self.scroll_x.min(self.max_scroll_x);
        let count = self.diff.lines().len();
        let body: AnyElement = if count == 0 {
            div()
                .p_4()
                .text_color(theme.muted_foreground)
                .child(t("No differences"))
                .into_any_element()
        } else {
            uniform_list(
                "diff-preview-rows",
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
            .child(toolbar(self, Wrap::Hidden, cx))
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

/// 比べた 2 つのテキスト（行の範囲はここを指す。変わっていない行と削除した行は変更前、追加した行は変更後）
#[derive(Clone, Copy)]
struct Sources<'a> {
    old: &'a str,
    new: &'a str,
}

fn unified_row(line: &UnifiedLine, sources: Sources, digits: usize, colors: &Colors) -> AnyElement {
    match line {
        UnifiedLine::Same { old, new, line } => line_row(
            [Some(*old), Some(*new)],
            Kind::Same,
            line_text(sources.old, line),
            &[],
            digits,
            colors,
        ),
        UnifiedLine::Removed(side) => line_row(
            [Some(side.number), None],
            Kind::Removed,
            side.text(sources.old),
            &side.changed,
            digits,
            colors,
        ),
        UnifiedLine::Added(side) => line_row(
            [None, Some(side.number)],
            Kind::Added,
            side.text(sources.new),
            &side.changed,
            digits,
            colors,
        ),
        UnifiedLine::Skipped(count) => skipped_row(*count, colors),
        UnifiedLine::NoNewline(_) => no_newline(colors)
            .w_full()
            .test_support()
            .into_any_element(),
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

fn split_row(row: &Row, sources: Sources, digits: usize, colors: &Colors) -> AnyElement {
    let (left, right) = match row {
        Row::Same { old, new, line } => {
            let text = line_text(sources.old, line);
            (
                half(Some((*old, text, &[][..])), Kind::Same, digits, colors),
                half(Some((*new, text, &[][..])), Kind::Same, digits, colors),
            )
        }
        Row::Changed(pair) => {
            fn side<'a>(
                side: Option<&'a SplitHalf>,
                source: &'a str,
            ) -> Option<(usize, &'a str, &'a [Range<usize>])> {
                side.map(|side| (side.number, side.text(source), side.changed.as_slice()))
            }
            (
                half(
                    side(pair.left(), sources.old),
                    Kind::Removed,
                    digits,
                    colors,
                ),
                half(side(pair.right(), sources.new), Kind::Added, digits, colors),
            )
        }
        Row::Skipped(count) => return skipped_row(*count, colors),
        // 印は改行のない側の列に出し、相手側は空欄
        Row::NoNewline(version) => {
            let marker = no_newline(colors)
                .flex_1()
                .min_w_0()
                .test_support()
                .into_any_element();
            let blank = half(None, Kind::Same, digits, colors);
            match version {
                DiffSide::Old => (marker, blank),
                DiffSide::New => (blank, marker),
            }
        }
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
        .child(tf!("⋯ {} lines", count))
        .into_any_element()
}

/// 最後の改行がない印（省略の行と同じ色。幅は呼ぶ側が決める）
fn no_newline(colors: &Colors) -> Stateful<Div> {
    div()
        .id("diff-no-newline")
        .px_2()
        .whitespace_nowrap()
        .overflow_hidden()
        .bg(colors.skipped)
        .text_color(colors.muted)
        .child(t("No newline at the end"))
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
        ch => column + char_columns(ch),
    })
}

/// タブでない 1 文字の表示上の桁数（半角を 1、それ以外を 2）
fn char_columns(ch: char) -> usize {
    if ch.is_ascii() { 1 } else { 2 }
}

fn number_text(number: Option<usize>, digits: usize) -> String {
    match number {
        Some(number) => format!("{number:>digits$}"),
        None => " ".repeat(digits),
    }
}

/// タブ文字を空白にする（表示上の桁で [`TAB_WIDTH`] 桁ごとにそろえる。数え方は [`columns`] と同じ）。
/// 変わった文字の範囲もずらす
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
            column += char_columns(ch);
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
    fn width_counts_fullwidth_as_two_and_aligns_tabs() {
        assert_eq!(columns("abc"), 3);
        assert_eq!(columns("aあ"), 3);
        assert_eq!(columns("a\tb"), 5);
        assert_eq!(columns(""), 0);
    }

    #[test]
    fn expands_tabs_to_spaces_and_shifts_ranges() {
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

    /// 全角のあとのタブも、見た目の桁（全角は 2）で次のタブ位置までを埋める（[`columns`] と同じ数え方）
    #[test]
    fn tabs_after_fullwidth_align_by_display_columns() {
        // `あ` は 2 桁なので、次のタブ位置（4 桁目）までは空白 2 つ
        assert_eq!(
            expand_tabs("あ\tb", &[4..5]),
            ("あ  b".to_string(), vec![5..6])
        );
        // `ああ` は 4 桁でタブ位置にちょうど乗るので、タブは 4 桁分
        assert_eq!(expand_tabs("ああ\tb", &[]).0, "ああ    b");
        for line in ["あ\tb", "aあ\tb", "ああ\tb", "\tあ\t", "aあい\tう\t"] {
            assert_eq!(
                columns(&expand_tabs(line, &[]).0),
                columns(line),
                "{line:?}"
            );
        }
    }

    /// 描いた画面にある、最後の改行がない印の数
    fn no_newline_markers(cx: &mut gpui_kit::VisualTestContext) -> usize {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("diff-no-newline").len()
        })
    }

    /// バーの中の差分でも、最後の改行の有無だけが違えば、最後の行を変更にして印を出す（上下でも左右でも 1 つ）
    #[gpui_kit::test]
    fn a_missing_final_newline_is_marked_in_the_bar(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::load(cx);
        });
        let side = |text: &str| diff::DiffInput {
            title: String::new(),
            text: text.into(),
        };
        let (view, cx) =
            cx.add_window_view(|_, cx| DiffPreview::new(side("a\nb\n"), side("a\nb"), cx));
        let counts = view.read_with(cx, |view, _| view.diff.counts());
        assert_eq!((counts.added, counts.removed), (1, 1));
        // `a` `−b` `+b` `印`
        assert_eq!(view.read_with(cx, |view, _| view.diff.lines().len()), 4);
        assert_eq!(no_newline_markers(cx), 1);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.toggle_layout(&ToggleDiffLayout, window, cx);
            });
        });
        // `a|a` `b|b` `|印`
        assert_eq!(view.read_with(cx, |view, _| view.diff.lines().len()), 3);
        assert_eq!(no_newline_markers(cx), 1);
        // 両方とも改行で終われば、印はない
        let (_, cx) = cx.add_window_view(|_, cx| DiffPreview::new(side("a\n"), side("b\n"), cx));
        assert_eq!(no_newline_markers(cx), 0);
    }
}
