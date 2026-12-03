//! 選択範囲への生成・変換（UUID・日時・連番・JSON・Base64・URL）。
//!
//! 計算は `zz-core` の [`transform_edit`]。ここは今の選択と時刻・乱数の種を渡し、
//! 返った置き換えを 1 回の置き換えにまとめて部品に当てる（元に戻すも 1 回で済む）。

use std::ops::Range;

use gpui_kit::{Context, Window};
use zz_core::app::document::{DocumentNotice, Verdict};
use zz_core::transform::edit::{SelectionAfter, transform_edit};
use zz_core::transform::text_transform::{Environment, TextTransform};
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
        if self.document.judge_edit() == Verdict::Block {
            self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
            cx.notify();
            return;
        }
        let mode = self.vim.mode();
        let selections: &[Range<usize>] = if mode == ModeKind::VisualBlock {
            &self.block
        } else {
            &[]
        };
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
}
