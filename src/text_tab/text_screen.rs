//! テキストの画面（[`TextScreen`]）: 本文の画面（[`TextPane`]）と、それを見せるためだけの状態。
//!
//! 文書の側（テキスト・Vim・付帯情報・保存）は [`super::TextTab`] が持ち、ここは文書を持たない。表・プレビューを
//! 見せている間も捨てない（その上に見せるものを替えるだけ。[`super::body`]）。

use gpui_kit::{App, Entity, FocusHandle, Window};
use zz_core::app::document::Document;
use zz_core::layout::scroll::{Placement, Scroll};
use zz_core::layout::view::EmptyLastLine;
use zz_core::vim::command::ScreenPosition;
use zz_core::vim::editor::Editor;

use super::mouse::Pressed;
use crate::text_pane::{Highlight, PaintedMatches, TextPane};

/// テキストの画面
pub(super) struct TextScreen {
    pane: Entity<TextPane>,
    /// 本文の画面に最後に渡したテキストの世代（変わったら、測ったものを捨てて描き直してもらう。変換中の文字でも
    /// 変わる）
    drawn: u64,
    /// 本文の上で左のボタンを押したまま引いているときの、押した所の単位と範囲
    pub(super) pressed: Pressed,
    /// Vim の `/` `?` で検索バーを開く前のスクロール位置（取り消したら戻す。`/` `?` を打っていなければ `None`）
    search_scroll: Option<Scroll>,
}

impl TextScreen {
    /// 本文の画面 `pane`（`editor` のテキストは、まだ渡していない）から作る
    pub(super) fn new(pane: Entity<TextPane>, editor: &Editor) -> Self {
        Self {
            pane,
            drawn: editor.buffer().generation(),
            pressed: Pressed::Released,
            search_scroll: None,
        }
    }

    pub(super) fn pane(&self) -> &Entity<TextPane> {
        &self.pane
    }

    /// 本文の画面のフォーカス
    pub(super) fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.pane.read(cx).focus_handle().cloned()
    }

    /// 本文の画面にフォーカスを置く
    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus) = self.focus_handle(cx) {
            window.focus(&focus, cx);
        }
    }

    /// 本文の画面に渡したテキストが、`editor` の今の世代より古いか
    pub(super) fn is_behind(&self, editor: &Editor) -> bool {
        self.drawn != editor.buffer().generation()
    }

    /// 今のテキストと、前に渡してからの変更の一覧と、色を付けるか（付帯情報が決める）を渡す
    pub(super) fn show_text(&mut self, editor: &mut Editor, document: &Document, cx: &mut App) {
        self.drawn = editor.buffer().generation();
        let text = editor.text().clone();
        let changes = editor.take_changes();
        let highlight = Highlight::from(document.highlights());
        self.pane.update(cx, |pane, cx| {
            pane.edited(text, &changes, document.language(), highlight, cx);
        });
    }

    /// 選択の一覧と、Core が決める塗り方・カーソルの形と、IME の変換中の文字の範囲と、塗る検索の一致を渡す
    pub(super) fn show_selections(
        &self,
        editor: &Editor,
        empty_last_line: EmptyLastLine,
        matches: Option<PaintedMatches>,
        cx: &mut App,
    ) {
        let selections = editor.drawn_selections();
        let (shape, cursor) = (editor.selection_shape(), editor.cursor_shape());
        let composition = editor
            .composition()
            .map_or_else(Vec::new, |composition| composition.ranges().to_vec());
        self.pane.update(cx, |pane, cx| {
            pane.select(&selections, shape, cursor, cx);
            pane.mark_composition(composition, cx);
            pane.count_empty_last_line(empty_last_line, cx);
            pane.highlight_matches(matches, cx);
        });
    }

    /// カーソルの行を、画面の `position` に見せる
    pub(super) fn place_cursor_line(&self, position: ScreenPosition, cx: &mut App) {
        let placement = match position {
            ScreenPosition::Top => Placement::Top,
            ScreenPosition::Center => Placement::Center,
            ScreenPosition::Bottom => Placement::Bottom,
        };
        self.pane
            .update(cx, |pane, cx| pane.place_cursor_line(placement, cx));
    }

    /// 今のスクロール位置を覚える（検索バーで Vim の `/` `?` を打ち始めた）
    pub(super) fn remember_scroll(&mut self, cx: &App) {
        self.search_scroll = Some(self.pane.read(cx).scroll_position());
    }

    /// 覚えたスクロール位置を捨てる（検索を決めた・Vim の外の操作で閉じた）
    pub(super) fn forget_scroll(&mut self) {
        self.search_scroll = None;
    }

    /// 覚えたスクロール位置に戻す（検索を取り消した）
    pub(super) fn restore_scroll(&mut self, cx: &mut App) {
        if let Some(scroll) = self.search_scroll.take() {
            self.pane
                .update(cx, |pane, cx| pane.restore_scroll(scroll, cx));
        }
    }
}
