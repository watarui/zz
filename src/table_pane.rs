//! CSV / TSV の表表示（[`TablePane`]）。タブの画面が本文の場所に出す。
//!
//! 状態は `zz-core` の状態機械（[`table::Table`]）。テキストはエディタコンポーネントが持ったままで（元に戻す履歴もそのまま）、
//! ここは
//! - テキストから索引（[`Sheet`]）を作って、表のコンポーネント（gpui-component の `DataTable`）に描かせ、
//! - キー・マウス・クリップボードの操作を `TableEvent` にして渡し、返った依頼（`TableEffect`）を
//!   エディタコンポーネントとセルの入力欄に当てる。
//!
//! `DataTable` に任せるのは、行と列の配置・見えている範囲だけを描くこと・スクロール・列の幅の変更。
//! カーソルと選択は `DataTable` のものを使わず、セルを描くときに自分で塗る（`DataTable` は 1 つのセルしか選べないため）。
//!
//! 見出しの行（列名が書いてある行。ふつうは 1 行目）は、列の名前（A, B, C …）の下に固定して描き、スクロールさせない。
//! 絞り込みはテキストを変えず、条件に合う行（[`Shown`]）だけを `DataTable` に並べる。
//!
//! 文書の画面は、エディタコンポーネントを表の下に隠したまま描く。元に戻す / やり直すはエディタコンポーネントの
//! アクションでしか呼べず、アクションは描いてあるエディタコンポーネントにしか届かないため。表のカーソルがあるセルの
//! 先頭にテキストのカーソルも置いておくので、テキスト表示に戻すと同じ場所から続けられる。
//!
//! 表（[`TablePane`]。Entity）とタブの画面の約束:
//! - 表は、表の中で済むことを済ませ、タブの画面に頼むことをデータ（[`Outcome`]）にする。頼まれたことは、
//!   持ち主によらない 1 つの解釈器（`owner`）が並んだ順に、タブの画面のメソッド（[`TableOwner`]）で当てる。
//! - 道は 2 本。タブの画面から頼んだこと（起きたこと `TableEvent`・操作 [`TableOp`]）は、戻り値の `Outcome` で
//!   その場で受ける。表の中で始まったこと（セルのマウス・自分の入力欄。`Ui`）は、表が当ててから `cx.emit` で知らせる
//!   （届くのは、いちばん外側の更新が終わったとき）。頼まれたことを `emit` で返したり、表の中で始まったことを
//!   戻り値で返したりはしない。
//! - 表はタブの画面のハンドルを持たない。表を更新するときはハンドルを写してから `update` し、返ったあとで
//!   `Outcome` を当てる（更新中の表を、もう 1 度更新しない）。
//! - フォーカスは表に持たせない（置き場所はタブの画面の側。キーはタブの画面が横取りして表に回し、
//!   アクションはタブの根の要素で受ける）。
//! - 表はタブの画面を名指ししない。タブの画面は [`TableOwner`] を実装し（文書の画面なら `document_view` の
//!   `table`）、表を出す・しまう、表に頼む、表とバーを置くのは、`owner` の関数を呼んで済ませる。
//!
//! モジュールの分担:
//! - このファイル: 表表示の間だけ持つ状態（[`TablePane`]）と、約束の型（[`Outcome`] [`TablePaneEffect`] [`TableOp`]）・
//!   列ごとの並べ替えのアクション・要素の ID などの語彙（表のほかのアクションとキーの文脈の名前は、コマンドの表が
//!   読めるよう `crate::actions` に置く）
//! - `lifecycle`: 表を作る（入力欄・`DataTable`・購読）
//! - `effects`: 状態機械に起きたことを渡し、表の中で済む依頼を済ませて、残りを `Outcome` にする
//! - `input`: キーを受けるかの判断と、マウス・入力欄で起きたこと（`Ui`）を `TableEvent` に直す
//! - `render`: 表を描く（`Render`）。`DataTable` に渡す描くための写しと、その入れ直し・スクロール・検索の一致のセル
//! - `cells`: セルの見た目（色・見出し・行番号・セル）と、`DataTable` の問いへの答え
//! - `column_lines`: 最後の行より下に伸ばす列の縦線（表に重ねる 1 枚の `canvas`）
//! - `metrics`: 行の高さ・列の幅・セルに描く文字列の計算
//! - `filter`: 絞り込みバー
//! - `sort_bar`: 並べ替えバー（複数の列で並べ替える）
//! - `widths`: すべての列の幅を中身に合わせる・開いたときの幅に戻す
//! - `menus`: 右クリックメニューと、操作（`TableOp`）を表に当てる所（並べ替え・行と列の挿入と削除・
//!   見出しの行）
//! - `owner`: 表の持ち主の約束（[`TableOwner`]）と、持ち主によらない受け口（表を出す・しまう、表に頼む入口と
//!   知らせの購読、頼まれたことを当てる解釈器、表のアクションの受け口、表とバーを置く所）

mod cells;
mod column_lines;
mod effects;
mod filter;
mod input;
mod lifecycle;
mod menus;
mod metrics;
mod owner;
mod render;
mod sort_bar;
mod widths;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::table::TableState;
use gpui_kit::{
    App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable as _, Pixels, Point,
    Subscription, Task, WeakEntity, Window,
};
use zz_core::app::document::Access;
use zz_core::app::table::{self, FindRequest, Notice, Settings, TableCommand};
use zz_core::command::CommandId;
use zz_core::sheet::resume::TableEntry;
use zz_core::sheet::shown::Shown;
use zz_core::sheet::sort_query::Sorted;
use zz_core::sheet::summary::{self, CellSummary};
use zz_core::sheet::{CellPos, Delimiter, Rect, Sheet};
use zz_core::transform::edit::TextEdit;
use zz_core::vim::{KeyGuide, ModeKind, TabRequest, Waiting};

use filter::FilterBar;
use input::Drag;
use render::TableDelegate;
use sort_bar::SortBar;

pub(crate) use input::Clip;
pub use menus::sort_items;
pub(crate) use owner::{
    OpenTable, TableOwner, render_filter_bar, render_sort_bar, render_table, sync_table,
    sync_table_settings, table_ex, table_follow_editor, table_key, table_left, table_op,
    table_released, table_text_changed, with_table_actions,
};
// 右クリックメニューを画面のテストで読む（OS のメニューは中を読めないので、macOS では画面のテストがない）
#[cfg(all(test, not(any(target_os = "macos", target_os = "windows"))))]
pub(crate) use menus::{MenuContext, MenuScope, table_menu};

// 列ごとの並べ替え（右クリックメニューの「この列で並べ替え」とパレットに、値の一覧から並べる。
// 表のほかの Action は `crate::actions`）
gpui_kit::actions!(
    zz,
    [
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
    ]
);

/// セルの要素の ID（行を上の 32 ビット、列を下の 32 ビットに詰める。どちらも 2^32 より少ないものとする）
pub(crate) fn cell_id(pos: CellPos) -> ElementId {
    ("table-pane-cell", (pos.row << 32) | pos.column).into()
}

/// 行番号の要素の ID の名前の側（番号の側は行）
pub(crate) const ROW_NUMBER_ID: &str = "table-pane-row";

/// 列の名前の要素の ID の名前の側（番号の側は列）
const COLUMN_LABEL_ID: &str = "table-pane-column";

/// 行番号の要素の ID
pub(crate) fn row_number_id(row: usize) -> ElementId {
    (ROW_NUMBER_ID, row).into()
}

/// 列の名前の要素の ID
pub(crate) fn column_label_id(column: usize) -> ElementId {
    (COLUMN_LABEL_ID, column).into()
}

/// 表を置く場所の要素の ID
pub(crate) const TABLE_ID: &str = "table-pane";

/// テキストから表の索引を作る
fn parse_sheet(text: &str, delimiter: Delimiter) -> Sheet {
    let _span = crate::instrument::span("sheet.parse");
    #[cfg(test)]
    PARSES.with(|parses| parses.set(parses.get() + 1));
    Sheet::parse(text, delimiter)
}

#[cfg(test)]
thread_local! {
    /// このスレッドで索引を作った回数（画面のテストが、作り直さずに済む所で作り直していないかを数える）
    static PARSES: Cell<usize> = const { Cell::new(0) };
}

/// このスレッドで索引を作った回数
#[cfg(test)]
pub(crate) fn sheet_parses() -> usize {
    PARSES.with(Cell::get)
}

/// 固定して描く見出しの行（見出しなしの表と、表にその行がないときは固定しない）
fn header_row_in(sheet: &Sheet, header_row: Option<usize>) -> Option<usize> {
    header_row.filter(|&row| row < sheet.row_count())
}

/// 表が、タブの画面（`DocumentView`）に頼むこと（並んだ順に当てる）。
///
/// 表の中で済むこと（セルの入力欄を開く・クリップボードに置く・並べ替えの書き方を覚える・描くための写しの入れ直し・
/// スクロール）は、返す前に表が自分で済ませている。タブの画面が当てるのは、テキスト・エディタのカーソル・フォーカス・
/// 検索バー・コマンドライン・タブの並び・知らせ・付帯情報・右クリックメニューに触れるものだけ
#[derive(Default)]
struct Outcome(Vec<TablePaneEffect>);

impl EventEmitter<Outcome> for TablePane {}

impl From<TablePaneEffect> for Outcome {
    fn from(effect: TablePaneEffect) -> Self {
        Self(vec![effect])
    }
}

impl Outcome {
    fn push(&mut self, effect: TablePaneEffect) {
        self.0.push(effect);
    }

    /// `other` の頼みを、このあとに続ける
    fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// テキストの置き換えを頼んだか（頼んだら、表の状態はテキストが変わった知らせのあとで落ち着く）
    fn replaces(&self) -> bool {
        self.0
            .iter()
            .any(|effect| matches!(effect, TablePaneEffect::Replace(_)))
    }

    /// 頼むことを、当てる順に
    fn effects(&self) -> &[TablePaneEffect] {
        &self.0
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 表の頼みごと 1 つ
enum TablePaneEffect {
    /// 出ている知らせを消す（表を押した。次の操作を始めたとき）。押したことの頼みより先に置く
    ClearMessage,
    /// テキストを置き換える（`change_text`）。1 回に多くても 1 つ
    Replace(TextEdit),
    Undo,
    Redo,
    /// 検索バーを開く・次 / 前の一致へ
    Find(FindRequest),
    /// Vim のコマンドライン（`:`）を開く
    OpenCommandLine,
    /// タブの並びへの頼み（`gt` `gT`）
    Tabs(TabRequest),
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー）
    RunApp(CommandId),
    Notify(Notice),
    /// 並べ替えバーの鍵の並びで並べ替えた（書き方は表がもう覚えた）
    NotifySorted(Sorted),
    /// 並べ替えを裏で計算し始めた（ステータスバーに計算中と出す）
    SortStarted,
    /// 並べ替えの計算が済んだか、やめた（計算中の知らせがまだ出ていれば消す）
    SortFinished,
    /// 読み取り専用なので開かなかった（並べ替えバー）
    EditBlocked,
    /// 見出しの行を付帯情報に入れる（表の写しはもう変えてある）
    SetHeaderRow(Option<usize>),
    /// 左から固定する列の数を付帯情報に入れる（表の写しはもう変えてある）
    FreezeColumns(usize),
    /// 表の状態が落ち着いた: エディタのカーソルを表のカーソルのセルへ置き、フォーカスが表にあれば置き直す。
    /// テキストの置き換えを頼んだ回には入れない（テキストが変わった知らせのあとの回に入る）
    Settled,
    /// フォーカスを置き直す（セルを押した・バーを閉じた。どこにフォーカスがあっても）
    Refocus,
    /// 右クリックメニュー（[`TablePane::context_menu`]。出す項目の範囲も）をここに出す。フォーカスを置き直したあとに
    /// 置く（項目の Action は、フォーカスのあるタブに届く）
    ContextMenu(Point<Pixels>, menus::MenuScope),
}

/// メニュー・コマンドパレット・ショートカットからの操作（Action 1 つに 1 つ）
#[derive(Debug, Clone, Copy)]
pub(crate) enum TableOp {
    OpenFilter,
    ClearFilter,
    FilterByCellValue,
    OpenSort,
    CloseSort,
    UseThisRowAsHeader,
    NoHeaderRow,
    FreezeColumns,
    UnfreezeColumns,
    FitColumnWidths,
    ResetColumnWidths,
    /// 行・列の挿入と削除、並べ替え
    Do(TableCommand),
    /// コピー・カット・貼り付け・すべて選ぶ
    Clip(Clip),
}

/// 表の索引と、それを作ったテキスト（タブの版の写しを共有する）
struct TableData {
    text: Arc<str>,
    sheet: Sheet,
}

impl TableData {
    fn new(text: Arc<str>, delimiter: Delimiter) -> Self {
        let sheet = parse_sheet(&text, delimiter);
        Self { text, sheet }
    }
}

/// 選んでいるセル: 表・選択の矩形・画面に並べている行（絞り込みで隠れた行は数えない。コピーと同じ）。
///
/// 同じ表（同じ索引）・同じ矩形・同じ行の並びなら等しい。要約を描くたびに数え直さないための鍵にする
#[derive(Clone)]
pub(crate) struct SelectedCells {
    data: Arc<TableData>,
    rect: Rect,
    displayed: Shown,
}

impl PartialEq for SelectedCells {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            && self.rect == other.rect
            && self.displayed == other.displayed
    }
}

impl SelectedCells {
    /// セルの値を読んで、個数・合計を数える
    pub(crate) fn summarize(&self) -> CellSummary {
        let TableData { text, sheet } = &*self.data;
        let columns = self.rect.columns();
        let rows = self.displayed.within(self.rect.rows());
        summary::summarize(rows.into_iter().flat_map(|row| {
            columns
                .clone()
                .map(move |column| sheet.value(text, CellPos::new(row, column)))
        }))
    }
}

/// 表表示の間だけ持つもの
pub(crate) struct TablePane {
    /// 自分を指す弱い参照（裏で済ませた計算の結果を当てに戻る）
    this: WeakEntity<Self>,
    table: table::Table,
    data: Arc<TableData>,
    data_table: Entity<TableState<TableDelegate>>,
    /// セルの入力欄
    cell_editor: Entity<TextareaState>,
    drag: Option<Drag>,
    /// 見出しにする行（付帯情報の写し。変わったら見せる行を決め直す）。`None` は見出しなし
    header_row: Option<usize>,
    /// 左から固定する列の数（付帯情報の写し。0 は固定しない。表の列より多ければ、表の列までを固定して描く）
    frozen_columns: usize,
    /// 付帯情報の読み取り専用か（写し。テキストを変えるかを状態機械が前もって決める。最後の門は `change_text`）
    access: Access,
    /// 絞り込みの条件と入力欄
    filter: FilterBar,
    /// 並べ替えの入力欄
    sort: SortBar,
    /// 裏で並べ替えを計算している仕事（落とすとやめる）
    sorting: Option<Task<()>>,
    /// 見せる行: 絞り込みの条件に合う行と、固定した見出しの行（絞り込んでいなければすべて）
    shown: Shown,
    /// 絞り込みの条件に合った見出しの行（データの行と同じ地の色で塗る。絞り込んでいない・合わなければ `None`）
    matched_header: Option<usize>,
    /// 表にしたときのテキストのカーソル（同じセルのままテキストに戻ったら、その位置へ戻す）
    entry: TableEntry,
    /// 表を置いた場所（ウインドウの座標。描くたびに入れる）。上端で、固定した見出しの行の、最後の列より右の
    /// 右クリックを見分ける（その行の要素は `DataTable` のもので、右クリックを受けない）。幅で、列を固定できるかを
    /// 決める
    area: Rc<Cell<gpui_kit::Bounds<Pixels>>>,
    /// 表の中で右ボタンを押した所。セル・行番号・列の名前が受けたら消し、受けなければセルのない所のメニューを出す
    right_press: Option<Point<Pixels>>,
    /// 縦線の `canvas` が置かれた場所（テストが、表の場所に重なっていることを確かめる）
    #[cfg(test)]
    lines_area: Cell<gpui_kit::Bounds<Pixels>>,
    _subscriptions: [Subscription; 4],
}

impl TablePane {
    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        let mut placeholders = self.filter.placeholders(cx);
        placeholders.extend(self.sort.placeholders(cx));
        placeholders
    }

    /// ステータスバーに出すモード
    pub(crate) fn mode(&self) -> ModeKind {
        self.table.mode()
    }

    /// ステータスバーに出す入力途中のキー
    pub(crate) fn pending_keys(&self) -> String {
        self.table.pending_keys()
    }

    /// 続きのキーを待っているなら、その待ち（キーガイドを出す相手）
    pub(crate) fn waiting(&self) -> Option<Waiting> {
        self.table.waiting()
    }

    /// 今の待ちで出すキーガイド（表で受け付けるキーだけ）
    pub(crate) fn key_guide(&self) -> Option<KeyGuide> {
        self.table.key_guide()
    }

    /// 基本のキーの一覧（表で効くキー。セルを書いている途中は `None`）
    pub(crate) fn key_guide_overview(&self) -> Option<KeyGuide> {
        self.table.key_guide_overview()
    }

    /// 行 `row` のセルが、上に動かずに残る見出し（列の英字の段と、その下に固定した行）に隠れない上の境
    /// （ウインドウの座標）。本体の行は見出しの下、固定した行は英字の段の下から見える。場面がセルを押す前に確かめる
    #[cfg(feature = "scene-player")]
    pub(crate) fn uncovered_top(&self, row: usize, cx: &App) -> Pixels {
        let height = metrics::row_height(cx.theme().mono_font_size);
        let top = self.area.get().top();
        match self.header_row() {
            Some(header_row) if header_row != row => top + height * 2.,
            _ => top + height,
        }
    }

    /// カーソルの行の、上端と下端（ウインドウの座標。表が最後に配置した場所とスクロールから求める）。
    /// キーガイドの帯がカーソルの行にかかるかを見る。見せる行にないときは `None`
    pub(crate) fn cursor_row_span(&self, cx: &App) -> Option<(Pixels, Pixels)> {
        let height = metrics::row_height(cx.theme().mono_font_size);
        let top = self.area.get().top();
        let row = self.table.cursor().row;
        let header_row = self.header_row();
        // 見出しは、列の名前の段と、その下に固定した行
        if header_row == Some(row) {
            return Some((top + height, top + height * 2.));
        }
        let index = self.displayed().index_without(row, header_row)?;
        let header = if header_row.is_some() {
            height * 2.
        } else {
            height
        };
        let scroll = self
            .data_table
            .read(cx)
            .vertical_scroll_handle
            .0
            .borrow()
            .base_handle
            .offset()
            .y;
        #[expect(clippy::cast_precision_loss, reason = "行の数は f64 で正確に表せる")]
        let index = index as f64;
        let row_top = top + header + Pixels::from(height.to_f64() * index + scroll.to_f64());
        Some((row_top, row_top + height))
    }

    /// ステータスバーに出す位置。表計算ソフトと同じセルの名前（`B11`。列は表の上に出す名前、行は左の行番号）
    pub(crate) fn position(&self) -> String {
        self.table.cursor().to_a1()
    }

    /// 選んでいるセル（選んでいなければ `None`）。ステータスバーの要約が数える
    pub(crate) fn selected_cells(&self) -> Option<SelectedCells> {
        let rect = self.table.selection(&self.data.sheet)?.rect;
        Some(SelectedCells {
            data: self.data.clone(),
            rect,
            displayed: self.displayed(),
        })
    }

    /// 入力欄でセルを書いているか
    pub(crate) fn is_editing(&self) -> bool {
        self.table.is_editing()
    }

    /// セルの入力欄のフォーカス
    pub(crate) fn cell_editor_focus(&self, cx: &App) -> FocusHandle {
        self.cell_editor.read(cx).focus_handle(cx)
    }

    /// 表（`DataTable`）にフォーカスがあるか（セル・絞り込み・並べ替えの入力欄でなく）
    pub(crate) fn data_table_focused(&self, window: &Window, cx: &App) -> bool {
        self.data_table.read(cx).focus_handle(cx).is_focused(window)
    }

    fn header_row(&self) -> Option<usize> {
        header_row_in(&self.data.sheet, self.header_row)
    }

    /// 固定して描く列の数（表の列までにしたもの）
    fn frozen_columns(&self) -> usize {
        self.frozen_columns.min(self.data.sheet.column_count())
    }

    /// 条件に合った行の数と、すべての行の数（どちらも見出しの行を含む。見出しの行は、合ったときだけ前の数に入る）
    pub(crate) fn counts(&self) -> (usize, usize) {
        let header_row = self.header_row();
        let matched =
            self.shown.len_without(header_row) + usize::from(self.matched_header.is_some());
        (matched, self.data.sheet.row_count())
    }

    /// 区切り文字（表で見せる言語が変わったかを、タブの画面が比べる）
    fn delimiter(&self) -> Delimiter {
        self.data.sheet.delimiter()
    }

    /// 設定（キーの流儀・`jk` の設定）が変わった
    fn set_settings(&mut self, settings: Settings) {
        self.table.set_settings(settings);
    }

    /// 表をしまうときに、テキストのカーソルを置く所: 表のカーソルがあったセルから続ける（[`TableEntry::resume`]）。
    /// 書きかけのセルの確定で変わったかもしれないので、`text`（今の版の全文）で位置を決める（表が索引を作った写しの
    /// ままなら、変わっていないので、その索引を使う。大きい表で作り直さない）
    fn resume_offset(&self, text: &Arc<str>) -> usize {
        let reindexed;
        let sheet = if Arc::ptr_eq(text, &self.data.text) {
            &self.data.sheet
        } else {
            reindexed = parse_sheet(text, self.data.sheet.delimiter());
            &reindexed
        };
        self.entry.resume(sheet, text, self.table.cursor())
    }

    /// 付帯情報の写しを入れ直す（付帯情報に起きたことを当てるたびに来る。同じなら何もしない）。
    /// 見出しの行が変わっていたら見せる行を決め直し、見出しの行か固定する列が変わっていたら描くための写しも入れ直す
    fn set_document(
        &mut self,
        access: Access,
        header_row: Option<usize>,
        frozen_columns: usize,
        cx: &mut App,
    ) {
        self.access = access;
        let refrozen = self.frozen_columns != frozen_columns;
        self.frozen_columns = frozen_columns;
        if self.header_row != header_row {
            self.header_row = header_row;
            self.refresh_shown();
            self.sync_view(cx);
        } else if refrozen {
            self.sync_view(cx);
        }
    }

    /// 見せる行をその場で決め直す（テキスト・見出しの行が変わったとき、条件をなくしたとき）。裏で調べている
    /// 絞り込みの結果は捨てる
    fn refresh_shown(&mut self) {
        (self.shown, self.matched_header) = self.filter.shown(&self.data, self.header_row());
    }

    /// 画面に並べる行（見せる行と、カーソルのある行）
    fn displayed(&self) -> Shown {
        self.table.displayed(&self.shown)
    }

    /// 表の中で始まったこと（マウス・自分の入力欄）の頼みを、タブの画面に知らせる（頼みがなければ知らせない）。
    /// 表は描き直す
    fn report(outcome: Outcome, cx: &mut Context<Self>) {
        cx.notify();
        if !outcome.is_empty() {
            cx.emit(outcome);
        }
    }
}

/// テストから表の今の様子を読む窓口
#[cfg(test)]
impl TablePane {
    /// 表のカーソル（行・列）
    pub(crate) fn cursor_cell(&self) -> (usize, usize) {
        let cursor = self.table.cursor();
        (cursor.row, cursor.column)
    }

    /// 選んでいる範囲（上・左・下・右）
    pub(crate) fn selected_rect(&self) -> Option<(usize, usize, usize, usize)> {
        let rect = self.table.selection(&self.data.sheet)?.rect;
        Some((rect.top(), rect.left(), rect.bottom(), rect.right()))
    }

    /// 書いている途中のセルの、入力欄の中身
    pub(crate) fn draft(&self, cx: &App) -> Option<String> {
        self.table
            .is_editing()
            .then(|| self.cell_editor.read(cx).value().to_string())
    }

    /// 左に固定して描いている列の数（描くための写し）
    pub(crate) fn drawn_frozen_columns(&self, cx: &App) -> usize {
        self.data_table.read(cx).delegate().frozen
    }

    /// 固定して描いている見出しの行（描くための写しの行）
    pub(crate) fn drawn_header_row(&self, cx: &App) -> Option<usize> {
        self.data_table.read(cx).delegate().header_row
    }

    /// 最後の行より下に引く列の縦線と、線を描く `canvas` が置かれた場所（描いたあとに読む）
    pub(crate) fn drawn_column_lines(
        &self,
        window: &Window,
        cx: &App,
    ) -> (Vec<gpui_kit::Bounds<Pixels>>, gpui_kit::Bounds<Pixels>) {
        let area = self.lines_area.get();
        (self.lines_below_rows(area, window, cx), area)
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    pub(crate) fn body_rows(&self, cx: &App) -> Vec<usize> {
        self.data_table.read(cx).delegate().body_rows()
    }

    /// 表が最後に配置した、本体の見えている行（固定した行を除いて数えた番号）と、横にスクロールする所の見えている
    /// 列（セルの列。左に固定した列は含めない）
    pub(crate) fn visible(&self, cx: &App) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let data_table = self.data_table.read(cx);
        let visible = data_table.visible_range();
        let frozen = data_table.delegate().frozen;
        (
            visible.rows().clone(),
            render::scrolled_columns(visible.cols(), frozen),
        )
    }

    /// 列の名前の段に出している文字（列の順）
    pub(crate) fn column_labels(&self, cx: &App) -> Vec<String> {
        let delegate = self.data_table.read(cx).delegate();
        (0..self.data.sheet.column_count())
            .map(|column| delegate.column_label_text(column))
            .collect()
    }

    /// 検索の一致で塗るセル（行・列と、選んでいる一致か）。行と列の順
    pub(crate) fn found_cells(&self, cx: &App) -> Vec<(usize, usize, zz_core::sheet::found::Hit)> {
        let mut cells: Vec<_> = self
            .data_table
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
    pub(crate) fn found_color(&self, pos: CellPos, cx: &App) -> Option<gpui_kit::Hsla> {
        let colors = render::Colors::new(cx);
        self.data_table
            .read(cx)
            .delegate()
            .found_color(pos, &colors)
    }

    /// 見出しの行のセルの地の色（見出しの地のままなら `None`）
    pub(crate) fn header_background(&self, pos: CellPos, cx: &App) -> Option<gpui_kit::Hsla> {
        let colors = render::Colors::new(cx);
        self.data_table
            .read(cx)
            .delegate()
            .header_background(pos, &colors)
    }

    /// 絞り込みの条件（入力欄の文字列）
    pub(crate) fn filter_query(&self) -> String {
        self.filter.query().to_string()
    }

    /// 絞り込みの入力欄にフォーカスがあるか
    pub(crate) fn filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.filter.is_focused(window, cx)
    }

    /// 絞り込みのバーに出している誤り（英語の文）
    pub(crate) fn filter_error(&self) -> Option<String> {
        self.filter
            .error(&self.data)
            .map(|error| error.message().to_string())
    }

    /// 絞り込みの条件に合う行を裏で調べているか
    pub(crate) fn filter_evaluating(&self) -> bool {
        self.filter.is_evaluating()
    }

    /// 並べ替えバーを開いているか
    pub(crate) fn sort_open(&self) -> bool {
        self.sort.is_open()
    }

    /// 並べ替えの入力欄の中身
    pub(crate) fn sort_query(&self, cx: &App) -> String {
        self.sort.query(cx)
    }

    /// 並べ替えの入力欄にフォーカスがあるか
    pub(crate) fn sort_focused(&self, window: &Window, cx: &App) -> bool {
        self.sort.is_focused(window, cx)
    }

    /// 並べ替えバーに出している、読めない語の誤り（英語の文。バーを閉じていれば `None`）
    pub(crate) fn sort_error(&self) -> Option<String> {
        if !self.sort.is_open() {
            return None;
        }
        self.resolved_sort()
            .error()
            .map(|error| error.message().to_string())
    }

    /// 見出しに出している並べ替えの印（列と印。列の順）
    pub(crate) fn sort_marks(&self, cx: &App) -> Vec<(usize, String)> {
        let delegate = self.data_table.read(cx).delegate();
        (0..self.data.sheet.column_count())
            .filter_map(|column| Some((column, delegate.sort_mark(column)?)))
            .collect()
    }
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn cell_ids_stay_apart_past_65536_columns() {
        assert_ne!(
            cell_id(CellPos::new(0, 1 << 16)),
            cell_id(CellPos::new(1, 0))
        );
        assert_ne!(cell_id(CellPos::new(2, 3)), cell_id(CellPos::new(3, 2)));
    }
}
