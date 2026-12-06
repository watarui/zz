//! 表の状態機械（`Grid`）に起きたことを渡し、返った依頼を当てる（effects as data の解釈器）。
//! テキスト・エディタのカーソルと、表の状態を合わせるのもここ。

use std::rc::Rc;

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::{App, ClipboardItem, Context, Focusable as _, Window};
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::{FindEvent, Panel};
use zz_core::app::grid::{Caret, Command, Draft, Event as GridEvent, FindRequest, Reaction, View};
use zz_core::key::{Key, KeyInput};
use zz_core::search::Direction;
use zz_core::sheet::CellPos;
use zz_core::sheet::follow::followed_row;
use zz_core::text::{common_prefix, floor_char_boundary};
use zz_core::vim;

use super::{DocumentView, GridData};
use crate::document_view::editor::TextChange;
use crate::rope_text::RopeText;

impl DocumentView {
    /// 表か、表のセルの入力欄にフォーカスがあるか
    fn grid_owns_focus(&self, window: &Window, cx: &App) -> bool {
        self.body.table().is_some_and(|pane| {
            self.focus.holder.is_focused(window)
                || pane.table.read(cx).focus_handle(cx).is_focused(window)
                || pane.editor.read(cx).focus_handle(cx).is_focused(window)
        })
    }

    /// 表に起きたことを渡し、返った依頼を当てる。表が受け取らなかったら false
    pub(super) fn grid_event(
        &mut self,
        event: GridEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table_mut() else {
            return false;
        };
        let before = pane.grid.cursor();
        let reaction = {
            let editor = pane.editor.read(cx);
            let draft = editor.value();
            let view = View {
                sheet: &pane.data.sheet,
                text: &pane.data.text,
                shown: &pane.shown,
                page_rows: pane.table.read(cx).visible_range().rows().len().max(1),
                // 見出しの行（固定して描いている行）までは、並べ替えで動かさない。見出しなしと、見出しにする行が
                // 表の外のとき（固定していない）は、すべて並べ替える
                header_rows: pane.pinned().map_or(0, |row| row + 1),
                access: self.document.access(),
                draft: Draft {
                    text: &draft,
                    caret: editor.cursor(),
                },
            };
            let _span = crate::telemetry::span("grid.key");
            pane.grid.handle(event, &view)
        };
        log::trace!(
            "grid {event:?} -> {:?} {:?} {reaction:?}",
            pane.grid.mode(),
            pane.grid.cursor()
        );
        let Reaction::Handled(commands) = reaction else {
            return false;
        };
        let mut replaced = false;
        for command in commands {
            replaced |= matches!(command, Command::Replace(_));
            self.apply_grid(command, window, cx);
        }
        // 置き換えを頼んだら、テキストが変わった知らせ（`grid_text_changed`）のあとでまとめて合わせる。
        // それまでは索引が古い
        if !replaced {
            self.grid_changed(before, window, cx);
        }
        true
    }

    /// 表の依頼を 1 つ当てる（effects as data の解釈器）
    fn apply_grid(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Replace(replacement) => {
                let change = TextChange::Replace {
                    range: replacement.range,
                    text: &replacement.text,
                };
                self.change_text(change, window, cx);
            }
            Command::OpenEditor { text, caret } => self.open_cell_editor(text, caret, window, cx),
            // フォーカスは、表の状態を合わせるとき（`grid_changed`）に表へ戻す
            Command::CloseEditor => {}
            Command::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Command::Undo => {
                self.change_text(TextChange::Action(&Undo), window, cx);
            }
            Command::Redo => {
                self.change_text(TextChange::Action(&Redo), window, cx);
            }
            Command::Find(request) => {
                let event = match request {
                    FindRequest::Open => FindEvent::Show(Panel::Find),
                    FindRequest::Next => FindEvent::Next(Direction::Forward),
                    FindRequest::Previous => FindEvent::Next(Direction::Backward),
                };
                self.send_find(event, window, cx);
            }
            // コマンドラインはテキストの Vim のものを使う（`:w` `:q` `:%s/…/…/` `:set`）
            Command::OpenCommandLine => {
                let colon = KeyInput::plain(Key::Char(':'), self.now());
                self.send(vim::Event::Key(colon), window, cx);
            }
            Command::Notify(notice) => {
                self.notify(&notice);
            }
            // 並べ替えバーの並べ替えが通った（止められたときは、この依頼は来ない）
            Command::NotifySorted(sorted) => {
                self.remember_sort(cx);
                self.notify(&sorted);
            }
        }
    }

    fn open_cell_editor(
        &self,
        text: String,
        caret: Caret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table() else {
            return;
        };
        pane.editor.update(cx, |editor, cx| {
            let end = text.len();
            editor.set_value(text, window, cx);
            match caret {
                Caret::Start => editor.set_selected_range(0..0, cx),
                Caret::End => editor.set_selected_range(end..end, cx),
                Caret::SelectAll => editor.set_selected_range(0..end, cx),
            }
            editor.focus(window, cx);
        });
    }

    /// 表の状態が変わったあと: 描き直し、カーソルを見える位置に保ち、エディタのカーソルとフォーカスを合わせる
    fn grid_changed(&mut self, before: CellPos, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_grid_view(cx);
        let cursor = self.body.table().map_or(before, |pane| pane.grid.cursor());
        self.reveal_grid_cursor(cursor.row != before.row, cursor.column != before.column, cx);
        self.sync_editor_cursor(cx);
        // 検索バーなど、ほかの場所にフォーカスがあるときは奪わない
        if self.grid_owns_focus(window, cx) {
            self.sync_focus(window, cx);
        }
        cx.notify();
    }

    /// エディタのカーソルを、表のカーソルがあるセルに置く（もうそのセルにあれば動かさない）。
    /// ステータスバーの列名の表示・元に戻したときの位置・テキスト表示に戻したときの位置になる
    fn sync_editor_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.body.table() else {
            return;
        };
        let sheet = &pane.data.sheet;
        let cursor = pane.grid.cursor();
        let offset = {
            let state = self.state.read(cx);
            if sheet.locate(state.cursor()) == cursor {
                return;
            }
            floor_char_boundary(&RopeText(state.text()), sheet.offset_of(cursor))
        };
        self.place_cursor(offset, cx);
    }

    /// テキストが変わった: 索引を作り直して、表に知らせる
    pub(in crate::document_view) fn grid_text_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            return;
        }
        let text = self.text(cx);
        let Some(pane) = self.body.table_mut() else {
            return;
        };
        // どこから変わったか。元に戻したときなど、表が頼んでいない変化では、そのセルへ付いていく
        // （エディタコンポーネントは、元に戻してもカーソルを変えた場所へ動かさない）
        let offset = common_prefix(&pane.data.text, &text);
        let data = GridData::new(text, pane.data.sheet.delimiter());
        // 見出しの行は番号で覚えているので、それより上で行が足された・消されたら、同じ行に付いていかせる
        // （元に戻す・やり直すでも、テキストの前後だけで決まるので合う）
        let header = pane.header_line.map(|row| {
            let (old, new) = (&pane.data, &data);
            followed_row(&old.sheet, &old.text, &new.sheet, &new.text, row)
        });
        let moved = header != pane.header_line;
        pane.data = Rc::new(data);
        pane.header_line = header;
        pane.refresh_shown();
        if moved {
            self.send_document(DocumentEvent::SetCsvHeaderLine(header), window, cx);
        }
        self.grid_event(GridEvent::TextChanged { offset }, window, cx);
    }

    /// 表の外（検索・コマンドライン）でエディタのカーソルが動いた: そのセルへ付いていく
    pub(in crate::document_view) fn grid_follow_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            return;
        }
        let offset = self.state.read(cx).cursor();
        self.grid_event(GridEvent::Located { offset }, window, cx);
    }

    /// 今の処理が終わってから（テキストが変わっていれば索引を作り直したあとで）エディタのカーソルに付いていく
    pub(in crate::document_view) fn grid_follow_editor_later(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            return;
        }
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.grid_follow_editor(window, cx));
        });
    }
}
