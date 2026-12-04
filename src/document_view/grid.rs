//! CSV / TSV の表表示。
//!
//! 状態は `zz-core` の状態機械（[`Grid`]）。テキストはエディタコンポーネントが持ったままで（元に戻す履歴もそのまま）、
//! ここは
//! - テキストから索引（[`Sheet`]）を作って、表のコンポーネント（gpui-component の `DataTable`）に描かせ、
//! - キー・マウス・クリップボードの操作を [`GridEvent`] にして渡し、返った依頼（[`Command`]）を
//!   エディタコンポーネントとセルの入力欄に当てる。
//!
//! `DataTable` に任せるのは、行と列の配置・見えている範囲だけを描くこと・スクロール・列の幅の変更。
//! カーソルと選択は `DataTable` のものを使わず、セルを描くときに自分で塗る（`DataTable` は 1 つのセルしか選べないため）。
//!
//! 見出しの行（列名が書いてある行。ふつうは 1 行目）は、列の番号の下に固定して描き、スクロールさせない。
//! 絞り込みはテキストを変えず、条件に合う行（[`Shown`]）だけを `DataTable` に並べる。
//!
//! エディタコンポーネントは表の下に隠したまま描く。元に戻す / やり直すはエディタコンポーネントのアクションでしか呼べず、
//! アクションは描いてあるエディタコンポーネントにしか届かないため。表のカーソルがあるセルの先頭にエディタのカーソルも
//! 置いておくので、テキスト表示に戻すと同じ場所から続けられる。

use std::iter;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::{Copy, Cut, Paste, Redo, Undo};
use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Sizable as _, Size,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    native_menu::NativeMenu,
    table::{Column, DataTable, TableDelegate, TableEvent, TableState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Div, ElementId, Entity,
    Focusable as _, FontWeight, Hsla, InteractiveElement as _, IntoElement, Keystroke,
    KeystrokeEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point,
    ScrollStrategy, SharedString, Styled, Subscription, TestSupportExt as _, WeakEntity, Window,
    div, px,
};
use zz_core::app::document::{Access, DocumentEvent, DocumentNotice};
use zz_core::app::find::{FindEvent, Panel};
use zz_core::app::grid::{
    Action as GridAction, Caret, Command, Draft, Event as GridEvent, FindRequest, Grid, Key,
    KeyInput, Keymap, Modifier, Reaction, Selection, Settings, Shape, View,
};
use zz_core::search::Direction;
use zz_core::sheet::edit::{Order, Sort, SortBy};
use zz_core::sheet::filter::Filter;
use zz_core::sheet::shown::Shown;
use zz_core::sheet::{CellPos, Delimiter, Sheet, measure};
use zz_core::text::common_prefix;
use zz_core::vim::{self, Millis, ModeKind, Toggle, VimOption};

use super::{DocumentView, editor_background, floor_boundary};
use crate::i18n::{t, tf};

gpui_kit::actions!(
    zz,
    [
        /// CSV / TSV を表で見せるか、テキストで見せるかを切り替える
        ToggleTable,
        InsertRowAbove,
        InsertRowBelow,
        DeleteRows,
        InsertColumnLeft,
        InsertColumnRight,
        DeleteColumns,
        /// カーソルの列の値で、行を昇順に並べ替える（数は数として、ほかは文字列として）
        SortAscending,
        SortDescending,
        /// 文字列として並べ替える
        SortAToZ,
        SortZToA,
        /// 数として並べ替える
        SortSmallestFirst,
        SortLargestFirst,
        /// 日付・日時として並べ替える
        SortOldestFirst,
        SortNewestFirst,
        /// 文字数で並べ替える
        SortShortestFirst,
        SortLongestFirst,
        /// 絞り込みの入力欄を開く
        ShowFilter,
        /// 絞り込みをやめて、入力欄を閉じる
        HideFilter,
        /// カーソルのセルと同じ値の行だけにする
        FilterByCell,
    ]
);

/// 表表示のキーの文脈（コピー・ペーストなどのショートカットを割り当てる）
pub const CONTEXT: &str = "CsvTable";

/// 並べ替えの項目 1 つ（画面に出す名前・コマンドパレットで探すための英語の名前・アクション）。
/// 画面に出す名前は英語で持ち、出す所で `t(...)` に通す
pub type SortItem = (&'static str, &'static str, Box<dyn gpui_kit::Action>);

/// 並べ替えの項目（メニューとコマンドパレットに、この順で並べる）。`None` は区切り
pub fn sort_items() -> Vec<Option<SortItem>> {
    vec![
        Some((
            zz_core::text!("Ascending"),
            "Ascending",
            Box::new(SortAscending),
        )),
        Some((
            zz_core::text!("Descending"),
            "Descending",
            Box::new(SortDescending),
        )),
        None,
        Some((zz_core::text!("A to Z"), "A to Z", Box::new(SortAToZ))),
        Some((zz_core::text!("Z to A"), "Z to A", Box::new(SortZToA))),
        Some((
            zz_core::text!("Smallest First"),
            "Smallest First",
            Box::new(SortSmallestFirst),
        )),
        Some((
            zz_core::text!("Largest First"),
            "Largest First",
            Box::new(SortLargestFirst),
        )),
        Some((
            zz_core::text!("Oldest First"),
            "Oldest First",
            Box::new(SortOldestFirst),
        )),
        Some((
            zz_core::text!("Newest First"),
            "Newest First",
            Box::new(SortNewestFirst),
        )),
        Some((
            zz_core::text!("Shortest First"),
            "Shortest First",
            Box::new(SortShortestFirst),
        )),
        Some((
            zz_core::text!("Longest First"),
            "Longest First",
            Box::new(SortLongestFirst),
        )),
    ]
}

/// 絞り込みの入力欄のキーの文脈（`Escape` で絞り込みをやめる）
pub const FILTER_CONTEXT: &str = "CsvFilter";

/// セルの左右の余白（入力欄の余白と同じにして、書き始めても文字が動かないようにする）
const CELL_PADDING: f32 = 8.;
/// 等幅フォントの半角 1 文字分の幅（文字の大きさに対する割合。少し広めに見積もる）
const CHAR_WIDTH: f32 = 0.62;
/// 列の幅を中身から決めるときに見る行の数
const SAMPLE_ROWS: usize = 200;
/// 列の幅を中身にぴったり合わせるとき（境目のダブルクリック）に見る行の数
const FIT_ROWS: usize = 5000;
/// 中身から決める列の幅の範囲
const MIN_COLUMN: f32 = 56.;
const MAX_COLUMN: f32 = 360.;
/// セルに描く文字数の上限（長い値は切って描く）
const SHOWN_CHARS: usize = 300;
/// 見出しの地に混ぜる文字の色の割合
const HEAD_TINT: f32 = 0.08;

/// セルの要素の ID（行と列から作る。列は 65536 より少ないものとして詰める）
pub(super) fn cell_id(pos: CellPos) -> ElementId {
    ("grid-cell", pos.row * (1 << 16) + pos.column).into()
}

/// 行番号の要素の ID
pub(super) fn row_number_id(row: usize) -> ElementId {
    ("grid-row", row).into()
}

/// 列の見出しの要素の ID
pub(super) fn column_header_id(column: usize) -> ElementId {
    ("grid-column", column).into()
}

/// 表を置く場所の要素の ID
pub(super) const TABLE_ID: &str = "csv-table";

/// 固定して描く見出しの行（表にその行がなければ固定しない）
fn pinned_row(sheet: &Sheet, header_line: usize) -> Option<usize> {
    (header_line < sheet.row_count()).then_some(header_line)
}

/// 表の索引と、それを作ったテキスト
struct GridData {
    text: String,
    sheet: Sheet,
}

impl GridData {
    fn new(text: String, delimiter: Delimiter) -> Self {
        let sheet = {
            let _span = crate::telemetry::span("sheet.parse");
            Sheet::parse(&text, delimiter)
        };
        Self { text, sheet }
    }
}

/// マウスのボタンを押したまま動かして選んでいるもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Cells,
    Rows,
}

/// コピー・ペーストなどのアクション（表表示のときは表に回す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clip {
    Copy,
    Cut,
    Paste,
    SelectAll,
}

/// 表表示の間だけ持つもの
pub(super) struct GridPane {
    grid: Grid,
    data: Rc<GridData>,
    table: Entity<TableState<GridDelegate>>,
    /// セルの入力欄
    editor: Entity<TextareaState>,
    drag: Option<Drag>,
    /// 見出しにする行（付帯情報の写し。変わったら見せる行を決め直す）
    header_line: usize,
    /// 絞り込みの条件（入力欄の文字列と、それを解析したもの）
    query: String,
    filter: Filter,
    filter_input: Entity<InputState>,
    /// 絞り込みの入力欄を出しているか（条件があれば、閉じていても出す）
    filter_open: bool,
    /// 見せる行: 絞り込みの条件に合う行と、固定した見出しの行（絞り込んでいなければすべて）
    shown: Shown,
    /// 表にしたときのセルと、セルの頭からのバイト数（同じセルのままテキストに戻ったら、その位置へ戻す）
    entry: (CellPos, usize),
    _subscriptions: [Subscription; 3],
}

impl GridPane {
    /// ステータスバーに出すモード
    pub(super) fn mode(&self) -> ModeKind {
        self.grid.mode()
    }

    /// ステータスバーに出す入力途中のキー
    pub(super) fn pending_keys(&self) -> String {
        self.grid.pending_keys()
    }

    /// ステータスバーに出す位置（1 始まり）
    pub(super) fn position(&self) -> String {
        let cursor = self.grid.cursor();
        format!("Row {}, Col {}", cursor.row + 1, cursor.column + 1)
    }

    fn pinned(&self) -> Option<usize> {
        pinned_row(&self.data.sheet, self.header_line)
    }

    /// 条件に合った行の数と、すべての行の数（どちらも見出しの行を除く）
    fn counts(&self) -> (usize, usize) {
        let pinned = self.pinned();
        let total = self.data.sheet.row_count() - usize::from(pinned.is_some());
        (self.shown.len_without(pinned), total)
    }

    /// 見せる行を決め直す（テキスト・条件・見出しの行が変わったとき）
    fn refresh_shown(&mut self) {
        let GridData { text, sheet } = &*self.data;
        let count = sheet.row_count();
        let pinned = self.pinned();
        self.shown = if self.filter.is_empty() {
            Shown::all(count)
        } else {
            let matched = self.filter.rows(sheet, text, pinned);
            Shown::only(matched.into_iter().chain(pinned), count)
        };
    }

    /// 画面に並べる行（見せる行と、カーソルのある行）
    fn displayed(&self) -> Shown {
        self.grid.displayed(&self.shown)
    }
}

/// 行の高さ（文字の大きさから決める）
fn row_height(font_size: Pixels) -> Pixels {
    (font_size * 2.).round().max(px(24.))
}

/// 見出しのセルを右へはみ出させる幅（負の余白）。
///
/// `DataTable` は、余白を自分で決める列の見出しに、並べ替えの印のための右の余白を足す。そのままだと見出しが
/// セルより狭くなって縦線がずれるので、同じだけ右へ広げて列の幅いっぱいにする
fn header_overhang(cx: &App) -> Pixels {
    let size = Size::Size(row_height(cx.theme().mono_font_size));
    -size.table_cell_padding().right
}

/// 半角 `count` 文字分の幅
fn cells(count: usize, font_size: Pixels) -> Pixels {
    #[expect(clippy::cast_precision_loss, reason = "文字数は小さい")]
    let count = count as f32;
    font_size * CHAR_WIDTH * count
}

/// 行番号の桁数（幅がころころ変わらないよう、2 桁分は取る）
fn digits(rows: usize) -> usize {
    rows.to_string().len().max(2)
}

/// 表の列の幅（0 番目は行番号の列）。中身の先頭の何行かから見積もる
fn estimate_widths(data: &GridData, font_size: Pixels) -> Vec<Pixels> {
    let number = cells(digits(data.sheet.row_count()), font_size) + px(18.);
    let columns = measure::column_widths(&data.sheet, &data.text, SAMPLE_ROWS)
        .into_iter()
        .map(|width| {
            (cells(width, font_size) + px(CELL_PADDING * 2. + 2.))
                .max(px(MIN_COLUMN))
                .min(px(MAX_COLUMN))
        });
    iter::once(number).chain(columns).collect()
}

/// セルに描く文字列。1 行に収めるので、改行とタブは記号にする
fn shown(value: &str) -> SharedString {
    let text: String = value
        .chars()
        .take(SHOWN_CHARS)
        .map(|ch| match ch {
            '\n' => '↵',
            '\t' => '→',
            ch => ch,
        })
        .collect();
    SharedString::from(text)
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
struct GridDelegate {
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
                    this.grid_column_menu(column, event.position, window, cx);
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
                    this.grid_row_menu(row, event.position, window, cx);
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
                    this.grid_cell_menu(pos, event.position, window, cx);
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

    /// その列の中身がすべて見える幅（余白を含む）
    fn fitted_width(&self, column: usize, font_size: Pixels) -> Pixels {
        let GridData { text, sheet } = &*self.data;
        let widest = (0..sheet.row_count().min(FIT_ROWS))
            .map(|row| measure::display_width(&sheet.value(text, CellPos::new(row, column))))
            .max()
            .unwrap_or(0);
        cells(widest.max(2), font_size) + px(CELL_PADDING * 2. + 2.)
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
        Some(self.fitted_width(column, cx.theme().mono_font_size))
    }
}

/// 右クリックメニューの「この列で並べ替え」の中身
fn sort_menu(read_only: bool) -> NativeMenu {
    sort_items()
        .into_iter()
        .fold(NativeMenu::new(), |menu, item| match item {
            Some((label, _, action)) => menu.menu_with_disabled(t(label), read_only, action),
            None => menu.separator(),
        })
}

/// GPUI のキーを表のキーに直す。表に渡さないキー（アプリのショートカットなど）は `None`
fn key_input(keystroke: &Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform || modifiers.alt || modifiers.function {
        return None;
    }
    let key = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        // Ctrl-Tab / Ctrl-Shift-Tab はタブの切り替えに割り当てている
        "tab" if modifiers.control => return None,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        // Shift-Delete はカットに割り当てている
        "delete" if modifiers.shift => return None,
        "delete" => Key::Delete,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "f2" => Key::F2,
        key => {
            // Ctrl 付きは修飾なしの文字（Ctrl-d なら d）、それ以外は Shift を反映した文字
            let text = if modifiers.control {
                key
            } else {
                keystroke.key_char.as_deref()?
            };
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Key::Char(ch),
                _ => return None,
            }
        }
    };
    let modifier = if modifiers.control {
        Modifier::Control
    } else if modifiers.shift && !matches!(key, Key::Char(_)) {
        Modifier::Shift
    } else {
        Modifier::None
    };
    Some(KeyInput { key, modifier, at })
}

impl DocumentView {
    /// 表表示にしているか
    pub(super) fn shows_table(&self) -> bool {
        self.grid.is_some()
    }

    fn grid_settings(&self) -> Settings {
        Settings {
            keymap: if self.vim_enabled() {
                Keymap::Vim
            } else {
                Keymap::Plain
            },
            escape_sequences: self.config.vim.escape_sequences.clone(),
            escape_timeout_ms: u64::from(self.config.vim.escape_timeout_ms),
        }
    }

    /// 設定が変わった（Vim の ON / OFF・`jk` の設定）
    pub(super) fn sync_grid_settings(&mut self, cx: &mut Context<Self>) {
        let settings = self.grid_settings();
        if let Some(pane) = &mut self.grid {
            pane.grid.set_settings(settings);
            cx.notify();
        }
    }

    /// 表で見せるかどうかを、付帯情報（言語と表示の切り替え）に合わせる
    pub(super) fn sync_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 差分の一覧は表にしない
        let wanted = self
            .document
            .table(&self.config)
            .filter(|_| !self.is_listing());
        let current = self.grid.as_ref().map(|pane| pane.data.sheet.delimiter());
        if wanted == current {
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
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        if self.vim_enabled() {
            self.send(vim::Event::Activated, window, cx);
        }
        let (text, offset) = {
            let state = self.state.read(cx);
            (state.text().to_string(), state.cursor())
        };
        let data = Rc::new(GridData::new(text, delimiter));
        let entry = {
            let pos = data.sheet.locate(offset);
            (pos, offset.saturating_sub(data.sheet.offset_of(pos)))
        };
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
                    this.grid_event(GridEvent::EditorBlurred, window, cx);
                }
            },
        );
        let header_line = self.document.csv_header_line();
        let shown = Shown::all(data.sheet.row_count());
        let delegate = GridDelegate {
            view: cx.entity().downgrade(),
            widths: estimate_widths(&data, cx.theme().mono_font_size),
            data: data.clone(),
            cursor: CellPos::default(),
            selection: None,
            editing: None,
            editor: editor.clone(),
            rows: shown.clone(),
            pinned: pinned_row(&data.sheet, header_line),
        };
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(
                "Filter (e.g. tokyo  City:osaka  3=abc  Value>=100  -draft  /^h\\d/  a OR b)",
            ))
        });
        let filtered = cx.subscribe_in(
            &filter_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value();
                    this.set_grid_filter(&query, window, cx);
                }
                // 条件を決めて、表に戻る
                InputEvent::PressEnter { .. } => this.leave_filter_input(window, cx),
                _ => {}
            },
        );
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
                table.update(cx, |table, _| {
                    table.delegate_mut().widths.clone_from(widths);
                });
            }
        });
        self.grid = Some(GridPane {
            grid: Grid::new(self.grid_settings()),
            data,
            table,
            editor,
            drag: None,
            header_line,
            query: String::new(),
            filter: Filter::default(),
            filter_input,
            filter_open: false,
            shown,
            entry,
            _subscriptions: [blurred, resized, filtered],
        });
        self.grid_event(GridEvent::Opened { offset }, window, cx);
        if self.is_active(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 書きかけのセルは確定する
        self.grid_event(GridEvent::EditorBlurred, window, cx);
        let active = self.is_active(window, cx);
        let Some(pane) = self.grid.take() else {
            return;
        };
        // 表のカーソルがあったセルの先頭から続ける。確定で変わったかもしれないので、今のテキストで位置を決める
        let offset = {
            let text = self.state.read(cx).text().to_string();
            let sheet = {
                let _span = crate::telemetry::span("sheet.parse");
                Sheet::parse(&text, pane.data.sheet.delimiter())
            };
            let pos = sheet.clamp(pane.grid.cursor());
            let start = sheet.offset_of(pos);
            match (pane.entry, sheet.cell(pos)) {
                // 入ったときと同じセルなら、セルの中の位置も戻す（セルが短くなっていれば末尾）
                ((entered, within), Some(cell)) if entered == pos => {
                    let mut offset = (start + within).min(cell.end);
                    while !text.is_char_boundary(offset) {
                        offset -= 1;
                    }
                    offset
                }
                _ => start,
            }
        };
        self.select(offset..offset, cx);
        self.expected_selection = offset..offset;
        if self.vim_enabled() {
            self.send(vim::Event::Activated, window, cx);
        }
        if active {
            self.sync_focus(window, cx);
        }
    }

    /// 表表示のときにフォーカスを置く場所（表表示でなければ `None`）
    pub(super) fn grid_focus(&self, cx: &App) -> Option<gpui_kit::FocusHandle> {
        let pane = self.grid.as_ref()?;
        Some(if self.vim.mode() == ModeKind::Command {
            self.command_line.read(cx).focus_handle(cx)
        } else if pane.grid.is_editing() {
            pane.editor.read(cx).focus_handle(cx)
        } else {
            self.focus.clone()
        })
    }

    /// 表か、表のセルの入力欄にフォーカスがあるか
    fn grid_owns_focus(&self, window: &Window, cx: &App) -> bool {
        self.grid.as_ref().is_some_and(|pane| {
            self.focus.is_focused(window)
                || pane.table.read(cx).focus_handle(cx).is_focused(window)
                || pane.editor.read(cx).focus_handle(cx).is_focused(window)
        })
    }

    /// 表に起きたことを渡し、返った依頼を当てる。表が受け取らなかったら false
    pub(super) fn grid_event(
        &mut self,
        event: GridEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = &mut self.grid else {
            return false;
        };
        let before = pane.grid.cursor();
        let reaction = {
            let editor = pane.editor.read(cx);
            let draft = editor.value();
            let view = View {
                sheet: &pane.data.sheet,
                text: &pane.data.text,
                shown: &pane.shown,
                page_rows: pane.table.read(cx).visible_range().rows().len().max(1),
                // 見出しの行（固定して描いている行）までは、並べ替えで動かさない
                header_rows: pane.header_line + 1,
                access: self.document.access(),
                draft: Draft {
                    text: &draft,
                    caret: editor.cursor(),
                },
            };
            let _span = crate::telemetry::span("grid.key");
            pane.grid.handle(event, &view)
        };
        log::trace!(
            "grid {event:?} -> {:?} {:?} {reaction:?}",
            pane.grid.mode(),
            pane.grid.cursor()
        );
        let Reaction::Handled(commands) = reaction else {
            return false;
        };
        let mut replaced = false;
        for command in commands {
            replaced |= matches!(command, Command::Replace(_));
            self.apply_grid(command, window, cx);
        }
        // 置き換えを頼んだら、テキストが変わった知らせ（`grid_text_changed`）のあとでまとめて合わせる。
        // それまでは索引が古い
        if !replaced {
            self.grid_changed(before, window, cx);
        }
        true
    }

    /// 表の依頼を 1 つ当てる（effects as data の解釈器）
    fn apply_grid(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Replace(replacement) => {
                self.replace(replacement.range, &replacement.text, window, cx);
            }
            Command::OpenEditor { text, caret } => self.open_cell_editor(text, caret, window, cx),
            // フォーカスは、表の状態を合わせるとき（`grid_changed`）に表へ戻す
            Command::CloseEditor => {}
            Command::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            Command::Undo | Command::Redo => {
                if self.document.access() == Access::ReadOnly {
                    self.notify_message(
                        crate::i18n::render(&DocumentNotice::EditBlocked.message()),
                        true,
                    );
                } else if command == Command::Undo {
                    self.dispatch_to_editor(&Undo, window, cx);
                } else {
                    self.dispatch_to_editor(&Redo, window, cx);
                }
            }
            Command::Find(request) => {
                let event = match request {
                    FindRequest::Open => FindEvent::Show(Panel::Find),
                    FindRequest::Next => FindEvent::Next(Direction::Forward),
                    FindRequest::Previous => FindEvent::Next(Direction::Backward),
                };
                self.send_find(event, window, cx);
            }
            // コマンドラインはテキストの Vim のものを使う（`:w` `:q` `:%s/…/…/` `:set`）
            Command::OpenCommandLine => {
                let colon = vim::KeyInput::plain(vim::Key::Char(':'), self.now());
                self.send(vim::Event::Key(colon), window, cx);
            }
            Command::Notify(notice) => {
                self.notify_message(crate::i18n::render(&notice.message()), notice.is_error());
            }
        }
    }

    fn open_cell_editor(
        &self,
        text: String,
        caret: Caret,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = &self.grid else {
            return;
        };
        pane.editor.update(cx, |editor, cx| {
            let end = text.len();
            editor.set_value(text, window, cx);
            match caret {
                Caret::Start => editor.set_selected_range(0..0, cx),
                Caret::End => editor.set_selected_range(end..end, cx),
                Caret::SelectAll => editor.set_selected_range(0..end, cx),
            }
            editor.focus(window, cx);
        });
    }

    /// 表の状態が変わったあと: 描き直し、カーソルを見える位置に保ち、エディタのカーソルとフォーカスを合わせる
    fn grid_changed(&mut self, before: CellPos, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_grid_view(cx);
        let cursor = self.grid.as_ref().map_or(before, |pane| pane.grid.cursor());
        self.reveal_grid_cursor(cursor.row != before.row, cursor.column != before.column, cx);
        self.sync_editor_cursor(cx);
        // 検索バーなど、ほかの場所にフォーカスがあるときは奪わない
        if self.grid_owns_focus(window, cx) {
            self.sync_focus(window, cx);
        }
        cx.notify();
    }

    /// `DataTable` に、描くための写しを入れ直す
    fn sync_grid_view(&mut self, cx: &mut Context<Self>) {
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
                let number = cells(new_digits, font_size) + px(18.);
                if let Some(width) = delegate.widths.first_mut() {
                    *width = number;
                }
                table.refresh(cx);
            }
            cx.notify();
        });
    }

    /// カーソルを見える位置までスクロールする（`rows` `columns`: 動いた向きにだけ）
    fn reveal_grid_cursor(&self, rows: bool, columns: bool, cx: &mut Context<Self>) {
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

    /// エディタのカーソルを、表のカーソルがあるセルに置く（もうそのセルにあれば動かさない）。
    /// ステータスバーの列名の表示・元に戻したときの位置・テキスト表示に戻したときの位置になる
    fn sync_editor_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            return;
        };
        let sheet = &pane.data.sheet;
        let cursor = pane.grid.cursor();
        let offset = {
            let state = self.state.read(cx);
            if sheet.locate(state.cursor()) == cursor {
                return;
            }
            floor_boundary(state.text(), sheet.offset_of(cursor))
        };
        self.select(offset..offset, cx);
        self.expected_selection = offset..offset;
    }

    /// テキストが変わった: 索引を作り直して、表に知らせる
    pub(super) fn grid_text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &mut self.grid else {
            return;
        };
        let text = self.state.read(cx).text().to_string();
        // どこから変わったか。元に戻したときなど、表が頼んでいない変化では、そのセルへ付いていく
        // （エディタコンポーネントは、元に戻してもカーソルを変えた場所へ動かさない）
        let offset = common_prefix(&pane.data.text, &text);
        pane.data = Rc::new(GridData::new(text, pane.data.sheet.delimiter()));
        pane.refresh_shown();
        self.grid_event(GridEvent::TextChanged { offset }, window, cx);
    }

    /// 表の外（検索・コマンドライン）でエディタのカーソルが動いた: そのセルへ付いていく
    pub(super) fn grid_follow_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.is_none() {
            return;
        }
        let offset = self.state.read(cx).cursor();
        self.grid_event(GridEvent::Located { offset }, window, cx);
    }

    /// 今の処理が終わってから（テキストが変わっていれば索引を作り直したあとで）エディタのカーソルに付いていく
    pub(super) fn grid_follow_editor_later(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.is_none() {
            return;
        }
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.grid_follow_editor(window, cx));
        });
    }

    /// 表表示のときのキー。処理した（コンポーネントに渡さない）なら true
    pub(super) fn grid_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = &self.grid else {
            return false;
        };
        let editor = pane.editor.read(cx);
        let on_editor = editor.focus_handle(cx).is_focused(window);
        let on_table = self.focus.is_focused(window)
            || pane.table.read(cx).focus_handle(cx).is_focused(window);
        // 検索バーなど、ほかの入力欄にフォーカスがあるとき・日本語の変換中は横取りしない
        if !(on_editor || on_table) || (on_editor && editor.is_composing()) {
            return false;
        }
        let Some(input) = key_input(&event.keystroke, self.now()) else {
            return false;
        };
        self.message = None;
        self.grid_event(GridEvent::Key(input), window, cx)
    }

    /// コピー・ペーストなどを表に回す。表表示でなければ false（エディタに回してもらう）
    pub(super) fn grid_clipboard(
        &mut self,
        clip: Clip,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.grid.is_none() {
            return false;
        }
        match clip {
            Clip::Copy => self.grid_event(GridEvent::Copy, window, cx),
            Clip::Cut => self.grid_event(GridEvent::Cut, window, cx),
            Clip::SelectAll => self.grid_event(GridEvent::SelectAll, window, cx),
            Clip::Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                self.grid_event(GridEvent::Paste(&text), window, cx)
            }
        };
        true
    }

    /// セルを押した
    fn grid_pressed(
        &mut self,
        pos: CellPos,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pane) = &mut self.grid {
            pane.drag = Some(Drag::Cells);
        }
        self.message = None;
        let pressed = if event.click_count >= 2 {
            GridEvent::DoubleClicked(pos)
        } else {
            GridEvent::Pressed {
                pos,
                extend: event.modifiers.shift,
            }
        };
        self.grid_event(pressed, window, cx);
        self.sync_focus(window, cx);
    }

    /// 行番号・列の見出しを押した
    fn grid_header_pressed(
        &mut self,
        shape: Shape,
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let extend = event.modifiers.shift;
        let (pressed, drag) = match shape {
            Shape::Rows => (
                GridEvent::RowPressed { row: index, extend },
                Some(Drag::Rows),
            ),
            _ => (
                GridEvent::ColumnPressed {
                    column: index,
                    extend,
                },
                None,
            ),
        };
        if let Some(pane) = &mut self.grid {
            pane.drag = drag;
        }
        self.message = None;
        self.grid_event(pressed, window, cx);
        self.sync_focus(window, cx);
    }

    /// ボタンを押したまま、セル（か行番号）の上へ動かした
    fn grid_dragged(&mut self, pos: CellPos, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            return;
        };
        let cursor = pane.grid.cursor();
        // マウスが動くたびに来るので、同じセル・同じ行の上では何もしない
        let dragged = match pane.drag {
            Some(Drag::Cells) if pos != cursor => GridEvent::Dragged(pos),
            Some(Drag::Rows) if pos.row != cursor.row => GridEvent::RowDragged(pos.row),
            _ => return,
        };
        self.grid_event(dragged, window, cx);
    }

    /// マウスのボタンを離した
    pub(super) fn grid_released(&mut self) {
        if let Some(pane) = &mut self.grid {
            pane.drag = None;
        }
    }

    /// セルを右クリックした: 選んでいる範囲の外なら、そのセルへ動いてからメニューを出す
    fn grid_cell_menu(
        &mut self,
        pos: CellPos,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = &self.grid else {
            return;
        };
        let inside = pane
            .grid
            .selection(&pane.data.sheet)
            .is_some_and(|selection| selection.rect.contains(pos));
        if !inside {
            self.grid_event(GridEvent::Pressed { pos, extend: false }, window, cx);
        }
        self.show_grid_menu(position, window, cx);
    }

    /// 行番号を右クリックした: 選んでいる行の外なら、その行を選んでからメニューを出す
    fn grid_row_menu(
        &mut self,
        row: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = &self.grid else {
            return;
        };
        let inside = pane
            .grid
            .selection(&pane.data.sheet)
            .is_some_and(|selection| {
                selection.shape == Shape::Rows && selection.rect.rows().contains(&row)
            });
        if !inside {
            let pressed = GridEvent::RowPressed { row, extend: false };
            self.grid_event(pressed, window, cx);
        }
        self.show_grid_menu(position, window, cx);
    }

    /// 列の見出しを右クリックした: 選んでいる列の外なら、その列を選んでからメニューを出す
    fn grid_column_menu(
        &mut self,
        column: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = &self.grid else {
            return;
        };
        let inside = pane
            .grid
            .selection(&pane.data.sheet)
            .is_some_and(|selection| {
                selection.shape == Shape::Columns && selection.rect.columns().contains(&column)
            });
        if !inside {
            let pressed = GridEvent::ColumnPressed {
                column,
                extend: false,
            };
            self.grid_event(pressed, window, cx);
        }
        self.show_grid_menu(position, window, cx);
    }

    /// 絞り込みの条件を変える（入力欄・メニューから）
    fn set_grid_filter(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &mut self.grid else {
            return;
        };
        if pane.query == query {
            return;
        }
        pane.query = query.to_string();
        pane.filter = Filter::parse(query);
        pane.refresh_shown();
        self.grid_event(GridEvent::Filtered, window, cx);
        // 並ぶ行が変わったので、カーソルが動いていなくても見える位置へ
        self.reveal_grid_cursor(true, false, cx);
    }

    /// 絞り込みの入力欄の中身を入れ替えて、その条件で絞り込む
    fn replace_grid_filter(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            return;
        };
        let input = pane.filter_input.clone();
        input.update(cx, |input, cx| {
            if input.value() != query {
                input.set_value(query.to_string(), window, cx);
            }
        });
        self.set_grid_filter(query, window, cx);
    }

    /// 絞り込みの入力欄を開いて、フォーカスを置く
    fn show_filter(&mut self, _: &ShowFilter, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &mut self.grid else {
            self.notify_message(t("Only available in the table view"), true);
            cx.notify();
            return;
        };
        pane.filter_open = true;
        pane.filter_input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// 絞り込みをやめて、入力欄を閉じる
    fn hide_filter(&mut self, _: &HideFilter, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &mut self.grid else {
            return;
        };
        pane.filter_open = false;
        self.replace_grid_filter("", window, cx);
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// 絞り込みの入力欄で Enter: 条件はそのままにして、表に戻る
    fn leave_filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = &mut self.grid {
            pane.filter_open = false;
        }
        self.sync_focus(window, cx);
        cx.notify();
    }

    /// カーソルのセルと同じ値の行だけにする
    fn filter_by_cell(&mut self, _: &FilterByCell, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            self.notify_message(t("Only available in the table view"), true);
            cx.notify();
            return;
        };
        let cursor = pane.grid.cursor();
        let value = pane.data.sheet.value(&pane.data.text, cursor);
        let query = Filter::query_for(cursor.column, &value);
        self.replace_grid_filter(&query, window, cx);
        cx.notify();
    }

    /// 絞り込みの入力欄（開いているか、条件があるときに、表の上に出す）
    pub(super) fn render_filter_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.grid.as_ref()?;
        if !pane.filter_open && pane.filter.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (matched, total) = pane.counts();
        let error = pane.filter.error();
        let count_color = if error.is_some() {
            theme.danger
        } else {
            theme.muted_foreground
        };
        let count = match error {
            Some(error) => crate::i18n::render(&error.message()),
            None if pane.filter.is_empty() => tf!("{} rows", total),
            None => tf!("{} / {} rows", matched, total),
        };
        Some(
            h_flex()
                .key_context(FILTER_CONTEXT)
                .gap_1()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .child(
                    Input::new(&pane.filter_input)
                        .small()
                        .flex_1()
                        .suffix(div().text_xs().text_color(count_color).child(count)),
                )
                .child(
                    Button::new("filter-hide")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .tooltip(t("Clear filter"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.hide_filter(&HideFilter, window, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    /// 表の右クリックメニュー。項目は Action で、フォーカスのあるこの画面に届く
    fn show_grid_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_focus(window, cx);
        let read_only = self.document.access() == Access::ReadOnly;
        let unfiltered = self.grid.as_ref().is_none_or(|pane| pane.filter.is_empty());
        NativeMenu::new()
            .menu_with_disabled(t("Cut"), read_only, Box::new(Cut))
            .menu(t("Copy"), Box::new(Copy))
            .menu_with_disabled(t("Paste"), read_only, Box::new(Paste))
            .separator()
            .menu_with_disabled(t("Insert Row Above"), read_only, Box::new(InsertRowAbove))
            .menu_with_disabled(t("Insert Row Below"), read_only, Box::new(InsertRowBelow))
            .menu_with_disabled(t("Delete Rows"), read_only, Box::new(DeleteRows))
            .separator()
            .menu_with_disabled(
                t("Insert Column Left"),
                read_only,
                Box::new(InsertColumnLeft),
            )
            .menu_with_disabled(
                t("Insert Column Right"),
                read_only,
                Box::new(InsertColumnRight),
            )
            .menu_with_disabled(t("Delete Columns"), read_only, Box::new(DeleteColumns))
            .separator()
            .submenu(t("Sort by This Column"), sort_menu(read_only))
            .separator()
            .menu(t("Filter by This Cell's Value"), Box::new(FilterByCell))
            .menu(t("Filter…"), Box::new(ShowFilter))
            .menu_with_disabled(t("Clear Filter"), unfiltered, Box::new(HideFilter))
            .separator()
            .menu(t("Show as Colored Text"), Box::new(ToggleTable))
            .show(position, window, cx);
    }

    /// 表で見せるか、テキストで見せるかを切り替える
    pub(super) fn toggle_table(
        &mut self,
        _: &ToggleTable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.language().delimiter().is_none() {
            self.notify_message(t("Only CSV / TSV can be shown as a table"), true);
            cx.notify();
            return;
        }
        self.send_document(
            DocumentEvent::SetOption(VimOption::Table, Toggle::Flip),
            window,
            cx,
        );
    }

    /// 行・列の挿入と削除（メニューとコマンドパレットから）
    fn grid_do(&mut self, action: GridAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.is_none() {
            self.notify_message(t("Only available in the table view"), true);
            cx.notify();
            return;
        }
        self.grid_event(GridEvent::Do(action), window, cx);
    }

    /// 表のアクションを受ける（画面のいちばん外側の要素に付ける）
    pub(super) fn with_grid_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(Self::toggle_table))
            .on_action(cx.listener(Self::show_filter))
            .on_action(cx.listener(Self::hide_filter))
            .on_action(cx.listener(Self::filter_by_cell))
            .on_action(cx.listener(|this, _: &InsertRowAbove, window, cx| {
                this.grid_do(GridAction::InsertRowAbove, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertRowBelow, window, cx| {
                this.grid_do(GridAction::InsertRowBelow, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteRows, window, cx| {
                this.grid_do(GridAction::DeleteRows, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertColumnLeft, window, cx| {
                this.grid_do(GridAction::InsertColumnLeft, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertColumnRight, window, cx| {
                this.grid_do(GridAction::InsertColumnRight, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteColumns, window, cx| {
                this.grid_do(GridAction::DeleteColumns, window, cx);
            }))
            .map(|element| Self::with_sort_actions(element, cx))
    }

    /// 並べ替えのアクションを受ける
    fn with_sort_actions(element: Div, cx: &mut Context<Self>) -> Div {
        use {Order::Ascending as Up, Order::Descending as Down};
        fn on<A: gpui_kit::Action>(
            element: Div,
            sort: Sort,
            cx: &mut Context<DocumentView>,
        ) -> Div {
            element.on_action(cx.listener(move |this, _: &A, window, cx| {
                this.grid_do(GridAction::Sort(sort), window, cx);
            }))
        }
        let element = on::<SortAscending>(element, Sort::new(SortBy::Auto, Up), cx);
        let element = on::<SortDescending>(element, Sort::new(SortBy::Auto, Down), cx);
        let element = on::<SortAToZ>(element, Sort::new(SortBy::Text, Up), cx);
        let element = on::<SortZToA>(element, Sort::new(SortBy::Text, Down), cx);
        let element = on::<SortSmallestFirst>(element, Sort::new(SortBy::Number, Up), cx);
        let element = on::<SortLargestFirst>(element, Sort::new(SortBy::Number, Down), cx);
        let element = on::<SortOldestFirst>(element, Sort::new(SortBy::Date, Up), cx);
        let element = on::<SortNewestFirst>(element, Sort::new(SortBy::Date, Down), cx);
        let element = on::<SortShortestFirst>(element, Sort::new(SortBy::Length, Up), cx);
        on::<SortLongestFirst>(element, Sort::new(SortBy::Length, Down), cx)
    }

    /// 表表示なら、本文の場所に出すもの（下に隠したエディタと、その上の表）
    pub(super) fn render_grid(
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

/// テストから状態を見るための窓口（画面を出さないテストは macOS でだけ動かしている）
#[cfg(all(test, target_os = "macos"))]
impl DocumentView {
    /// 表のカーソル（行・列）
    pub(super) fn grid_cursor(&self) -> Option<(usize, usize)> {
        let cursor = self.grid.as_ref()?.grid.cursor();
        Some((cursor.row, cursor.column))
    }

    /// 選んでいる範囲（上・左・下・右）
    pub(super) fn grid_selection(&self) -> Option<(usize, usize, usize, usize)> {
        let pane = self.grid.as_ref()?;
        let rect = pane.grid.selection(&pane.data.sheet)?.rect;
        Some((rect.top(), rect.left(), rect.bottom(), rect.right()))
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    pub(super) fn grid_body_rows(&self, cx: &App) -> Vec<usize> {
        let Some(pane) = &self.grid else {
            return Vec::new();
        };
        let delegate = pane.table.read(cx).delegate();
        (0..delegate.rows.len_without(delegate.pinned))
            .filter_map(|index| delegate.rows.nth_without(index, delegate.pinned))
            .collect()
    }

    /// 絞り込みの条件（入力欄の文字列）
    pub(super) fn grid_filter(&self) -> Option<String> {
        self.grid.as_ref().map(|pane| pane.query.clone())
    }

    /// 絞り込みの入力欄にフォーカスがあるか
    pub(super) fn grid_filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.grid.as_ref().is_some_and(|pane| {
            pane.filter_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        })
    }

    /// 書いている途中のセルの、入力欄の中身
    pub(super) fn grid_draft(&self, cx: &App) -> Option<String> {
        let pane = self.grid.as_ref()?;
        pane.grid
            .is_editing()
            .then(|| pane.editor.read(cx).value().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0)).map(|input| (input.key, input.modifier))
    }

    #[test]
    fn non_character_keys_pass_shift() {
        assert_eq!(input("tab"), Some((Key::Tab, Modifier::None)));
        assert_eq!(input("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(input("ctrl-tab"), None);
        assert_eq!(input("ctrl-shift-tab"), None);
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::Shift)));
        assert_eq!(input("shift-right"), Some((Key::Right, Modifier::Shift)));
        assert_eq!(input("f2"), Some((Key::F2, Modifier::None)));
        assert_eq!(input("pagedown"), Some((Key::PageDown, Modifier::None)));
    }

    #[test]
    fn ctrl_with_char_passes_unmodified_char() {
        assert_eq!(input("ctrl-d"), Some((Key::Char('d'), Modifier::Control)));
        assert_eq!(input("ctrl-["), Some((Key::Char('['), Modifier::Control)));
    }

    #[test]
    fn app_shortcuts_are_not_passed() {
        assert_eq!(input("cmd-c"), None);
        assert_eq!(input("alt-x"), None);
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
    }

    #[test]
    fn cells_render_on_single_line() {
        assert_eq!(shown("a\nb\tc").as_ref(), "a↵b→c");
        assert_eq!(shown(&"x".repeat(1000)).len(), SHOWN_CHARS);
    }
}
