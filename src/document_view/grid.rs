//! CSV / TSV の表表示。
//!
//! 状態は `zz-core` の状態機械（[`Grid`]）。テキストはエディタ部品が持ったままで（元に戻す履歴もそのまま）、
//! ここは
//! - テキストから索引（[`Sheet`]）を作って、表の部品（gpui-component の `DataTable`）に描かせ、
//! - キー・マウス・クリップボードの操作を [`GridEvent`] にして渡し、返った依頼（[`Command`]）を
//!   エディタ部品とセルの入力欄に当てる。
//!
//! 表の部品に任せるのは、行と列の配置・見えている範囲だけを描くこと・スクロール・列の幅の変更。
//! カーソルと選択は部品のものを使わず、セルを描くときに自分で塗る（部品は 1 つのセルしか選べないため）。
//!
//! エディタ部品は表の下に隠したまま描く。元に戻す / やり直すは部品のアクションでしか呼べず、
//! アクションは描いてある部品にしか届かないため。表のカーソルがあるセルの先頭にエディタのカーソルも
//! 置いておくので、テキスト表示に戻すと同じ場所から続けられる。

use std::iter;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, Undo};
use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Sizable as _, Size,
    input::{InputEvent, Textarea, TextareaState},
    native_menu::NativeMenu,
    table::{Column, DataTable, TableDelegate, TableEvent, TableState},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Div, ElementId, Entity,
    Focusable as _, Hsla, InteractiveElement as _, IntoElement, Keystroke, KeystrokeEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, ScrollStrategy,
    SharedString, Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};
use zz_core::app::document::{Access, DocumentEvent, DocumentNotice};
use zz_core::app::find::{FindEvent, Panel};
use zz_core::app::grid::{
    Action as GridAction, Caret, Command, Draft, Event as GridEvent, FindRequest, Grid, Key,
    KeyInput, Keymap, Modifier, Reaction, Selection, Settings, Shape, View,
};
use zz_core::search::Direction;
use zz_core::sheet::edit::Order;
use zz_core::sheet::{CellPos, Delimiter, Sheet, measure};
use zz_core::text::common_prefix;
use zz_core::vim::{self, Millis, ModeKind, Toggle, VimOption};

use super::{DocumentView, editor_background, floor_boundary};
use crate::debug_log::debug_log;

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
        /// カーソルの列の値で、行を昇順に並べ替える
        SortAscending,
        SortDescending,
    ]
);

/// 表表示のキーの文脈（コピー・ペーストなどのショートカットを割り当てる）
pub const CONTEXT: &str = "CsvTable";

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

/// 表の索引と、それを作ったテキスト
struct GridData {
    text: String,
    sheet: Sheet,
}

impl GridData {
    fn new(text: String, delimiter: Delimiter) -> Self {
        let sheet = Sheet::parse(&text, delimiter);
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
    _subscriptions: [Subscription; 2],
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
}

/// 行の高さ（文字の大きさから決める）
fn row_height(font_size: Pixels) -> Pixels {
    (font_size * 2.).round().max(px(24.))
}

/// 見出しのセルを右へはみ出させる幅（負の余白）。
///
/// 表の部品は、余白を自分で決める列の見出しに、並べ替えの印のための右の余白を足す。そのままだと見出しが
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
    /// 見出しと行番号の地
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
        Self {
            line: theme.table_row_border,
            head: theme.table_head,
            muted: theme.table_head_foreground,
            foreground: style.editor_foreground.unwrap_or(theme.foreground),
            background: editor_background(cx),
            selection: theme.selection,
            cursor: theme.caret,
        }
    }
}

/// 表の部品に渡す、描くための写し。
///
/// 部品は描くたびにここを読む。描いている最中に画面（[`DocumentView`]）は読めないので、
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
    /// 見出しの行（列名が書いてある行）
    header_row: usize,
    /// 見えているいちばん上の行
    top_row: usize,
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

    /// 列の見出しに出す列名。見出しの行がスクロールして見えなくなったときだけ出す
    /// （見えている間は、すぐ下に同じ値が並ぶので番号だけにする）
    fn header_name(&self, column: usize) -> Option<SharedString> {
        if self.top_row <= self.header_row {
            return None;
        }
        let pos = CellPos::new(self.header_row, column);
        let value = self.data.sheet.value(&self.data.text, pos);
        (!value.trim().is_empty()).then(|| shown(&value))
    }

    /// 左上の角。押すとすべてを選ぶ
    fn render_corner(&self, cx: &App) -> AnyElement {
        let colors = Colors::new(cx);
        let view = self.view.clone();
        div()
            .flex_1()
            .h_full()
            .mr(header_overhang(cx))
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
        let view = self.view.clone();
        let selected = self.selects_header(Shape::Columns, column);
        let current = self.cursor.column == column;
        let number = (column + 1).to_string();
        div()
            .flex_1()
            .h_full()
            .mr(header_overhang(cx))
            .flex()
            .items_center()
            .border_r_1()
            .border_color(colors.line)
            .when(selected, |this| this.bg(colors.selection))
            .when(current || selected, |this| {
                this.text_color(colors.foreground)
            })
            .map(|this| match self.header_name(column) {
                // 番号は薄く、列名ははっきり
                Some(name) => this
                    .px(px(CELL_PADDING))
                    .gap_1p5()
                    .child(div().flex_none().child(number))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.foreground)
                            .child(name),
                    ),
                None => this.justify_center().child(number),
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                window.prevent_default();
                let _ = view.update(cx, |this, cx| {
                    this.grid_header_pressed(Shape::Columns, column, event, window, cx);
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
                // フォーカスは自分で置く（表の部品に移させない）
                window.prevent_default();
                let _ = press.update(cx, |this, cx| this.grid_pressed(pos, event, window, cx));
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                // 表の部品の右クリックの印（行を枠で囲む）は出さない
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
        self.data.sheet.row_count()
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
        match col_ix.checked_sub(1) {
            Some(column) => self.render_column_header(column, cx),
            None => self.render_corner(cx),
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        match col_ix.checked_sub(1) {
            Some(column) => self.render_cell(CellPos::new(row_ix, column), cx),
            None => self.render_row_number(row_ix, cx),
        }
    }

    /// 見えている行が変わった: 見出しの行が見えなくなったら、見出しに列名を出す
    fn visible_rows_changed(
        &mut self,
        visible_range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let shown = self.top_row > self.header_row;
        self.top_row = visible_range.start;
        if shown != (self.top_row > self.header_row) {
            cx.notify();
        }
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

/// GPUI のキーを表のキーに直す。表に渡さないキー（アプリのショートカットなど）は `None`
fn key_input(keystroke: &Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform || modifiers.alt || modifiers.function {
        return None;
    }
    let key = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "enter" => Key::Enter,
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
        let delegate = GridDelegate {
            view: cx.entity().downgrade(),
            widths: estimate_widths(&data, cx.theme().mono_font_size),
            data: data.clone(),
            cursor: CellPos::default(),
            selection: None,
            editing: None,
            editor: editor.clone(),
            header_row: self.document.csv_header_line(),
            top_row: 0,
        };
        // 選択・並べ替え・列の入れ替えは部品のものを使わない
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
            _subscriptions: [blurred, resized],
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
            let sheet = Sheet::parse(&text, pane.data.sheet.delimiter());
            sheet.offset_of(sheet.clamp(pane.grid.cursor()))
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
                page_rows: pane.table.read(cx).visible_range().rows().len().max(1),
                // 見出しの行（列名の表示に使っているのと同じ行）までは、並べ替えで動かさない
                header_rows: self.document.csv_header_line() + 1,
                access: self.document.access(),
                draft: Draft {
                    text: &draft,
                    caret: editor.cursor(),
                },
            };
            pane.grid.handle(event, &view)
        };
        debug_log!(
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
                    self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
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
            Command::Notify(notice) => self.notify_message(notice.to_string(), notice.is_error()),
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
        self.reveal_grid_cursor(before, cx);
        self.sync_editor_cursor(cx);
        // 検索バーなど、ほかの場所にフォーカスがあるときは奪わない
        if self.grid_owns_focus(window, cx) {
            self.sync_focus(window, cx);
        }
        cx.notify();
    }

    /// 表の部品に、描くための写しを入れ直す
    fn sync_grid_view(&self, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            return;
        };
        let data = pane.data.clone();
        let cursor = pane.grid.cursor();
        let selection = pane.grid.selection(&data.sheet);
        let editing = pane.grid.is_editing().then_some(cursor);
        let font_size = cx.theme().mono_font_size;
        let header_row = self.document.csv_header_line();
        pane.table.update(cx, |table, cx| {
            let delegate = table.delegate_mut();
            let (old_digits, old_columns) = delegate.shape();
            delegate.data = data;
            delegate.cursor = cursor;
            delegate.selection = selection;
            delegate.editing = editing;
            delegate.header_row = header_row;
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

    /// カーソルが動いたら、見える位置までスクロールする（動いた向きにだけ）
    fn reveal_grid_cursor(&self, before: CellPos, cx: &mut Context<Self>) {
        let Some(pane) = &self.grid else {
            return;
        };
        let cursor = pane.grid.cursor();
        if cursor == before {
            return;
        }
        pane.table.update(cx, |table, cx| {
            if cursor.row != before.row {
                table
                    .vertical_scroll_handle
                    .scroll_to_item(cursor.row, ScrollStrategy::Nearest);
            }
            if cursor.column != before.column {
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
        // （エディタ部品は、元に戻してもカーソルを変えた場所へ動かさない）
        let offset = common_prefix(&pane.data.text, &text);
        pane.data = Rc::new(GridData::new(text, pane.data.sheet.delimiter()));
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

    /// 表表示のときのキー。処理した（部品に渡さない）なら true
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

    /// 表の右クリックメニュー。項目は Action で、フォーカスのあるこの画面に届く
    fn show_grid_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_focus(window, cx);
        let read_only = self.document.access() == Access::ReadOnly;
        NativeMenu::new()
            .menu_with_disabled("カット", read_only, Box::new(Cut))
            .menu("コピー", Box::new(Copy))
            .menu_with_disabled("ペースト", read_only, Box::new(Paste))
            .separator()
            .menu_with_disabled("上に行を挿入", read_only, Box::new(InsertRowAbove))
            .menu_with_disabled("下に行を挿入", read_only, Box::new(InsertRowBelow))
            .menu_with_disabled("行を削除", read_only, Box::new(DeleteRows))
            .separator()
            .menu_with_disabled("左に列を挿入", read_only, Box::new(InsertColumnLeft))
            .menu_with_disabled("右に列を挿入", read_only, Box::new(InsertColumnRight))
            .menu_with_disabled("列を削除", read_only, Box::new(DeleteColumns))
            .separator()
            .menu_with_disabled("この列で昇順に並べ替え", read_only, Box::new(SortAscending))
            .menu_with_disabled(
                "この列で降順に並べ替え",
                read_only,
                Box::new(SortDescending),
            )
            .separator()
            .menu("テキストで表示", Box::new(ToggleTable))
            .show(position, window, cx);
    }

    /// 表で見せるか、テキストで見せるかを切り替える
    pub(super) fn toggle_table(
        &mut self,
        _: &ToggleTable,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if Delimiter::of(self.document.language()).is_none() {
            self.notify_message("表で表示できるのは CSV / TSV だけです", true);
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
            self.notify_message("表表示のときだけ使えます", true);
            cx.notify();
            return;
        }
        self.grid_event(GridEvent::Do(action), window, cx);
    }

    /// 表のアクションを受ける（画面のいちばん外側の要素に付ける）
    pub(super) fn with_grid_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(Self::toggle_table))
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
            .on_action(cx.listener(|this, _: &SortAscending, window, cx| {
                this.grid_do(GridAction::Sort(Order::Ascending), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SortDescending, window, cx| {
                this.grid_do(GridAction::Sort(Order::Descending), window, cx);
            }))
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
        let table = DataTable::new(&pane.table)
            .bordered(false)
            .focus_ring(false)
            .with_size(Size::Size(height))
            .header_row_height(height);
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

/// テストから状態を見るための窓口
#[cfg(test)]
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

    /// 列の見出しに出している列名（出していなければ `None`）
    pub(super) fn grid_header_name(&self, column: usize, cx: &App) -> Option<String> {
        let delegate = self.grid.as_ref()?.table.read(cx).delegate();
        delegate.header_name(column).map(|name| name.to_string())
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
    fn 文字でないキーはシフトを伝える() {
        assert_eq!(input("tab"), Some((Key::Tab, Modifier::None)));
        assert_eq!(input("shift-tab"), Some((Key::Tab, Modifier::Shift)));
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::Shift)));
        assert_eq!(input("shift-right"), Some((Key::Right, Modifier::Shift)));
        assert_eq!(input("f2"), Some((Key::F2, Modifier::None)));
        assert_eq!(input("pagedown"), Some((Key::PageDown, Modifier::None)));
    }

    #[test]
    fn ctrlと文字は修飾なしの文字で伝える() {
        assert_eq!(input("ctrl-d"), Some((Key::Char('d'), Modifier::Control)));
        assert_eq!(input("ctrl-["), Some((Key::Char('['), Modifier::Control)));
    }

    #[test]
    fn アプリのショートカットは渡さない() {
        assert_eq!(input("cmd-c"), None);
        assert_eq!(input("alt-x"), None);
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
    }

    #[test]
    fn セルは1行に収めて描く() {
        assert_eq!(shown("a\nb\tc").as_ref(), "a↵b→c");
        assert_eq!(shown(&"x".repeat(1000)).len(), SHOWN_CHARS);
    }
}
