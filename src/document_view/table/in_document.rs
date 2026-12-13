//! タブの画面（`DocumentView`）の側の、表の受け口。`table/` で `impl DocumentView` を書くのはここだけ。
//!
//! - 表を出す・しまう（付帯情報と設定に合わせる）
//! - タブの画面から表に頼む入口: 起きたこと（`table_event`・`table_text_changed`・`table_key`・`table_ex`・
//!   `table_left`）と、操作（`table_op`。Action の受け口 `with_table_actions`・クリップボード・バーの閉じるボタン）。
//!   頼んだ結果（[`Outcome`]）は戻り値でその場で受ける
//! - 表の中で始まったこと（マウス・表の入力欄）の知らせ（`Outcome`）は、`open_table` で作る購読で受ける
//! - どちらの `Outcome` も、並んだ順に当てる解釈器（`apply_table`）に通す
//! - 本文の場所に表（の Entity）を置く所と、絞り込み・並べ替えバーを置く所

use std::sync::Arc;

use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, Div, ExternalPaths, InteractiveElement as _,
    IntoElement, KeystrokeEvent, ParentElement, Styled, Window, canvas, div,
};
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::FindEvent;
use zz_core::app::table::{FindRequest, Settings, TableCommand, TableEvent, TableEx};
use zz_core::i18n::Message;
use zz_core::key::{Key, KeyInput};
use zz_core::pattern::Direction;
use zz_core::sheet::Delimiter;
use zz_core::sheet::edit::{Order, Sort, SortBy};
use zz_core::sheet::found::Matches;
use zz_core::vim::{self, Toggle, VimOption};

use super::input::{self, Ui};
use super::{
    Outcome, SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst,
    SortNewestFirst, SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA, TableData,
    TableOp, TablePane, TablePaneEffect, parse_sheet,
};
use crate::actions::{
    ClearFilter, CloseSort, DeleteColumns, DeleteRows, FilterByCellValue, FitColumnWidths,
    FreezeColumns, InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow,
    NoHeaderRow, OpenFilter, OpenSort, ResetColumnWidths, ToggleTable, UnfreezeColumns,
    UseThisRowAsHeader,
};
use crate::document_view::edit_history::UndoDirection;
use crate::document_view::editor::TextChange;
use crate::document_view::key_input::key_input;
use crate::document_view::notices::Shown;
use crate::document_view::{Body, DocumentView, DocumentViewEvent};
use crate::registry::OnCommand as _;

/// 並べ替えを裏で計算している間、ステータスバーに出す知らせ
const SORTING: &str = zz_core::text!("Sorting…");

impl DocumentView {
    /// 表表示にしているか
    #[cfg(test)]
    pub(in crate::document_view) fn shows_table(&self) -> bool {
        matches!(self.body, Body::Table { .. })
    }

    /// Vim の外でカーソルを置いたときに、Vim に知らせて置ける位置へ直させるか。Vim を通して打っていて
    /// （Vim を使い、Insert モードでない）、エディタコンポーネントが表の下に隠れていないとき。
    /// 表表示では、エディタの選択は表のカーソルを写したものなので、Vim には渡さない
    pub(in crate::document_view) fn vim_places_cursor(&self) -> bool {
        match self.body {
            Body::Table { .. } => false,
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => !self.typing_directly(),
        }
    }

    /// エディタコンポーネントが表の下に隠れているか（表表示）。隠れている間は、エディタのスクロールを動かさず、
    /// 元に戻したあとは変わった所の頭に置く
    pub(in crate::document_view) fn editor_is_covered_by_table(&self) -> bool {
        match self.body {
            Body::Table { .. } => true,
            // プレビューもエディタコンポーネントを下に隠すが、今の動きのまま隠れていないとして扱う
            // （表と同じく何もしないほうがよいかは、確かめていない）
            Body::Text | Body::DiffListing(_) | Body::Preview(_) => false,
        }
    }

    fn table_settings(&self) -> Settings {
        Settings {
            keymap: self.config.keymap,
            // テキストの Vim（`Document::vim_settings`）と同じ割り当て
            bindings: vim::keymap::VIM,
            leader: crate::registry::leader(&self.config),
            escape_sequences: self.config.vim.escape_sequences.clone(),
            escape_timeout_ms: u64::from(self.config.vim.escape_timeout_ms),
        }
    }

    /// 設定が変わった（キーの流儀・`jk` の設定）
    pub(in crate::document_view) fn sync_table_settings(&mut self, cx: &mut Context<Self>) {
        let settings = self.table_settings();
        if let Some(pane) = self.body.table() {
            pane.update(cx, |pane, _| pane.table.set_settings(settings));
            cx.notify();
        }
    }

    /// 表で見せるかどうかを、付帯情報（言語と表示の切り替え）に合わせる
    pub(in crate::document_view) fn sync_table(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = match &self.body {
            // 差分の一覧とプレビュー（Markdown）は表にしない
            Body::DiffListing(_) | Body::Preview(_) => return,
            Body::Text => None,
            Body::Table { pane, .. } => Some(pane.read(cx).data.sheet.delimiter()),
        };
        let wanted = self.document.table(&self.config);
        if wanted == current {
            // 出したままなら、付帯情報の写し（読み取り専用か・見出しの行・固定する列）を入れ直す
            let (access, header_row) = (self.document.access(), self.document.header_row());
            let frozen_columns = self.document.frozen_columns();
            if let Some(pane) = self.body.table() {
                pane.update(cx, |pane, cx| {
                    pane.set_document(access, header_row, frozen_columns, cx);
                });
            }
            return;
        }
        if current.is_some() {
            self.close_table(window, cx);
        }
        if let Some(delimiter) = wanted {
            self.open_table(delimiter, window, cx);
        }
        cx.notify();
    }

    fn open_table(&mut self, delimiter: Delimiter, window: &mut Window, cx: &mut Context<Self>) {
        let _span = crate::instrument::span("table.open");
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        self.reset_vim_to_normal(window, cx);
        let (text, offset) = (self.text(cx), self.editor.read(cx).cursor());
        let data = TableData::new(text, delimiter);
        let settings = self.table_settings();
        let document = &self.document;
        let pane = cx.new(|cx| TablePane::new(data, offset, settings, document, window, cx));
        let outcomes = cx.subscribe_in(
            &pane,
            window,
            |this, pane, outcome: &Outcome, window, cx| {
                // しまったあとに届いた知らせは捨てる
                if this.body.table() == Some(pane) {
                    this.apply_table(outcome, window, cx);
                    cx.notify();
                }
            },
        );
        self.body = Body::Table {
            pane,
            _outcomes: outcomes,
        };
        self.table_event(TableEvent::Opened { offset }, window, cx);
        if self.has_focus(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 書きかけのセルは確定する
        self.table_event(TableEvent::CellEditorBlurred, window, cx);
        let focused = self.has_focus(window, cx);
        let Some(pane) = self.body.take_table() else {
            return;
        };
        // 表のカーソルがあったセルから続ける。確定で変わったかもしれないので、今のテキストで位置を決める
        // （表が索引を作った写しのままなら、変わっていないので、その索引を使う。大きい表で作り直さない）
        let offset = {
            let text = self.text(cx);
            let pane = pane.read(cx);
            let reindexed;
            let sheet = if Arc::ptr_eq(&text, &pane.data.text) {
                &pane.data.sheet
            } else {
                reindexed = parse_sheet(&text, pane.data.sheet.delimiter());
                &reindexed
            };
            pane.entry.resume(sheet, &text, pane.table.cursor())
        };
        self.place_cursor(offset, cx);
        self.reset_vim_to_normal(window, cx);
        if focused {
            self.sync_focus(window, cx);
        }
    }

    /// 表に起きたことを渡し、頼まれたことを当てる。表が受け取らなかったら false
    fn table_event(
        &mut self,
        event: TableEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table().cloned() else {
            return false;
        };
        let Some(outcome) = pane.update(cx, |pane, cx| pane.handle(event, window, cx)) else {
            return false;
        };
        self.apply_table(&outcome, window, cx);
        true
    }

    /// 表に頼まれたことを、並んだ順に当てる（effects as data の解釈器）
    fn apply_table(&mut self, outcome: &Outcome, window: &mut Window, cx: &mut Context<Self>) {
        for effect in outcome.effects() {
            match effect {
                TablePaneEffect::ClearMessage => self.clear_notice(),
                TablePaneEffect::Replace(replacement) => {
                    let change = TextChange::Replace {
                        range: replacement.range.clone(),
                        text: &replacement.text,
                    };
                    self.change_text(change, window, cx);
                }
                // 表は戻したあとに続けて編集を頼まないので、戻せたかは見ない
                TablePaneEffect::Undo => {
                    self.undo_or_redo(UndoDirection::Undo, window, cx);
                }
                TablePaneEffect::Redo => {
                    self.undo_or_redo(UndoDirection::Redo, window, cx);
                }
                TablePaneEffect::Find(request) => {
                    let event = match request {
                        FindRequest::Open => FindEvent::Show,
                        FindRequest::Next => FindEvent::Next(Direction::Forward),
                        FindRequest::Previous => FindEvent::Next(Direction::Backward),
                    };
                    self.send_find(event, window, cx);
                }
                // コマンドラインはテキストの Vim のものを使う（`:w` `:q` `:%s/…/…/` `:set`）。`:` は表が使用回数に
                // 数えたので、テキストの Vim では数えない
                TablePaneEffect::OpenCommandLine => {
                    let colon = KeyInput::plain(Key::Char(':'), self.vim.now());
                    self.vim.uncounted += 1;
                    self.send_to_vim(vim::Event::Key(colon), window, cx);
                    self.vim.uncounted -= 1;
                }
                // `gt` `gT`: テキストの Vim と同じく、タブの並びに頼む
                TablePaneEffect::Tabs(request) => cx.emit(DocumentViewEvent::Tabs(request.clone())),
                TablePaneEffect::RunApp(command) => self.run_app(*command, window, cx),
                TablePaneEffect::Notify(notice) => {
                    self.show_notice(notice);
                }
                TablePaneEffect::NotifySorted(sorted) => {
                    self.show_notice(sorted);
                }
                TablePaneEffect::SortStarted => {
                    self.show_notice(Shown::info(&Message::new(SORTING)));
                }
                TablePaneEffect::SortFinished => {
                    self.clear_notice_showing(&Message::new(SORTING));
                }
                TablePaneEffect::EditBlocked => self.show_edit_blocked(),
                TablePaneEffect::SetHeaderRow(row) => {
                    self.send_document(DocumentEvent::SetHeaderRow(*row), window, cx);
                }
                TablePaneEffect::FreezeColumns(count) => {
                    self.send_document(DocumentEvent::FreezeColumns(*count), window, cx);
                }
                TablePaneEffect::Settled => self.table_settled(window, cx),
                TablePaneEffect::Refocus => self.sync_focus(window, cx),
                // 中身は表が作り、出すのはここ（項目の Action は、フォーカスのあるタブに届く）
                TablePaneEffect::ContextMenu(position, scope) => {
                    if let Some(pane) = self.body.table() {
                        let menu = pane.read(cx).context_menu(*scope);
                        menu.show(*position, window, cx);
                    }
                }
                TablePaneEffect::ClipboardWritten => cx.emit(DocumentViewEvent::ClipboardWritten),
            }
        }
    }

    /// 表の状態が落ち着いた: エディタのカーソルとフォーカスを合わせて、描き直す
    fn table_settled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // エディタのカーソルを、表のカーソルがあるセルに置く（もうそのセルにあれば動かさない。Vim のキーなら、
        // Vim が置ける所に丸める）。ステータスバーの列名の表示・元に戻したときの位置・テキスト表示に戻したときの位置になる
        let keys = self.config.keymap;
        let offset = self
            .body
            .table()
            .and_then(|pane| pane.read(cx).editor_offset(self.editor.read(cx), keys));
        if let Some(offset) = offset {
            self.place_cursor(offset, cx);
        }
        // 検索バーなど、ほかの場所にフォーカスがあるときは奪わない
        let owns_focus = self.focus.holder.is_focused(window)
            || self
                .body
                .table()
                .is_some_and(|pane| pane.read(cx).has_focus(window, cx));
        if owns_focus {
            self.sync_focus(window, cx);
        }
        cx.notify();
    }

    /// テキストが変わった: 索引を作り直して、表に知らせる
    pub(in crate::document_view) fn table_text_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table().cloned() else {
            return;
        };
        let text = self.text(cx);
        let outcome = pane.update(cx, |pane, cx| pane.text_changed(text, window, cx));
        self.apply_table(&outcome, window, cx);
    }

    /// 表の外（検索・コマンドライン）でエディタのカーソルが動いた: そのセルへ付いていく
    pub(in crate::document_view) fn table_follow_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            return;
        }
        let offset = self.editor.read(cx).cursor();
        self.table_event(TableEvent::Located { offset }, window, cx);
    }

    /// `:` で決めた文字列が表のコマンド（`:B11` `:goto B11`。[`TableEx::parse`]）なら、表が受けて true。
    /// Vim のコマンドラインは実行せずに閉じる（開く前のモードとカーソルに戻ってから、表がセルへ動く）。
    /// 表表示でない・表のコマンドでなければ false（テキストの Vim に渡す。`:B11` は今までどおり読めないコマンド）
    pub(in crate::document_view) fn table_ex(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table().cloned() else {
            return false;
        };
        let Some(ex) = TableEx::parse(text) else {
            return false;
        };
        self.send_to_vim(vim::Event::CommandLineCancelled, window, cx);
        let handled = self.table_event(TableEvent::Ex(ex), window, cx);
        // 打った文字は利用者の文字なので trace の行にだけ書く（debug には着いた先のセルだけ）
        let cursor = pane.read(cx).position();
        log::debug!("table.ex_read cursor={cursor}");
        log::trace!(
            "table.ex_read text={} command={} cursor={cursor}",
            crate::logger::value(text.trim()),
            crate::logger::value(format_args!("{:?}", ex.command()))
        );
        handled
    }

    /// ほかのタブを選んで、このタブを離れた: 表に知らせる（Vim のキーで選んでいたら、表の `gt` と同じく選択をやめる。
    /// カーソルは動かした先のセルのまま）。表表示でなければ false
    pub(in crate::document_view) fn table_left(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.table_event(TableEvent::TabLeft, window, cx)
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
            let _ = this.update(cx, |this, cx| this.table_follow_editor(window, cx));
        });
    }

    /// 表表示のときのキー。処理した（コンポーネントに渡さない）なら true
    pub(in crate::document_view) fn table_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table() else {
            return false;
        };
        let on_holder = self.focus.holder.is_focused(window);
        if !pane.read(cx).takes_keys(on_holder, window, cx) {
            return false;
        }
        let Some(input) = key_input(&event.keystroke, self.vim.now()).and_then(input::table_key)
        else {
            return false;
        };
        self.clear_notice();
        self.table_event(TableEvent::Key(input), window, cx)
    }

    /// メニュー・コマンドパレット・ショートカットからの操作を表に当てる。表表示でなければ false
    /// （クリップボードの操作はエディタに回してもらう）
    pub(in crate::document_view) fn table_op(
        &mut self,
        op: TableOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table().cloned() else {
            return false;
        };
        let outcome = pane.update(cx, |pane, cx| pane.run(op, window, cx));
        self.apply_table(&outcome, window, cx);
        cx.notify();
        true
    }

    /// マウスのボタンを離した（どこで離しても来る。描き直しは頼まない）
    pub(in crate::document_view) fn table_released(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table().cloned() else {
            return;
        };
        let outcome = pane.update(cx, |pane, cx| pane.ui(Ui::Released, window, cx));
        self.apply_table(&outcome, window, cx);
    }

    /// 表のアクションを受ける（画面のいちばん外側の要素に付ける）。表表示でなければ、表でしか使えないと知らせる
    /// （閉じる操作だけは、何もしない）
    pub(in crate::document_view) fn with_table_actions(
        element: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        use {Order::Ascending as Up, Order::Descending as Down};
        fn on<A: Action>(element: Div, op: TableOp, cx: &mut Context<DocumentView>) -> Div {
            element.on_command(cx.listener(move |this, _: &A, window, cx| {
                if !this.table_op(op, window, cx) {
                    this.notify_table_only(cx);
                }
            }))
        }
        let sort = |by, order| TableOp::Do(TableCommand::Sort(Sort::new(by, order)));
        let element = element
            .on_command(cx.listener(Self::toggle_table))
            .on_command(cx.listener(|this, _: &ClearFilter, window, cx| {
                this.table_op(TableOp::ClearFilter, window, cx);
            }))
            .on_command(cx.listener(|this, _: &CloseSort, window, cx| {
                this.table_op(TableOp::CloseSort, window, cx);
            }));
        let element = on::<OpenFilter>(element, TableOp::OpenFilter, cx);
        let element = on::<FilterByCellValue>(element, TableOp::FilterByCellValue, cx);
        let element = on::<OpenSort>(element, TableOp::OpenSort, cx);
        let element = on::<UseThisRowAsHeader>(element, TableOp::UseThisRowAsHeader, cx);
        let element = on::<NoHeaderRow>(element, TableOp::NoHeaderRow, cx);
        let element = on::<FreezeColumns>(element, TableOp::FreezeColumns, cx);
        let element = on::<UnfreezeColumns>(element, TableOp::UnfreezeColumns, cx);
        let element = on::<FitColumnWidths>(element, TableOp::FitColumnWidths, cx);
        let element = on::<ResetColumnWidths>(element, TableOp::ResetColumnWidths, cx);
        let element = on::<InsertRowAbove>(element, TableOp::Do(TableCommand::InsertRowAbove), cx);
        let element = on::<InsertRowBelow>(element, TableOp::Do(TableCommand::InsertRowBelow), cx);
        let element = on::<DeleteRows>(element, TableOp::Do(TableCommand::DeleteRows), cx);
        let element =
            on::<InsertColumnLeft>(element, TableOp::Do(TableCommand::InsertColumnLeft), cx);
        let element =
            on::<InsertColumnRight>(element, TableOp::Do(TableCommand::InsertColumnRight), cx);
        let element = on::<DeleteColumns>(element, TableOp::Do(TableCommand::DeleteColumns), cx);
        let element = on::<SortAscending>(element, sort(SortBy::Auto, Up), cx);
        let element = on::<SortDescending>(element, sort(SortBy::Auto, Down), cx);
        let element = on::<SortAToZ>(element, sort(SortBy::Text, Up), cx);
        let element = on::<SortZToA>(element, sort(SortBy::Text, Down), cx);
        let element = on::<SortSmallestFirst>(element, sort(SortBy::Number, Up), cx);
        let element = on::<SortLargestFirst>(element, sort(SortBy::Number, Down), cx);
        let element = on::<SortOldestFirst>(element, sort(SortBy::Date, Up), cx);
        let element = on::<SortNewestFirst>(element, sort(SortBy::Date, Down), cx);
        let element = on::<SortShortestFirst>(element, sort(SortBy::Length, Up), cx);
        on::<SortLongestFirst>(element, sort(SortBy::Length, Down), cx)
    }

    /// 表で見せるか、テキストで見せるかを切り替える
    fn toggle_table(&mut self, _: &ToggleTable, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.language().delimiter().is_none() {
            self.show_notice(Shown::error(&Message::new(
                "Only CSV / TSV can be shown as a table",
            )));
            cx.notify();
            return;
        }
        self.send_document(
            DocumentEvent::SetOption(VimOption::Table, Toggle::Flip),
            window,
            cx,
        );
    }

    /// 表表示でしか使えない操作を、テキスト表示で呼んだ
    fn notify_table_only(&mut self, cx: &mut Context<Self>) {
        self.show_notice(Shown::error(&Message::new(
            "Only available in the table view",
        )));
        cx.notify();
    }

    /// 検索の一致を含むセルを求め直す（[`TablePane::refresh_found`]）。検索バーを開いていれば true
    fn refresh_found_cells(&self, cx: &mut App) -> bool {
        let Some(pane) = self.body.table() else {
            return false;
        };
        let matches = self.find.open_matches();
        // 描いている最中に呼ぶので、描き直しは頼まない
        pane.update(cx, |pane, cx| {
            pane.refresh_found(
                matches.map(|(ranges, current)| Matches { ranges, current }),
                cx,
            );
        });
        matches.is_some()
    }

    /// 表がこの描画で配置したあと（`canvas` の prepaint）に、見えている所が求めた範囲から出ていたら
    /// （スクロール・列の幅の変更）求め直して、もう 1 度描く
    fn watch_found_cells(cx: &Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        canvas(
            move |_, window, cx| {
                let refreshed = view
                    .update(cx, |this, cx| {
                        let stale = this
                            .body
                            .table()
                            .is_some_and(|pane| !pane.read(cx).found_covers_view(cx));
                        stale && this.refresh_found_cells(cx)
                    })
                    .unwrap_or(false);
                if refreshed {
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    /// 表表示なら、本文の場所に出すもの（下に隠したエディタと、その上の表）
    pub(in crate::document_view) fn render_table(
        &self,
        editor: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let searching = self.refresh_found_cells(cx);
        let pane = self.body.table()?.clone();
        Some(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(div().absolute().inset_0().child(editor))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        // 下に隠したエディタへのマウスを遮る。遮るとウインドウのファイルの受け口にも
                        // 届かないので、落とされたファイルはここで受けてウインドウへ渡す
                        .occlude()
                        .on_drop(cx.listener(|_, dropped: &ExternalPaths, _, cx| {
                            cx.emit(DocumentViewEvent::FilesDropped(dropped.paths().to_vec()));
                        }))
                        .child(pane),
                )
                // 表のあとに置いて、表が配置したあとに確かめる
                .children(searching.then(|| Self::watch_found_cells(cx)))
                .into_any_element(),
        )
    }

    /// 絞り込みの入力欄（開いているか、条件があるときに、表の上に出す）。
    ///
    /// 絞り込み・並べ替えのバーは、中身は表が作り、置くのはタブの画面（本文の場所の外、検索バーの下）。
    /// 本文の場所は下に隠したエディタへのマウスを遮る（`occlude`）ので、その中に置くと、バーの余白を押したときに
    /// 根の要素がフォーカスを置き場所へ移さなくなる
    pub(in crate::document_view) fn render_filter_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on_close = cx.listener(|this, _, window, cx| {
            this.table_op(TableOp::ClearFilter, window, cx);
        });
        self.body.table()?.read(cx).filter_bar(on_close, cx)
    }

    /// 並べ替えの入力欄（開いているときに、表の上に出す）
    pub(in crate::document_view) fn render_sort_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on_close = cx.listener(|this, _, window, cx| {
            this.table_op(TableOp::CloseSort, window, cx);
        });
        self.body.table()?.read(cx).sort_bar(on_close, cx)
    }

    /// 表の入力欄（セル・絞り込み・並べ替え）のどれかが、フォーカスを持って変換中か（表表示でなければ false）
    pub(in crate::document_view) fn table_is_composing(&self, window: &Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).is_composing(window, cx))
    }
}

/// テストから状態を見るための窓口（画面を出さないテストは macOS でだけ動かしている）
#[cfg(test)]
impl DocumentView {
    /// 表のカーソル（行・列）
    pub(in crate::document_view) fn table_cursor(&self, cx: &App) -> Option<(usize, usize)> {
        let cursor = self.body.table()?.read(cx).table.cursor();
        Some((cursor.row, cursor.column))
    }

    /// 表が左に固定して描いている列の数（描くための写し）
    pub(in crate::document_view) fn table_frozen_columns(&self, cx: &App) -> usize {
        self.body.table().map_or(0, |pane| {
            pane.read(cx).data_table.read(cx).delegate().frozen
        })
    }

    /// 選んでいる範囲（上・左・下・右）
    pub(in crate::document_view) fn table_selection(
        &self,
        cx: &App,
    ) -> Option<(usize, usize, usize, usize)> {
        let pane = self.body.table()?.read(cx);
        let rect = pane.table.selection(&pane.data.sheet)?.rect;
        Some((rect.top(), rect.left(), rect.bottom(), rect.right()))
    }

    /// 最後の行より下に引く列の縦線と、線を描く `canvas` が置かれた場所（描いたあとに読む）
    pub(in crate::document_view) fn table_lines_below_rows(
        &self,
        window: &Window,
        cx: &App,
    ) -> (
        Vec<gpui_kit::Bounds<gpui_kit::Pixels>>,
        gpui_kit::Bounds<gpui_kit::Pixels>,
    ) {
        self.body.table().map_or_else(Default::default, |pane| {
            let pane = pane.read(cx);
            let area = pane.lines_area.get();
            (pane.lines_below_rows(area, window, cx), area)
        })
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    pub(crate) fn table_body_rows(&self, cx: &App) -> Vec<usize> {
        self.body.table().map_or_else(Vec::new, |pane| {
            pane.read(cx).data_table.read(cx).delegate().body_rows()
        })
    }

    /// 絞り込みの条件（入力欄の文字列）
    pub(crate) fn table_filter(&self, cx: &App) -> Option<String> {
        self.body
            .table()
            .map(|pane| pane.read(cx).filter.query().to_string())
    }

    /// 絞り込みの入力欄にフォーカスがあるか
    pub(in crate::document_view) fn table_filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).filter.is_focused(window, cx))
    }

    /// 絞り込みのバーに出している誤り（英語の文）
    pub(in crate::document_view) fn table_filter_error(&self, cx: &App) -> Option<String> {
        let pane = self.body.table()?.read(cx);
        pane.filter
            .error(&pane.data)
            .map(|error| error.message().to_string())
    }

    /// 表の `DataTable` にフォーカスがあるか
    pub(in crate::document_view) fn data_table_focused(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        self.body.table().is_some_and(|pane| {
            let data_table = pane.read(cx).data_table.read(cx);
            data_table.focus_handle(cx).is_focused(window)
        })
    }

    /// 固定して描いている見出しの行（描くための写しの行。表表示でなければ `None`）
    pub(in crate::document_view) fn table_header_row(&self, cx: &App) -> Option<usize> {
        self.body
            .table()
            .and_then(|pane| pane.read(cx).data_table.read(cx).delegate().header_row)
    }

    /// 書いている途中のセルの、入力欄の中身
    pub(in crate::document_view) fn table_draft(&self, cx: &App) -> Option<String> {
        let pane = self.body.table()?.read(cx);
        pane.table
            .is_editing()
            .then(|| pane.cell_editor.read(cx).value().to_string())
    }

    /// 検索の一致で塗るセル（行・列と、選んでいる一致か）。行と列の順
    pub(in crate::document_view) fn table_found_cells(
        &self,
        cx: &App,
    ) -> Vec<(usize, usize, zz_core::sheet::found::Hit)> {
        let Some(pane) = self.body.table() else {
            return Vec::new();
        };
        let mut cells: Vec<_> = pane
            .read(cx)
            .data_table
            .read(cx)
            .delegate()
            .found
            .iter()
            .map(|(pos, hit)| (pos.row, pos.column, hit))
            .collect();
        cells.sort_unstable_by_key(|&(row, column, _)| (row, column));
        cells
    }

    /// 見出しの行のセルの地の色（見出しの地のままなら `None`）
    pub(in crate::document_view) fn table_header_background(
        &self,
        pos: zz_core::sheet::CellPos,
        cx: &App,
    ) -> Option<gpui_kit::Hsla> {
        let pane = self.body.table()?.read(cx);
        let colors = super::render::Colors::new(cx);
        pane.data_table
            .read(cx)
            .delegate()
            .header_background(pos, &colors)
    }

    /// 絞り込みの条件に合う行を裏で調べているか
    pub(in crate::document_view) fn table_filter_evaluating(&self, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).filter.is_evaluating())
    }

    /// 絞り込みのバーに出す数（条件に合った行の数と、すべての行の数）
    pub(in crate::document_view) fn table_filter_counts(&self, cx: &App) -> Option<(usize, usize)> {
        Some(self.body.table()?.read(cx).counts())
    }

    /// セルに重ねて塗る検索の一致の色（塗らなければ `None`）
    pub(in crate::document_view) fn table_found_color(
        &self,
        pos: zz_core::sheet::CellPos,
        cx: &App,
    ) -> Option<gpui_kit::Hsla> {
        let pane = self.body.table()?.read(cx);
        let colors = super::render::Colors::new(cx);
        pane.data_table
            .read(cx)
            .delegate()
            .found_color(pos, &colors)
    }

    /// 表が最後に配置した、本体の見えている行（固定した行を除いて数えた番号）と、横にスクロールする所の見えている
    /// 列（セルの列。左に固定した列は含めない）
    pub(in crate::document_view) fn table_visible(
        &self,
        cx: &App,
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        self.body.table().map_or((0..0, 0..0), |pane| {
            let data_table = pane.read(cx).data_table.read(cx);
            let visible = data_table.visible_range();
            let frozen = data_table.delegate().frozen;
            (
                visible.rows().clone(),
                super::render::scrolled_columns(visible.cols(), frozen),
            )
        })
    }

    /// 並べ替えバーを開いているか
    pub(in crate::document_view) fn table_sort_open(&self, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).sort.is_open())
    }

    /// 並べ替えの入力欄の中身
    pub(in crate::document_view) fn table_sort_query(&self, cx: &App) -> Option<String> {
        self.body.table().map(|pane| pane.read(cx).sort.query(cx))
    }

    /// 並べ替えの入力欄にフォーカスがあるか
    pub(in crate::document_view) fn table_sort_focused(&self, window: &Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).sort.is_focused(window, cx))
    }

    /// 列の名前の段に出している文字（列の順）
    pub(in crate::document_view) fn table_column_labels(&self, cx: &App) -> Vec<String> {
        let Some(pane) = self.body.table() else {
            return Vec::new();
        };
        let pane = pane.read(cx);
        let delegate = pane.data_table.read(cx).delegate();
        (0..pane.data.sheet.column_count())
            .map(|column| delegate.column_label_text(column))
            .collect()
    }

    /// 見出しに出している並べ替えの印（列と印。列の順）
    pub(in crate::document_view) fn table_sort_marks(&self, cx: &App) -> Vec<(usize, String)> {
        let Some(pane) = self.body.table() else {
            return Vec::new();
        };
        let pane = pane.read(cx);
        let delegate = pane.data_table.read(cx).delegate();
        (0..pane.data.sheet.column_count())
            .filter_map(|column| Some((column, delegate.sort_mark(column)?)))
            .collect()
    }

    /// バーに出している、読めない語の誤り（英語の文）
    pub(in crate::document_view) fn table_sort_error(&self, cx: &App) -> Option<String> {
        let pane = self.body.table()?.read(cx);
        if !pane.sort.is_open() {
            return None;
        }
        pane.resolved_sort()
            .error()
            .map(|error| error.message().to_string())
    }
}
