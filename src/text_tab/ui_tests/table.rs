//! テキストのタブの表（CSV / TSV）: 表を出す・しまう、キーで動かす・書く・元に戻す、Vim を切ったとき、読み取り専用、
//! `:B11`、絞り込み・並べ替えのバー、検索バー、マウス、ショートカット、ステータスバー、保存と読み直し、設定。
//!
//! 表の状態機械そのものの仕様は `zz-core` のテストにある。ここでは、テキストのタブとのつなぎ込みを確かめる。表の部品の
//! 細かい動き（セルの入力欄・マウス・配置・各バー・フォーカス）は `table/` の下のファイルに分けてある。

mod a1;
mod basic;
mod column_lines;
mod column_widths;
#[cfg(not(target_os = "macos"))]
mod control_keys;
mod filter;
mod focus;
mod frozen_columns;
mod header_row;
mod search_cells;
mod sort_bar;

use std::sync::Arc;

use gpui_kit::base::input::Copy;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, DocumentEvent, LanguageChoice};
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::sheet::CellPos;
use zz_core::sheet::found::Hit;
use zz_core::vim::{ModeKind, Toggle, VimOption};

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{file_text, message, mode, open_path, text};
use crate::actions::{OpenFilter, OpenSort, ToggleReadOnly, ToggleSearchEverywhere, ToggleTable};
use crate::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::table_pane::{SortAscending, TABLE_ID, TableOwner as _, TablePane, cell_id};
use crate::test_support::{act, clipboard, clipboard_key, input, keys, press, primary, render};

const PATH: &str = "/w/a.csv";

const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n";

const PEOPLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n";

/// 編集を止めたときの知らせ
const READ_ONLY: &str = "Cannot edit: the tab is read-only";

/// テキストのタブで CSV のファイルを、テキストのまま開く（`configure` で設定を変える）
fn open_csv<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let mut config = text_pane_config();
    config.csv.table = false;
    configure(&mut config);
    let host = Arc::new(MemoryHost::default().with_file(PATH, text));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    (host, tab, cx)
}

/// テキストのタブで CSV のファイルを開く（表で見せる設定の既定のまま。表で開く）
fn open_table<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let mut config = text_pane_config();
    configure(&mut config);
    let host = Arc::new(MemoryHost::default().with_file(PATH, text));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    assert!(shows_table(&tab, cx), "{}", summary(&tab, cx));
    (host, tab, cx)
}

/// セッションから戻した無題のタブ（付帯情報 `snapshot`・テキスト `text`）を、テキストのタブで開く
fn open_restored<'a>(
    cx: &'a mut TestAppContext,
    snapshot: zz_core::app::document::Snapshot,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let session = Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot,
            text: Some(text.into()),
            cursor: 0,
            top_line: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 表にしていたタブの付帯情報（`change` で、さらに変える）
fn table_snapshot(
    change: impl FnOnce(&mut Document, &AppConfig),
) -> zz_core::app::document::Snapshot {
    let config = text_pane_config();
    let mut document = Document::untitled();
    let csv = crate::languages::current()
        .by_name("CSV")
        .expect("a built-in language");
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    change(&mut document, &config);
    document.snapshot()
}

/// Vim を使わない
fn plain(config: &mut AppConfig) {
    config.keymap = KeyStyle::Plain;
}

fn shows_table(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    tab.read_with(cx, |tab, _| tab.shows_table())
}

/// 表の今の様子を、表（[`TablePane`]）の読み口で読む。表を出していなければ `None`
fn read_table<R>(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&TablePane, &App) -> R,
) -> Option<R> {
    tab.read_with(cx, |tab, cx| {
        tab.table().map(|pane| read(pane.read(cx), cx))
    })
}

/// 表のカーソル（行・列）
fn cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (usize, usize) {
    read_table(tab, cx, |pane, _| pane.cursor_cell()).expect("the table is shown")
}

/// 書いているセルの入力欄の中身（書いていなければ `None`）
fn draft(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    read_table(tab, cx, TablePane::draft).flatten()
}

/// 表のモード
fn table_mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    read_table(tab, cx, |pane, _| pane.mode()).expect("the table is shown")
}

/// テキストのカーソル（テキストの頭からのバイト）
fn text_cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, |tab, _| tab.text_cursor())
}

/// ステータスバーの位置
fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

fn cell(row: usize, column: usize) -> gpui_kit::ElementId {
    cell_id(CellPos::new(row, column))
}

/// 選んでいるセルの範囲（上・左・下・右）
fn selection(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize, usize)> {
    read_table(tab, cx, |pane, _| pane.selected_rect()).flatten()
}

/// 本体に並べている行（固定した見出しの行を除く）
fn body(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<usize> {
    read_table(tab, cx, TablePane::body_rows).unwrap_or_default()
}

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

/// 付帯情報の言語の選び方（ステータスバーの言語のメニューと同じ）で、`language` の表かテキストを選ぶ
fn choose(tab: &Entity<TextTab>, cx: &mut VisualTestContext, language: &str, table: bool) {
    let language = crate::languages::current()
        .by_name(language)
        .expect("a built-in language");
    let choice = LanguageChoice::of(&language, table);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

// MARK: 表を出す・しまう

/// 表を出すと、テキストのカーソルがあったセルから始め、しまうと、表のカーソルがあったセルの頭から続ける
#[gpui_kit::test]
fn toggle_table_switches_between_table_and_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, TABLE, |_| {});
    assert!(!shows_table(&tab, cx));
    keys(cx, "jll");
    act(cx, ToggleTable);
    assert!(shows_table(&tab, cx));
    assert_eq!(cursor(&tab, cx), (1, 1), "テキストのカーソルがあったセル");
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(TABLE_ID).is_some(), "表を描く");
    });
    keys(cx, "jsxyz<esc>");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,xyz,i\nj,k,l\n");
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,yz,i\nj,k,l\n");
}

/// 表をしまうと、テキストのカーソルは、表を出したときのセルの中の位置に戻る
#[gpui_kit::test]
fn closing_the_table_keeps_the_position_within_the_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, "abc,defg\nhij,klmn\n", |_| {});
    // 2 行目の 2 列目の 3 文字目（m）
    keys(cx, "jfm");
    act(cx, ToggleTable);
    assert_eq!(cursor(&tab, cx), (1, 1));
    act(cx, ToggleTable);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "abc,defg\nhij,kln\n");
}

/// ステータスバーの言語のメニューで、表か、色分けしたテキスト（Text View）かを選べる
#[gpui_kit::test]
fn the_language_menu_chooses_table_or_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    choose(&tab, cx, "CSV", false);
    assert!(!shows_table(&tab, cx));
    keys(cx, "x");
    assert_eq!(text(&tab, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    choose(&tab, cx, "CSV", true);
    assert!(shows_table(&tab, cx));
    // TSV にすると、タブで区切った表になる
    choose(&tab, cx, "TSV", true);
    assert!(shows_table(&tab, cx));
    keys(cx, "ggsx<esc>");
    assert_eq!(text(&tab, cx), "x\nd,e,f\ng,h,i\nj,k,l\n");
}

/// 表にしていたタブは、セッションから戻すと表で開き、残したカーソルのセルにいる
#[gpui_kit::test]
fn a_table_tab_restored_from_the_session_opens_the_table(cx: &mut TestAppContext) {
    let config = text_pane_config();
    let mut document = Document::untitled();
    let csv = crate::languages::current()
        .by_name("CSV")
        .expect("a built-in language");
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    // 3 行目の 2 列目（h）にカーソルがあった
    let session = Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot: document.snapshot(),
            text: Some(TABLE.into()),
            cursor: "a,b,c\nd,e,f\ng,".len(),
            top_line: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(session), config);
    let tab = selected_tab(&workspace, cx);
    assert!(shows_table(&tab, cx));
    assert_eq!(cursor(&tab, cx), (2, 1));
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// パレットの「Toggle Table View」でも、表とテキストを切り替える
#[gpui_kit::test]
fn the_palette_toggles_the_table(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    act(cx, ToggleSearchEverywhere);
    input(cx, ">table: toggle");
    press(cx, "enter");
    assert!(!shows_table(&tab, cx), "{}", summary(&tab, cx));
    act(cx, ToggleSearchEverywhere);
    input(cx, ">table: toggle");
    press(cx, "enter");
    assert!(shows_table(&tab, cx), "{}", summary(&tab, cx));
}

/// パレットの言語の選び方でも、表か、色分けしたテキスト（Text View）かを選べる
#[gpui_kit::test]
fn the_palette_language_chooses_table_or_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, TABLE, |_| {});
    act(cx, ToggleSearchEverywhere);
    input(cx, ">language: csv");
    press(cx, "enter");
    assert!(shows_table(&tab, cx), "{}", summary(&tab, cx));
    assert_eq!(message(&tab, cx), None, "使えないとは知らせない");
    act(cx, ToggleSearchEverywhere);
    input(cx, ">language: csv (text view)");
    press(cx, "enter");
    assert!(!shows_table(&tab, cx), "{}", summary(&tab, cx));
}

/// CSV / TSV でなければ、表にできないと知らせる
#[gpui_kit::test]
fn only_csv_and_tsv_can_be_tables(cx: &mut TestAppContext) {
    let mut config = text_pane_config();
    config.csv.table = false;
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TABLE));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Only CSV / TSV can be shown as a table")
    );
}

// MARK: キーで動かす・書く・元に戻す

#[gpui_kit::test]
fn vim_keys_move_and_write_a_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jl");
    assert_eq!(cursor(&tab, cx), (1, 1));
    keys(cx, "kh");
    assert_eq!(cursor(&tab, cx), (0, 0));
    keys(cx, "jli");
    assert_eq!(table_mode(&tab, cx), ModeKind::Insert);
    assert_eq!(draft(&tab, cx).as_deref(), Some("e"));
    keys(cx, "x<esc>");
    assert_eq!(text(&tab, cx), "a,b,c\nd,xe,f\ng,h,i\nj,k,l\n");
    assert_eq!(table_mode(&tab, cx), ModeKind::Normal);
    assert_eq!(draft(&tab, cx), None);
    // Enter で決めると、下のセルを書き始める
    keys(cx, "sy<enter>");
    assert_eq!(text(&tab, cx), "a,b,c\nd,y,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (2, 1));
    assert_eq!(draft(&tab, cx).as_deref(), Some("h"));
}

/// `dd` で行を消し、`u` 1 回で戻る（表の編集は、元に戻す 1 回分）。`Ctrl-R` でやり直す
#[gpui_kit::test]
fn dd_deletes_a_row_and_u_brings_it_back_in_one_step(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jldd");
    assert_eq!(text(&tab, cx), "a,b,c\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (1, 1));
    keys(cx, "u");
    assert_eq!(text(&tab, cx), TABLE);
    assert_eq!(cursor(&tab, cx).0, 1, "戻した行へ付いていく");
    keys(cx, "<c-r>");
    assert_eq!(text(&tab, cx), "a,b,c\ng,h,i\nj,k,l\n");
}

/// セルを書いて決めたのも、`u` 1 回で戻る
#[gpui_kit::test]
fn u_undoes_a_written_cell_in_one_step(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "sxyz<esc>");
    assert_eq!(text(&tab, cx), "xyz,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), TABLE);
}

/// `yy` で行を写し、`p` で下に貼る
#[gpui_kit::test]
fn yy_and_p_copy_a_row_below(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "yyjp");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\na,b,c\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (2, 0));
}

/// Vim を切っていれば、矢印で動き、文字を打つとセルを書き始める（中身を置き換える）
#[gpui_kit::test]
fn without_vim_arrows_move_and_typing_starts_writing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, plain);
    keys(cx, "<down>x");
    assert_eq!(draft(&tab, cx).as_deref(), Some("x"), "中身を置き換える");
    keys(cx, "y<enter>");
    assert_eq!(text(&tab, cx), "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (2, 0));
    assert_eq!(draft(&tab, cx), None, "続けては書かない");
    // Esc は書いたものを捨てる
    keys(cx, "zzz<esc>");
    assert_eq!(text(&tab, cx), "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n");
}

/// 表を出している間に打った文字は、表が受け、テキストに直には入らない（Vim を切っていても）
#[gpui_kit::test]
fn without_vim_keys_do_not_reach_the_text_directly(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, plain);
    keys(cx, "<right><right>");
    assert_eq!(cursor(&tab, cx), (0, 2));
    assert_eq!(text(&tab, cx), TABLE);
}

/// セルを押すと、そのセルへ動く
#[gpui_kit::test]
fn clicking_a_cell_moves_there(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    cx.run_until_parked();
    assert_eq!(cursor(&tab, cx), (2, 1));
    // 押したあとも、キーは表が受ける
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

// MARK: 読み取り専用（テキストを変える入口ごとに止まることは `read_only_entries`）

#[gpui_kit::test]
fn read_only_does_not_open_the_sort_bar(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, ToggleReadOnly);
    act(cx, OpenSort);
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.sort_open()),
        Some(false)
    );
    assert_eq!(message(&tab, cx).as_deref(), Some(READ_ONLY));
}

/// 読み取り専用でも、動く・選ぶ・写すはできる
#[gpui_kit::test]
fn read_only_still_moves_selects_and_copies(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    act(cx, ToggleReadOnly);
    keys(cx, "jvl");
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("d\te"));
    assert_eq!(text(&tab, cx), TABLE);
}

// MARK: コマンドライン

/// `:` とセルの名前で、そのセルへ動く。コマンドラインは閉じ、テキストのカーソルもそのセルの頭に置く
#[gpui_kit::test]
fn colon_and_a_cell_name_go_to_the_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, ":C3");
    assert_eq!(mode(&tab, cx), ModeKind::CommandLine);
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), (2, 2));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(message(&tab, cx), None);
    assert_eq!(text_cursor(&tab, cx), "a,b,c\nd,e,f\n".len() + "g,h,".len());
    assert_eq!(position(&tab, cx), "C3");
}

/// コマンドラインを決める Ctrl-M でも、セルの名前を表が読む
#[gpui_kit::test]
fn ctrl_m_also_reads_a_cell_name(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, ":B4<c-m>");
    assert_eq!(cursor(&tab, cx), (3, 1));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// 表のコマンドでなければテキストの Vim が受け、表はテキストのカーソルが動いた先へ付いていく
#[gpui_kit::test]
fn other_commands_go_to_the_text_vim(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, ":3<enter>");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), (2, 0));
    keys(cx, ":%s/g/z/<enter>");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\nz,h,i\nj,k,l\n");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\n,h,i\nj,k,l\n");
}

/// `:w` で、表で書いた中身をファイルに書く
#[gpui_kit::test]
fn colon_w_saves_the_table_edits(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jlsxyz<esc>:w<enter>");
    cx.run_until_parked();
    assert_eq!(
        file_text(&host, PATH).as_deref(),
        Some("a,b,c\nd,xyz,f\ng,h,i\nj,k,l\n")
    );
    assert!(!tab.read_with(cx, |tab, _| tab.has_unsaved_changes()));
    assert!(shows_table(&tab, cx), "表のまま");
}

/// 末尾に改行を足す設定なら、表で見ている CSV も、テキストの末尾に足して書く（末尾の改行の後ろは行にしないので、
/// 表の行は増えない）
#[gpui_kit::test]
fn a_csv_shown_as_a_table_gets_a_final_newline(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_table(cx, "a,b\nc,d", |config| {
        config.files.final_newline = zz_core::config::FinalNewline::Add;
    });
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(file_text(&host, PATH).as_deref(), Some("a,b\nc,d\n"));
    assert!(shows_table(&tab, cx), "表のまま");
    render(cx);
    let (second, third) = cx.update(|window, _| {
        (
            window.try_find(cell(1, 0)).is_some(),
            window.try_find(cell(2, 0)).is_some(),
        )
    });
    assert!(second && !third, "{}", summary(&tab, cx));
}

// MARK: 絞り込み・並べ替え

#[gpui_kit::test]
fn the_filter_bar_shows_only_matching_rows(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenFilter);
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            tab.read(cx)
                .table()
                .is_some_and(|pane| pane.read(cx).filter_focused(window, cx))
        })
    };
    assert!(focused(cx));
    keys(cx, "tokyo");
    assert_eq!(
        read_table(&tab, cx, TablePane::body_rows),
        Some(vec![1, 3, 5])
    );
    assert_eq!(text(&tab, cx), PEOPLE, "打った文字はテキストに入らない");
    // Enter で表に戻る。条件はそのまま
    keys(cx, "<enter>");
    assert!(!focused(cx));
    keys(cx, "jj");
    assert_eq!(cursor(&tab, cx), (3, 0), "隠れた行を飛ばす");
    // 入力欄での Esc で、絞り込みをやめる
    act(cx, OpenFilter);
    keys(cx, "<esc>");
    assert_eq!(
        read_table(&tab, cx, TablePane::body_rows),
        Some(vec![1, 2, 3, 4, 5])
    );
}

/// 並べ替えバーの Enter で、すべての鍵で 1 回で並べ替えて知らせる。元に戻すのも 1 回
#[gpui_kit::test]
fn the_sort_bar_sorts_by_all_keys_in_one_undoable_edit(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, OpenSort);
    keys(cx, "B -A<enter>");
    cx.run_until_parked();
    assert_eq!(
        text(&tab, cx),
        "name,city\ndan,kyoto\nbob,osaka\neve,tokyo\ncid,tokyo\nann,tokyo\n",
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Sorted by B, then A (Descending)")
    );
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.sort_open()),
        Some(false)
    );
    keys(cx, "u");
    assert_eq!(text(&tab, cx), PEOPLE);
}

/// 並べ替えのメニュー（アクション）は、カーソルのある列で並べ替える。見出しの行は動かさない
#[gpui_kit::test]
fn sort_ascending_sorts_by_the_cursor_column(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "name,n\nb,10\na,9\nc,100\n", |_| {});
    keys(cx, "jl");
    act(cx, SortAscending);
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "name,n\na,9\nb,10\nc,100\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "name,n\nb,10\na,9\nc,100\n");
}

// MARK: 検索

/// 表の `/` で検索バーを開き、打つたびに一致のセルへ動く。バーを閉じたら、キーは表に戻る
#[gpui_kit::test]
fn slash_moves_to_the_matching_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "/h");
    assert_eq!(cursor(&tab, cx), (2, 1), "打つたびに探す");
    keys(cx, "<esc>");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// 検索バーの一致を含むセルを塗り、選んでいる一致のセルを強く塗る。次へで動く
#[gpui_kit::test]
fn matching_cells_are_colored(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, PEOPLE, |_| {});
    act(cx, crate::actions::OpenFind);
    keys(cx, "tokyo");
    render(cx);
    assert_eq!(
        read_table(&tab, cx, TablePane::found_cells),
        Some(vec![
            (1, 1, Hit::Current),
            (3, 1, Hit::Match),
            (5, 1, Hit::Match)
        ])
    );
    assert_eq!(cursor(&tab, cx), (1, 1));
    keys(cx, "<enter>");
    assert_eq!(cursor(&tab, cx), (3, 1));
    render(cx);
    assert_eq!(
        read_table(&tab, cx, TablePane::found_cells),
        Some(vec![
            (1, 1, Hit::Match),
            (3, 1, Hit::Current),
            (5, 1, Hit::Match)
        ])
    );
}

/// 表の `/` で開くのも 2 行のバー。Tab で置換欄へ移り、すべて置換できる（表はテキストの変化から作り直る）
#[gpui_kit::test]
fn the_table_slash_opens_the_two_row_bar_and_replaces_all(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "/e");
    render(cx);
    let two_rows = cx.update(|window, _| {
        let pattern = window.find(PATTERN_ID).bounds();
        window
            .try_find(REPLACEMENT_ID)
            .is_some_and(|replacement| replacement.bounds().top() >= pattern.bottom())
    });
    assert!(two_rows, "置換欄は検索欄の下の行");
    press(cx, "tab");
    keys(cx, "E");
    assert_eq!(
        cx.update(|window, cx| tab.read(cx).find().fields(window, cx)),
        (Some("replacement"), "e".into(), "E".into())
    );
    crate::test_support::click(cx, "replace-all");
    assert_eq!(text(&tab, cx), "a,b,c\nd,E,f\ng,h,i\nj,k,l\n");
    assert!(shows_table(&tab, cx), "{}", summary(&tab, cx));
}

// MARK: ショートカット

/// 表のときだけ効くショートカット（コピー・貼り付け・元に戻す・やり直す・すべてを選ぶ）
#[gpui_kit::test]
fn copy_paste_and_undo_shortcuts_work_in_the_table(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "vl");
    cx.update(|window, cx| window.press(&clipboard_key("c"), cx));
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    keys(cx, "<esc>0jj");
    cx.update(|window, cx| window.press(&clipboard_key("v"), cx));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press(&primary("z"), cx));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), TABLE);
    cx.update(|window, cx| window.press(&primary("shift-z"), cx));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press(&primary("a"), cx));
    assert_eq!(selection(&tab, cx), Some((0, 0, 3, 2)));
    cx.update(|window, cx| window.press(&clipboard_key("x"), cx));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), ",,\n,,\n,,\n,,\n");
}

/// Vim を使わない表でも、アプリのショートカットで 1 段ずつ戻り、やり直せる
#[gpui_kit::test]
fn undo_shortcuts_step_through_table_edits_without_vim(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, plain);
    keys(cx, "<down>xy<enter><del>");
    let trail = [
        "a,b,c\nxy,e,f\n,h,i\nj,k,l\n",
        "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n",
        TABLE,
    ];
    assert_eq!(text(&tab, cx), trail[0], "{}", summary(&tab, cx));
    for expected in &trail[1..] {
        press(cx, &primary("z"));
        assert_eq!(text(&tab, cx), *expected);
    }
    for expected in trail.iter().rev().skip(1) {
        press(cx, &primary("shift-z"));
        assert_eq!(text(&tab, cx), *expected);
    }
}

/// セル・絞り込みバー・並べ替えバーに打っている間の元に戻す・やり直すは、その入力欄のもの。本文は変えない
#[gpui_kit::test]
fn table_inputs_keep_their_own_undo(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "x");
    let edited = TABLE.replacen('a', "", 1);
    assert_eq!(text(&tab, cx), edited);
    keys(cx, "jszz");
    assert_eq!(draft(&tab, cx).as_deref(), Some("zz"));
    press(cx, &primary("z"));
    assert_ne!(draft(&tab, cx).as_deref(), Some("zz"), "セルの入力欄が戻る");
    press(cx, &primary("shift-z"));
    assert_eq!(draft(&tab, cx).as_deref(), Some("zz"), "セルでやり直す");
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), edited, "本文は変えない");
    keys(cx, "<esc>u");
    assert_eq!(text(&tab, cx), edited, "セルを書いた分だけ戻る");
    act(cx, OpenFilter);
    keys(cx, "zz");
    let filter = |cx: &mut VisualTestContext| read_table(&tab, cx, |pane, _| pane.filter_query());
    assert_eq!(filter(cx).as_deref(), Some("zz"));
    press(cx, &primary("z"));
    assert_ne!(filter(cx).as_deref(), Some("zz"), "絞り込みの入力欄が戻る");
    press(cx, &primary("shift-z"));
    assert_eq!(
        filter(cx).as_deref(),
        Some("zz"),
        "絞り込みの入力欄でやり直す"
    );
    keys(cx, "<esc>");
    act(cx, OpenSort);
    keys(cx, "name");
    let sort = |cx: &mut VisualTestContext| read_table(&tab, cx, TablePane::sort_query);
    assert_eq!(sort(cx).as_deref(), Some("name"));
    press(cx, &primary("z"));
    assert_ne!(sort(cx).as_deref(), Some("name"), "並べ替えの入力欄が戻る");
    press(cx, &primary("shift-z"));
    assert_eq!(
        sort(cx).as_deref(),
        Some("name"),
        "並べ替えの入力欄でやり直す"
    );
    assert_eq!(text(&tab, cx), edited, "本文は変えない");
}

// MARK: ステータスバー

/// 位置はセルの名前（列は見出しの英字、行は左の行番号）
#[gpui_kit::test]
fn the_status_bar_shows_the_cell_name(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    assert_eq!(position(&tab, cx), "A1");
    keys(cx, "jjl");
    assert_eq!(position(&tab, cx), "B3");
}

/// 選んでいるセルの数・合計・平均を出す
#[gpui_kit::test]
fn the_status_bar_sums_the_selected_cells(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "n\n1\n2\n", |_| {});
    let shown = |cx: &mut VisualTestContext| tab.read_with(cx, TextTab::selection_summary);
    keys(cx, "j");
    assert_eq!(shown(cx), None);
    keys(cx, "vj");
    assert_eq!(shown(cx).as_deref(), Some("Count: 2  Sum: 3  Avg: 1.5"));
    keys(cx, "<esc>");
    assert_eq!(shown(cx), None);
}

/// モード表示は表のモード（セルを書いている間は INSERT）。コマンドラインを打っている間は COMMAND
#[gpui_kit::test]
fn the_status_bar_shows_the_table_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    let shown = |cx: &mut VisualTestContext| tab.read_with(cx, TextTab::badge_mode);
    keys(cx, "s");
    assert_eq!(shown(cx), Some(ModeKind::Insert));
    keys(cx, "<esc>:");
    assert_eq!(shown(cx), Some(ModeKind::CommandLine));
}

// MARK: 読み直し・設定

/// ほかで書き換えられたファイルを `:e!` で読み直すと、表も新しい中身になる
#[gpui_kit::test]
fn reloading_refreshes_the_table(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_table(cx, TABLE, |_| {});
    host.write_file(PATH, "x,y\n1,2\n3,4\n");
    keys(cx, ":e!<enter>");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "x,y\n1,2\n3,4\n");
    assert!(shows_table(&tab, cx));
    assert_eq!(
        read_table(&tab, cx, TablePane::body_rows),
        Some(vec![1, 2]),
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "jjlx");
    assert_eq!(text(&tab, cx), "x,y\n1,2\n3,\n");
}

/// ほかで書き換えられたファイルは、タブに戻ったときに読み直し、表も新しい中身になる
#[gpui_kit::test]
fn a_file_changed_elsewhere_refreshes_the_table_on_return(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_table(cx, TABLE, |_| {});
    host.write_file(PATH, "x,y\n1,2\n");
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.returned(window, cx)));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "x,y\n1,2\n", "{}", summary(&tab, cx));
    assert!(shows_table(&tab, cx));
    assert_eq!(read_table(&tab, cx, TablePane::body_rows), Some(vec![1]));
}

/// ほかのタブへ移ると、表は選択をやめる（カーソルは動かした先のセルのまま）
#[gpui_kit::test]
fn leaving_the_tab_ends_the_table_selection(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "vj");
    assert_eq!(table_mode(&tab, cx), ModeKind::Visual);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.on_left(window, cx)));
    assert_eq!(table_mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), (1, 0));
    keys(cx, "j");
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.selected_rect()).flatten(),
        None
    );
}

/// 設定で Vim を切ると、表のキーも Vim でなくなる
#[gpui_kit::test]
fn turning_vim_off_in_the_config_changes_the_table_keys(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "j");
    let mut config = text_pane_config();
    plain(&mut config);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    // Vim を使わないときは、j は文字
    keys(cx, "j<enter>");
    assert_eq!(text(&tab, cx), "a,b,c\nj,e,f\ng,h,i\nj,k,l\n");
}

/// 設定で表にすると表になり、設定で表を切るとテキストに戻る
#[gpui_kit::test]
fn turning_the_table_off_in_the_config_returns_to_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, TABLE, |_| {});
    let set_table = |cx: &mut VisualTestContext, table: bool| {
        let mut config = text_pane_config();
        config.csv.table = table;
        cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    };
    set_table(cx, true);
    assert!(shows_table(&tab, cx));
    set_table(cx, false);
    assert!(!shows_table(&tab, cx));
    keys(cx, "x");
    assert_eq!(text(&tab, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}
