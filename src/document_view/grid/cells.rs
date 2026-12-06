//! 表のセルの見た目: 色・見出し（列の番号と固定した行）・行番号・セル・書いているセル。
//!
//! [`GridDelegate`]（描くための写し）を読んで描き、`DataTable` の問い（列の数・行の数・列の幅）に答える。
//! 押す・ドラッグ・右クリックは、表の中で起きたこと（`Ui`）として表（`GridPane`）が当てる（タブの画面に頼むことは
//! 表が知らせる）。

use gpui_kit::component::{
    ActiveTheme, Sizable as _, Size,
    input::Textarea,
    table::{Column, TableDelegate, TableState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Styled, TestSupportExt as _, Window, div,
    px,
};
use zz_core::app::grid::Shape;
use zz_core::sheet::found::Hit;
use zz_core::sheet::{CellPos, measure, sort};

use super::input::Ui;
use super::menus::MenuTarget;
use super::metrics::{CELL_PADDING, MAX_FITTED, MIN_COLUMN, fitted_width, row_height, shown};
use super::render::GridDelegate;
use super::{cell_id, column_header_id, row_number_id};
use crate::document_view::editor::editor_background;
// 検索の一致を含むセルに重ねる色（テーマの `warning`）の濃さ。テキスト表示の検索の一致と同じ
use crate::document_view::search_marks::{CURRENT_FOUND_ALPHA, FOUND_ALPHA};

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
pub(super) struct Colors {
    /// マス目の線
    pub(super) line: Hsla,
    /// 見出し（列の番号・行番号・固定した行）の地。本文と見分けられるよう、少しだけ色を変える
    pub(super) head: Hsla,
    /// 見出しと行番号の文字
    pub(super) muted: Hsla,
    pub(super) foreground: Hsla,
    pub(super) background: Hsla,
    pub(super) selection: Hsla,
    pub(super) cursor: Hsla,
    /// 検索の一致を含むセルに重ねる色と、選んでいる一致を含むセルに重ねる濃い色
    pub(super) found: Hsla,
    pub(super) current_found: Hsla,
}

impl Colors {
    pub(super) fn new(cx: &App) -> Self {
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
            found: theme.warning.opacity(FOUND_ALPHA),
            current_found: theme.warning.opacity(CURRENT_FOUND_ALPHA),
        }
    }
}

impl GridDelegate {
    fn selects(&self, pos: CellPos) -> bool {
        self.selection
            .is_some_and(|selection| selection.rect.contains(pos))
    }

    /// セルに重ねて塗る検索の一致の色（検索バーを閉じている・一致を含まないなら `None`）
    pub(super) fn found_color(&self, pos: CellPos, colors: &Colors) -> Option<Hsla> {
        self.found.get(pos).map(|hit| match hit {
            Hit::Match => colors.found,
            Hit::Current => colors.current_found,
        })
    }

    /// 列の見出しに出す並べ替えの印（鍵の順番と向き。`①↑`）。並べ替えバーで打っている鍵の列にだけ出す
    pub(super) fn sort_mark(&self, column: usize) -> Option<String> {
        let rank = self.sort.iter().position(|key| key.column == column)?;
        let key = self.sort.get(rank)?;
        Some(sort::mark(rank, key.sort.order))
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

    /// 列の見出し（列の番号と、並べ替えバーで打っている鍵の印）。押すとその列を選ぶ
    fn render_column_header(&self, column: usize, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let (press, menu) = (self.pane.clone(), self.pane.clone());
        let selected = self.selects_header(Shape::Columns, column);
        let mark = self.sort_mark(column);
        let current = self.cursor.column == column || mark.is_some();
        let label = match mark {
            Some(mark) => format!("{} {mark}", column + 1),
            None => (column + 1).to_string(),
        };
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
                let pressed = Ui::HeaderPressed {
                    shape: Shape::Columns,
                    index: column,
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
                let pressed = Ui::HeaderPressed {
                    shape: Shape::Rows,
                    index: row,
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
            // 固定した見出しの行は、太い文字にして本文と見分ける（地の色は見出しのもの）
            .when(self.pinned == Some(pos.row), |this| {
                this.font_weight(FontWeight::SEMIBOLD)
            })
            .when(self.selects(pos), |this| this.bg(colors.selection))
            // 検索の一致は、選択の色の上・文字の下に重ねる（選んでいても一致が分かるように）
            .when_some(self.found_color(pos, &colors), |this, color| {
                this.child(div().absolute().inset_0().bg(color))
            })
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
            column.min_width(px(24.)).max_width(px(MAX_FITTED))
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
