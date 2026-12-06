//! 表の状態機械（`Grid`）に起きたことを渡し、返った依頼を当てる（effects as data の解釈器）。
//! テキスト・エディタのカーソルと、表の状態を合わせるのもここ。
//!
//! 状態機械に渡すところ・索引を作り直すところ・セルの入力欄を開くところは表の中で済むので [`GridPane`] のメソッド。
//! 返った依頼を当てるところ（テキストを変える・検索バーやコマンドラインを開く・知らせる）は `DocumentView`。

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::component::input::EditorState;
use gpui_kit::{App, ClipboardItem, Context, FocusHandle, Focusable as _, Window};
use zz_core::app::document::{Access, DocumentEvent};
use zz_core::app::find::{FindEvent, Panel};
use zz_core::app::grid::{Caret, Command, Draft, Event as GridEvent, FindRequest, Reaction, View};
use zz_core::key::{Key, KeyInput};
use zz_core::search::Direction;
use zz_core::sheet::CellPos;
use zz_core::sheet::follow::followed_row;
use zz_core::text::{common_prefix, floor_char_boundary};
use zz_core::vim;

use super::{DocumentView, GridData, GridPane};
use crate::document_view::ViewEvent;
use crate::document_view::editor::TextChange;
use crate::rope_text::RopeText;

/// テキストが変わって索引を作り直したあと、`DocumentView` に頼むこと
struct TextChanged {
    /// どこから変わったか（表のカーソルが、そのセルへ付いていく）
    offset: usize,
    /// 見出しの行が付いていって動いた先（付帯情報に入れ直す）。動いていなければ `None`
    header_moved: Option<usize>,
}

impl GridPane {
    /// 起きたことを状態機械に渡す。受け取らなかったら `None`（`access` は付帯情報の読み取り専用か）
    fn handle(&mut self, event: GridEvent<'_>, access: Access, cx: &App) -> Option<Vec<Command>> {
        let reaction = {
            let editor = self.editor.read(cx);
            let draft = editor.value();
            let view = View {
                sheet: &self.data.sheet,
                text: &self.data.text,
                shown: &self.shown,
                page_rows: self.table.read(cx).visible_range().rows().len().max(1),
                // 見出しの行（固定して描いている行）までは、並べ替えで動かさない。見出しなしと、見出しにする行が
                // 表の外のとき（固定していない）は、すべて並べ替える
                header_rows: self.pinned().map_or(0, |row| row + 1),
                access,
                draft: Draft {
                    text: &draft,
                    caret: editor.cursor(),
                },
            };
            let _span = crate::telemetry::span("grid.key");
            self.grid.handle(event, &view)
        };
        log::trace!(
            "grid {event:?} -> {:?} {:?} {reaction:?}",
            self.grid.mode(),
            self.grid.cursor()
        );
        let Reaction::Handled(commands) = reaction else {
            return None;
        };
        Some(commands)
    }

    /// テキストが変わった: 索引を作り直し、見出しの行を付いていかせて、見せる行を決め直す
    fn text_changed(&mut self, text: Arc<str>) -> TextChanged {
        // どこから変わったか。元に戻したときなど、表が頼んでいない変化では、そのセルへ付いていく
        // （エディタコンポーネントは、元に戻してもカーソルを変えた場所へ動かさない）
        let offset = common_prefix(&self.data.text, &text);
        let data = GridData::new(text, self.data.sheet.delimiter());
        // 見出しの行は番号で覚えているので、それより上で行が足された・消されたら、同じ行に付いていかせる
        // （元に戻す・やり直すでも、テキストの前後だけで決まるので合う）
        let header = self.header_line.map(|row| {
            let (old, new) = (&self.data, &data);
            followed_row(&old.sheet, &old.text, &new.sheet, &new.text, row)
        });
        let header_moved = header.filter(|_| header != self.header_line);
        self.data = Rc::new(data);
        self.header_line = header;
        self.refresh_shown();
        TextChanged {
            offset,
            header_moved,
        }
    }

    /// エディタのカーソルを置き直す先: 表のカーソルがあるセルの先頭（エディタのカーソルがもうそのセルにあれば `None`）
    fn editor_offset(&self, editor: &EditorState) -> Option<usize> {
        let sheet = &self.data.sheet;
        let cursor = self.grid.cursor();
        if sheet.locate(editor.cursor()) == cursor {
            return None;
        }
        Some(floor_char_boundary(
            &RopeText(editor.text()),
            sheet.offset_of(cursor),
        ))
    }

    /// セルの入力欄に中身を入れて、フォーカスを置く
    fn open_cell_editor(&self, text: String, caret: Caret, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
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

    /// 表か、表のセルの入力欄にフォーカスがあるか（`holder` はタブのフォーカスの置き場所）
    fn owns_focus(&self, holder: &FocusHandle, window: &Window, cx: &App) -> bool {
        holder.is_focused(window)
            || self.table.read(cx).focus_handle(cx).is_focused(window)
            || self.editor.read(cx).focus_handle(cx).is_focused(window)
    }
}

impl DocumentView {
    /// 表に起きたことを渡し、返った依頼を当てる。表が受け取らなかったら false
    pub(super) fn grid_event(
        &mut self,
        event: GridEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let access = self.document.access();
        let Some(pane) = self.body.table_mut() else {
            return false;
        };
        let before = pane.grid.cursor();
        let Some(commands) = pane.handle(event, access, cx) else {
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
            Command::OpenEditor { text, caret } => {
                if let Some(pane) = self.body.table() {
                    pane.open_cell_editor(text, caret, window, cx);
                }
            }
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
                let colon = KeyInput::plain(Key::Char(':'), self.vim.now());
                self.send(vim::Event::Key(colon), window, cx);
            }
            // `gt` `gT`: テキストの Vim と同じく、タブの並びに頼む
            Command::Tabs(request) => cx.emit(ViewEvent::Tabs(request)),
            Command::Notify(notice) => {
                self.notify(&notice);
            }
            // 並べ替えバーの並べ替えが通った（止められたときは、この依頼は来ない）
            Command::NotifySorted(sorted) => {
                if let Some(pane) = self.body.table_mut() {
                    pane.remember_sort(cx);
                }
                self.notify(&sorted);
            }
        }
    }

    /// 表の状態が変わったあと: 描き直し、カーソルを見える位置に保ち、エディタのカーソルとフォーカスを合わせる
    fn grid_changed(&mut self, before: CellPos, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_grid_view(cx);
        if let Some(pane) = self.body.table() {
            let cursor = pane.grid.cursor();
            pane.reveal_cursor(cursor.row != before.row, cursor.column != before.column, cx);
        }
        // エディタのカーソルを、表のカーソルがあるセルに置く（もうそのセルにあれば動かさない）。
        // ステータスバーの列名の表示・元に戻したときの位置・テキスト表示に戻したときの位置になる
        let offset = self
            .body
            .table()
            .and_then(|pane| pane.editor_offset(self.state.read(cx)));
        if let Some(offset) = offset {
            self.place_cursor(offset, cx);
        }
        // 検索バーなど、ほかの場所にフォーカスがあるときは奪わない
        let owns_focus = self
            .body
            .table()
            .is_some_and(|pane| pane.owns_focus(&self.focus.holder, window, cx));
        if owns_focus {
            self.sync_focus(window, cx);
        }
        cx.notify();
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
        let TextChanged {
            offset,
            header_moved,
        } = pane.text_changed(text);
        if let Some(row) = header_moved {
            self.send_document(DocumentEvent::SetCsvHeaderLine(Some(row)), window, cx);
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
