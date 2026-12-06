//! 表を作る: セルの入力欄・絞り込みと並べ替えの入力欄・`DataTable` と、それらの購読（表の中で始まったことは、
//! 表が当ててからタブの画面に知らせる）。

use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::table::{TableEvent, TableState};
use gpui_kit::{AppContext as _, Context, WeakEntity, Window};
use zz_core::app::document::Access;
use zz_core::app::grid::{Grid, Settings};
use zz_core::sheet::resume::Entry;
use zz_core::sheet::shown::Shown;

use super::filter::FilterBar;
use super::input::Ui;
use super::render::GridDelegate;
use super::sort_bar::SortBar;
use super::{GridData, GridPane, pinned_row};
use crate::document_view::DocumentView;

impl GridPane {
    /// 表を作る（`offset` は表にしたときのテキストのカーソル。`access` `header_line` は付帯情報の写し。
    /// `view` はセルのマウスを回す先）
    #[expect(
        clippy::too_many_arguments,
        reason = "`view` は、セルのマウスを表が自分で受けるようになったら要らなくなる"
    )]
    pub(super) fn new(
        data: GridData,
        offset: usize,
        settings: Settings,
        access: Access,
        header_line: Option<usize>,
        view: WeakEntity<DocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let data = Rc::new(data);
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
                    this.report_ui(Ui::CellBlurred, window, cx);
                }
            },
        );
        let delegate = GridDelegate::new(
            view,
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
        Self {
            grid: Grid::new(settings),
            shown: Shown::all(data.sheet.row_count()),
            entry: Entry::at(&data.sheet, offset),
            data,
            table,
            editor,
            drag: None,
            header_line,
            access,
            filter,
            sort,
            _subscriptions: [blurred, resized, filtered, sort_typed],
        }
    }
}
