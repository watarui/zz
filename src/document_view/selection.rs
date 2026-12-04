//! 選択とカーソルの見張り。
//!
//! Vim の状態機械は、エディタコンポーネントの選択を自分が頼んだとおりだと思っている。マウスなど Vim の外で
//! 選択が変わったら、頼んだもの（[`SelectionWatch`]）と比べて見つけ、Vim・検索バー・付帯情報に知らせる。

use std::ops::Range;

use gpui_kit::{App, Context, Window};
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::FindEvent;
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;

/// 最後に見た選択とカーソル
#[derive(Default)]
pub(super) struct SelectionWatch {
    /// 自分で（Vim の依頼などで）置いた選択範囲。これと違えば、外（マウスなど）で変わった
    expected: Range<usize>,
    /// 付帯情報に最後に知らせたカーソルの位置
    reported_cursor: usize,
}

impl DocumentView {
    /// カーソルを置く（自分で置いたものとして覚える。Vim には知らせない）
    pub(super) fn place_cursor(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.select(offset..offset, cx);
        self.selection.expected = offset..offset;
    }

    /// 保存しておいたカーソルの位置に戻す（付帯情報にも、もう知らせたものとして覚える）
    pub(super) fn restore_cursor(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.place_cursor(offset, cx);
        self.selection.reported_cursor = offset;
    }

    /// 今の選択を、自分で置いたものとして覚える（Vim の外で変わったと取り違えないように）
    pub(super) fn expect_current_selection(&mut self, cx: &App) {
        self.selection.expected = self.state.read(cx).selected_range();
    }

    /// Vim の外（マウスなど）で選択が変わったら Vim に知らせる
    pub(super) fn check_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ドラッグの途中では Vim に伝えない（選択を置き直すとドラッグの向きが狂う）。離したときにまとめて見る
        if self.focus.mouse_pressed() {
            return;
        }
        let (selection, cursor) = {
            let state = self.state.read(cx);
            (state.selected_range(), state.cursor())
        };
        if cursor != self.selection.reported_cursor {
            self.selection.reported_cursor = cursor;
            self.send_document(DocumentEvent::CursorMoved(cursor), window, cx);
        }
        if selection == self.selection.expected {
            return;
        }
        log::debug!(
            "selection changed outside Vim: {:?} -> {selection:?}",
            self.selection.expected
        );
        self.selection.expected = selection;
        self.send_find(FindEvent::SelectionChanged, window, cx);
        // 表表示では、エディタの選択は表のカーソルを写したものなので Vim には渡さない
        if self.shows_table() || self.typing_directly() || self.vim.mode() == ModeKind::Command {
            return;
        }
        self.send(Event::SelectionChanged, window, cx);
    }
}
