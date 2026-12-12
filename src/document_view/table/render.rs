//! 表を `DataTable` に描かせる: 表の Entity の描画（`Render`）と、描くための写し（[`TableDelegate`]）・
//! その入れ直し・スクロール・検索の一致のセル。
//!
//! 表を描く色（[`Colors`]）もここ。セルの見た目（見出し・行番号・セル）と `DataTable` への答え方は `cells`。
//!
//! 検索の一致を含むセル（検索バーを開いているときに塗る）も、ここで求めて写しに入れる。どのセルが一致を含むかは
//! Core（`zz_core::sheet::found`）が決め、ここでは表が配置した見えている行と列の前後 1 画面分だけを渡す
//! （10 MB の表で一致が多くても、手間は見えている所の広さで決まる）。テキスト表示の検索の強調
//! （`match_marks`）と同じく、描く前に前の配置の見えている所で求め、表がこの描画で配置したあとにもう 1 度確かめて、
//! スクロールで求めた範囲から出ていたら求め直して、もう 1 度描く。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Sizable as _, Size, input::TextareaState, table::DataTable,
};
use gpui_kit::{
    App, Context, Entity, Hsla, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, ScrollStrategy, Styled, TestSupportExt as _, WeakEntity,
    Window, div,
};
use zz_core::app::table::Selection;
use zz_core::pattern::match_marks::padded;
use zz_core::sheet::CellPos;
use zz_core::sheet::edit::SortKey;
use zz_core::sheet::found::{Found, Matches, Viewport, found_cells};
use zz_core::sheet::shown::Shown;

use super::input::Ui;
use super::menus::MenuTarget;
use super::metrics::{digits, estimate_widths, row_height, row_number_column_width};
use super::{TABLE_ID, TableData, TablePane};
use crate::highlight::editor_background;
// 検索の一致を含むセルに重ねる色（テーマの `warning`）の濃さ。テキスト表示の検索の一致と同じ
use crate::document_view::match_marks::{CURRENT_FOUND_ALPHA, FOUND_ALPHA};
use crate::theme::MonoFallbacks as _;

/// 見出しの地に混ぜる文字の色の割合
const HEAD_TINT: f32 = 0.08;

/// `DataTable` に渡す、描くための写し。
///
/// `DataTable` は描くたびにここを読む。描いている最中に表（[`TablePane`]）は読めないので、
/// 表の側から変わるたびに写しを入れ直す（[`TablePane::sync_view`]）。
/// 写しからセルを描くのは `cells`。
pub(super) struct TableDelegate {
    /// セルのマウスを回す先
    pub(super) pane: WeakEntity<TablePane>,
    pub(super) data: Arc<TableData>,
    pub(super) cursor: CellPos,
    pub(super) selection: Option<Selection>,
    /// 入力欄で書いているセル
    pub(super) editing: Option<CellPos>,
    pub(super) cell_editor: Entity<TextareaState>,
    /// 列の幅（表の列の順。0 番目は行番号の列）
    pub(super) widths: Vec<Pixels>,
    /// 画面に並べる行（絞り込みで隠した行を除く）
    pub(super) displayed: Shown,
    /// 見出しの行（列名が書いてある行）。列の名前（A, B, C …）の下に固定して描き、スクロールする本体には並べない
    pub(super) header_row: Option<usize>,
    /// 絞り込みの条件に合った見出しの行（そのセルはデータの行と同じ地の色で塗る）
    pub(super) matched_header: Option<usize>,
    /// 行番号の列の右に固定して描く列の数（表の列までにしたもの。横にスクロールしない）
    pub(super) frozen: usize,
    /// 検索の一致を含むセル（見えている所の前後 1 画面分だけ。検索バーを閉じていれば空）
    pub(super) found: Found,
    /// 並べ替えバーで打っている鍵（大事な順。見出しに順番と向きを出す。バーを閉じていれば空）
    pub(super) sort: Vec<SortKey>,
}

/// 表を描く色
#[derive(Clone, Copy)]
pub(super) struct Colors {
    /// マス目の線
    pub(super) line: Hsla,
    /// 見出し（列の名前・行番号・固定した行）の地。本文と見分けられるよう、少しだけ色を変える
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

impl TableDelegate {
    /// 表にした直後の写し（カーソルは左上、選択なし、すべての行を並べる）
    pub(super) fn new(
        pane: WeakEntity<TablePane>,
        data: Arc<TableData>,
        cell_editor: Entity<TextareaState>,
        (header_row, frozen): (Option<usize>, usize),
        font_size: Pixels,
    ) -> Self {
        Self {
            pane,
            widths: estimate_widths(&data, font_size),
            displayed: Shown::all(data.sheet.row_count()),
            data,
            cursor: CellPos::default(),
            selection: None,
            editing: None,
            cell_editor,
            header_row,
            matched_header: None,
            frozen,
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
        (0..self.displayed.len_without(self.header_row))
            .filter_map(|index| self.displayed.nth_without(index, self.header_row))
            .collect()
    }

    /// 行番号の桁数と列の数（変わったら、表の列を作り直す）
    fn shape(&self) -> (usize, usize) {
        let sheet = &self.data.sheet;
        (digits(sheet.row_count()), sheet.column_count())
    }

    /// 写しを入れ替える。列の数・行番号の桁数・固定する列の数が変わって、表の列を作り直す必要があれば true
    fn replace(&mut self, snapshot: Snapshot, font_size: Pixels) -> bool {
        let (old_digits, old_columns) = self.shape();
        let Snapshot {
            data,
            cursor,
            selection,
            editing,
            displayed,
            header_row,
            matched_header,
            frozen,
            sort,
        } = snapshot;
        self.data = data;
        self.cursor = cursor;
        self.selection = selection;
        self.editing = editing;
        self.displayed = displayed;
        self.header_row = header_row;
        self.matched_header = matched_header;
        let refrozen = self.frozen != frozen;
        self.frozen = frozen;
        self.sort = sort;
        let (new_digits, new_columns) = self.shape();
        if old_columns != new_columns {
            // 列が増減したら、どの列がどの幅だったかは分からないので、中身から決め直す
            self.widths = estimate_widths(&self.data, font_size);
            true
        } else if old_digits != new_digits {
            let number = row_number_column_width(new_digits, font_size);
            if let Some(width) = self.widths.first_mut() {
                *width = number;
            }
            true
        } else {
            refrozen
        }
    }

    /// 行番号の列と固定した列の幅の合計（横にスクロールしない所の幅）
    pub(super) fn frozen_width(&self, frozen: usize) -> Pixels {
        self.widths.iter().take(frozen + 1).copied().sum()
    }
}

/// 表の状態から写すもの（描くたびに `DataTable` が読む）
struct Snapshot {
    data: Arc<TableData>,
    cursor: CellPos,
    selection: Option<Selection>,
    editing: Option<CellPos>,
    displayed: Shown,
    header_row: Option<usize>,
    matched_header: Option<usize>,
    frozen: usize,
    sort: Vec<SortKey>,
}

/// 表が配置した、横にスクロールする所の見えている列（表の列の数え方。左に固定した列を除いて数える）を、
/// セルの列（`CellPos::column`）にする。`frozen` は固定した列の数
pub(super) fn scrolled_columns(visible: &Range<usize>, frozen: usize) -> Range<usize> {
    visible.start + frozen..visible.end + frozen
}

impl TablePane {
    /// `DataTable` に、描くための写しを入れ直す
    pub(super) fn sync_view(&self, cx: &mut App) {
        let snapshot = self.snapshot();
        let font_size = cx.theme().mono_font_size;
        self.data_table.update(cx, |data_table, cx| {
            if data_table.delegate_mut().replace(snapshot, font_size) {
                data_table.refresh(cx);
            }
            cx.notify();
        });
    }

    /// カーソルを見える位置までスクロールする（`rows` `columns`: 動いた向きにだけ。左に固定した列にいるなら、
    /// 横には動かさない（いつも見えている。`DataTable` に頼むと、スクロールする所の最初の列へ戻ってしまう））
    pub(super) fn reveal_cursor(&self, rows: bool, columns: bool, cx: &mut App) {
        let cursor = self.table.cursor();
        let columns = columns && cursor.column >= self.frozen_columns();
        if !(rows || columns) {
            return;
        }
        // 本体の何番目の行か。固定した行にいるなら、縦には動かさない（いつも見えている）
        let index = self
            .displayed()
            .index_without(cursor.row, self.header_row());
        self.data_table.update(cx, |data_table, cx| {
            if let Some(index) = index.filter(|_| rows) {
                data_table
                    .vertical_scroll_handle
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
            if columns {
                // 表の列は、行番号の列の分だけ 1 つずれる
                data_table.scroll_to_col(cursor.column + 1, cx);
            }
            cx.notify();
        });
    }

    /// 検索の一致を含むセルを、表が最後に配置した見えている行と列の前後 1 画面分で求め直し、描くための写しに入れる。
    /// 検索バーを閉じていれば（`matches` が `None`）消す
    pub(super) fn refresh_found(&self, matches: Option<Matches<'_>>, cx: &mut App) {
        let found = matches.map_or_else(Found::default, |matches| {
            let data_table = self.data_table.read(cx);
            let visible = data_table.visible_range();
            let delegate = data_table.delegate();
            let viewport = Viewport {
                displayed: &delegate.displayed,
                header_row: delegate.header_row,
                body: padded(visible.rows()),
                frozen: delegate.frozen,
                columns: padded(&scrolled_columns(visible.cols(), delegate.frozen)),
            };
            let _span = crate::instrument::span("table.found");
            found_cells(&delegate.data.sheet, &viewport, matches)
        });
        self.data_table
            .update(cx, |data_table, _| data_table.delegate_mut().found = found);
    }

    /// 表が最後に配置した見えている所を、求めた検索の一致のセルが覆っているか
    pub(super) fn found_covers_view(&self, cx: &App) -> bool {
        let data_table = self.data_table.read(cx);
        let visible = data_table.visible_range();
        let delegate = data_table.delegate();
        delegate.found.covers(
            visible.rows(),
            &scrolled_columns(visible.cols(), delegate.frozen),
        )
    }

    /// 今の表の状態の写し
    fn snapshot(&self) -> Snapshot {
        let cursor = self.table.cursor();
        Snapshot {
            data: self.data.clone(),
            cursor,
            selection: self.table.selection(&self.data.sheet),
            editing: self.table.is_editing().then_some(cursor),
            displayed: self.displayed(),
            header_row: self.header_row(),
            matched_header: self.matched_header,
            frozen: self.frozen_columns(),
            sort: self.sort.marked(&self.data),
        }
    }
}

impl Render for TablePane {
    /// 表（`DataTable`）を描く。本文の場所に置くのはタブの画面（下に隠したエディタとファイルの受け口を重ねる）
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = Colors::new(cx);
        let height = row_height(theme.mono_font_size);
        // 見出しは、列の名前と、その下に固定した行
        let header_height = if self.header_row().is_some() {
            height * 2.
        } else {
            height
        };
        let data_table = DataTable::new(&self.data_table)
            .bordered(false)
            .focus_ring(false)
            .with_size(Size::Size(height))
            .header_row_height(header_height);
        let area = self.area.clone();
        div()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(data_table) = bounds.first() {
                    area.set(*data_table);
                }
            })
            .id(TABLE_ID)
            .test_support()
            .size_full()
            .bg(colors.background)
            .font_family(theme.mono_font_family.clone())
            .font_weight(crate::theme::mono_font_weight(cx))
            .mono_fallbacks(cx)
            .text_size(theme.mono_font_size)
            .text_color(colors.foreground)
            .child(data_table)
            .child(Self::column_lines(cx))
            // セルのない所の右クリック。`DataTable` は右クリックを自分のメニュー（ここでは空で出ない）のために
            // 止めるので、外側では受けられない。押したことを先（capture）に覚えておき、セル・行番号・列の名前が
            // 受けなかったら（受けたら忘れる。`right_clicked`）、配る処理が終わったあとでメニューを出す
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if event.button != MouseButton::Right {
                    return;
                }
                this.right_press = Some(event.position);
                cx.defer_in(window, |this, window, cx| {
                    if let Some(position) = this.right_press.take() {
                        let target = this.right_clicked_outside_cells(position, cx);
                        this.report_ui(Ui::RightClicked(target, position), window, cx);
                    }
                });
            }))
    }
}

impl TablePane {
    /// セルのない所の右クリックが、どの行のものか。本体の行なら `DataTable` が覚えた右クリックの行
    /// （本体の何番目の行か）から決め、覚えた行は消す（`DataTable` の右クリックの印（行を枠で囲む）は出さない）。
    /// 固定した見出しの行は、押した高さで決める
    fn right_clicked_outside_cells(&self, position: Point<Pixels>, cx: &mut App) -> MenuTarget {
        let index = self.data_table.update(cx, |data_table, cx| {
            let index = data_table.right_clicked_row();
            data_table.set_right_clicked_row(None, cx);
            index
        });
        let header_row = self.header_row().filter(|_| {
            // 見出しは、列の名前の段（行の高さ）と、その下に固定した行（行の高さ）
            let height = row_height(cx.theme().mono_font_size);
            let below_top = position.y - self.area.get().top();
            height <= below_top && below_top < height * 2.
        });
        index
            .and_then(|index| self.displayed().nth_without(index, self.header_row()))
            .or(header_row)
            .map_or(MenuTarget::Table, MenuTarget::RowEnd)
    }
}
