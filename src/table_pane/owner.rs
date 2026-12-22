//! 表の持ち主（表を本文の場所に出すタブの画面）の約束（[`TableOwner`]）と、持ち主によらない受け口。
//!
//! 持ち主は、答えること（今の全文・テキストのカーソル・設定・付帯情報・フォーカス）と、すること（テキストの置き換え・
//! 元に戻す・テキストのカーソルを置く・Vim・コマンドライン・タブの並び・知らせ・付帯情報・フォーカス）を 1 つずつ
//! 持つ。検索バーは、持ち主の検索バー（[`FindBarOwner`]）を使う。それらの順序と組み合わせは、ここの関数
//! （`T: TableOwner` を受ける）が決める:
//!
//! - 表を出す・しまう（[`sync_table`]。付帯情報と設定に合わせる）
//! - 持ち主から表に頼む入口: 起きたこと（[`table_text_changed`]・[`table_follow_editor`]・[`table_ex`]・
//!   [`table_left`]・[`table_key`]・[`table_released`]）と、操作（[`table_op`]。Action の受け口
//!   [`with_table_actions`]・クリップボード・バーの閉じるボタン）。頼んだ結果（[`Outcome`]）は戻り値でその場で受ける
//! - 表の中で始まったこと（マウス・表の入力欄）の知らせ（`Outcome`）は、表を出すときに作る購読で受ける
//! - どちらの `Outcome` も、並んだ順に当てる 1 つの解釈器（[`apply`]）に通す
//! - 本文の場所に表（の Entity）を置く所（[`render_table`]）と、絞り込み・並べ替えバーを置く所
//!   （[`render_filter_bar`]・[`render_sort_bar`]）

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, Div, Entity, ExternalPaths,
    InteractiveElement as _, IntoElement, ParentElement, Styled, Subscription, Window, canvas, div,
};
use zz_core::app::document::{Document, DocumentEvent};
use zz_core::app::find::FindEvent;
use zz_core::app::status_notice::Severity;
use zz_core::app::table::{FindRequest, Settings, TableCommand, TableEvent, TableEx};
use zz_core::command::CommandId;
use zz_core::config::AppConfig;
use zz_core::i18n::Message;
use zz_core::key::KeyInput;
use zz_core::pattern::Direction;
use zz_core::sheet::Delimiter;
use zz_core::sheet::edit::{Order, Sort, SortBy};
use zz_core::sheet::found::Matches;
use zz_core::sheet::sort_query::Sorted;
use zz_core::transform::edit::TextEdit;
use zz_core::vim::{TabRequest, Toggle, VimOption};

use super::input::{self, Ui};
use super::{
    Outcome, SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst,
    SortNewestFirst, SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA, TableOp,
    TablePane, TablePaneEffect,
};
use crate::actions::{
    ClearFilter, CloseSort, DeleteColumns, DeleteRows, FilterByCellValue, FitColumnWidths,
    FreezeColumns, InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow,
    NoHeaderRow, OpenFilter, OpenSort, ResetColumnWidths, ToggleTable, UnfreezeColumns,
    UseThisRowAsHeader,
};
use crate::find_bar::FindBarOwner;

/// 並べ替えを裏で計算している間、ステータスバーに出す知らせ
const SORTING: &str = "Sorting…";

/// 並べ替えた知らせのひな形（鍵をつないだ文を 1 つの値として差し込む）
const SORTED: &str = "Sorted by {}";

/// 表を本文の場所に出すタブの画面。表が頼むことを 1 つずつ当てる方法と、表に答えることを持ち、当てる順序と
/// 組み合わせは、このモジュールの関数に任せる（検索バーの [`FindBarOwner`] と同じ形）。
///
/// 検索バーを持つタブの画面だけが表を出す（表の `/` `n` は持ち主の検索バーを使い、検索の一致のセルを塗る）ので、
/// [`FindBarOwner`] を前提にする
pub(crate) trait TableOwner: FindBarOwner {
    // 表の置き場

    /// 出している表（表で見せていなければ `None`）
    fn table(&self) -> Option<&Entity<TablePane>>;

    /// 表を入れる（`Some`）・外す（`None`）。前に出していた表を返す
    fn set_table(&mut self, table: Option<OpenTable>) -> Option<OpenTable>;

    // 読む

    /// 今の版の全文（同じ版なら同じ `Arc` を貸す）。表の索引はこれから作る
    fn table_text(&self, cx: &App) -> Arc<str>;

    /// テキストのカーソルの位置
    fn text_cursor(&self, cx: &App) -> usize;

    /// 表の状態機械の設定（キーの流儀・割り当ての表・`<Leader>`・`jk` の設定）
    fn table_settings(&self) -> Settings;

    /// 付帯情報（表で見せるか・読み取り専用か・見出しの行・固定する列）
    fn document(&self) -> &Document;

    /// 設定（表で見せるか）
    fn config(&self) -> &AppConfig;

    /// フォーカスがタブの置き場所にあるか（表の中にあるかは [`TablePane::has_focus`] が答える）
    fn owns_focus(&self, window: &Window, cx: &App) -> bool;

    /// このタブのどこかにフォーカスがあるか（選んでいるタブか）。表を出す・しまうときに、フォーカスを置き直すかを決める
    fn has_focus(&self, window: &Window, cx: &App) -> bool;

    // する

    /// テキストを置き換える（[`TablePaneEffect::Replace`]。元に戻す 1 回分。読み取り専用なら止めて知らせる）
    fn replace_text(&mut self, edit: &TextEdit, window: &mut Window, cx: &mut Context<Self>);

    /// 元に戻す（[`TablePaneEffect::Undo`]。表は戻したあとに続けて編集を頼まないので、戻せたかは返さない）
    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// やり直す（[`TablePaneEffect::Redo`]）
    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// テキストのカーソルを、表のカーソルのセルに置く（置く先は [`TablePane::editor_offset`] に、今のテキストと
    /// カーソルと選択を渡して求める。動かさなくてよければ置かない。置いたら、Vim を使っていれば、Vim の外で選択が
    /// 変わったと Vim に知らせる）。ステータスバーの位置・
    /// 元に戻したときの位置・テキスト表示に戻したときの位置になる
    fn place_text_cursor(&mut self, cx: &mut Context<Self>);

    /// テキストのカーソルを `offset` に置く（表をしまうとき。Vim を使っていれば、Vim の外で選択が変わったと Vim に
    /// 知らせる）
    fn place_text_cursor_at(&mut self, offset: usize, cx: &mut Context<Self>);

    /// テキストの Vim を Normal モードにする（表を出す・しまうとき。書きかけの状態を残さない）
    fn reset_to_normal(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// 検索バーに起きたことを渡す（[`TablePaneEffect::Find`]。[`FindBarOwner::run_find`]）
    fn find(&mut self, event: FindEvent<'_>, window: &mut Window, cx: &mut Context<Self>) {
        let _verdict = self.run_find(event, window, cx);
    }

    /// Vim のコマンドライン（`:`）を開く（[`TablePaneEffect::OpenCommandLine`]。テキストの Vim のものを使う）
    fn open_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// Vim のコマンドラインを、実行せずに閉じる（表がコマンドを受けた）
    fn cancel_command_line(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// タブの並びへの頼み（[`TablePaneEffect::Tabs`]。`gt` `gT`）
    fn tabs(&mut self, request: TabRequest, cx: &mut Context<Self>);

    /// アプリのコマンドを呼ぶ（[`TablePaneEffect::RunApp`]。`<Leader>` のあとのキー）
    fn run_app(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>);

    /// 知らせを出す（描き直しは呼んだ側が頼む）
    fn show_notice(&mut self, message: &Message, severity: Severity);

    /// 出ている知らせを消す
    fn clear_notice(&mut self);

    /// 出ている知らせが `message` なら消す（計算中の知らせ。計算の間にほかの知らせが出たら、そちらは残す）
    fn clear_notice_showing(&mut self, message: &Message);

    /// 編集を止めた（読み取り専用）と知らせる（[`TablePaneEffect::EditBlocked`]）
    fn show_edit_blocked(&mut self);

    /// 付帯情報に起きたこと（見出しの行・固定する列・表で見せるかの切り替え）を渡す
    fn send_document(&mut self, event: DocumentEvent, window: &mut Window, cx: &mut Context<Self>);

    /// フォーカスを置き直す（[`TablePaneEffect::Refocus`]。セルの入力欄・コマンドライン・置き場所のどれか）
    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

/// 出している表と、表の中で始まったことの知らせ（[`Outcome`]）の購読。持ち主が持ち、表をしまうときに捨てる
pub(crate) struct OpenTable {
    pane: Entity<TablePane>,
    _outcomes: Subscription,
}

impl OpenTable {
    /// 表の Entity
    pub(crate) fn pane(&self) -> &Entity<TablePane> {
        &self.pane
    }

    /// 表の Entity だけを取り出す（購読は捨てる）
    fn into_pane(self) -> Entity<TablePane> {
        self.pane
    }
}

/// 設定が変わった（キーの流儀・`jk` の設定）
pub(crate) fn sync_table_settings<T: TableOwner>(this: &T, cx: &mut Context<T>) {
    let settings = this.table_settings();
    if let Some(pane) = this.table() {
        pane.update(cx, |pane, _| pane.set_settings(settings));
        cx.notify();
    }
}

/// 表で見せるかどうかを、付帯情報（言語と表示の切り替え）と設定に合わせる
pub(crate) fn sync_table<T: TableOwner>(this: &mut T, window: &mut Window, cx: &mut Context<T>) {
    let current = this.table().map(|pane| pane.read(cx).delimiter());
    let document = this.document();
    let wanted = document.table(this.config());
    if wanted == current {
        // 出したままなら、付帯情報の写し（読み取り専用か・見出しの行・固定する列）を入れ直す
        let (access, header_row) = (document.access(), document.header_row());
        let frozen_columns = document.frozen_columns();
        if let Some(pane) = this.table() {
            pane.update(cx, |pane, cx| {
                pane.set_document(access, header_row, frozen_columns, cx);
            });
        }
        return;
    }
    if current.is_some() {
        close_table(this, window, cx);
    }
    if let Some(delimiter) = wanted {
        open_table(this, delimiter, window, cx);
    }
    cx.notify();
}

fn open_table<T: TableOwner>(
    this: &mut T,
    delimiter: Delimiter,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let _span = crate::instrument::span("table.open");
    // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
    this.reset_to_normal(window, cx);
    // 置き場所は、表を入れると表のものに替わる
    let focused = this.has_focus(window, cx);
    let (text, offset) = (this.table_text(cx), this.text_cursor(cx));
    let settings = this.table_settings();
    let document = this.document();
    let pane = cx.new(|cx| TablePane::new(text, delimiter, offset, settings, document, window, cx));
    let outcomes = cx.subscribe_in(
        &pane,
        window,
        |this: &mut T, pane, outcome: &Outcome, window, cx| {
            // しまったあとに届いた知らせは捨てる
            if this.table() == Some(pane) {
                apply(this, outcome, window, cx);
                cx.notify();
            }
        },
    );
    this.set_table(Some(OpenTable {
        pane,
        _outcomes: outcomes,
    }));
    table_event(this, TableEvent::Opened { offset }, window, cx);
    if focused {
        this.refocus(window, cx);
    }
}

fn close_table<T: TableOwner>(this: &mut T, window: &mut Window, cx: &mut Context<T>) {
    // 書きかけのセルは確定する
    table_event(this, TableEvent::CellEditorBlurred, window, cx);
    let focused = this.has_focus(window, cx);
    let Some(pane) = this.set_table(None).map(OpenTable::into_pane) else {
        return;
    };
    // 表のカーソルがあったセルから続ける
    let offset = pane.read(cx).resume_offset(&this.table_text(cx));
    this.place_text_cursor_at(offset, cx);
    this.reset_to_normal(window, cx);
    if focused {
        this.refocus(window, cx);
    }
}

/// 表に起きたことを渡し、頼まれたことを当てる。表が受け取らなかったら false
fn table_event<T: TableOwner>(
    this: &mut T,
    event: TableEvent<'_>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> bool {
    let Some(pane) = this.table().cloned() else {
        return false;
    };
    let Some(outcome) = pane.update(cx, |pane, cx| pane.handle(event, window, cx)) else {
        return false;
    };
    apply(this, &outcome, window, cx);
    true
}

/// 表に頼まれたことを、並んだ順に当てる（effects as data の解釈器）
fn apply<T: TableOwner>(this: &mut T, outcome: &Outcome, window: &mut Window, cx: &mut Context<T>) {
    for effect in outcome.effects() {
        match effect {
            TablePaneEffect::ClearMessage => this.clear_notice(),
            TablePaneEffect::Replace(edit) => this.replace_text(edit, window, cx),
            TablePaneEffect::Undo => this.undo(window, cx),
            TablePaneEffect::Redo => this.redo(window, cx),
            TablePaneEffect::Find(request) => {
                let event = match request {
                    FindRequest::Open => FindEvent::Show,
                    FindRequest::Next => FindEvent::Next(Direction::Forward),
                    FindRequest::Previous => FindEvent::Next(Direction::Backward),
                };
                this.find(event, window, cx);
            }
            // コマンドラインはテキストの Vim のものを使う（`:w` `:q` `:%s/…/…/` `:set`）
            TablePaneEffect::OpenCommandLine => this.open_command_line(window, cx),
            // `gt` `gT`: テキストの Vim と同じく、タブの並びに頼む
            TablePaneEffect::Tabs(request) => this.tabs(request.clone(), cx),
            TablePaneEffect::RunApp(command) => this.run_app(*command, window, cx),
            TablePaneEffect::Notify(notice) => {
                this.show_notice(&notice.message(), Severity::of_error(notice.is_error()));
            }
            TablePaneEffect::NotifySorted(sorted) => {
                this.show_notice(&sorted_message(sorted), Severity::Info);
            }
            TablePaneEffect::SortStarted => {
                this.show_notice(&Message::new(SORTING), Severity::Info);
            }
            TablePaneEffect::SortFinished => this.clear_notice_showing(&Message::new(SORTING)),
            TablePaneEffect::EditBlocked => this.show_edit_blocked(),
            TablePaneEffect::SetHeaderRow(row) => {
                this.send_document(DocumentEvent::SetHeaderRow(*row), window, cx);
            }
            TablePaneEffect::FreezeColumns(count) => {
                this.send_document(DocumentEvent::FreezeColumns(*count), window, cx);
            }
            TablePaneEffect::Settled => settled(this, window, cx),
            TablePaneEffect::Refocus => this.refocus(window, cx),
            // 中身は表が作り、出すのはここ（項目の Action は、フォーカスのあるタブに届く）
            TablePaneEffect::ContextMenu(position, scope) => {
                if let Some(pane) = this.table() {
                    let menu = pane.read(cx).context_menu(*scope);
                    menu.show(*position, window, cx);
                }
            }
        }
    }
}

/// 並べ替えた鍵の並びを文にする: `Sorted by B, then D (Newest First)`。
/// 並べ方の言葉はメニューと同じ（[`Sort::label`]）で、自動の昇順は、ふつうの並べ方なので書かない
fn sorted_message(sorted: &Sorted) -> Message {
    let keys: Vec<String> = sorted
        .keys()
        .iter()
        .map(|(name, sort)| {
            if *sort == Sort::from(Order::Ascending) {
                return name.clone();
            }
            format!("{name} ({})", sort.label())
        })
        .collect();
    Message::with(SORTED, vec![keys.join(", then ")])
}

/// 表の状態が落ち着いた: テキストのカーソルとフォーカスを合わせて、描き直す
fn settled<T: TableOwner>(this: &mut T, window: &mut Window, cx: &mut Context<T>) {
    // テキストのカーソルを、表のカーソルがあるセルに置く（もうそのセルにあれば動かさない。Vim のキーなら、
    // Vim が置ける所に丸める）
    this.place_text_cursor(cx);
    // 検索バーなど、ほかの場所にフォーカスがあるときは奪わない
    let on_table = this.owns_focus(window, cx)
        || this
            .table()
            .is_some_and(|pane| pane.read(cx).has_focus(window, cx));
    if on_table {
        this.refocus(window, cx);
    }
    cx.notify();
}

/// テキストが変わった: 索引を作り直して、表に知らせる
pub(crate) fn table_text_changed<T: TableOwner>(
    this: &mut T,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let Some(pane) = this.table().cloned() else {
        return;
    };
    let text = this.table_text(cx);
    let outcome = pane.update(cx, |pane, cx| pane.text_changed(text, window, cx));
    apply(this, &outcome, window, cx);
}

/// 表の外（検索・コマンドライン）でテキストのカーソルが動いた: そのセルへ付いていく
pub(crate) fn table_follow_editor<T: TableOwner>(
    this: &mut T,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let offset = this.text_cursor(cx);
    table_follow_offset(this, offset, window, cx);
}

/// 表の外でテキストの位置 `offset` を指した（`ファイル:行:列` で開いた）: そのセルへ付いていく。Normal モードの Vim は
/// 行の終わり（改行の前）にカーソルを置けないので、丸める前の位置を渡す（行の終わりの空のセルを指せる）
pub(crate) fn table_follow_offset<T: TableOwner>(
    this: &mut T,
    offset: usize,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    if this.table().is_none() {
        return;
    }
    table_event(this, TableEvent::Located { offset }, window, cx);
}

/// `:` で決めた文字列が表のコマンド（`:B11`。[`TableEx::parse`]）なら、表が受けて true。
/// Vim のコマンドラインは実行せずに閉じる（開く前のモードとカーソルに戻ってから、表がセルへ動く）。
/// 表表示でない・表のコマンドでなければ false（テキストの Vim に渡す。`:B11` は今までどおり読めないコマンド）
pub(crate) fn table_ex<T: TableOwner>(
    this: &mut T,
    text: &str,
    window: &mut Window,
    cx: &mut Context<T>,
) -> bool {
    let Some(pane) = this.table().cloned() else {
        return false;
    };
    let Some(ex) = TableEx::parse(text) else {
        return false;
    };
    this.cancel_command_line(window, cx);
    let handled = table_event(this, TableEvent::Ex(ex), window, cx);
    // 打った文字は利用者の文字なので trace の行にだけ書く（debug には着いた先のセルだけ）
    let cursor = pane.read(cx).position();
    log::debug!("table.ex_read cursor={cursor}");
    log::trace!(
        "table.ex_read text={} command={} cursor={cursor}",
        crate::logger::value(text.trim()),
        crate::logger::value(format_args!("{:?}", ex.command()))
    );
    handled
}

/// ほかのタブを選んで、このタブを離れた: 表に知らせる（Vim のキーで選んでいたら、表の `gt` と同じく選択をやめる。
/// カーソルは動かした先のセルのまま）。表表示でなければ false
pub(crate) fn table_left<T: TableOwner>(
    this: &mut T,
    window: &mut Window,
    cx: &mut Context<T>,
) -> bool {
    table_event(this, TableEvent::TabLeft, window, cx)
}

/// 表表示のときのキー（持ち主が Core のキーに直したもの）。処理した（コンポーネントに渡さない）なら true
pub(crate) fn table_key<T: TableOwner>(
    this: &mut T,
    key: KeyInput,
    window: &mut Window,
    cx: &mut Context<T>,
) -> bool {
    let Some(pane) = this.table() else {
        return false;
    };
    let on_holder = this.owns_focus(window, cx);
    if !pane.read(cx).takes_keys(on_holder, window, cx) {
        return false;
    }
    let Some(input) = input::table_key(key) else {
        return false;
    };
    this.clear_notice();
    table_event(this, TableEvent::Key(input), window, cx)
}

/// メニュー・コマンドパレット・ショートカットからの操作を表に当てる。表表示でなければ false
/// （クリップボードの操作はエディタに回してもらう）
pub(crate) fn table_op<T: TableOwner>(
    this: &mut T,
    op: TableOp,
    window: &mut Window,
    cx: &mut Context<T>,
) -> bool {
    let Some(pane) = this.table().cloned() else {
        return false;
    };
    let outcome = pane.update(cx, |pane, cx| pane.run(op, window, cx));
    apply(this, &outcome, window, cx);
    cx.notify();
    true
}

/// マウスのボタンを離した（どこで離しても来る。描き直しは頼まない）
pub(crate) fn table_released<T: TableOwner>(
    this: &mut T,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let Some(pane) = this.table().cloned() else {
        return;
    };
    let outcome = pane.update(cx, |pane, cx| pane.ui(Ui::Released, window, cx));
    apply(this, &outcome, window, cx);
}

/// 表のアクションを受ける（画面のいちばん外側の要素に付ける）。表表示でなければ、表でしか使えないと知らせる
/// （閉じる操作だけは、何もしない）
pub(crate) fn with_table_actions<T: TableOwner>(element: Div, cx: &mut Context<T>) -> Div {
    use {Order::Ascending as Up, Order::Descending as Down};
    fn on<A: Action, T: TableOwner>(element: Div, op: TableOp, cx: &mut Context<T>) -> Div {
        element.on_action(cx.listener(move |this, _: &A, window, cx| {
            if !table_op(this, op, window, cx) {
                notify_table_only(this, cx);
            }
        }))
    }
    let sort = |by, order| TableOp::Do(TableCommand::Sort(Sort::new(by, order)));
    let element = element
        .on_action(cx.listener(|this, _: &ToggleTable, window, cx| {
            toggle_table(this, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ClearFilter, window, cx| {
            table_op(this, TableOp::ClearFilter, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseSort, window, cx| {
            table_op(this, TableOp::CloseSort, window, cx);
        }));
    let element = on::<OpenFilter, T>(element, TableOp::OpenFilter, cx);
    let element = on::<FilterByCellValue, T>(element, TableOp::FilterByCellValue, cx);
    let element = on::<OpenSort, T>(element, TableOp::OpenSort, cx);
    let element = on::<UseThisRowAsHeader, T>(element, TableOp::UseThisRowAsHeader, cx);
    let element = on::<NoHeaderRow, T>(element, TableOp::NoHeaderRow, cx);
    let element = on::<FreezeColumns, T>(element, TableOp::FreezeColumns, cx);
    let element = on::<UnfreezeColumns, T>(element, TableOp::UnfreezeColumns, cx);
    let element = on::<FitColumnWidths, T>(element, TableOp::FitColumnWidths, cx);
    let element = on::<ResetColumnWidths, T>(element, TableOp::ResetColumnWidths, cx);
    let element = on::<InsertRowAbove, T>(element, TableOp::Do(TableCommand::InsertRowAbove), cx);
    let element = on::<InsertRowBelow, T>(element, TableOp::Do(TableCommand::InsertRowBelow), cx);
    let element = on::<DeleteRows, T>(element, TableOp::Do(TableCommand::DeleteRows), cx);
    let element =
        on::<InsertColumnLeft, T>(element, TableOp::Do(TableCommand::InsertColumnLeft), cx);
    let element =
        on::<InsertColumnRight, T>(element, TableOp::Do(TableCommand::InsertColumnRight), cx);
    let element = on::<DeleteColumns, T>(element, TableOp::Do(TableCommand::DeleteColumns), cx);
    let element = on::<SortAscending, T>(element, sort(SortBy::Auto, Up), cx);
    let element = on::<SortDescending, T>(element, sort(SortBy::Auto, Down), cx);
    let element = on::<SortAToZ, T>(element, sort(SortBy::Text, Up), cx);
    let element = on::<SortZToA, T>(element, sort(SortBy::Text, Down), cx);
    let element = on::<SortSmallestFirst, T>(element, sort(SortBy::Number, Up), cx);
    let element = on::<SortLargestFirst, T>(element, sort(SortBy::Number, Down), cx);
    let element = on::<SortOldestFirst, T>(element, sort(SortBy::Date, Up), cx);
    let element = on::<SortNewestFirst, T>(element, sort(SortBy::Date, Down), cx);
    let element = on::<SortShortestFirst, T>(element, sort(SortBy::Length, Up), cx);
    on::<SortLongestFirst, T>(element, sort(SortBy::Length, Down), cx)
}

/// 表で見せるか、テキストで見せるかを切り替える
fn toggle_table<T: TableOwner>(this: &mut T, window: &mut Window, cx: &mut Context<T>) {
    if this.document().language().delimiter().is_none() {
        this.show_notice(
            &Message::new("Only CSV / TSV can be shown as a table"),
            Severity::Error,
        );
        cx.notify();
        return;
    }
    this.send_document(
        DocumentEvent::SetOption(VimOption::Table, Toggle::Flip),
        window,
        cx,
    );
}

/// 表表示でしか使えない操作を、テキスト表示で呼んだ
fn notify_table_only<T: TableOwner>(this: &mut T, cx: &mut Context<T>) {
    this.show_notice(
        &Message::new("Only available in the table view"),
        Severity::Error,
    );
    cx.notify();
}

/// 検索の一致を含むセルを求め直す（[`TablePane::refresh_found`]）。検索バーを開いていれば true
fn refresh_found_cells<T: TableOwner>(this: &T, cx: &mut App) -> bool {
    let Some(pane) = this.table() else {
        return false;
    };
    let matches = this.find_bar().open_matches();
    // 描いている最中に呼ぶので、描き直しは頼まない
    pane.update(cx, |pane, cx| {
        pane.refresh_found(
            matches.map(|(ranges, current)| Matches { ranges, current }),
            cx,
        );
    });
    matches.is_some()
}

/// 表がこの描画で配置したあと（`canvas` の prepaint）に、見えている所が求めた範囲から出ていたら
/// （スクロール・列の幅の変更）求め直して、もう 1 度描く
fn watch_found_cells<T: TableOwner>(cx: &Context<T>) -> AnyElement {
    let view = cx.entity().downgrade();
    canvas(
        move |_, window, cx| {
            let refreshed = view
                .update(cx, |this, cx| {
                    let stale = this
                        .table()
                        .is_some_and(|pane| !pane.read(cx).found_covers_view(cx));
                    stale && refresh_found_cells(this, cx)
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

/// 表表示なら、本文の場所に出すもの（`under` と、その上に重ねた表）。表の場所は下に描いたものへのマウスを遮るので、
/// 落とされたファイルは `dropped` に渡す（遮ると、ウインドウの受け口まで届かないため）
pub(crate) fn render_table<T: TableOwner>(
    this: &T,
    under: impl IntoElement,
    dropped: impl Fn(&mut T, Vec<PathBuf>, &mut Context<T>) + 'static,
    cx: &mut Context<T>,
) -> Option<AnyElement> {
    let searching = refresh_found_cells(this, cx);
    let pane = this.table()?.clone();
    Some(
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(div().absolute().inset_0().child(under))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                        dropped(this, paths.paths().to_vec(), cx);
                    }))
                    .child(pane),
            )
            // 表のあとに置いて、表が配置したあとに確かめる
            .children(searching.then(|| watch_found_cells(cx)))
            .into_any_element(),
    )
}

/// 絞り込みの入力欄（開いているか、条件があるときに、表の上に出す）。
///
/// 絞り込み・並べ替えのバーは、中身は表が作り、置くのは持ち主（本文の場所の外、検索バーの下）。本文の場所は下に
/// 描いたものへのマウスを遮る（`occlude`）ので、その中に置くと、バーの余白を押したときに根の要素がフォーカスを
/// 置き場所へ移さなくなる
pub(crate) fn render_filter_bar<T: TableOwner>(
    this: &T,
    cx: &mut Context<T>,
) -> Option<AnyElement> {
    let on_close = cx.listener(|this, _, window, cx| {
        table_op(this, TableOp::ClearFilter, window, cx);
    });
    this.table()?.read(cx).filter_bar(on_close, cx)
}

/// 並べ替えの入力欄（開いているときに、表の上に出す）
pub(crate) fn render_sort_bar<T: TableOwner>(this: &T, cx: &mut Context<T>) -> Option<AnyElement> {
    let on_close = cx.listener(|this, _, window, cx| {
        table_op(this, TableOp::CloseSort, window, cx);
    });
    this.table()?.read(cx).sort_bar(on_close, cx)
}

#[cfg(test)]
mod tests {
    use zz_core::sheet::sort_query::{SortQuery, describe};
    use zz_core::sheet::{Delimiter, Sheet};

    use super::*;

    /// 並べ替えの知らせ: 鍵を大事な順につなぎ、並べ方はメニューと同じ言葉で添える（自動の昇順は添えない）。
    /// ログに書くひな形は、鍵を差し込む前の文
    #[test]
    fn sorted_notice_joins_the_keys_in_each_language() {
        let text = "Name,Age,Date\nb,30,2026-01-02\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let sorted = |query: &str| {
            let keys = SortQuery::parse(query)
                .resolve(&sheet)
                .ready()
                .expect("keys");
            describe(&keys)
        };
        let all = sorted_message(&sorted("B -C:date A:az"));
        assert_eq!(
            all.to_string(),
            "Sorted by B, then C (Newest First), then A (A to Z)"
        );
        assert_eq!(
            sorted_message(&sorted("-B A:len")).to_string(),
            "Sorted by B (Descending), then A (Shortest First)"
        );
        assert_eq!(all.template(), "Sorted by {}");
    }
}
