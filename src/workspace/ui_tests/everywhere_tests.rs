//! すべてを検索の開閉と、選んだ行の実行。`>` の `recently used` と、パレットの Undo / Redo。
//!
//! すべてを検索そのもの（3 つの段・`>`・`:`・混ぜた並び・行ごとのイベント）は `palette_view` のテストに、
//! 並べ方の決まりは `zz-core` の `app::search_everywhere` のテストにある。ここでは、ウインドウが開き閉じし、
//! 選ばれたことを今のタブへの操作に直すこと（本物の項目・タブ・最近使ったファイルで）を確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::palette_choices::{Choice, PaletteChoices};
use zz_core::command::CommandId;

use super::{
    PaletteScope, act, file, input, open, open_path, open_vim, open_with, palette_open, press,
    selected, selected_document_text, selected_path, session, shown, tab_ids, untitled,
    without_vim,
};
use crate::actions::{CloseTab, GoToFile, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// 開いているパレットの行の文字（強調する文字を `[…]` で囲み、添え書きは ` | ` のあと、印は `<…>`。並べる順）
fn rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map_or_else(Vec::new, |open| open.view.read(cx).marked_rows())
    })
}

/// すべてを検索を開き、`>` に続けて `command` を打って実行する
fn run_from_palette(cx: &mut VisualTestContext, command: &str) {
    act(cx, ToggleSearchEverywhere);
    input(cx, &format!(">{command}"));
    press(cx, "enter");
}

// ---- 開く・閉じる ----

/// 同じ操作をもう一度すると閉じる。ほかのパレットを開いていれば入れ替える
#[gpui_kit::test]
fn the_same_action_closes_search_everywhere(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleSearchEverywhere);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Everywhere
    )));
    act(cx, ToggleSearchEverywhere);
    assert!(!palette_open(&workspace, cx));
    act(cx, GoToFile);
    act(cx, ToggleSearchEverywhere);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Everywhere
    )));
    act(cx, GoToFile);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Files
    )));
}

/// Vim の Normal で Space を 2 回打つと開く（`<Leader><Space>`）。2 回目の Space は入力欄に入らない
#[gpui_kit::test]
fn space_space_in_normal_mode_opens_search_everywhere(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    press(cx, "space");
    assert!(!palette_open(&workspace, cx));
    press(cx, "space");
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Everywhere
    )));
    let query = workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map(|open| open.view.read(cx).query_text(cx))
    });
    assert_eq!(query.as_deref(), Some(""));
    // Esc で閉じると Normal に戻っている（`x` で 1 文字消える）
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    press(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc")
    );
}

// ---- 並び ----

/// 入力が空なら、直前に使ったコマンド（`recently used`）・開いているタブ（`open`）・最近開いたファイルの順
#[gpui_kit::test]
fn the_empty_query_lists_recent_commands_open_tabs_and_recent_files(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_recent_commands(&[CommandId::TogglePin, CommandId::NewTab]),
    );
    let session = session(vec![file(1, "/w/a.txt")], 1);
    let (workspace, cx) = open(cx, &host, Some(session));
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, CloseTab);
    act(cx, ToggleSearchEverywhere);
    assert_eq!(
        rows(&workspace, cx),
        [
            "tab: toggle pin | Toggle Tab Pin <recently used>",
            "workspace: new tab | New Tab <recently used>",
            "a.txt | /w/ <open>",
            "b.txt | /w/",
        ]
    );
}

// ---- 選んだ行の実行 ----

/// 開いていないファイルを選ぶと新しいタブで開き、開いているタブを選ぶとそのタブに移る
#[gpui_kit::test]
fn choosing_a_file_opens_it_or_selects_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let session = session(vec![file(1, "/w/a.txt"), untitled(2, "memo")], 2);
    let (workspace, cx) = open(cx, &host, Some(session));
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    act(cx, ToggleSearchEverywhere);
    input(cx, "b.txt");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    act(cx, ToggleSearchEverywhere);
    input(cx, "a.txt");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
    assert_eq!(selected(&workspace, cx), 1);
}

/// コマンドを選ぶと実行し、最近使ったものとして覚える（次に開いたときは上に `recently used`）
#[gpui_kit::test]
fn choosing_a_command_runs_and_remembers_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleSearchEverywhere);
    input(cx, "workspace: new tab");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(host.recent_commands(), [CommandId::NewTab]);
    act(cx, ToggleSearchEverywhere);
    assert_eq!(
        rows(&workspace, cx).first().map(String::as_str),
        Some("workspace: new tab | New Tab <recently used>")
    );
}

/// 打った文字で選んだ候補は覚えて保存し、次にその文字の頭を打つと一番上に並ぶ
#[gpui_kit::test]
fn a_choice_comes_first_when_its_text_is_typed_again(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/notes.txt", "a\n")
            .with_file("/w/old-notes.txt", "b\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/notes.txt");
    open_path(&workspace, cx, "/w/old-notes.txt");
    act(cx, ToggleSearchEverywhere);
    input(cx, "notes");
    // 名前の頭から一致する `notes.txt` が上
    let before = rows(&workspace, cx);
    assert!(before[0].starts_with("[notes]"), "{before:?}");
    let old = before.iter().position(|row| row.starts_with("old-"));
    assert!(old.is_some_and(|old| old > 0), "{before:?}");
    for _ in 0..old.unwrap_or(0) {
        press(cx, "down");
    }
    press(cx, "enter");
    assert_eq!(
        host.palette_choices().pairs(),
        [(
            "notes".to_string(),
            Choice::File(PathBuf::from("/w/old-notes.txt"))
        )]
    );
    act(cx, ToggleSearchEverywhere);
    input(cx, "not");
    let after = rows(&workspace, cx);
    assert!(after[0].starts_with("old-"), "{after:?}");
    // 覚えた文字より長く打ったら（`notes.`）、前の選び方は使わない
    input(cx, "es.");
    let longer = rows(&workspace, cx);
    assert!(longer[0].starts_with("[notes.]"), "{longer:?}");
}

/// 前の起動で選んだ候補を読み、今の文字に一致すれば一番上に並べる
#[gpui_kit::test]
fn choices_from_an_earlier_run_come_first(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default().with_palette_choices(PaletteChoices::from_saved([(
            "tab".to_string(),
            Choice::Command(CommandId::NewTab),
        )])),
    );
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleSearchEverywhere);
    input(cx, "ta");
    assert_eq!(
        rows(&workspace, cx).first().map(String::as_str),
        Some("workspace: new [ta]b | New Tab")
    );
}

/// `>` だけを打っても、最近使ったものの右に `recently used` と添える（続けて打ち始めたら添えない）
#[gpui_kit::test]
fn greater_than_alone_marks_recent_commands(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_recent_commands(&[CommandId::TogglePin]));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleSearchEverywhere);
    input(cx, ">");
    let rows_now = rows(&workspace, cx);
    assert_eq!(
        rows_now.first().map(String::as_str),
        Some("tab: toggle pin | Toggle Tab Pin <recently used>")
    );
    let marked = |rows: &[String]| {
        rows.iter()
            .filter(|row| row.ends_with("<recently used>"))
            .count()
    };
    assert_eq!(marked(&rows_now), 1, "{rows_now:?}");
    input(cx, "toggle pin");
    assert_eq!(marked(&rows(&workspace, cx)), 0);
}

// ---- Undo / Redo ----

/// パレットの Undo / Redo は、パレットを閉じてフォーカスが本文に戻ってから届き、本文を 1 段戻す / やり直す（Vim なし）
#[gpui_kit::test]
fn undo_and_redo_from_the_palette_without_vim(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    input(cx, "x");
    let text = |cx: &mut VisualTestContext| selected_document_text(&workspace, cx);
    assert_eq!(text(cx).as_deref(), Some("xabc"));
    run_from_palette(cx, "edit: undo");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(text(cx).as_deref(), Some("abc"));
    run_from_palette(cx, "edit: redo");
    assert_eq!(text(cx).as_deref(), Some("xabc"));
    // フォーカスは本文にあるので、そのまま打てる（カーソルは、やり直した段のあとの選択の所）
    input(cx, "z");
    assert_eq!(text(cx).as_deref(), Some("xzabc"));
}

/// Vim を入れていても同じ。戻ったあとも Normal のまま（`x` で 1 文字消える）
#[gpui_kit::test]
fn undo_and_redo_from_the_palette_with_vim(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    press(cx, "x");
    let text = |cx: &mut VisualTestContext| selected_document_text(&workspace, cx);
    assert_eq!(text(cx).as_deref(), Some("bc"));
    run_from_palette(cx, "edit: undo");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(text(cx).as_deref(), Some("abc"));
    run_from_palette(cx, "edit: redo");
    assert_eq!(text(cx).as_deref(), Some("bc"));
    press(cx, "x");
    assert_eq!(text(cx).as_deref(), Some("c"));
}
