//! CSV / TSV の表表示。
//!
//! 状態は `zz-core` の状態機械（[`Grid`]）。テキストはエディタコンポーネントが持ったままで（元に戻す履歴もそのまま）、
//! ここは
//! - テキストから索引（[`Sheet`]）を作って、表のコンポーネント（gpui-component の `DataTable`）に描かせ、
//! - キー・マウス・クリップボードの操作を `GridEvent` にして渡し、返った依頼（`Command`）を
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
//!
//! モジュールの分担:
//! - このファイル: 表表示の間だけ持つ状態（[`GridPane`]）と、アクション・要素の ID などの語彙
//! - `lifecycle`: 表表示に入る・出る（付帯情報と設定に合わせる）
//! - `commands`: 状態機械に起きたことを渡し、返った依頼を当てる（effects as data の解釈器）
//! - `input`: キー・マウス・クリップボードを `GridEvent` に直す
//! - `render`: `DataTable` に描かせる（描くための写しと、その入れ直し・スクロール・表を置く場所）
//! - `cells`: セルの見た目（色・見出し・行番号・セル）と、`DataTable` の問いへの答え
//! - `metrics`: 行の高さ・列の幅・セルに描く文字列の計算
//! - `filter`: 絞り込みバー
//! - `sort_bar`: 並べ替えバー（複数の列で並べ替える）
//! - `widths`: すべての列の幅を中身に合わせる・開いたときの幅に戻す
//! - `menus`: 右クリックメニュー・並べ替え・行と列の挿入と削除・Markdown の表としてのコピー・見出しの行のアクション

mod cells;
mod commands;
mod filter;
mod input;
mod lifecycle;
mod menus;
mod metrics;
mod render;
mod sort_bar;
mod widths;

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::TextareaState;
use gpui_kit::component::table::TableState;
use gpui_kit::{App, ElementId, Entity, FocusHandle, Focusable as _, Subscription, Window};
use zz_core::app::document::Access;
use zz_core::app::grid::{FindRequest, Grid, Notice};
use zz_core::sheet::resume::Entry;
use zz_core::sheet::shown::Shown;
use zz_core::sheet::sort::Sorted;
use zz_core::sheet::summary::{self, CellSummary};
use zz_core::sheet::{CellPos, Delimiter, Rect, Sheet};
use zz_core::transform::edit::Replacement;
use zz_core::vim::{KeyHints, ModeKind, TabRequest, Waiting};

use super::DocumentView;
use filter::FilterBar;
use input::Drag;
use render::GridDelegate;
use sort_bar::SortBar;

pub use filter::FILTER_CONTEXT;
pub(super) use input::Clip;
pub use menus::sort_items;
pub(super) use menus::sort_label;
pub use sort_bar::SORT_CONTEXT;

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
        /// 並べ替えの入力欄を開く（複数の列で並べ替える）
        ShowSort,
        /// 何も変えずに、並べ替えの入力欄を閉じる
        HideSort,
        /// 選んでいる範囲（1 セルだけなら表のすべて）を、Markdown の表としてコピーする
        CopyAsMarkdown,
        /// カーソルのある行を見出しの行にする（列の番号の下に固定し、並べ替えで動かさない）
        UseRowAsHeader,
        /// 見出しの行を持たない表として扱う（どの行も本文として並べ替え・絞り込む）
        NoHeaderRow,
        /// すべての列の幅を、中身が見える幅にする
        FitColumnWidths,
        /// すべての列の幅を、表を開いたときの幅に戻す
        ResetColumnWidths,
    ]
);

/// 表表示のキーの文脈（コピー・ペーストなどのショートカットを割り当てる）
pub const CONTEXT: &str = "CsvTable";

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

/// テキストから表の索引を作る
fn parse_sheet(text: &str, delimiter: Delimiter) -> Sheet {
    let _span = crate::telemetry::span("sheet.parse");
    Sheet::parse(text, delimiter)
}

/// 固定して描く見出しの行（見出しなしの表と、表にその行がないときは固定しない）
fn pinned_row(sheet: &Sheet, header_line: Option<usize>) -> Option<usize> {
    header_line.filter(|&line| line < sheet.row_count())
}

/// 表が、タブの画面（`DocumentView`）に頼むこと（並んだ順に当てる）。
///
/// 表の中で済むこと（セルの入力欄を開く・クリップボードに置く・並べ替えの書き方を覚える・描くための写しの入れ直し・
/// スクロール）は、返す前に表が自分で済ませている。タブの画面が当てるのは、テキスト・エディタのカーソル・フォーカス・
/// 検索バー・コマンドライン・タブの並び・知らせ・付帯情報に触れるものだけ
#[derive(Default)]
pub(super) struct Outcome(Vec<Effect>);

impl Outcome {
    fn push(&mut self, effect: Effect) {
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
            .any(|effect| matches!(effect, Effect::Replace(_)))
    }

    /// 頼むことを、当てる順に
    pub(super) fn effects(&self) -> &[Effect] {
        &self.0
    }
}

/// 表の頼みごと 1 つ
pub(super) enum Effect {
    /// テキストを置き換える（`change_text`）。1 回に多くても 1 つ
    Replace(Replacement),
    Undo,
    Redo,
    /// 検索バーを開く・次 / 前の一致へ
    Find(FindRequest),
    /// Vim のコマンドライン（`:`）を開く
    OpenCommandLine,
    /// タブの並びへの頼み（`gt` `gT`）
    Tabs(TabRequest),
    Notify(Notice),
    /// 並べ替えバーの鍵の並びで並べ替えた（書き方は表がもう覚えた）
    NotifySorted(Sorted),
    /// 見出しの行を付帯情報に入れる（表の写しはもう変えてある）
    SetHeaderLine(Option<usize>),
    /// 表の状態が落ち着いた: エディタのカーソルを表のカーソルのセルへ置き、フォーカスが表にあれば置き直す。
    /// テキストの置き換えを頼んだ回には入れない（テキストが変わった知らせのあとの回に入る）
    Settled,
}

/// 表の索引と、それを作ったテキスト（タブの版の写しを共有する）
pub(super) struct GridData {
    text: Arc<str>,
    sheet: Sheet,
}

impl GridData {
    fn new(text: Arc<str>, delimiter: Delimiter) -> Self {
        let sheet = parse_sheet(&text, delimiter);
        Self { text, sheet }
    }
}

/// 選んでいるセル: 表・選択の矩形・画面に並べている行（絞り込みで隠れた行は数えない。コピーと同じ）。
///
/// 同じ表（同じ索引）・同じ矩形・同じ行の並びなら等しい。要約を描くたびに数え直さないための鍵にする
#[derive(Clone)]
pub(super) struct SelectedCells {
    data: Rc<GridData>,
    rect: Rect,
    shown: Shown,
}

impl PartialEq for SelectedCells {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.data, &other.data) && self.rect == other.rect && self.shown == other.shown
    }
}

impl SelectedCells {
    /// セルの値を読んで、個数・合計を数える
    pub(super) fn summarize(&self) -> CellSummary {
        let GridData { text, sheet } = &*self.data;
        let columns = self.rect.columns();
        let rows = self.shown.within(self.rect.rows());
        summary::summarize(rows.into_iter().flat_map(|row| {
            columns
                .clone()
                .map(move |column| sheet.value(text, CellPos::new(row, column)))
        }))
    }
}

/// 表表示の間だけ持つもの
pub(super) struct GridPane {
    grid: Grid,
    data: Rc<GridData>,
    table: Entity<TableState<GridDelegate>>,
    /// セルの入力欄
    editor: Entity<TextareaState>,
    drag: Option<Drag>,
    /// 見出しにする行（付帯情報の写し。変わったら見せる行を決め直す）。`None` は見出しなし
    header_line: Option<usize>,
    /// 付帯情報の読み取り専用か（写し。テキストを変えるかを状態機械が前もって決める。最後の門は `change_text`）
    access: Access,
    /// 絞り込みの条件と入力欄
    filter: FilterBar,
    /// 並べ替えの入力欄
    sort: SortBar,
    /// 見せる行: 絞り込みの条件に合う行と、固定した見出しの行（絞り込んでいなければすべて）
    shown: Shown,
    /// 表にしたときのテキストのカーソル（同じセルのままテキストに戻ったら、その位置へ戻す）
    entry: Entry,
    _subscriptions: [Subscription; 4],
}

impl GridPane {
    /// 絞り込みと並べ替えの入力欄の案内を入れる（設定を読み直して言語が変わったとき）
    pub(super) fn label_inputs(&self, label: super::Label, window: &mut Window, cx: &mut App) {
        self.filter.label_inputs(label, window, cx);
        self.sort.label_inputs(label, window, cx);
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(super) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        let mut placeholders = self.filter.placeholders(cx);
        placeholders.extend(self.sort.placeholders(cx));
        placeholders
    }

    /// ステータスバーに出すモード
    pub(super) fn mode(&self) -> ModeKind {
        self.grid.mode()
    }

    /// ステータスバーに出す入力途中のキー
    pub(super) fn pending_keys(&self) -> String {
        self.grid.pending_keys()
    }

    /// 続きのキーを待っているなら、その待ち（キーの案内を出す相手）
    pub(super) fn waiting(&self) -> Option<Waiting> {
        self.grid.waiting()
    }

    /// 今の待ちで出すキーの案内（表で受け付けるキーだけ）
    pub(super) fn key_hints(&self) -> Option<KeyHints> {
        self.grid.key_hints()
    }

    /// ステータスバーに出す位置（1 始まり）
    pub(super) fn position(&self) -> String {
        let cursor = self.grid.cursor();
        crate::i18n::tf!("Row {}, Col {}", cursor.row + 1, cursor.column + 1)
    }

    /// 選んでいるセル（選んでいなければ `None`）。ステータスバーの要約が数える
    pub(super) fn selected_cells(&self) -> Option<SelectedCells> {
        let rect = self.grid.selection(&self.data.sheet)?.rect;
        Some(SelectedCells {
            data: self.data.clone(),
            rect,
            shown: self.displayed(),
        })
    }

    /// 入力欄でセルを書いているか
    pub(super) fn is_editing(&self) -> bool {
        self.grid.is_editing()
    }

    /// セルの入力欄のフォーカス
    pub(super) fn cell_editor_focus(&self, cx: &App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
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

    /// 付帯情報の写しを入れ直す（付帯情報に起きたことを当てるたびに来る。同じなら何もしない）。
    /// 見出しの行が変わっていたら、見せる行を決め直して描くための写しも入れ直す
    pub(super) fn set_document(
        &mut self,
        access: Access,
        header_line: Option<usize>,
        cx: &mut App,
    ) {
        self.access = access;
        if self.header_line != header_line {
            self.header_line = header_line;
            self.refresh_shown();
            self.sync_view(cx);
        }
    }

    /// 見せる行を決め直す（テキスト・条件・見出しの行が変わったとき）
    fn refresh_shown(&mut self) {
        self.shown = self.filter.shown(&self.data, self.pinned());
    }

    /// 画面に並べる行（見せる行と、カーソルのある行）
    fn displayed(&self) -> Shown {
        self.grid.displayed(&self.shown)
    }
}

impl DocumentView {
    /// 表表示にしているか
    pub(super) fn shows_table(&self) -> bool {
        matches!(self.body, super::Body::Table(_))
    }
}

/// テストから状態を見るための窓口（画面を出さないテストは macOS でだけ動かしている）
#[cfg(test)]
impl DocumentView {
    /// 表のカーソル（行・列）
    pub(super) fn grid_cursor(&self) -> Option<(usize, usize)> {
        let cursor = self.body.table()?.grid.cursor();
        Some((cursor.row, cursor.column))
    }

    /// 選んでいる範囲（上・左・下・右）
    pub(super) fn grid_selection(&self) -> Option<(usize, usize, usize, usize)> {
        let pane = self.body.table()?;
        let rect = pane.grid.selection(&pane.data.sheet)?.rect;
        Some((rect.top(), rect.left(), rect.bottom(), rect.right()))
    }

    /// スクロールする本体に並べている行（固定した行と、絞り込みで隠した行を除く）
    pub(super) fn grid_body_rows(&self, cx: &App) -> Vec<usize> {
        self.body
            .table()
            .map_or_else(Vec::new, |pane| pane.table.read(cx).delegate().body_rows())
    }

    /// 絞り込みの条件（入力欄の文字列）
    pub(super) fn grid_filter(&self) -> Option<String> {
        self.body
            .table()
            .map(|pane| pane.filter.query().to_string())
    }

    /// 絞り込みの入力欄にフォーカスがあるか
    pub(super) fn grid_filter_focused(&self, window: &gpui_kit::Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.filter.is_focused(window, cx))
    }

    /// 表の `DataTable` にフォーカスがあるか
    pub(super) fn grid_table_focused(&self, window: &gpui_kit::Window, cx: &App) -> bool {
        self.body
            .table()
            .is_some_and(|pane| pane.table.read(cx).focus_handle(cx).is_focused(window))
    }

    /// 固定して描いている見出しの行（描くための写しの行。表表示でなければ `None`）
    pub(super) fn grid_pinned(&self, cx: &App) -> Option<usize> {
        self.body
            .table()
            .and_then(|pane| pane.table.read(cx).delegate().pinned)
    }

    /// 書いている途中のセルの、入力欄の中身
    pub(super) fn grid_draft(&self, cx: &App) -> Option<String> {
        let pane = self.body.table()?;
        pane.grid
            .is_editing()
            .then(|| pane.editor.read(cx).value().to_string())
    }
}
