//! 表表示（CSV）のタブのフォーカス: タブを替えて戻ったとき・パレットを開いて閉じたとき。
//!
//! 表のフォーカスは、表（`DataTable`）・セルの入力欄・バーの入力欄のどれかに置く。ここでは、ウインドウがタブを
//! 替える・パレットを閉じるときに置き直したフォーカスで、テキストのタブの表のキーが続けて効くことを確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::next::ModeKind;

use super::{
    act, file, input, open_path, open_with, palette_open, press, select_tab, selected_path, session,
};
use crate::actions::{OpenFilter, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::table_pane::TableOwner as _;
use crate::test_support::keys;
use crate::text_tab::TextTab;
use crate::text_tab::testing::selected_tab;
use crate::workspace::Workspace;

/// 表で開く CSV の中身
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\n";

/// テキストのタブ（`/w/a.txt`。中身は `abc`）のあとに CSV を表で開く。タブの並びはテキスト・表で、表を選んでいる
fn open_text_and_table(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<TextTab>,
    Entity<TextTab>,
    &mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/t.csv", TABLE),
    );
    let config = AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    };
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![file(1, "/w/a.txt")], 1)),
        config,
    );
    let text = selected_tab(&workspace, cx);
    open_path(&workspace, cx, "/w/t.csv");
    let table = selected_tab(&workspace, cx);
    assert_eq!(cell(&table, cx), (0, 0), "表で開く");
    (workspace, text, table, cx)
}

/// 表のタブのどこにフォーカスがあるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// 表（`DataTable`）か本文の画面（キーを表に回す所）
    Table,
    /// 表のセルの入力欄
    CellEditor,
    /// 表の絞り込みの入力欄
    FilterInput,
    /// このタブの外か、上のどれでもない所
    Elsewhere,
}

fn place(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Place {
    cx.update(|window, cx| {
        let tab = tab.read(cx);
        let Some(table) = tab.table().map(|pane| pane.read(cx)) else {
            return Place::Elsewhere;
        };
        if table.data_table_focused(window, cx) || tab.has_focus(window, cx) {
            Place::Table
        } else if table.cell_editor_focus(cx).is_focused(window) {
            Place::CellEditor
        } else if table.filter_focused(window, cx) {
            Place::FilterInput
        } else {
            Place::Elsewhere
        }
    })
}

fn has_focus(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| tab.read(cx).has_focus(window, cx))
}

/// 表のカーソル（行・列。0 始まり）
fn cell(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (usize, usize) {
    tab.read_with(cx, |tab, cx| {
        tab.table()
            .expect("the table is shown")
            .read(cx)
            .cursor_cell()
    })
}

/// 表のモード
fn table_mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    tab.read_with(cx, |tab, cx| {
        tab.table().expect("the table is shown").read(cx).mode()
    })
}

fn text_of(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

/// 17
#[gpui_kit::test]
fn returning_with_gt_and_capital_gt_keeps_keys_in_the_table(cx: &mut TestAppContext) {
    let (workspace, text, table, cx) = open_text_and_table(cx);
    keys(cx, "jl");
    assert_eq!(cell(&table, cx), (1, 1));
    keys(cx, "gt");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert!(has_focus(&text, cx));
    keys(cx, "gT");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/t.csv"))
    );
    assert!(!has_focus(&text, cx));
    assert_eq!(place(&table, cx), Place::Table);
    keys(cx, "j");
    assert_eq!(cell(&table, cx), (2, 1));
    assert_eq!(
        text_of(&text, cx),
        "abc\n",
        "テキストのタブには 1 文字も入らない"
    );
    assert_eq!(text_of(&table, cx), TABLE);
}

/// 18: セルを書いている途中でタブを替えて戻る（今の動き: 替えたときに入力欄からフォーカスが外れて確定し、
/// Normal に戻る。戻ると置き場所にフォーカスがあり、表のキーが効く）
#[gpui_kit::test]
fn switching_tabs_while_editing_a_cell(cx: &mut TestAppContext) {
    let (workspace, text, table, cx) = open_text_and_table(cx);
    keys(cx, "jsx");
    assert_eq!(place(&table, cx), Place::CellEditor);
    select_tab(&workspace, cx, 1);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(text_of(&table, cx), "a,b,c\nx,e,f\ng,h,i\n");
    assert_eq!(table_mode(&table, cx), ModeKind::Normal);
    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/t.csv"))
    );
    assert_eq!(text_of(&table, cx), "a,b,c\nx,e,f\ng,h,i\n");
    assert_eq!(table_mode(&table, cx), ModeKind::Normal);
    assert_eq!(place(&table, cx), Place::Table);
    keys(cx, "j");
    assert_eq!(cell(&table, cx), (2, 0));
    assert_eq!(text_of(&text, cx), "abc\n");
}

/// 19: 絞り込みの入力欄にフォーカスがあるままタブを替えて戻る（今の動き: 戻ると置き場所にフォーカスがあり、
/// 条件は残る。入力欄には戻らない）
#[gpui_kit::test]
fn switching_tabs_while_the_filter_input_is_focused(cx: &mut TestAppContext) {
    let (workspace, text, table, cx) = open_text_and_table(cx);
    act(cx, OpenFilter);
    assert_eq!(place(&table, cx), Place::FilterInput);
    keys(cx, "e");
    select_tab(&workspace, cx, 1);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/t.csv"))
    );
    assert_eq!(place(&table, cx), Place::Table);
    // 条件で残った行（見出しと `d,e,f`）の間だけを動く（`g,h,i` は隠れたまま）
    keys(cx, "jj");
    assert_eq!(cell(&table, cx), (1, 0));
    assert_eq!(text_of(&text, cx), "abc\n");
    assert_eq!(text_of(&table, cx), TABLE);
}

/// 20
#[gpui_kit::test]
fn table_command_from_the_palette_keeps_keys_in_the_table(cx: &mut TestAppContext) {
    let (workspace, _text, table, cx) = open_text_and_table(cx);
    act(cx, ToggleSearchEverywhere);
    input(cx, ">table: insert row below");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(text_of(&table, cx), "a,b,c\n,,\nd,e,f\ng,h,i\n");
    assert_eq!(cell(&table, cx), (1, 0));
    assert_eq!(place(&table, cx), Place::Table);
    keys(cx, "j");
    assert_eq!(cell(&table, cx), (2, 0));
}

/// 21
#[gpui_kit::test]
fn closing_the_palette_returns_focus_to_the_table(cx: &mut TestAppContext) {
    let (workspace, _text, table, cx) = open_text_and_table(cx);
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    assert_eq!(place(&table, cx), Place::Elsewhere);
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(place(&table, cx), Place::Table);
    keys(cx, "j");
    assert_eq!(cell(&table, cx), (1, 0));
    assert_eq!(text_of(&table, cx), TABLE);
}
