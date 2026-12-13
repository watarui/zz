//! 表のセルの見た目: 見出し（列の名前 A, B, C … と固定した行）・行番号・セル・書いているセル。
//!
//! [`TableDelegate`]（描くための写し）を読んで描き、`DataTable` の問い（列の数・行の数・列の幅）に答える。
//! 押す・ドラッグ・右クリックは、表の中で起きたこと（`Ui`）として表（`TablePane`）が当てる（タブの画面に頼むことは
//! 表が知らせる）。

use gpui_kit::component::{
    ActiveTheme, Sizable as _, Size,
    input::Textarea,
    table::{Column, TableDelegate as DataTableDelegate, TableState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    MouseMoveEvent, ParentElement, Pixels, Styled, TestSupportExt as _, Window, div, px,
};
use zz_core::sheet::a1::column_label;
use zz_core::sheet::found::Hit;
use zz_core::sheet::{CellPos, measure, sort_query};

use super::input::Ui;
use super::menus::MenuTarget;
use super::metrics::{
    CELL_PADDING, MAX_FITTED_WIDTH, MIN_COLUMN_WIDTH, cell_label, fitted_width, row_height,
};
use super::render::{Colors, TableDelegate};
use super::{cell_id, column_label_id, row_number_id};
use crate::theme::MonoFallbacks as _;

/// 見出しのセルを右へはみ出させる幅（負の余白）。
///
/// `DataTable` は、余白を自分で決める上の段のセル（列の名前）に、並べ替えの印のための右の余白を足す。そのままだと
/// 上の段のセルが本体のセルより狭くなって縦線がずれるので、同じだけ右へ広げて列の幅いっぱいにする
fn header_overhang(cx: &App) -> Pixels {
    let size = Size::Size(row_height(cx.theme().mono_font_size));
    -size.table_cell_padding().right
}

impl TableDelegate {
    fn selects(&self, pos: CellPos) -> bool {
        self.selection
            .is_some_and(|selection| selection.rect.contains(pos))
    }

    /// 見出しの行のセルの地の色: 絞り込みの条件に合った見出しの行は、データの行と同じ地の色で塗る
    /// （合わなければ `None` で、見出しの地のまま）
    pub(super) fn header_background(&self, pos: CellPos, colors: &Colors) -> Option<Hsla> {
        (self.matched_header == Some(pos.row)).then_some(colors.background)
    }

    /// セルに重ねて塗る検索の一致の色（検索バーを閉じている・一致を含まないなら `None`）
    pub(super) fn found_color(&self, pos: CellPos, colors: &Colors) -> Option<Hsla> {
        self.found.get(pos).map(|hit| match hit {
            Hit::Match => colors.found,
            Hit::Current => colors.current_found,
        })
    }

    /// 列の名前の横に出す並べ替えの印（鍵の順番と向き。`①↑`）。並べ替えバーで打っている鍵の列にだけ出す
    pub(super) fn sort_mark(&self, column: usize) -> Option<String> {
        let rank = self.sort.iter().position(|key| key.column == column)?;
        let key = self.sort.get(rank)?;
        Some(sort_query::mark(rank, key.sort.order))
    }

    /// 列の名前の段に出す文字: 列の名前（`A` `B` … `AA`）と、並べ替えバーで打っている鍵の印（`B ①↑`）
    pub(super) fn column_label_text(&self, column: usize) -> String {
        let label = column_label(column);
        match self.sort_mark(column) {
            Some(mark) => format!("{label} {mark}"),
            None => label,
        }
    }

    /// 見出しのセル 1 つ: 上に列の名前（か左上の角）、その下に固定した行のセル
    fn render_head(band: AnyElement, header_row: Option<AnyElement>, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        // 本体の行は、行の高さから下の線を引いた分がセルになる。番号の段も同じ高さにして、
        // 残り（線 1 本と、本体と同じ高さのセル）を固定した行に使う
        let band_height = row_height(cx.theme().mono_font_size) - px(1.);
        let slot = match header_row {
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
            .children(header_row.map(|cell| {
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
        let pane = self.pane.clone();
        div()
            .size_full()
            .border_r_1()
            .border_color(colors.line)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.prevent_default();
                let _ = pane.update(cx, |pane, cx| {
                    pane.report_ui(Ui::CornerPressed, window, cx);
                });
            })
            .into_any_element()
    }

    /// 列の名前（`A` `B` … と、並べ替えバーで打っている鍵の印）。押すとその列を選ぶ
    fn render_column_label(&self, column: usize, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let (press, menu) = (self.pane.clone(), self.pane.clone());
        let selected = self
            .selection
            .is_some_and(|selection| selection.includes_column_label(column));
        let current = self.cursor.column == column || self.sort_mark(column).is_some();
        let label = self.column_label_text(column);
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
            .child(label)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                let pressed = Ui::ColumnLabelPressed {
                    column,
                    extend: event.modifiers.shift,
                };
                let _ = press.update(cx, |pane, cx| pane.report_ui(pressed, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let clicked = Ui::RightClicked(MenuTarget::Column(column), event.position);
                let _ = menu.update(cx, |pane, cx| pane.report_ui(clicked, window, cx));
            })
            .id(column_label_id(column))
            .test_support()
            .into_any_element()
    }

    /// 行番号。押すとその行を選び、押したまま動かすと行の範囲を選ぶ
    fn render_row_number(&self, row: usize, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let selected = self
            .selection
            .is_some_and(|selection| selection.includes_row_number(row));
        let current = self.cursor.row == row;
        let pos = CellPos::new(row, 0);
        let (press, drag, menu) = (self.pane.clone(), self.pane.clone(), self.pane.clone());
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
                let pressed = Ui::RowNumberPressed {
                    row,
                    extend: event.modifiers.shift,
                };
                let _ = press.update(cx, |pane, cx| pane.report_ui(pressed, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let clicked = Ui::RightClicked(MenuTarget::Row(row), event.position);
                let _ = menu.update(cx, |pane, cx| pane.report_ui(clicked, window, cx));
            })
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let _ =
                        drag.update(cx, |pane, cx| pane.report_ui(Ui::Dragged(pos), window, cx));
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
        let (press, drag, menu) = (self.pane.clone(), self.pane.clone(), self.pane.clone());
        cell.px(px(CELL_PADDING))
            // 固定した見出しの行は、本文より太い文字にして見分ける（地の色は見出しのもの）
            .when(self.header_row == Some(pos.row), |this| {
                this.font_weight(crate::theme::mono_heading_weight(cx))
            })
            .when_some(self.header_background(pos, &colors), Styled::bg)
            .when(self.selects(pos), |this| this.bg(colors.selection))
            // 検索の一致は、選択の色の上・文字の下に重ねる（選んでいても一致が分かるように）
            .when_some(self.found_color(pos, &colors), |this, color| {
                this.child(div().absolute().inset_0().bg(color))
            })
            // 数は右に寄せる
            .when(measure::number(&value).is_some(), Styled::justify_end)
            // 幅が足りないときは、右に寄せた数も先頭から見せて末尾を省く（`min_w_0` がないと縮まず、左が切れる）
            .child(div().min_w_0().truncate().child(cell_label(&value)))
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
                // 入力の記録: 捕まえる段で貯めたクリックの押す所を、このセルにする
                crate::recording::Recorder::clicked_cell(pos, cx);
                let pressed = Ui::Pressed {
                    pos,
                    double: event.click_count >= 2,
                    extend: event.modifiers.shift,
                };
                let _ = press.update(cx, |pane, cx| pane.report_ui(pressed, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                // DataTable の右クリックの印（行を枠で囲む）は出さない
                cx.stop_propagation();
                window.prevent_default();
                let clicked = Ui::RightClicked(MenuTarget::Cell(pos), event.position);
                let _ = menu.update(cx, |pane, cx| pane.report_ui(clicked, window, cx));
            })
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    // 入力の記録: 捕まえる段で見たドラッグの終わりの押す所を、このセルにする
                    crate::recording::Recorder::dragged_over_cell(pos, cx);
                    let _ =
                        drag.update(cx, |pane, cx| pane.report_ui(Ui::Dragged(pos), window, cx));
                }
            })
            .id(cell_id(pos))
            .test_support()
            .into_any_element()
    }

    /// 入力欄で書いているセル
    fn render_editing_cell(&self, pos: CellPos, cell: Div, colors: Colors, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let pane = self.pane.clone();
        cell.bg(colors.background)
            // 書いている間の右クリックでは、表のメニューを出さない（セルのない所のメニューも）
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                cx.stop_propagation();
                let _ = pane.update(cx, |pane, _| pane.right_press = None);
            })
            .child(
                Textarea::new(&self.cell_editor)
                    .appearance(false)
                    .small()
                    .font_family(theme.mono_font_family.clone())
                    .font_weight(crate::theme::mono_font_weight(cx))
                    .mono_fallbacks(cx)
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

impl DataTableDelegate for TableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.data.sheet.column_count() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        self.displayed.len_without(self.header_row)
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let width = self
            .widths
            .get(col_ix)
            .copied()
            .unwrap_or(px(MIN_COLUMN_WIDTH));
        // 余白はセルの中で自分で取る（セルいっぱいにマウスを受け、線を引くため）
        let column = Column::new(format!("c{col_ix}"), "")
            .width(width)
            .p_0()
            .movable(false)
            .selectable(false);
        // 行番号の列と、そのすぐ右の固定した列は、横にスクロールしない
        if col_ix == 0 {
            return column.fixed_left().resizable(false);
        }
        let column = column.min_width(px(24.)).max_width(px(MAX_FITTED_WIDTH));
        if col_ix <= self.frozen {
            column.fixed_left()
        } else {
            column
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (band, header_row) = match col_ix.checked_sub(1) {
            Some(column) => (
                self.render_column_label(column, cx),
                self.header_row
                    .map(|row| self.render_cell(CellPos::new(row, column), cx)),
            ),
            None => (
                self.render_corner(cx),
                self.header_row.map(|row| self.render_row_number(row, cx)),
            ),
        };
        Self::render_head(band, header_row, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        // 本体の `row_ix` 番目は、固定した行と隠した行を飛ばして数えた行
        let Some(row) = self.displayed.nth_without(row_ix, self.header_row) else {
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
