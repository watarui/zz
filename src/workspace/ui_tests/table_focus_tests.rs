//! 表表示（CSV）のタブのフォーカス: タブを替えて戻ったとき・パレットを開いて閉じたとき。
//!
//! 表は自分のフォーカスを持たず、タブの画面の置き場所・セルの入力欄・バーの入力欄のどれかに置く
//! （`document_view` の `table_focus` のテスト）。ここでは、ウインドウがタブを替える・パレットを閉じるときに
//! 置き直したフォーカスで、表のキーが続けて効くことを確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};

use super::{
    act, file, input, open_path, open_with, palette_open, press, select_tab, selected_path, session,
};
use crate::actions::{OpenFilter, ToggleSearchEverywhere};
use crate::document_view::{DocumentView, FocusPlace};
use crate::host::memory::MemoryHost;
use crate::test_support::keys;
use crate::workspace::Workspace;

/// 表で開く CSV の中身
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\n";

/// テキストのタブ（`/w/a.txt`。中身は `abc`）のあとに CSV を表で開く。タブの並びはテキスト・表で、表を選んでいる
fn open_text_and_table(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<DocumentView>,
    Entity<DocumentView>,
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
    let text = selected_document(&workspace, cx);
    open_path(&workspace, cx, "/w/t.csv");
    let table = selected_document(&workspace, cx);
    assert_eq!(summary_word(&table, cx, "table"), "table=0:0", "表で開く");
    (workspace, text, table, cx)
}

fn selected_document(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<DocumentView> {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .selected_document()
            .cloned()
            .expect("a document tab is selected")
    })
}

fn place(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> FocusPlace {
    cx.update(|window, cx| view.read(cx).focus_place(window, cx))
}

fn has_focus(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).has_focus(window, cx))
}

/// タブの画面の要約（`summary`）のうち、`name=` で始まる語（`table=1:1` `mode=Normal`）
fn summary_word(view: &Entity<DocumentView>, cx: &mut VisualTestContext, name: &str) -> String {
    let summary = view.read_with(cx, DocumentView::summary);
    let prefix = format!("{name}=");
    summary
        .split_whitespace()
        .find(|word| word.starts_with(&prefix))
        .unwrap_or_default()
        .to_string()
}

fn text_of(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, cx| view.text(cx).to_string())
}

/// 17
#[gpui_kit::test]
fn returning_with_gt_and_capital_gt_keeps_keys_in_the_table(cx: &mut TestAppContext) {
    let (workspace, text, table, cx) = open_text_and_table(cx);
    keys(cx, "jl");
    assert_eq!(summary_word(&table, cx, "table"), "table=1:1");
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
    assert!(has_focus(&table, cx));
    assert!(!has_focus(&text, cx));
    assert_eq!(place(&table, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(summary_word(&table, cx, "table"), "table=2:1");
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
    assert_eq!(place(&table, cx), FocusPlace::CellEditor);
    select_tab(&workspace, cx, 1);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(text_of(&table, cx), "a,b,c\nx,e,f\ng,h,i\n");
    assert_eq!(summary_word(&table, cx, "mode"), "mode=Normal");
    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/t.csv"))
    );
    assert_eq!(text_of(&table, cx), "a,b,c\nx,e,f\ng,h,i\n");
    assert_eq!(summary_word(&table, cx, "mode"), "mode=Normal");
    assert_eq!(place(&table, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(summary_word(&table, cx, "table"), "table=2:0");
    assert_eq!(text_of(&text, cx), "abc\n");
}

/// 19: 絞り込みの入力欄にフォーカスがあるままタブを替えて戻る（今の動き: 戻ると置き場所にフォーカスがあり、
/// 条件は残る。入力欄には戻らない）
#[gpui_kit::test]
fn switching_tabs_while_the_filter_input_is_focused(cx: &mut TestAppContext) {
    let (workspace, text, table, cx) = open_text_and_table(cx);
    act(cx, OpenFilter);
    assert_eq!(place(&table, cx), FocusPlace::FilterInput);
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
    assert_eq!(place(&table, cx), FocusPlace::Holder);
    // 条件で残った行（見出しと `d,e,f`）の間だけを動く（`g,h,i` は隠れたまま）
    keys(cx, "jj");
    assert_eq!(summary_word(&table, cx, "table"), "table=1:0");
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
    assert_eq!(summary_word(&table, cx, "table"), "table=1:0");
    assert_eq!(place(&table, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(summary_word(&table, cx, "table"), "table=2:0");
}

/// 21
#[gpui_kit::test]
fn closing_the_palette_returns_focus_to_the_table(cx: &mut TestAppContext) {
    let (workspace, _text, table, cx) = open_text_and_table(cx);
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    assert_eq!(place(&table, cx), FocusPlace::Elsewhere);
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(place(&table, cx), FocusPlace::Holder);
    keys(cx, "j");
    assert_eq!(summary_word(&table, cx, "table"), "table=1:0");
    assert_eq!(text_of(&table, cx), TABLE);
}
