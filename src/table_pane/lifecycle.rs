//! 表を作る: セルの入力欄・絞り込みと並べ替えの入力欄・`DataTable` と、それらの購読（表の中で始まったことは、
//! 表が当ててからタブの画面に知らせる）。

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::table::{TableEvent as DataTableEvent, TableState};
use gpui_kit::{AppContext as _, Context, Window};
use zz_core::app::document::Document;
use zz_core::app::table::{self, Settings};
use zz_core::sheet::Delimiter;
use zz_core::sheet::resume::TableEntry;
use zz_core::sheet::shown::Shown;

use super::filter::FilterBar;
use super::input::Ui;
use super::render::TableDelegate;
use super::sort_bar::SortBar;
use super::{TableData, TablePane, header_row_in};

impl TablePane {
    /// `text`（今の版の全文）を `delimiter` で区切った表を作る（`offset` は表にしたときのテキストのカーソル。
    /// `document` からは、読み取り専用か・見出しの行・固定する列を写す）
    pub(super) fn new(
        text: Arc<str>,
        delimiter: Delimiter,
        offset: usize,
        settings: Settings,
        document: &Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (access, header_row) = (document.access(), document.header_row());
        let frozen_columns = document.frozen_columns();
        let data = Arc::new(TableData::new(text, delimiter));
        let cell_editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(1)
                .soft_wrap(false)
                .submit_on_enter(true)
        });
        let blurred = cx.subscribe_in(
            &cell_editor,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) {
                    this.report_ui(Ui::CellEditorBlurred, window, cx);
                }
            },
        );
        let delegate = TableDelegate::new(
            cx.weak_entity(),
            data.clone(),
            cell_editor.clone(),
            (
                header_row_in(&data.sheet, header_row),
                frozen_columns.min(data.sheet.column_count()),
            ),
            cx.theme().mono_font_size,
        );
        let (filter, filtered) = FilterBar::new(window, cx);
        let (sort, sort_typed) = SortBar::new(window, cx);
        // 選択・並べ替え・列の入れ替えは DataTable のものを使わない
        let data_table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .cell_selectable(false)
                .row_selectable(false)
                .col_selectable(false)
                .sortable(false)
                .col_movable(false)
        });
        // 列の幅を変えたら覚えておく（表の列を作り直すときに、その幅から始める）
        let resized = cx.subscribe(&data_table, |_, data_table, event: &DataTableEvent, cx| {
            if let DataTableEvent::ColumnWidthsChanged(widths) = event {
                data_table.update(cx, |data_table, _| {
                    data_table.delegate_mut().set_widths(widths);
                });
            }
        });
        Self {
            this: cx.weak_entity(),
            table: table::Table::new(settings),
            shown: Shown::all(data.sheet.row_count()),
            matched_header: None,
            entry: TableEntry::at(&data.sheet, offset),
            data,
            data_table,
            cell_editor,
            drag: None,
            header_row,
            frozen_columns,
            access,
            filter,
            sort,
            sorting: None,
            area: Rc::default(),
            right_press: None,
            #[cfg(test)]
            lines_area: std::cell::Cell::default(),
            _subscriptions: [blurred, resized, filtered, sort_typed],
        }
    }
}
