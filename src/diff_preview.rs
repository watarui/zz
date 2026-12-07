//! 一括置換のプレビュー: すべて置換する前と後の差分を、検索バーのすぐ下に色付きの行の一覧で見せる。
//!
//! タブで開く差分ビューアは [`crate::diff_view`]（カーソルや選択が使える）。こちらは検索バーの下に埋め込む軽い表示:
//!
//! - 並べ方は上下（1 列）で、変わる行とその前後だけ。並べ方・範囲・向きを切り替えるボタンは出さない。
//!   上に 1 行、置き換える数と、増える行・減る行の数（`+3 −1`）を出す
//! - 置き換えるものがない（打つ途中で一致がなくなった）ときは、上の行に 0 件とだけ出し、差分の行は出さない
//! - 行は多いことがあるので、見えている行だけを描く（`uniform_list`）。長い行は横にスクロールして見る
//! - 高さは、上の行と「行の数 × 1 行の高さ」で、全体が [`MAX_HEIGHT`] まで。`uniform_list` は親の高さが決まって
//!   いないと 0 になるので、行の数から決める。収まらない分は縦にスクロールする（いちばん下の行が途中で切れない
//!   高さにする）
//! - 差分の計算は裏のスレッドでする（全文どうしを比べるので、大きなテキストでは時間がかかる。打つたびに作り直すので、
//!   画面のスレッドを止めない）。差分を作るのも、描くのに要る数（いちばん長い行の桁数・行番号の桁数）を数えるのも裏。
//!   新しく頼むと前の仕事を捨て、捨てた仕事の結果は当てない。計算している間は前の差分を見せておく（打つたびに
//!   空にしてちらつかせない）
//! - フォーカスを取らない（押しても置換欄のフォーカスはそのまま。Enter で当てられるように）。ホイールでスクロールだけする

use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::{ActiveTheme, Theme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, HighlightStyle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement, Pixels, Render, ScrollEvent, SharedString, Stateful, Styled,
    StyledText, Task, TestSupportExt as _, TextRun, Window, div, font, px, uniform_list,
};
use zz_core::app::diff::{self, Diff, DiffInput, Lines};
use zz_core::transform::line_diff::{UnifiedLine, line_text};

use zz_core::i18n::Message;

use crate::diff_toolbar::summary;
use crate::i18n::{render, t, tf};

/// プレビューの要素の ID（画面を出さないテストが高さを測り、押す）
pub const ID: &str = "diff-preview";

/// 行の要素の ID の名前（何行目かと組にする。画面を出さないテストが、描いた行を数える）
pub const LINE_ID: &str = "diff-preview-line";

/// プレビュー全体（上の行・行の一覧・下の線）の高さの上限
pub const MAX_HEIGHT: Pixels = px(280.);

/// 上の行（置き換える数と増減）の高さ
const HEADER_HEIGHT: Pixels = px(24.);

/// 下の線の太さ（`border_b_1`）
const BORDER_WIDTH: Pixels = px(1.);

/// タブ 1 つ分の幅（タブ文字を空白にするとき）
const TAB_WIDTH: usize = 4;

/// 横スクロールで、一番長い行の末尾を左端からこの桁数だけ残して止める
const SCROLL_MARGIN_COLUMNS: usize = 20;

/// すべて置換する前と後の差分を見せる画面。検索バーが持ち、置換の結果が変わるたびに [`DiffPreview::compare`] で
/// 作り直す（置き換えるものがなくなれば [`DiffPreview::show_empty`]）
#[derive(Default)]
pub struct DiffPreview {
    /// 見せているもの
    shown: Shown,
    /// 裏で計算している仕事（新しく頼むと前の仕事を捨て、その結果は受け取らない）
    computing: Option<Task<()>>,
    /// 本文を左へずらしている量
    scroll_x: Pixels,
    /// 横スクロールの上限（描くときに文字の幅から決める）
    max_scroll_x: Pixels,
}

/// 見せているもの
#[derive(Default)]
enum Shown {
    /// 最初の計算が済むまで（上の行に「計算中…」）
    #[default]
    Computing,
    /// 置き換えるものがない（上の行に 0 件。差分の行は出さない）
    Empty,
    /// 比べ終えた差分（ほかの 2 つよりずっと大きいので箱に入れる）
    Compared(Box<Comparison>),
}

impl Shown {
    /// 比べ終えた差分（出していなければ `None`）
    fn comparison(&self) -> Option<&Comparison> {
        match self {
            Self::Compared(comparison) => Some(comparison),
            Self::Computing | Self::Empty => None,
        }
    }
}

/// 比べ終えた差分と、描くのに要る数（どれも裏のスレッドで作る）
struct Comparison {
    diff: Diff,
    /// 置き換える数（上の行に出す）
    replacements: usize,
    /// 一番長い行の桁数
    max_columns: usize,
    /// 行番号の桁数（大きいほうのテキストの行数から）
    digits: usize,
}

impl Comparison {
    /// `before`（今の全文）と `after`（すべて置換したあとの全文）を比べる。全文の大きさに比例する仕事は
    /// すべてここでする（裏のスレッドで呼ぶ）。比べる時間の上限は、比べ始めたときから数える
    fn compute(before: Arc<str>, after: Arc<str>, replacements: usize) -> Self {
        let _span = crate::instrument::span("diff_preview.compute");
        let side = |text: Arc<str>| DiffInput {
            title: String::new(),
            text,
        };
        let (mut diff, job) = Diff::new(side(before), side(after));
        let accepted = diff.finish(job.run(Some(Instant::now() + diff::TIME_LIMIT)));
        debug_assert!(accepted, "作ったばかりの差分の計算なので、世代は合う");
        let max_columns = [&diff.old().text, &diff.new_side().text]
            .into_iter()
            .flat_map(|text| text.lines())
            .map(columns)
            .max()
            .unwrap_or(0);
        let digits = number_digits(&diff);
        Self {
            diff,
            replacements,
            max_columns,
            digits,
        }
    }
}

impl DiffPreview {
    /// `before`（今の全文）と `after`（すべて置換したあとの全文。置き換える数は `replacements`）を比べて見せる。
    /// 裏で比べ、済むまでは前の差分を見せておく。前に頼んだ計算は捨てる（結果を受け取らない）
    pub fn compare(
        &mut self,
        before: Arc<str>,
        after: Arc<str>,
        replacements: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work =
            cx.background_spawn(async move { Comparison::compute(before, after, replacements) });
        self.computing = Some(cx.spawn_in(window, async move |this, cx| {
            let comparison = work.await;
            let _ = this.update(cx, |this, cx| this.finish(comparison, cx));
        }));
    }

    /// 置き換えるものがない（0 件）と見せる。頼んでいた計算は捨てる（あとから古い差分が出てこないように）
    pub fn show_empty(&mut self, cx: &mut Context<Self>) {
        if matches!(self.shown, Shown::Computing) {
            log::debug!("replace preview: shown, nothing to replace");
        }
        self.computing = None;
        self.shown = Shown::Empty;
        cx.notify();
    }

    /// 裏の計算が済んだ（捨てた仕事の結果はここに来ない）。開いて最初に見せるときだけ、置き換える数・増える行と
    /// 減る行の数・一覧の段の数を debug のログに書く（打つたびに作り直したときは書かない）
    fn finish(&mut self, comparison: Comparison, cx: &mut Context<Self>) {
        if matches!(self.shown, Shown::Computing) {
            let counts = comparison.diff.counts();
            log::debug!(
                "replace preview: shown, {} replacements, +{} -{} lines in {} rows",
                comparison.replacements,
                counts.added,
                counts.removed,
                unified_lines(&comparison.diff).len()
            );
        }
        self.computing = None;
        self.shown = Shown::Compared(Box::new(comparison));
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

    /// 見えている行（`range`）を描く。どの行も高さを `row_height` にそろえる（一覧の高さを行の数から決めるので）
    fn render_rows(&self, range: Range<usize>, row_height: Pixels, cx: &App) -> Vec<AnyElement> {
        let Some(shown) = self.shown.comparison() else {
            return Vec::new();
        };
        let colors = Colors::new(cx, self.scroll_x);
        let sources = Sources {
            old: &shown.diff.old().text,
            new: &shown.diff.new_side().text,
        };
        let first = range.start;
        unified_lines(&shown.diff)
            .get(range)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(offset, line)| {
                div()
                    .id((LINE_ID, first + offset))
                    .h(row_height)
                    .child(unified_row(line, sources, shown.digits, &colors))
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    /// 一番長い行を、末尾の少し手前まで左へ送れる量（半角 1 文字の幅 × 桁数）
    fn max_scroll(&self, window: &mut Window, theme: &Theme) -> Pixels {
        let Some(shown) = self.shown.comparison() else {
            return px(0.);
        };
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
        let columns = shown.max_columns.saturating_sub(SCROLL_MARGIN_COLUMNS) as f32;
        width * columns
    }

    /// 上の行: 置き換える数と、増える行・減る行の数（最初の計算が済むまでは「計算中…」。置き換えるものがなければ
    /// 0 件とだけ）
    fn render_header(&self, theme: &Theme) -> Div {
        let header = h_flex()
            .flex_none()
            .h(HEADER_HEIGHT)
            .px_3()
            .gap_2()
            .text_size(px(12.5))
            .text_color(theme.muted_foreground);
        match &self.shown {
            Shown::Computing => header.child(t("Computing…")),
            Shown::Empty => header.child(render(&replacements(0))),
            Shown::Compared(shown) => {
                let (changes, simplified) = summary(&shown.diff, theme);
                header
                    .child(render(&replacements(shown.replacements)))
                    .child(changes)
                    .children(simplified)
            }
        }
    }
}

/// 置き換える数の文（英語は 1 件のときだけ単数）
fn replacements(count: usize) -> Message {
    match count {
        1 => zz_core::message!("1 replacement"),
        count => zz_core::message!("{} replacements", count),
    }
}

/// 見せている差分を、テストで読む
#[cfg(test)]
impl DiffPreview {
    /// 比べた元（今の全文。比べ終えた差分を出していなければ `None`）
    pub fn before(&self) -> Option<Arc<str>> {
        self.shown
            .comparison()
            .map(|shown| shown.diff.old().text.clone())
    }

    /// 置き換える数と、増える行・減る行の数（最初の計算が済むまでは `None`。0 件なら `(0, 0, 0)`）
    pub fn counts(&self) -> Option<(usize, usize, usize)> {
        match &self.shown {
            Shown::Computing => None,
            Shown::Empty => Some((0, 0, 0)),
            Shown::Compared(shown) => {
                let counts = shown.diff.counts();
                Some((shown.replacements, counts.added, counts.removed))
            }
        }
    }

    /// 見せる行を、記号と本文で（`-cat` `+dog` ` x`。省略の行は `⋯`、最後の改行がない印は `\`）
    pub fn lines(&self) -> Vec<String> {
        let Some(shown) = self.shown.comparison() else {
            return Vec::new();
        };
        let (old, new) = (&*shown.diff.old().text, &*shown.diff.new_side().text);
        unified_lines(&shown.diff)
            .iter()
            .map(|line| match line {
                UnifiedLine::Same { line, .. } => format!(" {}", line_text(old, line)),
                UnifiedLine::Removed(side) => format!("-{}", side.text(old)),
                UnifiedLine::Added(side) => format!("+{}", side.text(new)),
                UnifiedLine::Skipped(_) => "⋯".to_string(),
                UnifiedLine::NoNewline(_) => "\\".to_string(),
            })
            .collect()
    }
}

/// 上下に並べた行（プレビューは並べ方を切り替えないので、いつも上下）
fn unified_lines(diff: &Diff) -> &[UnifiedLine] {
    match diff.lines() {
        Lines::Unified(lines) => lines,
        Lines::Split(_) => &[],
    }
}

/// 1 行の高さ: 等幅の文字の 1 行の高さ（行の高さの決まりを、画面の画素にそろえたもの）。一覧の文字の行の高さも
/// これにする
fn row_height(window: &Window, theme: &Theme) -> Pixels {
    let line_height = window
        .text_style()
        .line_height
        .to_pixels(theme.mono_font_size.into(), window.rem_size());
    window.pixel_snap(line_height)
}

/// 行の一覧の高さ: 行の数 × 1 行の高さ。プレビュー全体（上の行・下の線を含む）が [`MAX_HEIGHT`] に収まる行の数まで
/// （行の高さの整数倍にして、いちばん下の行が途中で切れないようにする）
fn list_height(lines: usize, row_height: Pixels) -> Pixels {
    let room = MAX_HEIGHT - HEADER_HEIGHT - BORDER_WIDTH;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0 以上の小さい数（プレビューに入る行の数）"
    )]
    let fits = (room / row_height).floor().max(0.) as usize;
    row_height * lines.min(fits)
}

/// 行番号の桁数（大きいほうのテキストの行数から）
fn number_digits(diff: &Diff) -> usize {
    let lines = |text: &str| text.lines().count();
    let most = lines(&diff.old().text).max(lines(&diff.new_side().text));
    most.max(1).to_string().len()
}

impl Render for DiffPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        self.max_scroll_x = self.max_scroll(window, &theme);
        self.scroll_x = self.scroll_x.min(self.max_scroll_x);
        let row_height = row_height(window, &theme);
        let lines = self
            .shown
            .comparison()
            .map_or(0, |shown| unified_lines(&shown.diff).len());
        let list_height = list_height(lines, row_height);
        // 置き換えるものがない・違いがない（置き換えても同じ）なら、上の行だけ
        let list = (lines > 0).then(|| {
            div()
                .h(list_height)
                .font_family(theme.mono_font_family.clone())
                .text_size(theme.mono_font_size)
                .line_height(row_height)
                .on_scroll(cx.listener(Self::scroll))
                .child(
                    uniform_list(
                        "diff-preview-rows",
                        lines,
                        cx.processor(move |this, range, _, cx| {
                            this.render_rows(range, row_height, cx)
                        }),
                    )
                    .size_full(),
                )
        });
        v_flex()
            .id(ID)
            .flex_none()
            .h(HEADER_HEIGHT + list_height + BORDER_WIDTH)
            .overflow_hidden()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            // 押してもフォーカスを移さない（置換欄にフォーカスを残し、Enter で当てられるようにする）。
            // 止めないと、親のタブの画面（フォーカスを持てる要素）がフォーカスを取る
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .child(self.render_header(&theme))
            .children(list)
            .test_support()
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
}

impl Colors {
    fn new(cx: &App, scroll_x: Pixels) -> Self {
        let theme = cx.theme();
        Self {
            scroll_x,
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
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use zz_core::i18n::UiLanguage;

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

    /// 一覧の高さは行の数 × 1 行の高さで、全体（上の行・下の線を含む）が上限に収まる行の数まで
    #[test]
    fn the_list_is_as_tall_as_its_lines_up_to_the_limit() {
        let row = px(21.);
        assert_eq!(list_height(0, row), px(0.));
        assert_eq!(list_height(3, row), px(63.));
        // 280 − 24 − 1 = 255 に入るのは 12 行（252）
        assert_eq!(list_height(12, row), px(252.));
        assert_eq!(list_height(1000, row), px(252.));
        assert!(HEADER_HEIGHT + list_height(1000, row) + BORDER_WIDTH <= MAX_HEIGHT);
    }

    /// 見えないウインドウに、空のプレビューを出す
    fn preview(cx: &mut TestAppContext) -> (Entity<DiffPreview>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::load(cx);
        });
        cx.add_window_view(|_, _| DiffPreview::default())
    }

    /// 比べるよう頼み、裏の計算が済むまで進める
    fn compare(
        view: &Entity<DiffPreview>,
        cx: &mut VisualTestContext,
        before: &str,
        after: &str,
        replacements: usize,
    ) {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.compare(before.into(), after.into(), replacements, window, cx);
            });
        });
        cx.run_until_parked();
    }

    /// 描いた画面にある、最後の改行がない印の数
    fn no_newline_markers(cx: &mut VisualTestContext) -> usize {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all("diff-no-newline").len()
        })
    }

    /// 裏で比べ、済むまでは計算中。済んだら置き換える数・増減・行がそろう
    #[gpui_kit::test]
    fn compares_in_the_background(cx: &mut TestAppContext) {
        let (view, cx) = preview(cx);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.compare("cat\nx\n".into(), "dog\nx\n".into(), 1, window, cx);
            });
        });
        assert_eq!(view.read_with(cx, |view, _| view.counts()), None, "計算中");
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |view, _| view.counts()), Some((1, 1, 1)));
        assert_eq!(
            view.read_with(cx, |view, _| view.lines()),
            ["-cat", "+dog", " x"]
        );
    }

    /// 続けて頼めば、最後に頼んだものを見せる（前の仕事は捨てる）
    #[gpui_kit::test]
    fn the_last_comparison_wins(cx: &mut TestAppContext) {
        let (view, cx) = preview(cx);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.compare("a\n".into(), "b\n".into(), 1, window, cx);
                view.compare("a\n".into(), "c\n".into(), 1, window, cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |view, _| view.lines()), ["-a", "+c"]);
    }

    /// 0 件にすると、頼んでいた計算は捨てる（済んでも古い差分を出さない）。次に頼めば差分を出し直す
    #[gpui_kit::test]
    fn showing_empty_drops_the_pending_comparison(cx: &mut TestAppContext) {
        let (view, cx) = preview(cx);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.compare("cat\n".into(), "dog\n".into(), 1, window, cx);
                view.show_empty(cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |view, _| view.counts()), Some((0, 0, 0)));
        assert_eq!(
            view.read_with(cx, |view, _| view.lines()),
            Vec::<String>::new()
        );
        compare(&view, cx, "cat\n", "dog\n", 1);
        assert_eq!(view.read_with(cx, |view, _| view.lines()), ["-cat", "+dog"]);
    }

    /// 上の行の置き換える数: 英語は 1 件のときだけ単数。日本語は「件を置換」
    #[test]
    fn the_count_is_singular_only_for_one() {
        let text = |count, language| replacements(count).render(language);
        assert_eq!(text(0, UiLanguage::En), "0 replacements");
        assert_eq!(text(1, UiLanguage::En), "1 replacement");
        assert_eq!(text(2, UiLanguage::En), "2 replacements");
        assert_eq!(text(0, UiLanguage::Ja), "0 件を置換");
        assert_eq!(text(1, UiLanguage::Ja), "1 件を置換");
        assert_eq!(text(2, UiLanguage::Ja), "2 件を置換");
    }

    /// 最後の改行の有無だけが違えば、最後の行を変更にして印を出す
    #[gpui_kit::test]
    fn a_missing_final_newline_is_marked(cx: &mut TestAppContext) {
        let (view, cx) = preview(cx);
        compare(&view, cx, "a\nb\n", "a\nb", 1);
        assert_eq!(view.read_with(cx, |view, _| view.counts()), Some((1, 1, 1)));
        assert_eq!(
            view.read_with(cx, |view, _| view.lines()),
            [" a", "-b", "+b", "\\"]
        );
        assert_eq!(no_newline_markers(cx), 1);
        // 両方とも改行で終われば、印はない
        compare(&view, cx, "a\n", "b\n", 1);
        assert_eq!(no_newline_markers(cx), 0);
    }
}
