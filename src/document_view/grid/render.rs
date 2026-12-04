//! 表を `DataTable` に描かせる: 描くための写し（[`GridDelegate`]）と、その入れ直し・スクロール・表を置く場所。
//!
//! セルの見た目（色・見出し・行番号・セル）と `DataTable` への答え方は `cells`。

use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Sizable as _, Size, input::TextareaState, table::DataTable,
};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Pixels,
    ScrollStrategy, Styled, TestSupportExt as _, WeakEntity, div,
};
use zz_core::app::grid::Selection;
use zz_core::sheet::CellPos;
use zz_core::sheet::shown::Shown;

use super::cells::Colors;
use super::metrics::{digits, estimate_widths, number_column_width, row_height};
use super::{DocumentView, GridData, GridPane, TABLE_ID};

/// `DataTable` に渡す、描くための写し。
///
/// `DataTable` は描くたびにここを読む。描いている最中に画面（[`DocumentView`]）は読めないので、
/// 画面の側から変わるたびに写しを入れ直す（[`DocumentView::sync_grid_view`]）。
/// 写しからセルを描くのは `cells`。
pub(super) struct GridDelegate {
    pub(super) view: WeakEntity<DocumentView>,
    pub(super) data: Rc<GridData>,
    pub(super) cursor: CellPos,
    pub(super) selection: Option<Selection>,
    /// 入力欄で書いているセル
    pub(super) editing: Option<CellPos>,
    pub(super) editor: Entity<TextareaState>,
    /// 列の幅（表の列の順。0 番目は行番号の列）
    pub(super) widths: Vec<Pixels>,
    /// 画面に並べる行（絞り込みで隠した行を除く）
    pub(super) rows: Shown,
    /// 見出しの行（列名が書いてある行）。列の番号の下に固定して描き、スクロールする本体には並べない
    pub(super) pinned: Option<usize>,
}

impl GridDelegate {
    /// 表にした直後の写し（カーソルは左上、選択なし、すべての行を並べる）
    pub(super) fn new(
        view: WeakEntity<DocumentView>,
        data: Rc<GridData>,
        editor: Entity<TextareaState>,
        pinned: Option<usize>,
        font_size: Pixels,
    ) -> Self {
        Self {
            view,
            widths: estimate_widths(&data, font_size),
            rows: Shown::all(data.sheet.row_count()),
            data,
            cursor: CellPos::default(),
            selection: None,
            editing: None,
            editor,
            pinned,
        }
    }

    /// 利用者が列の幅を変えた
    pub(super) fn set_widths(&mut self, widths: &[Pixels]) {
        self.widths = widths.to_vec();
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    #[cfg(all(test, any(target_os = "macos", zz_ui_tests)))]
    pub(super) fn body_rows(&self) -> Vec<usize> {
        (0..self.rows.len_without(self.pinned))
            .filter_map(|index| self.rows.nth_without(index, self.pinned))
            .collect()
    }

    /// 行番号の桁数と列の数（変わったら、表の列を作り直す）
    fn shape(&self) -> (usize, usize) {
        let sheet = &self.data.sheet;
        (digits(sheet.row_count()), sheet.column_count())
    }

    /// 写しを入れ替える。列の数か行番号の桁数が変わって、表の列を作り直す必要があれば true
    fn replace(&mut self, snapshot: Snapshot, font_size: Pixels) -> bool {
        let (old_digits, old_columns) = self.shape();
        let Snapshot {
            data,
            cursor,
            selection,
            editing,
            rows,
            pinned,
        } = snapshot;
        self.data = data;
        self.cursor = cursor;
        self.selection = selection;
        self.editing = editing;
        self.rows = rows;
        self.pinned = pinned;
        let (new_digits, new_columns) = self.shape();
        if old_columns != new_columns {
            // 列が増減したら、どの列がどの幅だったかは分からないので、中身から決め直す
            self.widths = estimate_widths(&self.data, font_size);
            true
        } else if old_digits != new_digits {
            let number = number_column_width(new_digits, font_size);
            if let Some(width) = self.widths.first_mut() {
                *width = number;
            }
            true
        } else {
            false
        }
    }
}

/// 表の状態から写すもの（描くたびに `DataTable` が読む）
struct Snapshot {
    data: Rc<GridData>,
    cursor: CellPos,
    selection: Option<Selection>,
    editing: Option<CellPos>,
    rows: Shown,
    pinned: Option<usize>,
}

impl GridPane {
    /// 今の表の状態の写し
    fn snapshot(&self) -> Snapshot {
        let cursor = self.grid.cursor();
        Snapshot {
            data: self.data.clone(),
            cursor,
            selection: self.grid.selection(&self.data.sheet),
            editing: self.grid.is_editing().then_some(cursor),
            rows: self.displayed(),
            pinned: self.pinned(),
        }
    }
}

impl DocumentView {
    /// `DataTable` に、描くための写しを入れ直す
    pub(super) fn sync_grid_view(&mut self, cx: &mut Context<Self>) {
        let header_line = self.document.csv_header_line();
        let Some(pane) = &mut self.grid else {
            return;
        };
        if pane.header_line != header_line {
            pane.header_line = header_line;
            pane.refresh_shown();
        }
        let snapshot = pane.snapshot();
        let font_size = cx.theme().mono_font_size;
        pane.table.update(cx, |table, cx| {
            if table.delegate_mut().replace(snapshot, font_size) {
                table.refresh(cx);
            }
            cx.notify();
        });
    }

    /// カーソルを見える位置までスクロールする（`rows` `columns`: 動いた向きにだけ）
    pub(super) fn reveal_grid_cursor(&self, rows: bool, columns: bool, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            return;
        };
        if !(rows || columns) {
            return;
        }
        let cursor = pane.grid.cursor();
        // 本体の何番目の行か。固定した行にいるなら、縦には動かさない（いつも見えている）
        let index = pane.displayed().index_without(cursor.row, pane.pinned());
        pane.table.update(cx, |table, cx| {
            if let Some(index) = index.filter(|_| rows) {
                table
                    .vertical_scroll_handle
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
            if columns {
                // 表の列は、行番号の列の分だけ 1 つずれる
                table.scroll_to_col(cursor.column + 1, cx);
            }
            cx.notify();
        });
    }

    /// 表表示なら、本文の場所に出すもの（下に隠したエディタと、その上の表）
    pub(in crate::document_view) fn render_grid(
        &self,
        editor: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pane = self.grid.as_ref()?;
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
                        .occlude()
                        .bg(colors.background)
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size)
                        .text_color(colors.foreground)
                        .child(table),
                )
                .into_any_element(),
        )
    }
}
