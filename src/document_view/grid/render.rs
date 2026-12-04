//! 表を `DataTable` に描かせる: 描くための写し（[`GridDelegate`]）・色・列の幅・セルの見た目。

use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Sizable as _, Size,
    input::{Textarea, TextareaState},
    table::{Column, DataTable, TableDelegate, TableState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, ScrollStrategy, Styled,
    TestSupportExt as _, WeakEntity, Window, div, px,
};
use zz_core::app::grid::{Selection, Shape};
use zz_core::sheet::shown::Shown;
use zz_core::sheet::{CellPos, measure};

use super::metrics::{
    CELL_PADDING, MIN_COLUMN, digits, estimate_widths, fitted_width, number_column_width,
    row_height, shown,
};

use super::input::Clip;
use super::menus::MenuTarget;
use super::{DocumentView, GridData, TABLE_ID, cell_id, column_header_id, row_number_id};
use crate::document_view::editor::editor_background;

/// 見出しの地に混ぜる文字の色の割合
const HEAD_TINT: f32 = 0.08;

/// 見出しのセルを右へはみ出させる幅（負の余白）。
///
/// `DataTable` は、余白を自分で決める列の見出しに、並べ替えの印のための右の余白を足す。そのままだと見出しが
/// セルより狭くなって縦線がずれるので、同じだけ右へ広げて列の幅いっぱいにする
fn header_overhang(cx: &App) -> Pixels {
    let size = Size::Size(row_height(cx.theme().mono_font_size));
    -size.table_cell_padding().right
}

/// 表を描く色
#[derive(Clone, Copy)]
struct Colors {
    /// マス目の線
    line: Hsla,
    /// 見出し（列の番号・行番号・固定した行）の地。本文と見分けられるよう、少しだけ色を変える
    head: Hsla,
    /// 見出しと行番号の文字
    muted: Hsla,
    foreground: Hsla,
    background: Hsla,
    selection: Hsla,
    cursor: Hsla,
}

impl Colors {
    fn new(cx: &App) -> Self {
        let theme = cx.theme();
        let style = &theme.highlight_theme.style;
        let foreground = style.editor_foreground.unwrap_or(theme.foreground);
        let background = editor_background(cx);
        Self {
            line: theme.table_row_border,
            // 本文の色に文字の色を少し混ぜる（暗い配色では明るく、明るい配色では暗くなる）
            head: background.blend(foreground.opacity(HEAD_TINT)),
            muted: theme.table_head_foreground,
            foreground,
            background,
            selection: theme.selection,
            cursor: theme.caret,
        }
    }
}

/// `DataTable` に渡す、描くための写し。
///
/// `DataTable` は描くたびにここを読む。描いている最中に画面（[`DocumentView`]）は読めないので、
/// 画面の側から変わるたびに写しを入れ直す（[`DocumentView::sync_grid_view`]）。
pub(super) struct GridDelegate {
    view: WeakEntity<DocumentView>,
    data: Rc<GridData>,
    cursor: CellPos,
    selection: Option<Selection>,
    /// 入力欄で書いているセル
    editing: Option<CellPos>,
    editor: Entity<TextareaState>,
    /// 列の幅（表の列の順。0 番目は行番号の列）
    widths: Vec<Pixels>,
    /// 画面に並べる行（絞り込みで隠した行を除く）
    rows: Shown,
    /// 見出しの行（列名が書いてある行）。列の番号の下に固定して描き、スクロールする本体には並べない
    pinned: Option<usize>,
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
    #[cfg(all(test, target_os = "macos"))]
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

    fn selects(&self, pos: CellPos) -> bool {
        self.selection
            .is_some_and(|selection| selection.rect.contains(pos))
    }

    /// 行ごと・列ごとに選んでいるとき、その行番号・見出しも塗る
    fn selects_header(&self, shape: Shape, index: usize) -> bool {
        self.selection.is_some_and(|selection| {
            let rect = selection.rect;
            match (selection.shape, shape) {
                (Shape::All, _) => true,
                (Shape::Rows, Shape::Rows) => rect.rows().contains(&index),
                (Shape::Columns, Shape::Columns) => rect.columns().contains(&index),
                _ => false,
            }
        })
    }

    /// 見出しのセル 1 つ: 上に列の番号（か左上の角）、その下に固定した行のセル
    fn render_head(band: AnyElement, pinned: Option<AnyElement>, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        // 本体の行は、行の高さから下の線を引いた分がセルになる。番号の段も同じ高さにして、
        // 残り（線 1 本と、本体と同じ高さのセル）を固定した行に使う
        let band_height = row_height(cx.theme().mono_font_size) - px(1.);
        let slot = match pinned {
            Some(_) => div().flex_none().h(band_height),
            None => div().flex_1().min_h_0(),
        };
        div()
            .flex_1()
            .h_full()
            .mr(header_overhang(cx))
            .flex()
            .flex_col()
            .bg(colors.head)
            .child(slot.child(band))
            .children(pinned.map(|cell| {
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(colors.line)
                    .child(cell)
            }))
            .into_any_element()
    }

    /// 左上の角。押すとすべてを選ぶ
    fn render_corner(&self, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let view = self.view.clone();
        div()
            .size_full()
            .border_r_1()
            .border_color(colors.line)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.prevent_default();
                let _ = view.update(cx, |this, cx| {
                    this.grid_clipboard(Clip::SelectAll, window, cx);
                    this.sync_focus(window, cx);
                });
            })
            .into_any_element()
    }

    /// 列の見出し（列の番号）。押すとその列を選ぶ
    fn render_column_header(&self, column: usize, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let (view, menu) = (self.view.clone(), self.view.clone());
        let selected = self.selects_header(Shape::Columns, column);
        let current = self.cursor.column == column;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .border_r_1()
            .border_color(colors.line)
            .when(selected, |this| this.bg(colors.selection))
            .when(current || selected, |this| {
                this.text_color(colors.foreground)
            })
            .child((column + 1).to_string())
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                let _ = view.update(cx, |this, cx| {
                    this.grid_header_pressed(Shape::Columns, column, event, window, cx);
                });
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let _ = menu.update(cx, |this, cx| {
                    this.grid_context_menu(MenuTarget::Column(column), event.position, window, cx);
                });
            })
            .id(column_header_id(column))
            .test_support()
            .into_any_element()
    }

    /// 行番号。押すとその行を選び、押したまま動かすと行の範囲を選ぶ
    fn render_row_number(&self, row: usize, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let selected = self.selects_header(Shape::Rows, row);
        let current = self.cursor.row == row;
        let pos = CellPos::new(row, 0);
        let (press, drag, menu) = (self.view.clone(), self.view.clone(), self.view.clone());
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_end()
            .px(px(6.))
            .bg(if selected {
                colors.selection
            } else {
                colors.head
            })
            .text_color(if current || selected {
                colors.foreground
            } else {
                colors.muted
            })
            .border_r_1()
            .border_color(colors.line)
            .child((row + 1).to_string())
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                let _ = press.update(cx, |this, cx| {
                    this.grid_header_pressed(Shape::Rows, row, event, window, cx);
                });
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let _ = menu.update(cx, |this, cx| {
                    this.grid_context_menu(MenuTarget::Row(row), event.position, window, cx);
                });
            })
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let _ = drag.update(cx, |this, cx| this.grid_dragged(pos, window, cx));
                }
            })
            .id(row_number_id(row))
            .test_support()
            .into_any_element()
    }

    /// セル
    fn render_cell(&self, pos: CellPos, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let cell = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .border_r_1()
            .border_color(colors.line);
        if self.editing == Some(pos) {
            return self.render_editing_cell(pos, cell, colors, cx);
        }
        let value = self.data.sheet.value(&self.data.text, pos);
        let (press, drag, menu) = (self.view.clone(), self.view.clone(), self.view.clone());
        cell.px(px(CELL_PADDING))
            // 固定した見出しの行は、太い文字にして本文と見分ける（地の色は見出しのもの）
            .when(self.pinned == Some(pos.row), |this| {
                this.font_weight(FontWeight::SEMIBOLD)
            })
            .when(self.selects(pos), |this| this.bg(colors.selection))
            // 数は右に寄せる
            .when(measure::number(&value).is_some(), Styled::justify_end)
            // 幅が足りないときは、右に寄せた数も先頭から見せて末尾を省く（`min_w_0` がないと縮まず、左が切れる）
            .child(div().min_w_0().truncate().child(shown(&value)))
            .when(pos == self.cursor, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(colors.cursor),
                )
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                // フォーカスは自分で置く（DataTable に移させない）
                window.prevent_default();
                let _ = press.update(cx, |this, cx| this.grid_pressed(pos, event, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                // DataTable の右クリックの印（行を枠で囲む）は出さない
                cx.stop_propagation();
                window.prevent_default();
                let _ = menu.update(cx, |this, cx| {
                    this.grid_context_menu(MenuTarget::Cell(pos), event.position, window, cx);
                });
            })
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let _ = drag.update(cx, |this, cx| this.grid_dragged(pos, window, cx));
                }
            })
            .id(cell_id(pos))
            .test_support()
            .into_any_element()
    }

    /// 入力欄で書いているセル
    fn render_editing_cell(&self, pos: CellPos, cell: Div, colors: Colors, cx: &App) -> AnyElement {
        let theme = cx.theme();
        cell.bg(colors.background)
            .child(
                Textarea::new(&self.editor)
                    .appearance(false)
                    .small()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .text_color(colors.foreground),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .border_2()
                    .border_color(colors.cursor),
            )
            .id(cell_id(pos))
            .test_support()
            .into_any_element()
    }
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.data.sheet.column_count() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len_without(self.pinned)
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let width = self.widths.get(col_ix).copied().unwrap_or(px(MIN_COLUMN));
        // 余白はセルの中で自分で取る（セルいっぱいにマウスを受け、線を引くため）
        let column = Column::new(format!("c{col_ix}"), "")
            .width(width)
            .p_0()
            .movable(false)
            .selectable(false);
        if col_ix == 0 {
            column.fixed_left().resizable(false)
        } else {
            column.min_width(px(24.)).max_width(px(2000.))
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (band, pinned) = match col_ix.checked_sub(1) {
            Some(column) => (
                self.render_column_header(column, cx),
                self.pinned
                    .map(|row| self.render_cell(CellPos::new(row, column), cx)),
            ),
            None => (
                self.render_corner(cx),
                self.pinned.map(|row| self.render_row_number(row, cx)),
            ),
        };
        Self::render_head(band, pinned, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        // 本体の `row_ix` 番目は、固定した行と隠した行を飛ばして数えた行
        let Some(row) = self.rows.nth_without(row_ix, self.pinned) else {
            return div().into_any_element();
        };
        match col_ix.checked_sub(1) {
            Some(column) => self.render_cell(CellPos::new(row, column), cx),
            None => self.render_row_number(row, cx),
        }
    }

    /// 本体に並べる行がないとき（見出しの行だけの表・条件に合う行がない）は、何も描かない
    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    /// 列の境目のダブルクリック: 中身がすべて見える幅にする
    fn fit_column(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Pixels> {
        let column = col_ix.checked_sub(1)?;
        Some(fitted_width(&self.data, column, cx.theme().mono_font_size))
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
        let rows = pane.displayed();
        let pinned = pane.pinned();
        let data = pane.data.clone();
        let cursor = pane.grid.cursor();
        let selection = pane.grid.selection(&data.sheet);
        let editing = pane.grid.is_editing().then_some(cursor);
        let font_size = cx.theme().mono_font_size;
        pane.table.update(cx, |table, cx| {
            let delegate = table.delegate_mut();
            let (old_digits, old_columns) = delegate.shape();
            delegate.data = data;
            delegate.cursor = cursor;
            delegate.selection = selection;
            delegate.editing = editing;
            delegate.rows = rows;
            delegate.pinned = pinned;
            let (new_digits, new_columns) = delegate.shape();
            if old_columns != new_columns {
                // 列が増減したら、どの列がどの幅だったかは分からないので、中身から決め直す
                delegate.widths = estimate_widths(&delegate.data, font_size);
                table.refresh(cx);
            } else if old_digits != new_digits {
                let number = number_column_width(new_digits, font_size);
                if let Some(width) = delegate.widths.first_mut() {
                    *width = number;
                }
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
