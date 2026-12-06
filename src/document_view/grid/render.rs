//! 表を `DataTable` に描かせる: 描くための写し（[`GridDelegate`]）と、その入れ直し・スクロール・表を置く場所。
//!
//! セルの見た目（色・見出し・行番号・セル）と `DataTable` への答え方は `cells`。
//!
//! 検索の一致を含むセル（検索バーを開いているときに塗る）も、ここで求めて写しに入れる。どのセルが一致を含むかは
//! Core（`zz_core::sheet::found`）が決め、ここでは表が配置した見えている行と列の前後 1 画面分だけを渡す
//! （10 MB の表で一致が多くても、手間は見えている所の広さで決まる）。テキスト表示の検索の強調
//! （`search_marks`）と同じく、描く前に前の配置の見えている所で求め、表がこの描画で配置したあとにもう 1 度確かめて、
//! スクロールで求めた範囲から出ていたら求め直して、もう 1 度描く。

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Sizable as _, Size, input::TextareaState, table::DataTable,
};
use gpui_kit::{
    AnyElement, App, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement, Pixels, ScrollStrategy, Styled, TestSupportExt as _, WeakEntity, canvas, div,
};
use zz_core::app::grid::Selection;
use zz_core::sheet::CellPos;
use zz_core::sheet::edit::ColumnSort;
use zz_core::sheet::found::{Found, Matches, Viewport, found_cells};
use zz_core::sheet::shown::Shown;

use super::cells::Colors;
use super::metrics::{digits, estimate_widths, number_column_width, row_height};
use super::{DocumentView, GridData, GridPane, TABLE_ID};
use crate::document_view::ViewEvent;

/// `DataTable` に渡す、描くための写し。
///
/// `DataTable` は描くたびにここを読む。描いている最中に画面（[`DocumentView`]）は読めないので、
/// 画面の側から変わるたびに写しを入れ直す（[`GridPane::sync_view`]）。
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
    /// 検索の一致を含むセル（見えている所の前後 1 画面分だけ。検索バーを閉じていれば空）
    pub(super) found: Found,
    /// 並べ替えバーで打っている鍵（大事な順。見出しに順番と向きを出す。バーを閉じていれば空）
    pub(super) sort: Vec<ColumnSort>,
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
            found: Found::default(),
            sort: Vec::new(),
        }
    }

    /// 利用者が列の幅を変えた
    pub(super) fn set_widths(&mut self, widths: &[Pixels]) {
        self.widths = widths.to_vec();
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    #[cfg(test)]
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
            sort,
        } = snapshot;
        self.data = data;
        self.cursor = cursor;
        self.selection = selection;
        self.editing = editing;
        self.rows = rows;
        self.pinned = pinned;
        self.sort = sort;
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
    sort: Vec<ColumnSort>,
}

impl GridPane {
    /// `DataTable` に、描くための写しを入れ直す（`header_line` は付帯情報の見出しの行。変わっていれば見せる行も決め直す）
    pub(super) fn sync_view(&mut self, header_line: Option<usize>, cx: &mut App) {
        if self.header_line != header_line {
            self.header_line = header_line;
            self.refresh_shown();
        }
        let snapshot = self.snapshot();
        let font_size = cx.theme().mono_font_size;
        self.table.update(cx, |table, cx| {
            if table.delegate_mut().replace(snapshot, font_size) {
                table.refresh(cx);
            }
            cx.notify();
        });
    }

    /// カーソルを見える位置までスクロールする（`rows` `columns`: 動いた向きにだけ）
    pub(super) fn reveal_cursor(&self, rows: bool, columns: bool, cx: &mut App) {
        if !(rows || columns) {
            return;
        }
        let cursor = self.grid.cursor();
        // 本体の何番目の行か。固定した行にいるなら、縦には動かさない（いつも見えている）
        let index = self.displayed().index_without(cursor.row, self.pinned());
        self.table.update(cx, |table, cx| {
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

    /// 検索の一致を含むセルを、表が最後に配置した見えている行と列の前後 1 画面分で求め直し、描くための写しに入れる。
    /// 検索バーを閉じていれば（`matches` が `None`）消す
    fn refresh_found(&self, matches: Option<Matches<'_>>, cx: &mut App) {
        let found = matches.map_or_else(Found::default, |matches| {
            let table = self.table.read(cx);
            let visible = table.visible_range();
            let delegate = table.delegate();
            // 表の列は行番号の列の分だけ 1 つずれるが、見えている列は左に固定した行番号の列を除いて数えるので、
            // そのままセルの列（`CellPos::column`）になる
            let viewport = Viewport {
                shown: &delegate.rows,
                pinned: delegate.pinned,
                body: padded(visible.rows()),
                columns: padded(visible.cols()),
            };
            let _span = crate::telemetry::span("grid.found");
            found_cells(&delegate.data.sheet, &viewport, matches)
        });
        self.table
            .update(cx, |table, _| table.delegate_mut().found = found);
    }

    /// 表が最後に配置した見えている所を、求めた検索の一致のセルが覆っているか
    fn found_covers_view(&self, cx: &App) -> bool {
        let table = self.table.read(cx);
        let visible = table.visible_range();
        table
            .delegate()
            .found
            .covers(visible.rows(), visible.cols())
    }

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
            sort: self.sort.marked(&self.data, self.pinned()),
        }
    }
}

impl DocumentView {
    /// `DataTable` に、描くための写しを入れ直す（[`GridPane::sync_view`]。見出しの行は付帯情報から）
    pub(super) fn sync_grid_view(&mut self, cx: &mut Context<Self>) {
        let header_line = self.document.csv_header_line();
        if let Some(pane) = self.body.table_mut() {
            pane.sync_view(header_line, cx);
        }
    }

    /// 検索の一致を含むセルを求め直す（[`GridPane::refresh_found`]）。検索バーを開いていれば true
    fn refresh_found_cells(&self, cx: &mut App) -> bool {
        let Some(pane) = self.body.table() else {
            return false;
        };
        let matches = self.find.open_matches();
        pane.refresh_found(
            matches.map(|(ranges, current)| Matches { ranges, current }),
            cx,
        );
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
                            .is_some_and(|pane| !pane.found_covers_view(cx));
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
    pub(in crate::document_view) fn render_grid(
        &self,
        editor: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let searching = self.refresh_found_cells(cx);
        let pane = self.body.table()?;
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
}

/// 見えている範囲に前後 1 画面分ずつ足した範囲（少しのスクロールでは求め直さない）
fn padded(range: &Range<usize>) -> Range<usize> {
    let page = range.len().max(1);
    range.start.saturating_sub(page)..range.end.saturating_add(page)
}

/// テストから検索の一致のセルを見るための窓口
#[cfg(test)]
impl DocumentView {
    /// 検索の一致で塗るセル（行・列と、選んでいる一致か）。行と列の順
    pub(in crate::document_view) fn grid_found_cells(
        &self,
        cx: &App,
    ) -> Vec<(usize, usize, zz_core::sheet::found::Hit)> {
        let Some(pane) = self.body.table() else {
            return Vec::new();
        };
        let mut cells: Vec<_> = pane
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
        pos: CellPos,
        cx: &App,
    ) -> Option<gpui_kit::Hsla> {
        let pane = self.body.table()?;
        let colors = super::cells::Colors::new(cx);
        pane.table.read(cx).delegate().found_color(pos, &colors)
    }

    /// 表が最後に配置した、本体の見えている行（固定した行を除いて数えた番号）と列
    pub(in crate::document_view) fn grid_visible(&self, cx: &App) -> (Range<usize>, Range<usize>) {
        self.body.table().map_or((0..0, 0..0), |pane| {
            let table = pane.table.read(cx);
            let visible = table.visible_range();
            (visible.rows().clone(), visible.cols().clone())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_adds_a_page_on_each_side() {
        assert_eq!(padded(&(10..30)), 0..50);
        assert_eq!(padded(&(30..50)), 10..70);
        assert_eq!(padded(&(0..0)), 0..1);
    }
}
