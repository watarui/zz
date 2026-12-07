//! 差分のツールバー（左右の名前・向きを逆にするボタン・増減・並べ方・範囲）。
//!
//! タブの差分ビューア（[`crate::diff_view`]）が使う。折り返しのボタンはタブの差分ビューアだけが出す。
//! 一括置換のプレビュー（[`crate::diff_preview`]）は、ボタンを出さず、増減の要約（[`summary`]）だけを使う。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _, Theme,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
};
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px,
};
use zz_core::app::diff::{CompareDirection, Diff, DiffLayout, DiffProgress, DiffScope};
use zz_core::transform::line_diff::Precision;

use crate::i18n::t;

/// ツールバーを出す画面がすること
pub trait DiffToolbar: Sized + 'static {
    fn diff(&self) -> &Diff;
    /// 比べる向きを逆にする（名前の並びはそのままで、矢印が逆を向く）
    fn on_reverse(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn on_toggle_layout(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn on_toggle_scope(&mut self, window: &mut Window, cx: &mut Context<Self>);
    /// 折り返しを切り替える（[`Wrap::Hidden`] なら呼ばれない）
    fn on_toggle_soft_wrap(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
}

/// 折り返しのボタン
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// 出さない
    Hidden,
    /// 出すが押せない（左右に並べているとき）
    Unavailable,
    Off,
    On,
}

/// 増減の要約（計算中・違いなし・`+3 −1`）と、比べきれなかったときの「簡略表示」の印
pub fn summary(diff: &Diff, theme: &Theme) -> (String, Option<impl IntoElement + use<>>) {
    let counts = diff.counts();
    let summary = match diff.status() {
        DiffProgress::Computing => t("Computing…").to_string(),
        DiffProgress::Ready(_) if diff.is_identical() => t("No differences").to_string(),
        DiffProgress::Ready(_) => format!("+{} −{}", counts.added, counts.removed),
    };
    // 比べきれなかったときは、変わった所をまとめて置き換えにしたと知らせる
    let simplified = (diff.status() == DiffProgress::Ready(Precision::Coarse)).then(|| {
        div()
            .id("diff-simplified")
            .flex_none()
            .text_color(theme.warning)
            .child(t("Simplified"))
            .tooltip(|window, cx| {
                Tooltip::new(t(
                    "Comparing took too long, so the remaining changes are shown as whole blocks",
                ))
                .build(window, cx)
            })
            .test_support()
    });
    (summary, simplified)
}

/// ツールバー。並べたい所で、色や大きさを足して使う
pub fn toolbar<T: DiffToolbar>(this: &T, wrap: Wrap, cx: &mut Context<T>) -> Div {
    let diff = this.diff();
    let theme = cx.theme().clone();
    let (summary, simplified) = summary(diff, &theme);
    let (arrow, hint) = match diff.direction() {
        CompareDirection::LeftToRight => (
            IconName::ArrowRight,
            t("The left side is the original. Click to swap sides"),
        ),
        CompareDirection::RightToLeft => (
            IconName::ArrowLeft,
            t("The right side is the original. Click to swap sides"),
        ),
    };
    let name = |title: &str| {
        div()
            .flex_shrink(1.)
            .min_w_0()
            .truncate()
            .child(title.to_string())
    };
    let layout = diff.layout();
    let layout_button =
        |id: &'static str, icon: IconName, tooltip: &'static str, wanted: DiffLayout| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(tooltip)
                .selected(layout == wanted)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.diff().layout() != wanted {
                        this.on_toggle_layout(window, cx);
                    }
                }))
        };
    let unified = layout_button(
        "diff-unified",
        IconName::Rows2,
        t("Unified View"),
        DiffLayout::Unified,
    );
    let split = layout_button(
        "diff-split",
        IconName::Columns2,
        t("Split View"),
        DiffLayout::Split,
    );
    let wrap_button = (wrap != Wrap::Hidden).then(|| {
        Button::new("diff-wrap")
            .ghost()
            .xsmall()
            .icon(IconName::TextWrap)
            .tooltip(t("Wrap Lines (Unified Only)"))
            .selected(wrap == Wrap::On)
            .disabled(wrap == Wrap::Unavailable)
            .on_click(cx.listener(|this, _, window, cx| this.on_toggle_soft_wrap(window, cx)))
    });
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
                .child(name(&diff.left().title))
                .child(
                    Button::new("diff-reverse")
                        .ghost()
                        .xsmall()
                        .icon(arrow)
                        .tooltip(hint)
                        .on_click(cx.listener(|this, _, window, cx| this.on_reverse(window, cx))),
                )
                .child(name(&diff.right().title)),
        )
        .child(div().text_color(theme.muted_foreground).child(summary))
        .children(simplified)
        .children(wrap_button)
        .child(unified)
        .child(split)
        .child(
            Button::new("diff-scope")
                .ghost()
                .xsmall()
                .icon(IconName::ListFilter)
                .tooltip(t("Show Changes Only"))
                .selected(diff.scope() == DiffScope::Changes)
                .on_click(cx.listener(|this, _, window, cx| this.on_toggle_scope(window, cx))),
        )
}
