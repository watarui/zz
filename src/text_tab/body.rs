//! 本文の場所に出すもの（[`Body`]）: テキストの画面だけか、その上に重ねたプレビューか、表か。
//!
//! 種類で答えが変わることは、できるだけここに集める（種類を足したら、ここの `match` でコンパイラが教える）。
//! 出す・しまうのは、プレビューが [`super::preview`]、表が [`super::table`]。テキストの画面
//! （[`super::text_view::TextView`]）は、どれを出している間もタブが持つ。

use std::ops::Range;

use gpui_kit::{App, Context, Entity, Pixels, Window};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::editor::Editor;
use zz_core::vim::guide::KeyGuide;
use zz_core::vim::keymap::Lead;

use super::TextTab;
use super::text_view::TextView;
use crate::preview_pane::PreviewPane;
use crate::status_parts::StatusBody;
use crate::table_pane::{self, OpenTable, TablePane};

/// 本文の場所に出すもの
pub(super) enum Body {
    /// 本文の画面
    Text,
    /// 本文の画面の上に重ねた Markdown のプレビュー
    Preview(Entity<PreviewPane>),
    /// 表（CSV / TSV。本文の画面は描かない）
    Table(OpenTable),
}

/// キーを読んでいる本文
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reader {
    Text,
    Table,
    Preview,
}

impl Body {
    /// 出している表
    pub(super) fn table(&self) -> Option<&Entity<TablePane>> {
        match self {
            Self::Table(table) => Some(table.pane()),
            Self::Text | Self::Preview(_) => None,
        }
    }

    /// 出しているプレビュー
    pub(super) fn preview(&self) -> Option<&Entity<PreviewPane>> {
        match self {
            Self::Preview(pane) => Some(pane),
            Self::Text | Self::Table(_) => None,
        }
    }

    /// 本文の画面が見えているか（隠している間は、変更箇所の印からの操作をしない）
    pub(super) fn shows_text(&self) -> bool {
        matches!(self, Self::Text)
    }

    /// ステータスバーの形
    pub(super) fn status(&self) -> StatusBody {
        match self {
            Self::Text | Self::Preview(_) => StatusBody::Text,
            Self::Table(_) => StatusBody::Table,
        }
    }

    /// プレビューの中（マウスで文字を選んだ）か、表の中（`DataTable` か、セルの入力欄）にフォーカスがあるか
    fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Text => false,
            Self::Preview(pane) => pane.read(cx).focused(window, cx),
            Self::Table(table) => table.pane().read(cx).has_focus(window, cx),
        }
    }

    /// キーを読んでいる本文（本文にフォーカスがあるとき）。プレビューのキーは、Vim を切っていても同じ。セルを書いて
    /// いる間は、だれも読まない
    pub(super) fn reader(&self, key_style: KeyStyle, cx: &App) -> Option<Reader> {
        let vim = key_style == KeyStyle::Vim;
        match self {
            Self::Text => vim.then_some(Reader::Text),
            Self::Table(table) => {
                (vim && !table.pane().read(cx).is_editing()).then_some(Reader::Table)
            }
            Self::Preview(_) => Some(Reader::Preview),
        }
    }

    /// 続きのキーを待っている前置きと、打ちかけのキー
    pub(super) fn pending(&self, editor: &Editor, cx: &App) -> Option<(Option<Lead>, String)> {
        match self {
            Self::Text => {
                let vim = editor.vim()?;
                Some((vim.pending().lead(), vim.pending_keys()))
            }
            Self::Table(table) => {
                let pane = table.pane().read(cx);
                Some((pane.lead(), pane.pending_keys()))
            }
            Self::Preview(pane) => Some((pane.read(cx).keys().lead(), String::new())),
        }
    }

    /// 続きのキーのキーガイド（待っていなければ `None`）
    pub(super) fn next_keys(
        &self,
        editor: &Editor,
        config: &AppConfig,
        cx: &App,
    ) -> Option<KeyGuide> {
        match self {
            Self::Text => editor.key_guide(),
            Self::Table(table) => table.pane().read(cx).key_guide(),
            Self::Preview(pane) => pane
                .read(cx)
                .keys()
                .key_guide(&crate::registry::leader(config)),
        }
    }

    /// 基本のキーの一覧
    pub(super) fn key_overview(&self, editor: &Editor, cx: &App) -> Option<KeyGuide> {
        match self {
            Self::Text => Some(editor.key_overview()),
            Self::Table(table) => table.pane().read(cx).key_guide_overview(),
            Self::Preview(_) => Some(zz_core::app::preview::key_guide_overview()),
        }
    }

    /// カーソルの行（本文の場所の上の端から）と、本文の場所の高さ。プレビューにはカーソルがない
    pub(super) fn cursor_row(&self, view: &TextView, cx: &App) -> Option<(Range<Pixels>, Pixels)> {
        match self {
            Self::Text => view.pane().read(cx).cursor_row(),
            Self::Table(table) => table.pane().read(cx).cursor_row(cx),
            Self::Preview(_) => None,
        }
    }
}

impl TextTab {
    /// 本文の場所に出すものを、付帯情報（言語と表示の切り替え）と設定に合わせる。言語を変えて表示が移るとき、
    /// プレビューから表へは、プレビューをしまってから表を出す。表からプレビューへは、表をしまって（テキストに戻して）
    /// からプレビューを出す
    pub(super) fn sync_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 差分の一覧は、プレビューにも表にもしない
        if self.is_diff_listing() {
            return;
        }
        self.sync_preview(window, cx);
        // プレビューは表にしない
        if self.body.preview().is_some() {
            return;
        }
        let shown = self.body.table().is_some();
        table_pane::sync_table(self, window, cx);
        if shown && self.body.table().is_none() {
            self.sync_preview(window, cx);
        }
    }

    /// キーを受ける所にフォーカスがあるか（本文の画面か、マウスで文字を選んだプレビューの中か、表の中）
    pub(super) fn on_body(&self, window: &Window, cx: &App) -> bool {
        self.has_focus(window, cx) || self.body.contains_focus(window, cx)
    }
}
