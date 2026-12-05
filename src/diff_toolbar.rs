//! 差分のツールバー（左右の名前・向きを逆にするボタン・増減・並べ方・範囲）。
//!
//! タブの差分ビューア（[`crate::diff_view`]）と AI バーの中の差分（[`crate::diff_rows`]）が同じものを使う。
//! 折り返しのボタンはタブの差分ビューアだけが出す。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::{Context, Div, ParentElement, Styled, Window, div, px};
use zz_core::app::diff::{Diff, Direction, Layout, Scope};

use crate::i18n::t;

/// ツールバーを出す画面がすること
pub trait DiffToolbar: Sized + 'static {
    fn diff(&self) -> &Diff;
    /// 比べる向きを逆にする（名前の並びはそのままで、矢印が逆を向く）
    fn on_reverse(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn on_toggle_layout(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn on_toggle_scope(&mut self, window: &mut Window, cx: &mut Context<Self>);
    /// 折り返しを切り替える（[`Wrap::Hidden`] なら呼ばれない）
    fn on_toggle_wrap(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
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

/// ツールバー。並べたい所で、色や大きさを足して使う
pub fn toolbar<T: DiffToolbar>(this: &T, wrap: Wrap, cx: &mut Context<T>) -> Div {
    let diff = this.diff();
    let theme = cx.theme().clone();
    let counts = diff.counts();
    let summary = if diff.is_identical() {
        t("No differences").to_string()
    } else {
        format!("+{} −{}", counts.added, counts.removed)
    };
    let (arrow, hint) = match diff.direction() {
        Direction::LeftToRight => (
            IconName::ArrowRight,
            t("The left side is the original. Click to swap sides"),
        ),
        Direction::RightToLeft => (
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
        |id: &'static str, icon: IconName, tooltip: &'static str, wanted: Layout| {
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
        Layout::Unified,
    );
    let split = layout_button(
        "diff-split",
        IconName::Columns2,
        t("Split View"),
        Layout::Split,
    );
    let wrap_button = (wrap != Wrap::Hidden).then(|| {
        Button::new("diff-wrap")
            .ghost()
            .xsmall()
            .icon(IconName::TextWrap)
            .tooltip(t("Wrap Lines (Unified Only)"))
            .selected(wrap == Wrap::On)
            .disabled(wrap == Wrap::Unavailable)
            .on_click(cx.listener(|this, _, window, cx| this.on_toggle_wrap(window, cx)))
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
        .children(wrap_button)
        .child(unified)
        .child(split)
        .child(
            Button::new("diff-scope")
                .ghost()
                .xsmall()
                .icon(IconName::ListFilter)
                .tooltip(t("Show Changes Only"))
                .selected(diff.scope() == Scope::Changes)
                .on_click(cx.listener(|this, _, window, cx| this.on_toggle_scope(window, cx))),
        )
}
