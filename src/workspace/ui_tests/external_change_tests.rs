//! 読んだあとにほかのアプリが書き換えたファイルを、黙って上書き保存しない: ウインドウの道。
//!
//! Vim を使わないときの保存のキー（Cmd-S。Linux は Ctrl-S）とメニュー（Action）、パレットの「保存（ほかの変更を
//! 上書き）」と「ファイルを読み直す」、Vim の `:wa`、セッションから戻したタブ。1 つのタブの中の決まりは
//! `document_view` の `ui_tests/external_change.rs`。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{
    act, file, input, last_notice, open_path, open_with, press, primary, selected_document_text,
    session, with_vim, without_vim,
};
use crate::actions::{ReloadFile, Save, SaveOverwriting, ToggleCommandPalette};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// Vim を使わないときに止めた知らせ（仮の文言）
const CHANGED_ELSEWHERE_PLAIN: &str = "This file was changed elsewhere after it was opened. To overwrite: \"Save (Overwrite Other Changes)\", to reload: \"Reload File\" in the command palette";

/// Vim を使うときに止めた知らせ（仮の文言）
const CHANGED_ELSEWHERE_VIM: &str =
    "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!";

/// ほかのアプリが書いた中身
const ELSEWHERE: &[u8] = b"from vim\n";

/// 選んでいるタブのステータスバーに出ている知らせ
fn shown_message(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).shown_message())
    })
}

/// コマンドパレットを開き、`command` を打って実行する
fn run_from_palette(cx: &mut VisualTestContext, command: &str) {
    act(cx, ToggleCommandPalette);
    input(cx, command);
    press(cx, "enter");
}

fn host() -> Arc<MemoryHost> {
    Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"))
}

/// Vim を使わないとき: 保存のキーもメニュー（Action）も止まり、パレットの項目を添えて知らせる。
/// パレットの「保存（ほかの変更を上書き）」は上書きし、そのあとは保存のキーで続けて保存できる
#[gpui_kit::test]
fn without_vim_the_save_key_and_the_menu_stop_and_the_palette_overwrites(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");

    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        shown_message(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_PLAIN)
    );
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));

    run_from_palette(cx, "Save (Overwrite Other Changes)");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xabc\n"[..]));
    input(cx, "y");
    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xyabc\n"[..]));
}

/// パレットの「ファイルを読み直す」は、保存していない変更があれば確かめてから、ほかのアプリの中身を読む。
/// 読み直したあとは保存できる
#[gpui_kit::test]
fn the_palette_reloads_the_file_after_asking(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    act(cx, Save);

    run_from_palette(cx, "Reload File");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Reopen");
    cx.run_until_parked();
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
    input(cx, "x");
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xfrom vim\n"[..]));
}

/// Action を直に送っても同じ（メニューやキーに割り当てたとき）。変更がなければ確かめずに読み直す
#[gpui_kit::test]
fn the_actions_work_without_the_palette(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    host.write_file("/w/a.txt", "from vim\n");
    act(cx, ReloadFile);
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("from vim\n")
    );
    input(cx, "x");
    host.write_file("/w/a.txt", "again\n");
    act(cx, SaveOverwriting);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xfrom vim\n"[..]));
}

/// `:wa` は、ほかで書き換えられたファイルのタブを書かずに飛ばし、飛ばしたタブを知らせる（ほかのタブは書く）。
/// `:wa!` は上書きする
#[gpui_kit::test]
fn write_all_skips_files_changed_elsewhere(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    press(cx, ":");
    input(cx, "wa");
    press(cx, "enter");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt")
    );
    press(cx, ":");
    input(cx, "wa!");
    press(cx, "enter");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
}

/// セッションから戻したタブは、戻したときの印と比べる（戻したあとにほかで書き換えられたら止める）
#[gpui_kit::test]
fn a_restored_tab_is_guarded_from_when_it_was_restored(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![file(7, "/w/a.txt")], 7)),
        with_vim(),
    );
    input(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(
        shown_message(&workspace, cx).as_deref(),
        Some(CHANGED_ELSEWHERE_VIM)
    );
}
