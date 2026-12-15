//! 画面を出さずにウインドウを動かして確かめるテスト。
//!
//! 本物のエディタコンポーネントを見えないウインドウに描き、キーやクリックを送って、テキストや状態を確かめる
//! （状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる）。
//!
//! このファイルには、どのテストも使う補助関数（開く・キーを打つ・知らせを読むなど）だけを置く。
//! テストは機能ごとに `ui_tests/` の下のファイルに分け、補助関数は `super::` で使う。

mod against_core;
mod change_marks;
mod column_colors;
#[cfg(target_os = "linux")]
mod control_aliases;
mod cursor;
mod external_change;
mod invisibles;
mod languages;
mod markdown_preview;
mod mode_badge;
mod normal_mode_selection;
mod read_only_entries;
mod ruler;
mod scroll_margin;
mod selection_summary;
mod status_menus;
mod status_position;
mod table_a1;
mod table_basic;
mod table_column_lines;
mod table_column_widths;
#[cfg(not(target_os = "macos"))]
mod table_control_keys;
mod table_filter;
mod table_focus;
mod table_frozen_columns;
mod table_header_row;
mod table_search_cells;
mod table_sort_bar;
mod view_toggles;
mod vim_screen_rows;
mod vim_scroll;

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::sheet::CellPos;
use zz_core::vim::ModeKind;

use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, press, primary, summary};

use super::DocumentView;
use crate::table_pane::{TableOwner as _, TablePane, cell_id};

// MARK: どのテストも使う補助関数

/// 3 列 4 行の表
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n";

/// ファイルを開いた画面を、見えないウインドウに出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let path = format!("/nonexistent/zz/{name}");
    let host = Arc::new(MemoryHost::default().with_file(&path, text));
    open_in(cx, &host, &path, configure)
}

/// `build` で作った画面を見えないウインドウに出し、前面にして、選んだタブにする
fn show(
    cx: &mut TestAppContext,
    config: AppConfig,
    build: impl FnOnce(
        AppConfig,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<DocumentView>,
    ) -> DocumentView,
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::shortcuts::apply_shortcuts(&config.keys.shortcuts, cx);
        crate::theme::load(cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        crate::theme::apply(&config, window, cx);
        build(config, window, cx)
    });
    // 前面のウインドウにする（前面でないウインドウには、フォーカスが移った知らせが届かない）
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.on_selected(window, cx));
        window.render_frame(cx);
    });
    (view, cx)
}

/// 外界（記憶だけのファイル）の `path` のファイルを開いた画面を、見えないウインドウに出す
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let mut config = AppConfig::default();
    configure(&mut config);
    // 本物の開き方（`Workspace::read_file`）と同じく、ディスクの印は読む前に取る
    let disk = host.stamp(path);
    let (path, loaded) = host.decoded(path).expect("the file is in the memory host");
    let host: Arc<dyn crate::host::Host> = host.clone();
    show(cx, config, |config, window, cx| {
        DocumentView::file(
            config,
            host,
            path,
            loaded,
            zz_core::app::document::KnownDisk::from(disk),
            window,
            cx,
        )
    })
}

/// 外界（記憶だけのファイル）に `path` のファイル 1 つだけを置いて開いた画面を、見えないウインドウに出す。外界も
/// 返す（保存したバイト・ほかのアプリの書き換え・消したファイルを、テストが外界で見たり作ったりするため）
fn open_with_host<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (view, cx) = open_in(cx, &host, path, configure);
    (host, view, cx)
}

/// セッションから戻したタブ（付帯情報・テキスト・カーソルの位置）を、見えないウインドウに出す
fn open_restored<'a>(
    cx: &'a mut TestAppContext,
    snapshot: zz_core::app::document::Snapshot,
    text: &str,
    cursor: usize,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let document = zz_core::app::document::Document::restore(snapshot, text);
    let text = std::sync::Arc::from(text);
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::restored(config, host, document, text, cursor, window, cx)
    })
}

/// 無題のタブを見えないウインドウに出す
fn open_untitled<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = host.clone();
    let text = text.to_string();
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::untitled(config, host, text, window, cx)
    })
}

/// Vim を使わない設定
fn without_vim(config: &mut AppConfig) {
    config.keymap = KeyStyle::Plain;
}

/// ステータスバーの知らせ（文と、エラーの色か）
fn message(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, bool) {
    view.read_with(cx, |view, _| {
        (
            view.notices.text().unwrap_or_default().to_string(),
            view.notices.shows_error(),
        )
    })
}

/// 本文の選択（エディタコンポーネントの選択。複数あるときは、最後に動かしたもの）
fn selected(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    view.read_with(cx, |view, cx| view.editor.read(cx).selected_range())
}

/// エディタコンポーネントが選択の色で塗る範囲（1 つだけ選んでいるとき。塗らなければ `None`）。描いてから読む
fn painted(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<std::ops::Range<usize>> {
    let ranges: Vec<_> = cx.update(|window, cx| {
        window.render_frame(cx);
        let view = view.read(cx);
        let state = view.editor.read(cx);
        if !window.is_window_active() || !state.has_selection_focus(window, cx) {
            return Vec::new();
        }
        // 矩形選択は行ごとの範囲、複数の選択（次の同じ語など）はそのすべて
        let ranges = if view.active_vim_mode() == Some(ModeKind::VisualBlock) {
            view.vim.block.clone()
        } else {
            state
                .selections()
                .into_iter()
                .map(|(range, _)| range)
                .collect()
        };
        ranges
            .into_iter()
            .filter(|range| !range.is_empty())
            .collect()
    });
    assert!(ranges.len() <= 1, "{ranges:?}");
    ranges.into_iter().next()
}

/// 本文のカーソル（バイトオフセット）
fn text_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.editor.read(cx).cursor())
}

fn save(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.save(window, cx)));
    cx.run_until_parked();
}

/// 画面が閉じたいと知らせた回数を数える（閉じたあとの知らせを添えたものも）
fn count_close_requests(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::Cell<usize>> {
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = count.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, event: &super::DocumentViewEvent, _| {
            if matches!(
                event,
                super::DocumentViewEvent::CloseRequested
                    | super::DocumentViewEvent::CloseWithNotice(_)
            ) {
                counter.set(counter.get() + 1);
            }
        })
        .detach();
    });
    count
}

/// 表で開く設定（既定）
fn table(config: &mut AppConfig) {
    config.csv.table = true;
}

/// CSV をテキスト表示で開く設定
fn text_view(config: &mut AppConfig) {
    config.csv.table = false;
}

/// 表で開き、Vim は使わない設定
fn plain_table(config: &mut AppConfig) {
    config.csv.table = true;
    config.keymap = KeyStyle::Plain;
}

/// 表の今の様子を、表（[`TablePane`]）の読み口で読む。表表示でなければ `None`
fn read_table<R>(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&TablePane, &App) -> R,
) -> Option<R> {
    view.read_with(cx, |view, cx| {
        view.table().map(|pane| read(pane.read(cx), cx))
    })
}

fn text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::text).to_string()
}

fn cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, usize) {
    read_table(view, cx, |pane, _| pane.cursor_cell()).unwrap()
}

fn selection(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize, usize)> {
    read_table(view, cx, |pane, _| pane.selected_rect()).flatten()
}

fn draft(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    read_table(view, cx, TablePane::draft).flatten()
}

fn mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, DocumentView::shown_mode)
}

fn cell(row: usize, column: usize) -> gpui_kit::ElementId {
    cell_id(CellPos::new(row, column))
}

// MARK: 表のテストが使う補助関数

/// `rows` 行 `columns` 列の表（セルは `r行-c列`）
fn big(rows: usize, columns: usize) -> String {
    (0..rows)
        .map(|row| {
            let cells: Vec<String> = (0..columns)
                .map(|column| format!("r{row}-c{column}"))
                .collect();
            cells.join(",") + "\n"
        })
        .collect()
}

/// セルが、ウインドウの中に見えているか
fn shows(cx: &mut VisualTestContext, row: usize, column: usize) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        window.try_find(cell(row, column)).is_some_and(|cell| {
            let bounds = cell.bounds();
            cell.visible()
                && bounds.origin.x >= gpui_kit::px(0.)
                && bounds.origin.y >= gpui_kit::px(0.)
                && bounds.origin.x + bounds.size.width <= viewport.width
                && bounds.origin.y + bounds.size.height <= viewport.height
        })
    })
}

/// 見出しと 5 行。`tokyo` で絞り込むと 1・3・5 行目が残る
const PEOPLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n";

fn body(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<usize> {
    read_table(view, cx, TablePane::body_rows).unwrap_or_default()
}

// MARK: 検索バーを使うテストの補助関数

/// 置換バーを開くキー（`keymap` と同じ）
fn replace_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    }
}

/// バーを開いているか
fn find_bar_state(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> zz_core::app::find::BarState {
    view.read_with(cx, |view, _| view.find.machine().state())
}

/// 置換で開いて（フォーカスは置換欄に行く）、検索語と置換文字列を打つ（欄は押してフォーカスを移す）
fn find_and_replace(cx: &mut VisualTestContext, pattern: &str, replacement: &str) {
    press(cx, replace_key());
    crate::test_support::click(cx, crate::find_bar::PATTERN_ID);
    keys(cx, pattern);
    crate::test_support::click(cx, crate::find_bar::REPLACEMENT_ID);
    keys(cx, replacement);
}
