//! タブの画面（`DocumentView`）の側の、表の受け口。`grid/` で `impl DocumentView` を書くのはここだけ。
//!
//! - 表を出す・しまう（付帯情報と設定に合わせる）
//! - 表に入る 3 つの道: 起きたこと（`table_event`・`table_text_changed`・`table_key`）、操作（`table_request`。
//!   Action の受け口 `with_table_actions` とクリップボード）、表の中で起きたこと（`table_ui`）
//! - 表が頼んだこと（[`Outcome`]）を並んだ順に当てる解釈器（`apply_table`）
//! - 本文の場所に表を置く所と、絞り込み・並べ替えバー

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::component::{
    ActiveTheme as _, FocusableExt as _, Sizable as _, Size, table::DataTable,
};
use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, Div, ExternalPaths, InteractiveElement as _,
    IntoElement, KeystrokeEvent, ParentElement, Styled, TestSupportExt as _, Window, canvas, div,
};
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::{FindEvent, Panel};
use zz_core::app::grid::{Action as GridAction, Event as GridEvent, FindRequest, Settings};
use zz_core::config::Keymap;
use zz_core::key::{Key, KeyInput};
use zz_core::search::Direction;
use zz_core::sheet::Delimiter;
use zz_core::sheet::edit::{Order, Sort, SortBy};
use zz_core::sheet::found::Matches;
use zz_core::vim::{self, Toggle, VimOption};

use super::cells::Colors;
use super::input::{self, Ui};
use super::metrics::row_height;
use super::{
    CopyAsMarkdown, DeleteColumns, DeleteRows, Effect, FilterByCell, FitColumnWidths, GridData,
    GridPane, HideFilter, HideSort, InsertColumnLeft, InsertColumnRight, InsertRowAbove,
    InsertRowBelow, NoHeaderRow, Outcome, Request, ResetColumnWidths, ShowFilter, ShowSort,
    SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst, SortNewestFirst,
    SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA, TABLE_ID, ToggleTable,
    UseRowAsHeader, parse_sheet,
};
use crate::document_view::editor::TextChange;
use crate::document_view::key_input::key_input;
use crate::document_view::messages::Severity;
use crate::document_view::{Body, DocumentView, ViewEvent};
use crate::i18n::t;

impl DocumentView {
    /// 表表示にしているか
    pub(in crate::document_view) fn shows_table(&self) -> bool {
        matches!(self.body, Body::Table { .. })
    }

    fn grid_settings(&self) -> Settings {
        Settings {
            keymap: self.config.keymap,
            // テキストの Vim（`vim_settings`）と同じ割り当て
            bindings: vim::keymap::VIM,
            escape_sequences: self.config.vim.escape_sequences.clone(),
            escape_timeout_ms: u64::from(self.config.vim.escape_timeout_ms),
        }
    }

    /// 設定が変わった（キーの流儀・`jk` の設定）
    pub(in crate::document_view) fn sync_grid_settings(&mut self, cx: &mut Context<Self>) {
        let settings = self.grid_settings();
        if let Some(pane) = self.body.table() {
            pane.update(cx, |pane, _| pane.grid.set_settings(settings));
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
            // 差分の一覧は表にしない
            Body::Listing(_) => return,
            Body::Text => None,
            Body::Table { pane, .. } => Some(pane.read(cx).data.sheet.delimiter()),
        };
        let wanted = self.document.table(&self.config);
        if wanted == current {
            // 出したままなら、付帯情報の写し（読み取り専用か・見出しの行）を入れ直す
            let (access, header_line) = (self.document.access(), self.document.csv_header_line());
            if let Some(pane) = self.body.table() {
                pane.update(cx, |pane, cx| pane.set_document(access, header_line, cx));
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
        let _span = crate::telemetry::span("grid.open");
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        match self.config.keymap {
            Keymap::Vim => {
                self.send(vim::Event::Activated, window, cx);
            }
            Keymap::Plain => {}
        }
        let (text, offset) = (self.text(cx), self.state.read(cx).cursor());
        let pane = GridPane::new(
            GridData::new(text, delimiter),
            offset,
            self.grid_settings(),
            self.document.access(),
            self.document.csv_header_line(),
            window,
            cx,
        );
        let pane = cx.new(|_| pane);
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
        self.table_event(GridEvent::Opened { offset }, window, cx);
        if self.is_active(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 書きかけのセルは確定する
        self.table_event(GridEvent::EditorBlurred, window, cx);
        let active = self.is_active(window, cx);
        let Some(pane) = self.body.take_table() else {
            return;
        };
        // 表のカーソルがあったセルから続ける。確定で変わったかもしれないので、今のテキストで位置を決める
        let offset = {
            let text = self.text(cx);
            let pane = pane.read(cx);
            let sheet = parse_sheet(&text, pane.data.sheet.delimiter());
            pane.entry.resume(&sheet, &text, pane.grid.cursor())
        };
        self.place_cursor(offset, cx);
        match self.config.keymap {
            Keymap::Vim => {
                self.send(vim::Event::Activated, window, cx);
            }
            Keymap::Plain => {}
        }
        if active {
            self.sync_focus(window, cx);
        }
    }

    /// 表に起きたことを渡し、頼まれたことを当てる。表が受け取らなかったら false
    fn table_event(
        &mut self,
        event: GridEvent<'_>,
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
                Effect::ClearMessage => self.clear_message(),
                Effect::Replace(replacement) => {
                    let change = TextChange::Replace {
                        range: replacement.range.clone(),
                        text: &replacement.text,
                    };
                    self.change_text(change, window, cx);
                }
                Effect::Undo => {
                    self.change_text(TextChange::Action(&Undo), window, cx);
                }
                Effect::Redo => {
                    self.change_text(TextChange::Action(&Redo), window, cx);
                }
                Effect::Find(request) => {
                    let event = match request {
                        FindRequest::Open => FindEvent::Show(Panel::Find),
                        FindRequest::Next => FindEvent::Next(Direction::Forward),
                        FindRequest::Previous => FindEvent::Next(Direction::Backward),
                    };
                    self.send_find(event, window, cx);
                }
                // コマンドラインはテキストの Vim のものを使う（`:w` `:q` `:%s/…/…/` `:set`）
                Effect::OpenCommandLine => {
                    let colon = KeyInput::plain(Key::Char(':'), self.vim.now());
                    self.send(vim::Event::Key(colon), window, cx);
                }
                // `gt` `gT`: テキストの Vim と同じく、タブの並びに頼む
                Effect::Tabs(request) => cx.emit(ViewEvent::Tabs(request.clone())),
                Effect::Notify(notice) => {
                    self.notify(notice);
                }
                Effect::NotifySorted(sorted) => {
                    self.notify(sorted);
                }
                Effect::EditBlocked => self.notify_edit_blocked(),
                Effect::SetHeaderLine(line) => {
                    self.send_document(DocumentEvent::SetCsvHeaderLine(*line), window, cx);
                }
                Effect::Settled => self.table_settled(window, cx),
                Effect::Refocus => self.sync_focus(window, cx),
                // 中身は表が作り、出すのはここ（項目の Action は、フォーカスのあるタブに届く）
                Effect::ContextMenu(position) => {
                    if let Some(pane) = self.body.table() {
                        let menu = pane.read(cx).context_menu();
                        menu.show(*position, window, cx);
                    }
                }
            }
        }
    }

    /// 表の状態が落ち着いた: エディタのカーソルとフォーカスを合わせて、描き直す
    fn table_settled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // エディタのカーソルを、表のカーソルがあるセルに置く（もうそのセルにあれば動かさない）。
        // ステータスバーの列名の表示・元に戻したときの位置・テキスト表示に戻したときの位置になる
        let offset = self
            .body
            .table()
            .and_then(|pane| pane.read(cx).editor_offset(self.state.read(cx)));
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
    pub(in crate::document_view) fn grid_follow_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            return;
        }
        let offset = self.state.read(cx).cursor();
        self.table_event(GridEvent::Located { offset }, window, cx);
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
        self.clear_message();
        self.table_event(GridEvent::Key(input), window, cx)
    }

    /// メニュー・コマンドパレット・ショートカットからの操作を表に当てる。表表示でなければ false
    /// （クリップボードの操作はエディタに回してもらう）
    pub(in crate::document_view) fn table_request(
        &mut self,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.body.table().cloned() else {
            return false;
        };
        let outcome = pane.update(cx, |pane, cx| pane.run(request, window, cx));
        self.apply_table(&outcome, window, cx);
        cx.notify();
        true
    }

    /// 表の中で起きたこと（マウス・表の入力欄）を表に渡し、頼まれたことを当てる
    pub(super) fn table_ui(&mut self, ui: Ui, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.body.table().cloned() else {
            return;
        };
        let outcome = pane.update(cx, |pane, cx| pane.ui(ui, window, cx));
        self.apply_table(&outcome, window, cx);
        cx.notify();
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
        fn on<A: Action>(element: Div, request: Request, cx: &mut Context<DocumentView>) -> Div {
            element.on_action(cx.listener(move |this, _: &A, window, cx| {
                if !this.table_request(request, window, cx) {
                    this.notify_table_only(cx);
                }
            }))
        }
        let sort = |by, order| Request::Do(GridAction::Sort(Sort::new(by, order)));
        let element = element
            .on_action(cx.listener(Self::toggle_table))
            .on_action(cx.listener(|this, _: &HideFilter, window, cx| {
                this.table_request(Request::HideFilter, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HideSort, window, cx| {
                this.table_request(Request::HideSort, window, cx);
            }));
        let element = on::<ShowFilter>(element, Request::ShowFilter, cx);
        let element = on::<FilterByCell>(element, Request::FilterByCell, cx);
        let element = on::<ShowSort>(element, Request::ShowSort, cx);
        let element = on::<CopyAsMarkdown>(element, Request::CopyAsMarkdown, cx);
        let element = on::<UseRowAsHeader>(element, Request::UseRowAsHeader, cx);
        let element = on::<NoHeaderRow>(element, Request::NoHeaderRow, cx);
        let element = on::<FitColumnWidths>(element, Request::FitColumnWidths, cx);
        let element = on::<ResetColumnWidths>(element, Request::ResetColumnWidths, cx);
        let element = on::<InsertRowAbove>(element, Request::Do(GridAction::InsertRowAbove), cx);
        let element = on::<InsertRowBelow>(element, Request::Do(GridAction::InsertRowBelow), cx);
        let element = on::<DeleteRows>(element, Request::Do(GridAction::DeleteRows), cx);
        let element =
            on::<InsertColumnLeft>(element, Request::Do(GridAction::InsertColumnLeft), cx);
        let element =
            on::<InsertColumnRight>(element, Request::Do(GridAction::InsertColumnRight), cx);
        let element = on::<DeleteColumns>(element, Request::Do(GridAction::DeleteColumns), cx);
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
            self.notify_message(t("Only CSV / TSV can be shown as a table"), Severity::Error);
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
        self.notify_message(t("Only available in the table view"), Severity::Error);
        cx.notify();
    }

    /// 検索の一致を含むセルを求め直す（[`GridPane::refresh_found`]）。検索バーを開いていれば true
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
        let pane = self.body.table()?.read(cx);
        let theme = cx.theme();
        let colors = Colors::new(cx);
        let height = row_height(theme.mono_font_size);
        // 見出しは、列の番号と、その下に固定した行
        let header_height = if pane.pinned().is_some() {
            height * 2.
        } else {
            height
        };
        let table = DataTable::new(&pane.table)
            .bordered(false)
            .focus_ring(false)
            .with_size(Size::Size(height))
            .header_row_height(header_height);
        Some(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(div().absolute().inset_0().child(editor))
                .child(
                    div()
                        .id(TABLE_ID)
                        .test_support()
                        .absolute()
                        .inset_0()
                        // 下に隠したエディタへのマウスを遮る。遮るとウインドウのファイルの受け口にも
                        // 届かないので、落とされたファイルはここで受けてウインドウへ渡す
                        .occlude()
                        .on_drop(cx.listener(|_, dropped: &ExternalPaths, _, cx| {
                            cx.emit(ViewEvent::FilesDropped(dropped.paths().to_vec()));
                        }))
                        .bg(colors.background)
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size)
                        .text_color(colors.foreground)
                        .child(table),
                )
                // 表のあとに置いて、表が配置したあとに確かめる
                .children(searching.then(|| Self::watch_found_cells(cx)))
                .into_any_element(),
        )
    }

    /// 絞り込みの入力欄（開いているか、条件があるときに、表の上に出す）
    pub(in crate::document_view) fn render_filter_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on_close = cx.listener(|this, _, window, cx| {
            this.table_request(Request::HideFilter, window, cx);
        });
        self.body.table()?.read(cx).filter_bar(on_close, cx)
    }

    /// 並べ替えの入力欄（開いているときに、表の上に出す）
    pub(in crate::document_view) fn render_sort_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on_close = cx.listener(|this, _, window, cx| {
            this.table_request(Request::HideSort, window, cx);
        });
        self.body.table()?.read(cx).sort_bar(on_close, cx)
    }
}

/// テストから状態を見るための窓口（画面を出さないテストは macOS でだけ動かしている）
#[cfg(test)]
impl DocumentView {
    /// 表のカーソル（行・列）
    pub(in crate::document_view) fn grid_cursor(&self, cx: &App) -> Option<(usize, usize)> {
        let cursor = self.body.table()?.read(cx).grid.cursor();
        Some((cursor.row, cursor.column))
    }

    /// 選んでいる範囲（上・左・下・右）
    pub(in crate::document_view) fn grid_selection(
        &self,
        cx: &App,
    ) -> Option<(usize, usize, usize, usize)> {
        let pane = self.body.table()?.read(cx);
        let rect = pane.grid.selection(&pane.data.sheet)?.rect;
        Some((rect.top(), rect.left(), rect.bottom(), rect.right()))
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    pub(in crate::document_view) fn grid_body_rows(&self, cx: &App) -> Vec<usize> {
        self.body.table().map_or_else(Vec::new, |pane| {
            pane.read(cx).table.read(cx).delegate().body_rows()
        })
    }

    /// 絞り込みの条件（入力欄の文字列）
    pub(in crate::document_view) fn grid_filter(&self, cx: &App) -> Option<String> {
        self.body
            .table()
            .map(|pane| pane.read(cx).filter.query().to_string())
    }

    /// 絞り込みの入力欄にフォーカスがあるか
    pub(in crate::document_view) fn grid_filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).filter.is_focused(window, cx))
    }

    /// 表の `DataTable` にフォーカスがあるか
    pub(in crate::document_view) fn grid_table_focused(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        self.body.table().is_some_and(|pane| {
            let table = pane.read(cx).table.read(cx);
            table.focus_handle(cx).is_focused(window)
        })
    }

    /// 固定して描いている見出しの行（描くための写しの行。表表示でなければ `None`）
    pub(in crate::document_view) fn grid_pinned(&self, cx: &App) -> Option<usize> {
        self.body
            .table()
            .and_then(|pane| pane.read(cx).table.read(cx).delegate().pinned)
    }

    /// 書いている途中のセルの、入力欄の中身
    pub(in crate::document_view) fn grid_draft(&self, cx: &App) -> Option<String> {
        let pane = self.body.table()?.read(cx);
        pane.grid
            .is_editing()
            .then(|| pane.editor.read(cx).value().to_string())
    }

    /// 検索の一致で塗るセル（行・列と、選んでいる一致か）。行と列の順
    pub(in crate::document_view) fn grid_found_cells(
        &self,
        cx: &App,
    ) -> Vec<(usize, usize, zz_core::sheet::found::Hit)> {
        let Some(pane) = self.body.table() else {
            return Vec::new();
        };
        let mut cells: Vec<_> = pane
            .read(cx)
            .table
            .read(cx)
            .delegate()
            .found
            .iter()
            .map(|(pos, hit)| (pos.row, pos.column, hit))
            .collect();
        cells.sort_unstable_by_key(|&(row, column, _)| (row, column));
        cells
    }

    /// セルに重ねて塗る検索の一致の色（塗らなければ `None`）
    pub(in crate::document_view) fn grid_found_color(
        &self,
        pos: zz_core::sheet::CellPos,
        cx: &App,
    ) -> Option<gpui_kit::Hsla> {
        let pane = self.body.table()?.read(cx);
        let colors = Colors::new(cx);
        pane.table.read(cx).delegate().found_color(pos, &colors)
    }

    /// 表が最後に配置した、本体の見えている行（固定した行を除いて数えた番号）と列
    pub(in crate::document_view) fn grid_visible(
        &self,
        cx: &App,
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        self.body.table().map_or((0..0, 0..0), |pane| {
            let table = pane.read(cx).table.read(cx);
            let visible = table.visible_range();
            (visible.rows().clone(), visible.cols().clone())
        })
    }

    /// 並べ替えバーを開いているか
    pub(in crate::document_view) fn grid_sort_open(&self, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).sort.is_open())
    }

    /// 並べ替えの入力欄の中身
    pub(in crate::document_view) fn grid_sort_query(&self, cx: &App) -> Option<String> {
        self.body.table().map(|pane| pane.read(cx).sort.query(cx))
    }

    /// 並べ替えの入力欄にフォーカスがあるか
    pub(in crate::document_view) fn grid_sort_focused(&self, window: &Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.read(cx).sort.is_focused(window, cx))
    }

    /// 見出しに出している並べ替えの印（列と印。列の順）
    pub(in crate::document_view) fn grid_sort_marks(&self, cx: &App) -> Vec<(usize, String)> {
        let Some(pane) = self.body.table() else {
            return Vec::new();
        };
        let pane = pane.read(cx);
        let delegate = pane.table.read(cx).delegate();
        (0..pane.data.sheet.column_count())
            .filter_map(|column| Some((column, delegate.sort_mark(column)?)))
            .collect()
    }

    /// バーに出している、読めない語の誤り（英語の文）
    pub(in crate::document_view) fn grid_sort_error(&self, cx: &App) -> Option<String> {
        let pane = self.body.table()?.read(cx);
        if !pane.sort.is_open() {
            return None;
        }
        pane.resolved_sort()
            .error()
            .map(|error| error.message().to_string())
    }
}
