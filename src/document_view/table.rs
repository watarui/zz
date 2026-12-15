//! タブの画面（`DocumentView`）の側の、表（[`TablePane`]）の受け口。表のために `impl DocumentView` を書くのは
//! ここだけ。
//!
//! 表を出す・しまう、表に頼む、頼まれたことを並んだ順に当てる、表とバーを置くのは、持ち主によらない関数
//! （[`crate::table_pane`] の `sync_table`・`table_key`・`render_table` など）が決める。ここは、表の持ち主の約束
//! （[`TableOwner`]）を文書の画面の動きで実装し、文書の画面にだけあることを足す:
//!
//! - 差分の一覧とプレビュー（Markdown）は表にしない
//! - エディタコンポーネントは表の下に隠して描く（表表示の間は、Vim の外で置いたカーソルを Vim に直させない・
//!   エディタのスクロールを動かさない）

use std::sync::Arc;

use gpui_kit::{App, Context, Entity, Window};
use zz_core::app::document::{Document, DocumentEvent};
use zz_core::app::table::Settings;
use zz_core::command::CommandId;
use zz_core::config::AppConfig;
use zz_core::i18n::Message;
use zz_core::key::{Key, KeyInput};
use zz_core::text::RopeText;
use zz_core::transform::edit::TextEdit;
use zz_core::vim::{self, TabRequest};

use super::edit_history::UndoDirection;
use super::editor::TextChange;
use super::notices::{Severity, Shown};
use super::{Body, DocumentView, DocumentViewEvent};
use crate::table_pane::{self, OpenTable, TableOwner, TablePane};

impl DocumentView {
    /// 表表示にしているか
    #[cfg(test)]
    pub(in crate::document_view) fn shows_table(&self) -> bool {
        matches!(self.body, Body::Table(_))
    }

    /// Vim の外でカーソルを置いたときに、Vim に知らせて置ける位置へ直させるか。Vim を通して打っていて
    /// （Vim を使い、Insert モードでない）、エディタコンポーネントが表の下に隠れていないとき。
    /// 表表示では、エディタの選択は表のカーソルを写したものなので、Vim には渡さない
    pub(in crate::document_view) fn vim_places_cursor(&self) -> bool {
        match self.body {
            Body::Table(_) => false,
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => !self.typing_directly(),
        }
    }

    /// エディタコンポーネントが表の下に隠れているか（表表示）。隠れている間は、エディタのスクロールを動かさず、
    /// 元に戻したあとは変わった所の頭に置く
    pub(in crate::document_view) fn editor_is_covered_by_table(&self) -> bool {
        match self.body {
            Body::Table(_) => true,
            // プレビューもエディタコンポーネントを下に隠すが、今の動きのまま隠れていないとして扱う
            // （表と同じく何もしないほうがよいかは、確かめていない）
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => false,
        }
    }

    /// 表で見せるかどうかを、付帯情報（言語と表示の切り替え）に合わせる（[`table_pane::sync_table`]）
    pub(in crate::document_view) fn sync_table(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.body {
            // 差分の一覧とプレビュー（Markdown）は表にしない
            Body::DiffListing(_) | Body::Preview(_) => {}
            Body::Text | Body::Table(_) => table_pane::sync_table(self, window, cx),
        }
    }

    /// 今の処理が終わってから（テキストが変わっていれば索引を作り直したあとで）エディタのカーソルに付いていく
    pub(in crate::document_view) fn table_follow_editor_later(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            return;
        }
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                table_pane::table_follow_editor(this, window, cx);
            });
        });
    }

    /// 表の入力欄（セル・絞り込み・並べ替え）のどれかが、フォーカスを持って変換中か（表表示でなければ false）
    pub(in crate::document_view) fn table_is_composing(&self, window: &Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).is_composing(window, cx))
    }
}

impl TableOwner for DocumentView {
    fn table(&self) -> Option<&Entity<TablePane>> {
        self.body.table()
    }

    fn set_table(&mut self, table: Option<OpenTable>) -> Option<OpenTable> {
        let shown = self.body.take_table();
        if let Some(table) = table {
            self.body = Body::Table(table);
        }
        shown
    }

    fn table_text(&self, cx: &App) -> Arc<str> {
        self.text(cx)
    }

    fn text_cursor(&self, cx: &App) -> usize {
        self.editor.read(cx).cursor()
    }

    fn table_settings(&self) -> Settings {
        Settings {
            keymap: self.config.keymap,
            // テキストの Vim（`Document::vim_settings`）と同じ割り当て
            bindings: vim::keymap::VIM,
            leader: crate::registry::leader(&self.config),
            escape_sequences: self.config.vim.escape_sequences.clone(),
        }
    }

    fn document(&self) -> &Document {
        &self.document
    }

    fn config(&self) -> &AppConfig {
        &self.config
    }

    fn owns_focus(&self, window: &Window, _: &App) -> bool {
        self.focus.holder.is_focused(window)
    }

    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        Self::has_focus(self, window, cx)
    }

    fn replace_text(&mut self, edit: &TextEdit, window: &mut Window, cx: &mut Context<Self>) {
        let change = TextChange::Replace {
            range: edit.range.clone(),
            text: &edit.text,
        };
        self.change_text(change, window, cx);
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo_or_redo(UndoDirection::Undo, window, cx);
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo_or_redo(UndoDirection::Redo, window, cx);
    }

    fn place_text_cursor(&mut self, cx: &mut Context<Self>) {
        let keys = self.config.keymap;
        let offset = self.body.table().and_then(|pane| {
            let editor = self.editor.read(cx);
            pane.read(cx).editor_offset(
                &RopeText(editor.text()),
                editor.cursor(),
                &editor.selected_range(),
                keys,
            )
        });
        if let Some(offset) = offset {
            self.place_cursor(offset, cx);
        }
    }

    fn place_text_cursor_at(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.place_cursor(offset, cx);
    }

    fn reset_to_normal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_vim_to_normal(window, cx);
    }

    fn open_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let colon = KeyInput::plain(Key::Char(':'), self.vim.now());
        self.send_to_vim(vim::Event::Key(colon), window, cx);
    }

    fn cancel_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_to_vim(vim::Event::CommandLineCancelled, window, cx);
    }

    fn tabs(&mut self, request: TabRequest, cx: &mut Context<Self>) {
        cx.emit(DocumentViewEvent::Tabs(request));
    }

    fn run_app(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        Self::run_app(self, command, window, cx);
    }

    fn show_notice(&mut self, message: &Message, severity: Severity) {
        Self::show_notice(self, Shown::new(message, severity));
    }

    fn clear_notice(&mut self) {
        Self::clear_notice(self);
    }

    fn clear_notice_showing(&mut self, message: &Message) {
        Self::clear_notice_showing(self, message);
    }

    fn show_edit_blocked(&mut self) {
        Self::show_edit_blocked(self);
    }

    fn send_document(&mut self, event: DocumentEvent, window: &mut Window, cx: &mut Context<Self>) {
        Self::send_document(self, event, window, cx);
    }

    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_focus(window, cx);
    }
}
