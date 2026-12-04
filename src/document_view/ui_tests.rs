//! 画面を出さずにウインドウを動かして確かめるテスト。
//!
//! 本物のエディタコンポーネントを見えないウインドウに描き、キーやクリックを送って、テキストや状態を確かめる
//! （状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる）。
//!
//! このファイルには、どのテストも使う補助関数（開く・キーを打つ・知らせを読むなど）と、表表示などのテストを置く。
//! 機能ごとのテストは `ui_tests/` の下のファイルに分け、補助関数は `super::` で使う。

mod context_menu;
mod ex_commands;
mod find_bar;
mod git_menu;
mod invisibles;
mod multi_cursor;
mod status_menus;
mod toggles;
mod vim_macros;

use std::sync::Arc;

use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Action, ClipboardItem, Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::encoding::{FileMode, TextEncoding};
use zz_core::sheet::CellPos;
use zz_core::vim::ModeKind;

use crate::host::memory::MemoryHost;

use super::grid::{
    SortAscending, SortDescending, TABLE_ID, cell_id, column_header_id, row_number_id,
};
use super::{
    DeleteColumns, DocumentView, FilterByCell, HideFilter, InsertRowBelow, ShowFilter, ToggleTable,
};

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
        crate::keymap::bind(cx);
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
        view.update(cx, |view, cx| view.activate(window, cx));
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
    let (path, loaded) = crate::host::Host::load_file(host.as_ref(), std::path::Path::new(path))
        .expect("the file is in the memory host");
    let host: Arc<dyn crate::host::Host> = host.clone();
    show(cx, config, |config, window, cx| {
        DocumentView::file(config, host, path, loaded, window, cx)
    })
}

/// セッションから戻したタブ（付帯情報・テキスト・カーソルの位置）を、見えないウインドウに出す
fn open_restored<'a>(
    cx: &'a mut TestAppContext,
    document: zz_core::app::document::Document,
    text: &str,
    cursor: usize,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let text = text.to_string();
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::restored(config, host, document, text, cursor, window, cx)
    })
}

/// macOS では Cmd、Linux では Ctrl を付けたキー（アプリのショートカットの修飾キー。`main.rs` の `primary!` と同じ）
fn primary(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("cmd-{key}")
    } else {
        format!("ctrl-{key}")
    }
}

/// コピー・貼り付け・カットのキー。Linux では Ctrl-C / V / X は Vim のキー（Ctrl-V は矩形選択）なので、
/// Cmd を Ctrl 系に割り当て直している環境と同じく Ctrl-Insert / Shift-Insert / Shift-Delete を使う
fn clipboard_key(action: &str) -> String {
    if cfg!(target_os = "macos") {
        return primary(action);
    }
    match action {
        "c" => "ctrl-insert",
        "v" => "shift-insert",
        _ => "shift-delete",
    }
    .to_string()
}

/// スクラッチパッドを見えないウインドウに出す
fn open_scratch<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = host.clone();
    let text = text.to_string();
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::scratch(config, host, text, window, cx)
    })
}

/// キーを 1 つ押す（`cmd-d` `ctrl-alt-w` のような GPUI の書き方。アプリのショートカットを送るときに使う）
fn press(cx: &mut VisualTestContext, key: &str) {
    cx.update(|window, cx| window.press(key, cx));
    cx.run_until_parked();
}

/// Vim を使わない設定
fn without_vim(config: &mut AppConfig) {
    config.vim.enabled = false;
}

/// ステータスバーの知らせ（文と、エラーの色か）
fn message(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, bool) {
    view.read_with(cx, |view, _| {
        (
            view.messages.text().unwrap_or_default().to_string(),
            view.messages.shows_error(),
        )
    })
}

/// 本文の選択（エディタコンポーネントの選択。複数あるときは、最後に動かしたもの）
fn selected(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    view.read_with(cx, |view, cx| view.state.read(cx).selected_range())
}

/// 本文のカーソル（バイトオフセット）
fn text_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.state.read(cx).cursor())
}

/// 開いているファイル（スクラッチパッドなら `None`）
fn path(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<std::path::PathBuf> {
    view.read_with(cx, |view, _| view.path().map(std::path::Path::to_path_buf))
}

fn save(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.save(window, cx)));
    cx.run_until_parked();
}

/// 画面が閉じたいと知らせた回数を数える
fn count_close_requests(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::Cell<usize>> {
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = count.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, event: &super::ViewEvent, _| {
            if matches!(event, super::ViewEvent::CloseRequested) {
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

/// 色分けしたテキストで開く設定
fn colored(config: &mut AppConfig) {
    config.csv.table = false;
}

/// 表で開き、Vim は使わない設定
fn plain_table(config: &mut AppConfig) {
    config.csv.table = true;
    config.vim.enabled = false;
}

/// キーを順に打つ。`<esc>` `<enter>` `<s-tab>` `<c-r>` のように書いたものは 1 つのキー、ほかは文字
fn keys(cx: &mut VisualTestContext, keys: &str) {
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        let special = rest
            .strip_prefix('<')
            .and_then(|tail| tail.split_once('>'))
            .filter(|(name, _)| !name.is_empty());
        if let Some((name, tail)) = special {
            let key = match name {
                "esc" => "escape".to_string(),
                "bs" => "backspace".to_string(),
                "del" => "delete".to_string(),
                name => match name.split_once('-') {
                    Some(("s", key)) => format!("shift-{key}"),
                    Some(("c", key)) => format!("ctrl-{key}"),
                    _ => name.to_string(),
                },
            };
            cx.update(|window, cx| window.press(&key, cx));
            rest = tail;
        } else {
            cx.update(|window, cx| window.input(&ch.to_string(), cx));
            rest = &rest[ch.len_utf8()..];
        }
        cx.run_until_parked();
    }
}

/// アクションを送る（メニューやショートカットから来るもの）
fn act(cx: &mut VisualTestContext, action: impl Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    cx.run_until_parked();
}

fn text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::text)
}

fn cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, usize) {
    view.read_with(cx, |view, _| view.grid_cursor()).unwrap()
}

fn selection(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize, usize)> {
    view.read_with(cx, |view, _| view.grid_selection())
}

fn draft(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, DocumentView::grid_draft)
}

fn mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, |view, _| view.shown_mode())
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn cell(row: usize, column: usize) -> gpui_kit::ElementId {
    cell_id(CellPos::new(row, column))
}

// MARK: キーで動かす・書く

#[gpui_kit::test]
fn edits_cell_in_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "jl");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "s");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "xyz<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,xyz,f\ng,h,i\nj,k,l\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(draft(&view, cx), None);
}

#[gpui_kit::test]
fn starts_editing_from_current_value(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "a");
    assert_eq!(draft(&view, cx).as_deref(), Some("a"));
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "ax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "iy<esc>");
    assert_eq!(text(&view, cx), "yax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn enter_and_tab_commit_and_continue_in_next_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "1,2\n3,4\n", table);
    keys(cx, "sx<enter>");
    assert_eq!(text(&view, cx), "x,2\n3,4\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx).as_deref(), Some("3"), "下のセルを開く");
    // 中身を選んでいるので、打つと置き換わる
    keys(cx, "y<tab>");
    assert_eq!(text(&view, cx), "x,2\ny,4\n");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "z<s-tab>");
    assert_eq!(text(&view, cx), "x,2\ny,z\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    keys(cx, "<esc>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "x,2\ny,z\n");
}

#[gpui_kit::test]
fn quotes_values_with_delimiters_or_newlines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    keys(cx, "sp,q<esc>");
    assert_eq!(text(&view, cx), "\"p,q\",b\n");
    keys(cx, "lsl1<s-enter>l2<esc>");
    assert_eq!(text(&view, cx), "\"p,q\",\"l1\nl2\"\n");
}

#[gpui_kit::test]
fn typing_jk_commits_and_exits(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    keys(cx, "axjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "ax,b\n");
}

#[gpui_kit::test]
fn delete_paste_undo_redo_rows(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jldd");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nd,e,f\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 1));
    // 元に戻すのはエディタコンポーネントの履歴（表の下に隠してある）
    keys(cx, "gg0u");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(cursor(&view, cx).0, 1, "戻した行へ付いていく");
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn select_range_and_clear(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vjl");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(selection(&view, cx), Some((0, 0, 1, 1)));
    keys(cx, "d");
    assert_eq!(text(&view, cx), ",,c\n,,f\ng,h,i\nj,k,l\n");
    assert_eq!(selection(&view, cx), None);
    keys(cx, "jjVjd");
    assert_eq!(text(&view, cx), ",,c\n,,f\n");
}

#[gpui_kit::test]
fn add_row_and_start_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    keys(cx, "lo");
    assert_eq!(text(&view, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "x<tab>y<esc>");
    assert_eq!(text(&view, cx), "a,b\nx,y\nc,d\n");
}

#[gpui_kit::test]
fn select_with_arrows_and_shift(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<down><right>");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "<s-right><s-down>");
    assert_eq!(selection(&view, cx), Some((1, 1, 2, 2)));
    keys(cx, "<esc>");
    assert_eq!(selection(&view, cx), None);
}

// MARK: Vim を使わないとき

#[gpui_kit::test]
fn without_vim_typing_starts_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, plain_table);
    keys(cx, "<down>x");
    assert_eq!(draft(&view, cx).as_deref(), Some("x"), "中身を置き換える");
    keys(cx, "y<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 0));
    assert_eq!(draft(&view, cx), None, "続けては書かない");
    // Esc は書いたものを捨てる
    keys(cx, "zzz<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n");
    // Enter は今の値から書き始める
    keys(cx, "<enter>!<tab>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng!,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "<del>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng!,,i\nj,k,l\n");
}

// MARK: マウス

#[gpui_kit::test]
fn clicking_cell_moves_there(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    assert_eq!(cursor(&view, cx), (2, 1));
    // 押したあともキーが効く（フォーカスが表にある）
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn double_click_starts_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(cursor(&view, cx), (1, 2));
    assert_eq!(draft(&view, cx).as_deref(), Some("f"));
    keys(cx, "!");
    // ほかのセルを押すと確定する
    cx.update(|window, cx| window.click(cell(0, 0), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f!\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (0, 0));
    assert_eq!(draft(&view, cx), None);
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f!\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn dragging_selects_range(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.drag_to(cell(0, 1), cell(2, 2), cx));
    assert_eq!(selection(&view, cx), Some((0, 1, 2, 2)));
    assert_eq!(cursor(&view, cx), (2, 2));
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("b\tc\ne\tf\nh\ti"));
}

#[gpui_kit::test]
fn clicking_row_number_or_column_header_selects_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(row_number_id(1), cx));
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    assert_eq!(selection(&view, cx), Some((1, 0, 1, 2)));
    cx.update(|window, cx| window.drag_to(row_number_id(1), row_number_id(3), cx));
    assert_eq!(selection(&view, cx), Some((1, 0, 3, 2)));
    cx.update(|window, cx| window.click(column_header_id(2), cx));
    assert_eq!(selection(&view, cx), Some((0, 2, 3, 2)));
    act(cx, DeleteColumns);
    assert_eq!(text(&view, cx), "a,b\nd,e\ng,h\nj,k\n");
}

// MARK: クリップボード・メニュー

#[gpui_kit::test]
fn copy_cut_and_paste(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vl");
    act(cx, Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    assert_eq!(text(&view, cx), ",,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "jj");
    act(cx, Paste);
    assert_eq!(text(&view, cx), ",,c\nd,e,f\na,b,i\nj,k,l\n");
    // ほかのアプリでコピーした、タブ区切りの複数行
    cx.write_to_clipboard(ClipboardItem::new_string("1\t2\n3\t4\n".to_string()));
    keys(cx, "ggl");
    act(cx, Paste);
    assert_eq!(text(&view, cx), ",1,2\nd,3,4\na,b,i\nj,k,l\n");
    act(cx, SelectAll);
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)));
}

#[gpui_kit::test]
fn add_row_from_menu(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    act(cx, InsertRowBelow);
    assert_eq!(text(&view, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&view, cx), (1, 0));
}

// MARK: 表とテキストの切り替え・検索・コマンドライン

#[gpui_kit::test]
fn toggle_between_table_and_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, colored);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    // テキストで 2 行目の 2 列目へ動いてから、表にする
    keys(cx, "jll");
    act(cx, ToggleTable);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(cursor(&view, cx), (1, 1), "テキストのカーソルがあったセル");
    keys(cx, "jsxyz<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,xyz,i\nj,k,l\n");
    // テキストに戻すと、表のカーソルがあったセルの先頭から続けられる
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,yz,i\nj,k,l\n");
}

#[gpui_kit::test]
fn toggling_keeps_position_within_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "abc,defg\nhij,klmn\n", colored);
    // 2 行目の 2 列目の 3 文字目（m）
    keys(cx, "jfm");
    act(cx, ToggleTable);
    assert_eq!(cursor(&view, cx), (1, 1));
    act(cx, ToggleTable);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc,defg\nhij,kln\n");
}

#[gpui_kit::test]
fn toggling_large_table_keeps_same_row_visible(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 3), colored);
    keys(cx, "300G");
    act(cx, ToggleTable);
    assert_eq!(cursor(&view, cx), (299, 0));
    assert!(shows(cx, 299, 0), "表でもその行が見える");
    keys(cx, "j");
    act(cx, ToggleTable);
    keys(cx, "x");
    assert!(
        text(&view, cx).contains("\n300-c0,"),
        "表で動いた行から続ける"
    );
}

#[gpui_kit::test]
fn only_csv_and_tsv_can_be_tables(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TABLE, table);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
}

#[gpui_kit::test]
fn tsv_is_also_shown_as_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.tsv", "a\tb,c\nd\te\n", table);
    keys(cx, "lsx\ty<esc>");
    assert_eq!(text(&view, cx), "a\t\"x\ty\"\nd\te\n");
}

#[gpui_kit::test]
fn search_moves_to_matching_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/h");
    assert_eq!(cursor(&view, cx), (2, 1), "打つたびに探す");
    keys(cx, "<esc>");
    // 検索バーを閉じたら、表にフォーカスが戻ってキーが効く
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn command_line_moves_to_row(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":");
    assert_eq!(mode(&view, cx), ModeKind::Command);
    keys(cx, "3<enter>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor(&view, cx), (2, 0));
    // 置換もテキストの Vim のものが使える
    keys(cx, ":%s/g/z/<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\nz,h,i\nj,k,l\n");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\n,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn norm_runs_keys_on_each_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", colored);
    keys(cx, ":%norm A;<enter>");
    assert_eq!(text(&view, cx), "a;\nb;\nc;\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    // 行が増えても、次はずれた先の元の行で押す
    keys(cx, ":%norm yyp<enter>");
    assert_eq!(text(&view, cx), "a;\na;\nb;\nb;\nc;\nc;\n");
    // 行が減っても同じ（元の 1〜4 行目をそれぞれ消す）
    keys(cx, ":1,4norm dd<enter>");
    assert_eq!(text(&view, cx), "c;\nc;\n");
}

#[gpui_kit::test]
fn move_and_copy_lines_with_m_and_t(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", colored);
    keys(cx, ":m$<enter>");
    assert_eq!(text(&view, cx), "b\nc\na\n");
    keys(cx, ":t0<enter>");
    assert_eq!(text(&view, cx), "a\nb\nc\na\n");
}

// MARK: 配置

#[gpui_kit::test]
fn cells_are_laid_out_in_grid(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let first = window.find(cell(0, 0));
        let right = window.find(cell(0, 1));
        let below = window.find(cell(1, 0));
        let number = window.find(row_number_id(0));
        let header = window.find(column_header_id(0));
        assert!(first.visible() && right.visible() && below.visible());
        let (first, right, below) = (first.bounds(), right.bounds(), below.bounds());
        assert!(first.size.width > gpui_kit::px(20.), "{first:?}");
        assert!(first.size.height > gpui_kit::px(16.), "{first:?}");
        assert_eq!(right.origin.y, first.origin.y);
        assert!(right.origin.x >= first.origin.x + first.size.width);
        assert_eq!(below.origin.x, first.origin.x);
        assert!(below.origin.y >= first.origin.y + first.size.height);
        // 行番号はセルの左、列の見出しはセルの上
        assert!(number.bounds().origin.x < first.origin.x);
        assert_eq!(number.bounds().origin.y, first.origin.y);
        assert!(header.bounds().origin.y < first.origin.y);
        assert_eq!(header.bounds().origin.x, first.origin.x);
    });
}

// MARK: テキスト表示（表にしないとき）は今までどおり

#[gpui_kit::test]
fn text_view_is_editable_with_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", colored);
    keys(cx, "ix<esc>");
    assert_eq!(text(&view, cx), "xa,b\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `jk` で Insert モードを抜けると、打った `j` を消し、Esc と同じくカーソルを 1 文字左（打った最後の文字）に置く
#[gpui_kit::test]
fn leaving_insert_mode_with_jk_erases_the_j(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "lixyjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "axybc\n");
    assert_eq!(selected(&view, cx), 2..2);
}

/// `o` で入れた字下げに何も打たずに `jk` で抜けると、`j` と字下げを消し、カーソルは空の行の頭
#[gpui_kit::test]
fn leaving_an_untouched_auto_indent_with_jk_removes_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\nd\n", |_| {});
    keys(cx, "ojk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "    abc\n\nd\n");
    assert_eq!(selected(&view, cx), 8..8);
}

/// Insert モードの Enter でエディタが入れた字下げも、何も打たずに抜けたら消す
#[gpui_kit::test]
fn leaving_right_after_enter_removes_the_new_line_indent(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "A<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n");
    keys(cx, "A<enter><esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n\n");
}

/// 自動で入れた字下げに何も打たずに Enter を押すと、その行の字下げを消す（字下げは新しい行へ移り、
/// 空の行に空白を残さない。Vim と同じ）
#[gpui_kit::test]
fn breaking_an_untouched_auto_indent_leaves_no_blanks_on_the_empty_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "o<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n\n    x\n");
    // エディタが Enter で入れた字下げも同じ
    keys(cx, "A<enter><enter>y<esc>");
    assert_eq!(text(&view, cx), "    abc\n\n    x\n\n    y\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 矩形選択の `I` を `jk` で抜けても、ほかの行に同じ文字列が入り、`j` はどの行にも残らない
#[gpui_kit::test]
fn leaving_a_block_insert_with_jk_replicates_without_the_j(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\n", |_| {});
    keys(cx, "l<c-v>jjI-jk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "a-b\nc-d\ne-f\n");
    assert_eq!(selected(&view, cx), 1..1);
}

// MARK: 大きな表・スクロール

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

#[gpui_kit::test]
fn scrolls_to_keep_cursor_visible(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 60), table);
    assert!(shows(cx, 0, 0));
    assert!(!shows(cx, 399, 0), "見えている行だけを描く");
    keys(cx, "G");
    assert_eq!(cursor(&view, cx), (399, 0));
    assert!(shows(cx, 399, 0), "最後の行まで下へ");
    keys(cx, "$");
    assert_eq!(cursor(&view, cx), (399, 59));
    assert!(shows(cx, 399, 59), "最後の列まで右へ");
    keys(cx, "gg0");
    assert!(shows(cx, 0, 0), "先頭へ戻る");
    // 1 行ずつ下へ動いても、カーソルのセルは見えたまま
    keys(cx, "20j");
    keys(cx, &"j".repeat(30));
    assert_eq!(cursor(&view, cx), (50, 0));
    assert!(shows(cx, 50, 0));
    // ページ単位でも
    keys(cx, "<c-f><c-f><c-d>");
    let (row, _) = cursor(&view, cx);
    assert!(row > 50);
    assert!(shows(cx, row, 0));
}

#[gpui_kit::test]
fn large_table_is_editable(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 60), table);
    keys(cx, "G$sx<esc>");
    let text = text(&view, cx);
    assert!(
        text.ends_with("r399-c58,x\n"),
        "{:?}",
        &text[text.len() - 30..]
    );
    assert_eq!(text.lines().count(), 400);
}

// MARK: 編集できないとき・設定の切り替え

#[gpui_kit::test]
fn read_only_does_not_edit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    act(cx, super::ToggleReadOnly);
    keys(cx, "sddx");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(draft(&view, cx), None);
    // 動く・選ぶ・コピーはできる
    keys(cx, "jvl");
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("d\te"));
}

#[gpui_kit::test]
fn follows_vim_on_and_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            plain_table(&mut config);
            view.set_config(config, window, cx);
        });
    });
    // Vim を使わないときは、j は文字
    keys(cx, "j<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nj,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn disabling_table_in_config_returns_to_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            colored(&mut config);
            view.set_config(config, window, cx);
        });
    });
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

// MARK: ショートカット・右クリック

#[gpui_kit::test]
fn copy_and_undo_shortcuts_work_in_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vl");
    cx.update(|window, cx| window.press(&clipboard_key("c"), cx));
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    keys(cx, "<esc>0jj");
    cx.update(|window, cx| window.press(&clipboard_key("v"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press(&primary("z"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), TABLE);
    cx.update(|window, cx| window.press(&primary("shift-z"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press(&primary("a"), cx));
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)));
    cx.update(|window, cx| window.press(&clipboard_key("x"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), ",,\n,,\n,,\n,,\n");
}

#[gpui_kit::test]
fn copy_while_editing_copies_from_input(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "a");
    // 入力欄の中身をすべて選んでコピーする（表のセルのコピーにはならない）
    cx.update(|window, cx| {
        window.press(&primary("a"), cx);
        window.press(&primary("c"), cx);
    });
    assert_eq!(clipboard(cx).as_deref(), Some("a"));
    assert_eq!(selection(&view, cx), None);
    assert_eq!(draft(&view, cx).as_deref(), Some("a"));
}

#[gpui_kit::test]
fn right_click_moves_to_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.right_click(cell(2, 1), cx));
    assert_eq!(cursor(&view, cx), (2, 1));
    // 選んでいる範囲の中なら、範囲はそのまま
    keys(cx, "<esc>gg0vjl");
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    assert_eq!(selection(&view, cx), Some((0, 0, 1, 1)));
}

// MARK: 表の外で起きたこと

#[gpui_kit::test]
fn table_commits_pending_edit_while_search_bar_open(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "sx");
    // 書いている途中に検索バーを開くと、入力欄からフォーカスが外れて確定する
    cx.update(|window, cx| window.press(&primary("f"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(draft(&view, cx), None);
    // 検索バーに打った文字は、表には届かない
    keys(cx, "k");
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (3, 1), "見つかったセルへ");
    keys(cx, "<esc>");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,,l\n");
}

#[gpui_kit::test]
fn table_fills_body_without_hiding_status_bar(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "big.csv", &big(400, 60), table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        let table = window.find(TABLE_ID).bounds();
        assert_eq!(table.origin.x, gpui_kit::px(0.));
        assert_eq!(table.origin.y, gpui_kit::px(0.), "タブバーのすぐ下から");
        assert_eq!(table.size.width, viewport.width);
        // 下にステータスバー（高さ 28）が残る
        assert_eq!(
            table.origin.y + table.size.height,
            viewport.height - gpui_kit::px(28.)
        );
        // 行番号の列・見出し・セルが、表の中に収まっている
        let first = window.find(cell(0, 0)).bounds();
        let number = window.find(row_number_id(0)).bounds();
        let header = window.find(column_header_id(0)).bounds();
        assert_eq!(number.origin.x, table.origin.x);
        assert_eq!(number.origin.x + number.size.width, first.origin.x);
        assert_eq!(
            header.size.width, first.size.width,
            "見出しとセルの幅がそろう"
        );
        assert_eq!(header.origin.y, table.origin.y);
        assert!(header.size.height >= gpui_kit::px(20.));
        assert!(first.origin.y >= header.origin.y + header.size.height);
    });
}

#[gpui_kit::test]
fn set_toggles_table_and_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, colored);
    keys(cx, ":set table<enter>");
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "j:set notable<enter>");
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    // テキストに戻ると、表のカーソルがあった行から続けられる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn restores_saved_table_view_and_cursor(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::vim::{Toggle, VimOption};

    let config = AppConfig::default();
    // 表にしていたタブの付帯情報
    let mut document = Document::scratch();
    let csv = crate::languages::current().by_name("CSV").unwrap();
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    // 3 行目の 2 列目（h）にカーソルがあった
    let (view, cx) = open_restored(cx, Document::restore(document.snapshot()), TABLE, 14);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// `:set ts` で決めたタブの幅は付帯情報に残り、戻したタブでも Insert モードの Tab と `>>` に効く
#[gpui_kit::test]
fn restores_the_tab_width_set_for_the_tab(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::config::TabWidth;

    let mut document = Document::scratch();
    let two = TabWidth::new(2).unwrap();
    document.handle(DocumentEvent::SetTabWidth(two), &AppConfig::default());
    let (view, cx) = open_restored(cx, Document::restore(document.snapshot()), "a\nb\n", 0);
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n  b\n");
}

#[gpui_kit::test]
fn sorts_by_cursor_column(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "name,n\nb,10\na,9\nc,100\n", table);
    keys(cx, "jl");
    act(cx, SortAscending);
    assert_eq!(
        text(&view, cx),
        "name,n\na,9\nb,10\nc,100\n",
        "見出しの行は動かさない"
    );
    act(cx, SortDescending);
    assert_eq!(text(&view, cx), "name,n\nc,100\nb,10\na,9\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "name,n\na,9\nb,10\nc,100\n");
}

#[gpui_kit::test]
fn clicking_inside_edited_cell_keeps_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.double_click(cell(1, 1), cx));
    assert_eq!(draft(&view, cx).as_deref(), Some("e"));
    // 入力欄の中を押す（カーソルを動かすだけ。確定も、ほかのセルへの移動もしない）
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "!<esc>");
    let text = text(&view, cx);
    assert!(
        text == "a,b,c\nd,e!,f\ng,h,i\nj,k,l\n" || text == "a,b,c\nd,!e,f\ng,h,i\nj,k,l\n",
        "{text:?}"
    );
}

#[gpui_kit::test]
fn tab_moves_to_next_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<tab><tab><tab>");
    assert_eq!(cursor(&view, cx), (1, 0), "行の終わりからは次の行の先頭");
    keys(cx, "<s-tab>");
    assert_eq!(cursor(&view, cx), (0, 2));
    keys(cx, "<home><end>");
    assert_eq!(cursor(&view, cx), (0, 2));
}

#[gpui_kit::test]
fn can_write_missing_cells_of_short_rows(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b,c\nd\n", table);
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,,x\n", "間を空のセルで埋める");
}

#[gpui_kit::test]
fn repeated_search_moves_to_next_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "ab,b\nc,ab\nab,d\n", table);
    keys(cx, "/ab");
    let first = cursor(&view, cx);
    keys(cx, "<enter>");
    let second = cursor(&view, cx);
    keys(cx, "<enter>");
    let third = cursor(&view, cx);
    let mut found = vec![first, second, third];
    found.sort_unstable();
    assert_eq!(found, [(0, 0), (1, 1), (2, 0)], "見つかったセルを順に回る");
    // 検索バーを閉じて、n で次へ
    keys(cx, "<esc>n");
    assert_ne!(cursor(&view, cx), third);
}

#[gpui_kit::test]
fn csv_opens_as_table_by_default(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, |_| {});
    assert!(view.read_with(cx, |view, _| view.shows_table()));
}

#[gpui_kit::test]
fn language_menu_chooses_table_or_highlighted_text(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let choose = |cx: &mut VisualTestContext, language: &str, table| {
        let language = crate::languages::current().by_name(language).unwrap();
        let choice = LanguageChoice::of(&language, table);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.send_document(DocumentEvent::Choose(choice), window, cx);
            });
        });
        cx.run_until_parked();
    };
    // CSV (Color)
    choose(cx, "CSV", false);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    // CSV
    choose(cx, "CSV", true);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    // TSV にすると、タブで区切った表になる
    choose(cx, "TSV", true);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "ggsx<esc>");
    assert_eq!(text(&view, cx), "x\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 定義ファイルのルールで色を付ける言語（Config）でも、描けて、編集できる
#[gpui_kit::test]
fn rule_highlighted_language_renders_and_edits(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let (view, cx) = open(cx, "my.conf", "# c\nport = 1\n", |_| {});
    assert_eq!(
        view.read_with(cx, |view, _| view.document.language().name().to_string()),
        "Config"
    );
    keys(cx, "x");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), " c\nport = 1\n");
    // 言語のメニューでルールの言語に切り替えても同じ
    let (view, cx) = open(cx, "a.txt", "# c\nport = 1\n", |_| {});
    let config = crate::languages::current().by_name("Config").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&config, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, "jx");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "# c\nort = 1\n");
}

/// 定義ファイルを読み直して設定を当てると、開いているタブは同じ名前の新しい定義で色を付け直す
#[gpui_kit::test]
fn reloaded_definition_replaces_the_open_tab_language(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, ".env", "A=1\n", |_| {});
    let before = view.read_with(cx, |view, _| view.highlighted.clone());
    assert_eq!(before.name(), "Env");
    // 読み直した（中身は組み込みと同じでも、別の読み込みで作った定義になる）
    crate::languages::install(zz_core::syntax::Languages::builtin());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    let (document, highlighted) = view.read_with(cx, |view, _| {
        (view.document.language().clone(), view.highlighted.clone())
    });
    assert!(!highlighted.same_definition(&before));
    assert!(highlighted.same_definition(&document));
    assert_eq!(highlighted.name(), "Env");
    // 編集もできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "=1\n");
}

// MARK: 見出しの行の固定

#[gpui_kit::test]
fn header_row_stays_visible_when_scrolling(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 6), table);
    let body = view.read_with(cx, DocumentView::grid_body_rows);
    assert_eq!(body.first(), Some(&1), "1 行目は本体に並べない");
    assert_eq!(body.len(), 399);
    cx.update(|window, cx| {
        window.render_frame(cx);
        // 上から、列の番号・固定した 1 行目・2 行目
        let number = window.find(column_header_id(0)).bounds();
        let head = window.find(cell(0, 0)).bounds();
        let first = window.find(cell(1, 0)).bounds();
        assert!(number.origin.y + number.size.height <= head.origin.y);
        assert!(head.origin.y + head.size.height <= first.origin.y);
        assert_eq!(
            (number.origin.x, head.origin.x),
            (first.origin.x, first.origin.x)
        );
        assert_eq!(
            (number.size.width, head.size.width),
            (first.size.width, first.size.width),
            "見出しとセルの幅がそろう"
        );
        assert_eq!(head.size.height, first.size.height, "行の高さもそろう");
        // 行番号も同じ行に並ぶ
        let row_number = window.find(row_number_id(0)).bounds();
        assert_eq!(row_number.origin.y, head.origin.y);
        assert_eq!(row_number.origin.x + row_number.size.width, head.origin.x);
    });
    let top = cx.update(|window, _| window.find(cell(0, 0)).bounds());
    keys(cx, "G");
    assert_eq!(cursor(&view, cx), (399, 0));
    assert!(shows(cx, 399, 0));
    assert!(shows(cx, 0, 0), "1 行目は固定したまま");
    assert!(!shows(cx, 1, 0));
    assert_eq!(cx.update(|window, _| window.find(cell(0, 0)).bounds()), top);
    // 右へスクロールすると、見出しも一緒に動く
    keys(cx, "$");
    assert!(shows(cx, 0, 5) && shows(cx, 399, 5));
}

#[gpui_kit::test]
fn sticky_header_row_is_navigable_and_editable(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(cell(0, 1), cx));
    assert_eq!(cursor(&view, cx), (0, 1));
    keys(cx, "sname<esc>");
    assert_eq!(text(&view, cx), "a,name,c\nd,e,f\ng,h,i\nj,k,l\n");
    // 下の行と行き来できる
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "k");
    assert_eq!(cursor(&view, cx), (0, 1));
    cx.update(|window, cx| window.double_click(cell(0, 2), cx));
    assert_eq!(draft(&view, cx).as_deref(), Some("c"));
    // 行番号を押すと、その行を選ぶ
    keys(cx, "<esc>");
    cx.update(|window, cx| window.click(row_number_id(0), cx));
    assert_eq!(selection(&view, cx), Some((0, 0, 0, 2)));
}

#[gpui_kit::test]
fn single_row_table_has_only_header_row(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    assert_eq!(
        view.read_with(cx, DocumentView::grid_body_rows),
        [0usize; 0]
    );
    assert!(shows(cx, 0, 0));
    // 行を足すと、本体に並ぶ
    keys(cx, "ox<esc>");
    assert_eq!(text(&view, cx), "a,b\nx,\n");
    assert_eq!(view.read_with(cx, DocumentView::grid_body_rows), [1]);
    assert!(shows(cx, 1, 0));
}

// MARK: 絞り込み

/// 見出しと 5 行。`tokyo` で絞り込むと 1・3・5 行目が残る
const PEOPLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n";

fn body(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<usize> {
    view.read_with(cx, DocumentView::grid_body_rows)
}

fn filter_focused(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).grid_filter_focused(window, cx))
}

#[gpui_kit::test]
fn filter_shows_only_matching_rows(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.press(&primary("shift-f"), cx));
    cx.run_until_parked();
    assert!(filter_focused(&view, cx));
    keys(cx, "tokyo");
    assert_eq!(body(&view, cx), [1, 3, 5]);
    assert!(shows(cx, 0, 0), "見出しの行は残る");
    assert!(shows(cx, 3, 0) && !shows(cx, 2, 0));
    // 並んだ行は、すき間なく詰めて描く
    cx.update(|window, cx| {
        window.render_frame(cx);
        let first = window.find(cell(1, 0)).bounds();
        let second = window.find(cell(3, 0)).bounds();
        let gap = second.origin.y - (first.origin.y + first.size.height);
        assert!(gap <= gpui_kit::px(2.), "{gap:?}");
    });
    // Enter で表に戻る。条件はそのまま
    keys(cx, "<enter>");
    assert!(!filter_focused(&view, cx));
    keys(cx, "jj");
    assert_eq!(cursor(&view, cx), (3, 0), "隠れた行を飛ばす");
    keys(cx, "dd");
    assert_eq!(
        text(&view, cx),
        "name,city\nann,tokyo\nbob,osaka\ndan,kyoto\neve,tokyo\n"
    );
    assert_eq!(body(&view, cx), [1, 4]);
    assert_eq!(cursor(&view, cx), (4, 0));
    // 表での Esc は、絞り込みをやめない
    keys(cx, "<esc>");
    assert_eq!(
        view.read_with(cx, |view, _| view.grid_filter()).as_deref(),
        Some("tokyo")
    );
    // 入力欄での Esc で、絞り込みをやめて表に戻る
    cx.update(|window, cx| window.press(&primary("shift-f"), cx));
    cx.run_until_parked();
    assert!(filter_focused(&view, cx));
    keys(cx, "<esc>");
    assert!(!filter_focused(&view, cx));
    assert_eq!(body(&view, cx), [1, 2, 3, 4]);
    keys(cx, "k");
    assert_eq!(cursor(&view, cx), (3, 0));
}

#[gpui_kit::test]
fn filter_input_keys_do_not_reach_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ShowFilter);
    keys(cx, "city=osaka");
    assert_eq!(text(&view, cx), PEOPLE);
    assert_eq!(body(&view, cx), [2]);
    // 書きかけのセルは、入力欄を開くと確定する
    keys(cx, "<enter>jsx");
    act(cx, ShowFilter);
    assert_eq!(draft(&view, cx), None);
    assert_eq!(
        text(&view, cx),
        "name,city\nann,tokyo\nx,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n"
    );
}

#[gpui_kit::test]
fn filter_by_cell_value(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    cx.update(|window, cx| window.click(cell(4, 1), cx));
    act(cx, FilterByCell);
    assert_eq!(
        view.read_with(cx, |view, _| view.grid_filter()).as_deref(),
        Some("2=\"kyoto\"")
    );
    assert_eq!(body(&view, cx), [4]);
    assert_eq!(cursor(&view, cx), (4, 1));
    act(cx, HideFilter);
    assert_eq!(body(&view, cx), [1, 2, 3, 4, 5]);
    assert_eq!(
        view.read_with(cx, |view, _| view.grid_filter()).as_deref(),
        Some("")
    );
}

#[gpui_kit::test]
fn scrolls_to_filtered_row(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 6), table);
    keys(cx, "G");
    assert!(shows(cx, 399, 0));
    act(cx, ShowFilter);
    keys(cx, "r39");
    // 39 行目と 390〜399 行目が残り、カーソルのある行が見えている
    assert_eq!(body(&view, cx).len(), 11);
    assert_eq!(cursor(&view, cx), (399, 0));
    assert!(shows(cx, 39, 0) && shows(cx, 399, 0));
    // 条件を消すと、カーソルのある行が見えるところへ戻る
    keys(cx, "<esc>");
    assert_eq!(body(&view, cx).len(), 399);
    assert!(shows(cx, 399, 0));
}

#[gpui_kit::test]
fn right_click_column_header_selects_column(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.right_click(column_header_id(1), cx));
    assert_eq!(selection(&view, cx), Some((0, 1, 3, 1)));
    assert_eq!(cursor(&view, cx), (0, 1));
}

// MARK: 並べ替えの種類・絞り込みの OR と正規表現

#[gpui_kit::test]
fn sort_with_chosen_comparison(cx: &mut TestAppContext) {
    use super::grid::{SortAToZ, SortLongestFirst, SortNewestFirst};

    let table_text = "name,day\nbb,2026-02-01\nA,2025/12/31\nccc,2026-10-01\n";
    let (view, cx) = open(cx, "a.csv", table_text, table);
    keys(cx, "jl");
    act(cx, SortNewestFirst);
    assert_eq!(
        text(&view, cx),
        "name,day\nccc,2026-10-01\nbb,2026-02-01\nA,2025/12/31\n"
    );
    keys(cx, "h");
    act(cx, SortAToZ);
    assert_eq!(
        text(&view, cx),
        "name,day\nA,2025/12/31\nbb,2026-02-01\nccc,2026-10-01\n"
    );
    act(cx, SortLongestFirst);
    assert_eq!(
        text(&view, cx),
        "name,day\nccc,2026-10-01\nbb,2026-02-01\nA,2025/12/31\n"
    );
    act(cx, SortAscending);
    assert_eq!(
        text(&view, cx),
        "name,day\nA,2025/12/31\nbb,2026-02-01\nccc,2026-10-01\n"
    );
}

#[gpui_kit::test]
fn filter_with_or_and_regex(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, ShowFilter);
    keys(cx, "osaka OR kyoto");
    assert_eq!(body(&view, cx), [2, 4]);
    cx.update(|window, cx| window.press(&primary("a"), cx));
    keys(cx, "name:/^[ab]/");
    assert_eq!(body(&view, cx), [1, 2]);
    // 正しくない正規表現は、どの行にも合わない
    cx.update(|window, cx| window.press(&primary("a"), cx));
    keys(cx, "/(/");
    assert_eq!(body(&view, cx), [0usize; 0]);
}

// MARK: ステータスバー

#[gpui_kit::test]
fn status_bar_toggles_read_only_and_wrap(cx: &mut TestAppContext) {
    use zz_core::app::document::Access;

    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    let access = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.document.access());
    let wraps = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.wraps());
    assert_eq!(access(cx), Access::Editable);
    cx.update(|window, cx| window.click("read-only", cx));
    cx.run_until_parked();
    assert_eq!(access(cx), Access::ReadOnly);
    cx.update(|window, cx| window.click("read-only", cx));
    cx.run_until_parked();
    assert_eq!(access(cx), Access::Editable);
    let before = wraps(cx);
    cx.update(|window, cx| window.click("wrap", cx));
    cx.run_until_parked();
    assert_eq!(wraps(cx), !before);
}

#[gpui_kit::test]
fn table_view_hides_wrap_button(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("read-only").is_some());
        assert!(window.try_find("wrap").is_none());
    });
}

// MARK: クリップボード

#[gpui_kit::test]
fn yy_yanked_line_goes_to_clipboard(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jyy");
    assert_eq!(clipboard(cx).as_deref(), Some("def\n"));
}

#[gpui_kit::test]
fn p_pastes_text_copied_elsewhere(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.write_to_clipboard(ClipboardItem::new_string("xy".to_string()));
    // ウインドウに戻ってきたときに読む
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "axybc\n");
}

#[gpui_kit::test]
fn p_pastes_text_copied_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    // Insert モードで選んでコピー（エディタコンポーネントがクリップボードに書く）
    keys(cx, "i");
    view.update(cx, |view, cx| view.select(1..3, cx));
    act(cx, Copy);
    keys(cx, "<esc>0P");
    assert_eq!(text(&view, cx), "bcabc\n");
}

// MARK: カーソル

fn cursor_look(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(super::cursor::Look, bool)> {
    cx.update(|window, cx| view.read(cx).cursor_look(window, cx))
}

#[gpui_kit::test]
fn normal_mode_draws_own_block_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::cursor::Look::Block, true))
    );
}

#[gpui_kit::test]
fn visual_mode_draws_block_cursor_on_the_moving_end(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", |_| {});
    keys(cx, "lvl");
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::cursor::Look::Block, true))
    );
    let shown = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.state.read(cx).selected_range(), view.shown_cursor(cx))
        })
    };
    // エディタコンポーネントの選択は `c` の後ろまで。カーソルは `c` に描く
    assert_eq!(shown(&view, cx), (1..3, 2));
    keys(cx, "o");
    assert_eq!(shown(&view, cx), (1..3, 1));
    keys(cx, "<esc>Vj");
    assert_eq!(shown(&view, cx).1, 6);
}

#[gpui_kit::test]
fn selection_rows_follow_the_laid_out_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n\nij\n", |_| {});
    keys(cx, "lvjj");
    let spans = cx.update(|window, cx| {
        let view = view.read(cx);
        let state = view.state.read(cx);
        super::selection_corners::selection_spans(state, window, cx).unwrap_or_default()
    });
    // `bcd` と改行、`efgh` と改行、空の行の改行
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert!(spans[0].left > spans[1].left);
    assert_eq!(spans[1].left, spans[2].left);
    assert!(spans[2].right > spans[2].left);
    assert!(spans[1].right > spans[2].right);
}

#[gpui_kit::test]
fn selection_rows_are_found_when_scrolled_past_the_first_line(cx: &mut TestAppContext) {
    let text = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    keys(cx, "Gkvk");
    let spans = cx.update(|window, cx| {
        let state = view.read(cx).state.read(cx);
        super::selection_corners::selection_spans(state, window, cx)
    });
    assert_eq!(spans.map(|spans| spans.len()), Some(2));
}

#[gpui_kit::test]
fn insert_mode_leaves_blink_to_editor_but_draws_expand(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Blink;
    });
    keys(cx, "i");
    assert_eq!(cursor_look(&view, cx), None);
    let (view, cx) = open(cx, "b.txt", "abc\n", |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Expand;
    });
    keys(cx, "i");
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::cursor::Look::Line, true))
    );
}

// MARK: マウスで本文を押す

#[gpui_kit::test]
fn normal_mode_click_past_eol_draws_cursor_on_last_char(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    let bounds = view.read_with(cx, |view, cx| view.state.read(cx).input_bounds());
    let past_end = gpui_kit::point(
        bounds.right() - gpui_kit::px(4.),
        bounds.top() + gpui_kit::px(4.),
    );
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(past_end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    // エディタコンポーネントは行末（改行の上）に置くが、描くのは Vim が戻す先の `c`
    let placed_and_shown = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.state.read(cx).cursor(), view.shown_cursor(cx))
        })
    };
    assert_eq!(placed_and_shown(&view, cx), (3, 2));

    cx.simulate_mouse_up(past_end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(placed_and_shown(&view, cx), (2, 2));
}

// MARK: ファイルの保存・開き直し・アクセス権（外界は記憶だけの MemoryHost）

/// 開いたときの改行コード（CRLF）で書き戻す
#[gpui_kit::test]
fn saving_writes_back_with_the_original_line_ending(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"ab\r\ncd\r\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"b\r\ncd\r\n".to_vec()));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    let (text, error) = message(&view, cx);
    assert!(text.starts_with("Saved"), "{text}");
    assert!(!error);
}

/// 保存する文字コードを変えると、その文字コードで書く
#[gpui_kit::test]
fn saving_after_changing_the_encoding_converts_the_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "あ\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(
                zz_core::app::document::DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(vec![0x82, 0xA0, b'\n']));
}

/// 書けなければ、変更は保存していないまま残り、エラーとして知らせる
#[gpui_kit::test]
fn failed_save_keeps_the_changes_and_reports_an_error(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/locked.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/locked.txt", |_| {});
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/locked.txt"), Some(b"abc\n".to_vec()));
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    let (text, error) = message(&view, cx);
    assert!(text.starts_with("Cannot save"), "{text}");
    assert!(error);
}

/// 表せない文字があれば保存しない（`Shift_JIS` に絵文字）
#[gpui_kit::test]
fn unrepresentable_characters_are_not_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "😀\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(
                zz_core::app::document::DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some("😀\n".as_bytes().to_vec()));
    assert!(message(&view, cx).1);
}

#[gpui_kit::test]
fn permissions_are_changed_through_the_file_menu(cx: &mut TestAppContext) {
    use super::FileAction;
    let host = Arc::new(MemoryHost::default().with_file("/w/run.sh", "echo\n"));
    let (view, cx) = open_in(cx, &host, "/w/run.sh", |_| {});
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.file_mode);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o644)));
    let act_on_file = |action, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.file_action(action, window, cx)));
        cx.run_until_parked();
    };
    act_on_file(FileAction::ToggleExecutable, cx);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o755)));
    act_on_file(FileAction::SetMode(FileMode::from_bits(0o600)), cx);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o600)));
    assert_eq!(
        crate::host::Host::file_mode(host.as_ref(), std::path::Path::new("/w/run.sh")).ok(),
        Some(FileMode::from_bits(0o600))
    );
}

/// 文字コードを指定して開き直す（保存していない変更がなければ確かめない）
#[gpui_kit::test]
fn reopening_with_an_encoding_reads_the_file_again(cx: &mut TestAppContext) {
    use super::FileAction;
    // 「あいa」の Shift_JIS（5 バイト）
    let host =
        Arc::new(MemoryHost::default().with_bytes("/w/sjis.txt", &[0x82, 0xA0, 0x82, 0xA2, b'a']));
    let (view, cx) = open_in(cx, &host, "/w/sjis.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_action(FileAction::Reopen(TextEncoding::ShiftJis), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&view, cx), "あいa");
    assert_eq!(
        view.read_with(cx, |view, _| view.document.encoding()),
        TextEncoding::ShiftJis
    );
    // UTF-16 としては読めない（奇数のバイト数）ので、知らせて元のまま
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_action(FileAction::Reopen(TextEncoding::Utf16Le), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&view, cx), "あいa");
    assert!(message(&view, cx).1);
}

/// `:r ファイル` は、今のファイルのフォルダから読んで次の行に差し込む
#[gpui_kit::test]
fn read_command_inserts_a_file_below_the_cursor(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "one\ntwo\n")
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r other.txt<enter>");
    assert_eq!(text(&view, cx), "one\ninserted\ntwo\n");
    keys(cx, ":r missing.txt<enter>");
    assert_eq!(text(&view, cx), "one\ninserted\ntwo\n");
    assert!(message(&view, cx).1);
}

// MARK: 元に戻す / やり直す

/// Vim の `u` で元に戻すと、カーソルは変わり始めた所へ動く（エディタコンポーネントは動かさない）
#[gpui_kit::test]
fn undo_moves_the_cursor_to_the_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nxyz\nthree\n", |_| {});
    keys(cx, "jdd");
    assert_eq!(text(&view, cx), "one\nthree\n");
    keys(cx, "gg");
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\nxyz\nthree\n");
    assert_eq!(text_cursor(&view, cx), 4, "消した行の頭");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `x` を元に戻す・やり直すと、どちらもその文字の位置へ動く
#[gpui_kit::test]
fn undo_and_redo_follow_a_character_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jlx");
    assert_eq!(text(&view, cx), "abc\ndf\n");
    keys(cx, "gg");
    keys(cx, "u");
    assert_eq!(text_cursor(&view, cx), 5);
    keys(cx, "gg<c-r>");
    assert_eq!(text(&view, cx), "abc\ndf\n");
    assert_eq!(text_cursor(&view, cx), 5);
}

// MARK: 開き直したあとの「保存していない」・読み取り専用・保存して閉じる・列の色

/// 文字コードを指定して開き直しても、中身はファイルと同じなので「保存していない」にはしない
#[gpui_kit::test]
fn reopening_with_an_encoding_leaves_the_tab_saved(cx: &mut TestAppContext) {
    use super::FileAction;
    let host = Arc::new(MemoryHost::default().with_bytes("/w/sjis.txt", &[0x82, 0xA0, 0x82, 0xA2]));
    let (view, cx) = open_in(cx, &host, "/w/sjis.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_action(FileAction::Reopen(TextEncoding::ShiftJis), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "あい");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    // そのあとの編集は「保存していない」にする
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// `:e!` で変更を捨てて読み直すと、「保存していない」ではなくなる
#[gpui_kit::test]
fn revert_discards_changes_and_leaves_the_tab_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "abc\n");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// Vim を使わないとき、読み取り専用なら打った文字も貼り付けも入らない
#[gpui_kit::test]
fn read_only_blocks_typing_and_pasting_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |config| {
        config.vim.enabled = false;
    });
    act(cx, super::ToggleReadOnly);
    keys(cx, "xyz<enter><bs>");
    assert_eq!(text(&view, cx), "abc\n");
    cx.write_to_clipboard(ClipboardItem::new_string("P".to_string()));
    cx.update(|window, cx| window.press(&clipboard_key("v"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\n");
    // 戻すと打てる
    act(cx, super::ToggleReadOnly);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "xabc\n");
}

/// Insert モードのまま読み取り専用にしても、打った文字は入らない
#[gpui_kit::test]
fn read_only_blocks_typing_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "i");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    act(cx, super::ToggleReadOnly);
    keys(cx, "xyz");
    assert_eq!(text(&view, cx), "abc\n");
}

/// 読み取り専用なら、`:r` と `:{範囲}!` もテキストを変えない（知らせて止める。外部コマンドも動かさない）
#[gpui_kit::test]
fn read_only_blocks_ex_commands_that_edit(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "b\na\n")
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    act(cx, super::ToggleReadOnly);
    keys(cx, ":r other.txt<enter>");
    assert_eq!(text(&view, cx), "b\na\n");
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    // 止めたら、コマンドラインは閉じて Normal モードに戻る
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, ":%!sort<enter>");
    keys(cx, ":r !date<enter>");
    assert_eq!(
        host.commands(),
        Vec::<String>::new(),
        "外部コマンドを動かさない"
    );
    assert_eq!(text(&view, cx), "b\na\n");
    // `:!`（出力を知らせるだけ）は動かす
    keys(cx, ":!date<enter>");
    assert_eq!(host.commands(), ["date"]);
}

/// 読み取り専用でも、Vim を通さない Shell の置き換え（開き直し）は通す
#[gpui_kit::test]
fn read_only_still_lets_the_file_be_reloaded(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |config| {
        config.vim.enabled = false;
    });
    keys(cx, "x");
    act(cx, super::ToggleReadOnly);
    cx.update(|window, cx| view.update(cx, |view, cx| view.revert(window, cx)));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\n");
}

/// 保存先のあるファイルの `:wq` は、保存して閉じる
#[gpui_kit::test]
fn write_quit_saves_and_closes_a_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    let closes = count_close_requests(&view, cx);
    keys(cx, "x:wq<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(closes.get(), 1);
}

/// 書けないファイルの `:wq` は、保存できないので閉じない
#[gpui_kit::test]
fn write_quit_keeps_the_tab_when_saving_fails(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/locked.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/locked.txt", |_| {});
    let closes = count_close_requests(&view, cx);
    keys(cx, "x:wq<enter>");
    assert_eq!(host.bytes("/w/locked.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(closes.get(), 0);
    assert!(message(&view, cx).1);
    keys(cx, ":x<enter>");
    assert_eq!(closes.get(), 0);
}

/// スクラッチパッドの `:wq` は、保存先を選んで保存し終えてから閉じる。選ぶのをやめたら閉じない
#[gpui_kit::test]
fn write_quit_on_scratch_closes_after_the_save_dialog(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "memo\n");
    let closes = count_close_requests(&view, cx);
    // やめる
    keys(cx, ":wq<enter>");
    assert!(cx.did_prompt_for_new_path());
    assert_eq!(closes.get(), 0, "保存先を選ぶ前には閉じない");
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(closes.get(), 0);
    // 選ぶ
    keys(cx, ":x<enter>");
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(closes.get(), 1);
}

/// CSV の列の色は、配色（明るい / 暗い）の切り替えと設定の `theme.csv_palette` に付いてくる
#[gpui_kit::test]
fn column_colors_follow_the_appearance_and_the_palette(cx: &mut TestAppContext) {
    use crate::highlight::ColumnColors;
    use zz_core::config::{Appearance, Color, Palette};
    let (view, cx) = open(cx, "a.csv", TABLE, colored);
    let colors =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.column_colors.clone());
    let apply = |appearance, cx: &mut VisualTestContext| {
        let mut config = AppConfig::default();
        colored(&mut config);
        config.theme.appearance = appearance;
        cx.update(|window, cx| crate::theme::apply(&config, window, cx));
        cx.run_until_parked();
    };
    apply(Appearance::Light, cx);
    assert_eq!(colors(cx), ColumnColors::new(false, None));
    apply(Appearance::Dark, cx);
    assert_eq!(colors(cx), ColumnColors::new(true, None));
    // 設定の色
    let palette = Palette::new(vec![Color::parse("#112233").unwrap()]).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            colored(&mut config);
            config.theme.csv_palette = Some(palette.clone());
            view.set_config(config, window, cx);
        });
    });
    assert_eq!(colors(cx), ColumnColors::new(true, Some(&palette)));
    // 編集もできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 入力欄の案内（プレースホルダ）は、設定を読み直したときに今の言語で入れ直す
#[gpui_kit::test]
fn placeholders_are_set_again_when_the_config_is_reloaded(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let placeholders =
        |cx: &mut VisualTestContext| view.read_with(cx, super::DocumentView::placeholders);
    let fresh = placeholders(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.overwrite_placeholders(window, cx);
        });
    });
    assert!(
        placeholders(cx)
            .iter()
            .all(|placeholder| placeholder == "stale")
    );
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            table(&mut config);
            view.set_config(config, window, cx);
        });
    });
    assert_eq!(placeholders(cx), fresh);
}

// MARK: 外部コマンド

/// `:r !` で外部コマンドを動かし、その結果をテストが渡す（外部コマンドは記憶だけの外界が受ける）
#[gpui_kit::test]
fn read_command_inserts_the_command_output(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r !echo hi<enter>");
    assert_eq!(host.commands(), ["echo hi"]);
    assert!(host.finish_command(0, Ok("hi\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\nhi\n");
    // 失敗はエラーとして知らせ、テキストは変えない
    keys(cx, ":r !nope<enter>");
    assert!(host.finish_command(1, Err("not found".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\nhi\n");
    let (shown, error) = message(&view, cx);
    assert!(error && shown.contains("not found"), "{shown}");
}

/// 次のコマンドを動かすと、前のコマンドは止まり、その結果は当たらない
#[gpui_kit::test]
fn a_new_command_replaces_the_running_one(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r !first<enter>");
    keys(cx, ":r !second<enter>");
    // 前のコマンドを待っていた側は、もういない（捨てられて、プロセスも止まる）
    assert!(!host.finish_command(0, Ok("first\n".to_string())));
    assert!(host.finish_command(1, Ok("second\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\nsecond\n");
}

// MARK: AI（コマンドは記憶だけの外界が受け、結果はテストが渡す）

/// AI のバーの今の段階
fn ai_stage(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> zz_core::app::ai::Stage {
    view.read_with(cx, |view, _| view.ai.stage().clone())
}

/// AI のバーを開いて指示を打ち、Enter で頼む
fn ask_ai(cx: &mut VisualTestContext, instruction: &str) {
    act(cx, super::ShowAi);
    cx.update(|window, cx| window.input(instruction, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.press("enter", cx));
    cx.run_until_parked();
}

/// 書き換えの返事は確認に出し、Cmd-Enter（Linux は Ctrl-Enter）で当てる
#[gpui_kit::test]
fn ai_rewrite_is_reviewed_then_applied(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\nb,2\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "uppercase");
    let commands = host.commands();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(commands[0].starts_with("claude -p"), "{commands:?}");
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(
        prompt.contains("uppercase") && prompt.contains("a,1"),
        "{prompt}"
    );
    assert!(matches!(ai_stage(&view, cx), Stage::Running { .. }));
    assert!(host.finish_command(0, Ok("<edit>\nA,1\nB,2\n</edit>".to_string())));
    cx.run_until_parked();
    assert!(matches!(ai_stage(&view, cx), Stage::Reviewing { .. }));
    // 当てるまではテキストは変わらない
    assert_eq!(text(&view, cx), "a,1\nb,2\n");
    cx.update(|window, cx| window.press(&primary("enter"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "A,1\nB,2\n");
}

/// 質問の答えはバーに出し、テキストは変えない
#[gpui_kit::test]
fn ai_answer_does_not_change_the_text(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\nb,2\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "how many rows?");
    assert!(host.finish_command(0, Ok("<answer>\n2 rows\n</answer>".to_string())));
    cx.run_until_parked();
    assert!(matches!(ai_stage(&view, cx), Stage::Answered(answer) if answer.contains("2 rows")));
    assert_eq!(text(&view, cx), "a,1\nb,2\n");
}

/// 待っている間にバーを閉じると取り消す（コマンドは止まり、あとから結果が来ても当たらない）
#[gpui_kit::test]
fn hiding_the_ai_bar_cancels_the_running_command(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "uppercase");
    act(cx, super::HideAi);
    assert_eq!(ai_stage(&view, cx), Stage::Hidden);
    assert!(!host.finish_command(0, Ok("<edit>\nA,1\n</edit>".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,1\n");
}
