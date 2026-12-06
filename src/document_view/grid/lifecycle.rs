//! 表表示に入る・出る。付帯情報（言語と表示の切り替え）と設定に合わせる。

use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::table::{TableEvent, TableState};
use gpui_kit::{AppContext as _, Context, Window};
use zz_core::app::grid::{Event as GridEvent, Grid, Settings};
use zz_core::config::Keymap;
use zz_core::sheet::Delimiter;
use zz_core::sheet::resume::Entry;
use zz_core::sheet::shown::Shown;
use zz_core::vim;

use super::filter::FilterBar;
use super::render::GridDelegate;
use super::sort_bar::SortBar;
use super::{DocumentView, GridData, GridPane, parse_sheet, pinned_row};
use crate::document_view::Body;

impl DocumentView {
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
        if let Some(pane) = self.body.table_mut() {
            pane.grid.set_settings(settings);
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
            Body::Table(pane) => Some(pane.data.sheet.delimiter()),
        };
        let wanted = self.document.table(&self.config);
        if wanted == current {
            // 出したままなら、付帯情報の写し（読み取り専用か・見出しの行）を入れ直す
            let (access, header_line) = (self.document.access(), self.document.csv_header_line());
            if let Some(pane) = self.body.table_mut() {
                pane.set_document(access, header_line, cx);
            }
            return;
        }
        if current.is_some() {
            self.close_grid(window, cx);
        }
        if let Some(delimiter) = wanted {
            self.open_grid(delimiter, window, cx);
        }
        cx.notify();
    }

    fn open_grid(&mut self, delimiter: Delimiter, window: &mut Window, cx: &mut Context<Self>) {
        let _span = crate::telemetry::span("grid.open");
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        match self.config.keymap {
            Keymap::Vim => {
                self.send(vim::Event::Activated, window, cx);
            }
            Keymap::Plain => {}
        }
        let (text, offset) = (self.text(cx), self.state.read(cx).cursor());
        let data = Rc::new(GridData::new(text, delimiter));
        let editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(1)
                .soft_wrap(false)
                .submit_on_enter(true)
        });
        let blurred = cx.subscribe_in(
            &editor,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) {
                    this.table_event(GridEvent::EditorBlurred, window, cx);
                }
            },
        );
        let header_line = self.document.csv_header_line();
        let delegate = GridDelegate::new(
            cx.entity().downgrade(),
            data.clone(),
            editor.clone(),
            pinned_row(&data.sheet, header_line),
            cx.theme().mono_font_size,
        );
        let (filter, filtered) = FilterBar::new(window, cx);
        let (sort, sort_typed) = SortBar::new(window, cx);
        // 選択・並べ替え・列の入れ替えは DataTable のものを使わない
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .cell_selectable(false)
                .row_selectable(false)
                .col_selectable(false)
                .sortable(false)
                .col_movable(false)
        });
        // 列の幅を変えたら覚えておく（表の列を作り直すときに、その幅から始める）
        let resized = cx.subscribe(&table, |_, table, event: &TableEvent, cx| {
            if let TableEvent::ColumnWidthsChanged(widths) = event {
                table.update(cx, |table, _| table.delegate_mut().set_widths(widths));
            }
        });
        self.body = Body::Table(Box::new(GridPane {
            grid: Grid::new(self.grid_settings()),
            shown: Shown::all(data.sheet.row_count()),
            entry: Entry::at(&data.sheet, offset),
            data,
            table,
            editor,
            drag: None,
            header_line,
            access: self.document.access(),
            filter,
            sort,
            _subscriptions: [blurred, resized, filtered, sort_typed],
        }));
        self.table_event(GridEvent::Opened { offset }, window, cx);
        if self.is_active(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 書きかけのセルは確定する
        self.table_event(GridEvent::EditorBlurred, window, cx);
        let active = self.is_active(window, cx);
        let Some(pane) = self.body.take_table() else {
            return;
        };
        // 表のカーソルがあったセルから続ける。確定で変わったかもしれないので、今のテキストで位置を決める
        let offset = {
            let text = self.text(cx);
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
}
