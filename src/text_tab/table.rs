//! テキストのタブの側の、表（[`TablePane`]）の受け口。表のために書く `impl TextTab` は、ほかのファイルからは
//! ここの関数と持ち主によらない関数を呼ぶだけにする。
//!
//! 表を出す・しまう、表に頼む、頼まれたことを並んだ順に当てる、表とバーを置くのは、持ち主によらない関数
//! （[`crate::table_pane`] の `sync_table`・`table_key`・`render_table` など）が決める。ここは、表の持ち主の約束
//! （[`TableOwner`]）を Core の画面のないエディタ（`HeadlessEditor`）の入口で実装し、テキストのタブにだけあることを
//! 足す:
//!
//! - テキストの置き換えは `replace_match`（元に戻す 1 回分。読み取り専用なら止めて知らせる）、元に戻す・やり直すは
//!   `undo_outside_vim`・`redo_outside_vim`、テキストのカーソルを置くのは `select`（Vim の外で置いた扱い）
//! - 表を出している間、本文の画面（`TextPane`）は描かない。本文の画面のフォーカスは、タブのいちばん外側の要素に
//!   付け替えて、フォーカスの置き場所にする（キーはタブが横取りして表に回す）
//! - `:B11` は、コマンドラインで Enter を Core に渡す前に、打ってある文字列を表に読ませる
//! - プレビュー（Markdown）は表にしない

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, InteractiveElement as _, KeystrokeEvent,
    MouseMoveEvent, MouseUpEvent, Window, div,
};
use zz_core::app::document::{Document, DocumentEvent};
use zz_core::app::status_notice::Severity;
use zz_core::app::table::Settings;
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::i18n::Message;
use zz_core::key::{Key, KeyInput, Modifier};
use zz_core::text::Selections;
use zz_core::transform::edit::TextEdit;
use zz_core::vim::{self, CommandLineKind, TabRequest};

use super::preview::Body;
use super::{MessageLine, TextTab, TextTabEvent};
use crate::actions::TABLE_CONTEXT;
use crate::key_route::key_input;
use crate::table_pane::{self, OpenTable, TableOwner, TablePane};

impl TextTab {
    /// 表で見せているか
    pub(crate) fn shows_table(&self) -> bool {
        matches!(self.body, Body::Table(_))
    }

    /// 本文の場所に出すもの（プレビューか表）を、付帯情報（言語と表示の切り替え）と設定に合わせる。言語を変えて
    /// 表示が移るとき、プレビューから表へは、プレビューをしまってから表を出す。表からプレビューへは、表をしまって
    /// （テキストに戻して）からプレビューを出す
    pub(super) fn sync_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 差分の一覧は、プレビューにも表にもしない
        if self.is_diff_listing() {
            return;
        }
        self.sync_preview(window, cx);
        let shown = self.shows_table();
        self.sync_table(window, cx);
        if shown && !self.shows_table() {
            self.sync_preview(window, cx);
        }
    }

    /// 表で見せるかどうかを合わせる（[`table_pane::sync_table`]。プレビューは表にしない）
    fn sync_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.body {
            Body::Preview(_) => {}
            Body::Text | Body::Table(_) => table_pane::sync_table(self, window, cx),
        }
    }

    /// 表の中（`DataTable` か、セルの入力欄）にフォーカスがあるか（表を出していなければ false）
    pub(super) fn table_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.table()
            .is_some_and(|pane| pane.read(cx).has_focus(window, cx))
    }

    /// 表の入力欄（セル・絞り込み・並べ替え）のどれかが、フォーカスを持って変換中か（表を出していなければ false）
    pub(super) fn table_is_composing(&self, window: &Window, cx: &App) -> bool {
        self.table()
            .is_some_and(|pane| pane.read(cx).is_composing(window, cx))
    }

    /// 表を出している間のキー（コマンドラインを打っている間を除く）を表に渡す。表が受けたら true（受けなかった
    /// キーは、アプリのショートカットと、フォーカスのある入力欄に任せる）
    pub(super) fn table_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(input) = key_input(&event.keystroke, self.clock.now()) else {
            return false;
        };
        table_pane::table_key(self, input, window, cx)
    }

    /// 表を出している間に、コマンドラインを決めるキー（Enter と、その別名の Ctrl のキー）を押した: 打ってある `:` の
    /// コマンドが表のコマンド（`:B11`）なら、表が受ける（コマンドラインは表が取り消す）。ほかは Core に渡してから、
    /// テキストのカーソルが動いた先のセルへ付いていく。表を出していない・コマンドラインを打っていない・決めるキーで
    /// なければ `None`（呼び出し側が Core に渡す）。返すのは、だれかが受けたか
    pub(super) fn submit_in_table(
        &mut self,
        input: KeyInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        self.table()?;
        let (kind, typed) = self.editor.command_line()?;
        if !submits_command_line(input) {
            return None;
        }
        if kind == CommandLineKind::Ex {
            let typed = typed.to_owned();
            if table_pane::table_ex(self, &typed, window, cx) {
                return Some(true);
            }
        }
        let taken = self.press_editor(input, window, cx);
        self.table_follow_editor_later(window, cx);
        Some(taken)
    }

    /// 今の処理が終わってから（テキストが変わっていれば、変わった知らせで索引を作り直したあとで）、テキストの
    /// カーソルに付いていく
    fn table_follow_editor_later(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.table().is_none() {
            return;
        }
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                table_pane::table_follow_editor(this, window, cx);
            });
        });
    }

    /// フォーカスの置き場所（本文の画面のフォーカス。表を出している間は、タブのいちばん外側の要素に付け替える）
    fn holder(&self, cx: &App) -> Option<FocusHandle> {
        self.pane.read(cx).focus_handle().cloned()
    }

    /// 本文にフォーカスを置く: 検索バーで Vim の `/` `?` を打っている間はその検索欄（コマンドラインは、そこで打つ）、
    /// 表で書いているセルがあればその入力欄、ほかはフォーカスの置き場所（本文で打つコマンドラインの間も、キーは
    /// タブが横取りして Core に渡すので置き場所）
    pub(super) fn focus_body(&self, window: &mut Window, cx: &mut App) {
        if self.find.types_vim_search() {
            self.find.refocus_pattern(window, cx);
            return;
        }
        let editing = self
            .table()
            .map(|pane| pane.read(cx))
            .filter(|pane| pane.is_editing() && self.editor.command_line().is_none())
            .map(|pane| pane.cell_editor_focus(cx));
        let Some(focus) = editing.or_else(|| self.holder(cx)) else {
            return;
        };
        if !focus.is_focused(window) {
            window.focus(&focus, cx);
        }
    }

    /// 表を出しているなら、いちばん外側の要素に、表のときだけ効くショートカットの文脈と、フォーカスの置き場所と、
    /// マウスのボタンを離したことを表に知らせる受け口を付ける
    pub(super) fn with_table_root(&self, element: Div, cx: &mut Context<Self>) -> Div {
        if !self.shows_table() {
            return element;
        }
        let element = element.key_context(TABLE_CONTEXT);
        let element = match self.holder(cx) {
            Some(holder) => element.track_focus(&holder),
            None => element,
        };
        element
            .capture_any_mouse_up(cx.listener(|_, _: &MouseUpEvent, window, cx| {
                // 表の中の受け口が押したのを終えてから知らせる
                let this = cx.entity().downgrade();
                window.defer(cx, move |window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        table_pane::table_released(this, window, cx);
                    });
                });
            }))
            // ウインドウの外で離したときは、次に動かしたときに気づく
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button.is_none() {
                    table_pane::table_released(this, window, cx);
                }
            }))
    }

    /// 表を出しているなら、本文の場所に出す表（本文の画面は描かない）。落とされたファイルはウインドウに渡す
    pub(super) fn render_table_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dropped = |_: &mut Self, paths, cx: &mut Context<Self>| {
            cx.emit(TextTabEvent::FilesDropped(paths));
        };
        table_pane::render_table(self, div(), dropped, cx)
    }

    /// Vim の外でテキストのカーソルを `offset` に置く（表のカーソルのセル）
    fn place_cursor_for_table(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.prepare(cx);
        // 表を出している間、Vim は Normal モードにいるので、返る依頼はカーソルの形だけ（描くときに読む）
        let _ = self.editor.select(&Selections::cursor(offset));
        self.show_changes(cx);
    }
}

/// コマンドラインを決めるキー（Enter と、Core がコマンドラインで Enter に読み替える Ctrl のキー）
fn submits_command_line(input: KeyInput) -> bool {
    match (input.key, input.modifier) {
        (Key::Enter, _) => true,
        (Key::Char(ch), Modifier::Control) => {
            vim::keymap::control_alias(ch, true) == Some(Key::Enter)
        }
        _ => false,
    }
}

impl TableOwner for TextTab {
    fn table(&self) -> Option<&Entity<TablePane>> {
        match &self.body {
            Body::Table(table) => Some(table.pane()),
            Body::Text | Body::Preview(_) => None,
        }
    }

    fn set_table(&mut self, table: Option<OpenTable>) -> Option<OpenTable> {
        let shown = match std::mem::replace(&mut self.body, Body::Text) {
            Body::Table(shown) => Some(shown),
            body @ (Body::Text | Body::Preview(_)) => {
                self.body = body;
                None
            }
        };
        if let Some(table) = table {
            self.body = Body::Table(table);
        }
        shown
    }

    fn table_text(&self, _: &App) -> Arc<str> {
        self.whole_text()
    }

    fn text_cursor(&self, _: &App) -> usize {
        self.editor.shown_cursor()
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

    fn owns_focus(&self, window: &Window, cx: &App) -> bool {
        Self::has_focus(self, window, cx)
    }

    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        // 表を出している間は、置き場所がいちばん外側の要素なので、その内側（表・バー・検索バー）も入る
        self.holder(cx)
            .is_some_and(|holder| holder.contains_focused(window, cx) || holder.is_focused(window))
    }

    fn replace_text(&mut self, edit: &TextEdit, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare(cx);
        let pressed = self.editor.replace_match(edit.range.clone(), &edit.text);
        self.finish(pressed, window, cx);
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rewind(true, window, cx);
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rewind(false, window, cx);
    }

    fn place_text_cursor(&mut self, cx: &mut Context<Self>) {
        let offset = self.table().and_then(|pane| {
            pane.read(cx).editor_offset(
                self.editor.text(),
                self.editor.shown_cursor(),
                &self.editor.selection(),
                self.editor.key_style(),
            )
        });
        if let Some(offset) = offset {
            self.place_cursor_for_table(offset, cx);
        }
    }

    fn place_text_cursor_at(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.place_cursor_for_table(offset, cx);
    }

    fn reset_to_normal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_vim_to_normal(window, cx);
    }

    fn open_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Vim を使わないときはコマンドラインがない
        if self.editor.key_style() != KeyStyle::Vim {
            return;
        }
        let colon = KeyInput::plain(Key::Char(':'), self.clock.now());
        self.press_editor(colon, window, cx);
    }

    fn cancel_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let requests = self.editor.cancel_command_line();
        self.after_press(requests, window, cx);
    }

    fn tabs(&mut self, request: TabRequest, cx: &mut Context<Self>) {
        cx.emit(TextTabEvent::Tabs(request));
    }

    fn run_app(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        Self::dispatch_command(command, window, cx);
    }

    fn show_notice(&mut self, message: &Message, severity: Severity) {
        self.set_notice(message.to_string(), severity);
    }

    fn clear_notice(&mut self) {
        self.message = MessageLine::Empty;
    }

    fn clear_notice_showing(&mut self, message: &Message) {
        if matches!(&self.message, MessageLine::Notice { text, .. } if *text == message.to_string())
        {
            self.message = MessageLine::Empty;
        }
    }

    fn show_edit_blocked(&mut self) {
        self.notice_edit_blocked();
    }

    fn send_document(&mut self, event: DocumentEvent, window: &mut Window, cx: &mut Context<Self>) {
        Self::send_document(self, event, window, cx);
    }

    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_body(window, cx);
    }
}
