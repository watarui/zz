//! 選択範囲への生成・変換（UUID・日時・連番・JSON・Base64・URL）。
//!
//! 生成は、選択が 1 つなら本文には入れず、クリップボードにコピーしてエディタの上のバーに値を出す
//! （別の場所へ貼るために作ることが多いため）。矩形選択なら行ごとに別の値を入れる。
//!
//! 計算は `zz-core` の [`transform_edit`]。ここは今の選択と時刻・乱数の種を渡し、
//! 返った置き換えを 1 回の置き換えにまとめて部品に当てる（元に戻すも 1 回で済む）。

use std::ops::Range;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, IntoElement as _, ParentElement, Styled, Window, div,
};
use zz_core::app::document::{DocumentNotice, Verdict};
use zz_core::transform::edit::{SelectionAfter, transform_edit};
use zz_core::transform::text_transform::{Environment, Generator, TextTransform};
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;

impl DocumentView {
    /// 選択範囲に生成・変換をかける。矩形選択なら行ごとの範囲それぞれにかける
    pub fn transform(
        &mut self,
        transform: TextTransform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = self.vim.mode();
        let selections: &[Range<usize>] = if self.vim_enabled() && mode == ModeKind::VisualBlock {
            &self.block
        } else {
            &[]
        };
        if matches!(transform, TextTransform::Generate(_)) && selections.len() <= 1 {
            self.generate_to_clipboard(transform, cx);
            return;
        }
        self.generated = None;
        if self.document.judge_edit() == Verdict::Block {
            self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
            cx.notify();
            return;
        }
        let (text, current) = {
            let state = self.state.read(cx);
            (state.text().to_string(), state.selected_range())
        };
        let edit = match transform_edit(
            transform,
            &text,
            selections,
            current,
            &Environment::current(),
        ) {
            Ok(edit) => edit,
            Err(error) => {
                self.notify_message(error.to_string(), true);
                cx.notify();
                return;
            }
        };
        let Some(replacement) = edit.merged(&text) else {
            return;
        };
        self.replace(replacement.range, &replacement.text, window, cx);
        match edit.selection {
            SelectionAfter::Cursor(offset) => self.select(offset..offset, cx),
            SelectionAfter::Ranges(ranges) => self.select_block(ranges, cx),
        }
        // ビジュアルモードなどは抜けて Normal に戻す（Insert モードならそのまま続けて打てる）
        if mode == ModeKind::Insert {
            self.expected_selection = self.state.read(cx).selected_range();
        } else {
            self.send(Event::Activated, window, cx);
        }
        self.notify_message(transform.title(), false);
        cx.notify();
    }

    /// 値を 1 つ作ってクリップボードにコピーし、バーに出す。連番は 1 つでは意味がないので知らせるだけ
    fn generate_to_clipboard(&mut self, transform: TextTransform, cx: &mut Context<Self>) {
        if transform == TextTransform::Generate(Generator::Sequence) {
            self.notify_message("連番は矩形選択（Ctrl-v）で行を選んでから使います", true);
            cx.notify();
            return;
        }
        match transform.apply(&[""], &Environment::current()) {
            Ok(values) => {
                let value = values.into_iter().next().unwrap_or_default();
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                self.generated = Some(Generated {
                    title: transform.title(),
                    value,
                });
            }
            Err(error) => self.notify_message(error.to_string(), true),
        }
        cx.notify();
    }

    /// 生成した値のバー（クリップボードにコピー済み）
    pub(super) fn render_generated_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let generated = self.generated.as_ref()?;
        let theme = cx.theme();
        let value = generated.value.clone();
        Some(
            h_flex()
                .gap_2()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .text_sm()
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(generated.title),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_family(theme.mono_font_family.clone())
                        .child(generated.value.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("コピーしました"),
                )
                .child(
                    Button::new("generated-copy")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .tooltip("もう一度コピー")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                        })),
                )
                .child(
                    Button::new("generated-hide")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.generated = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }
}

/// 生成してクリップボードにコピーした値
pub(super) struct Generated {
    title: &'static str,
    value: String,
}
