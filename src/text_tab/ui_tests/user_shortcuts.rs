//! 設定の `[keys.shortcuts]` で割り当てたキー: Vim のモードの中でも、そのコマンドの効く所ではアプリが受ける。
//! 効かない所（ほかの文脈のコマンドのキー）では、Vim のキーのまま。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::command::CommandId;
use zz_core::config::ShortcutKey;
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, untitled_session};
use crate::host::memory::MemoryHost;
use crate::table_pane::TableOwner as _;
use crate::test_support::{keys, press, primary};

/// `command` に `key` を割り当てた設定で、中身 `text` の `path`（`None` なら無題のタブ）を開く
fn open_assigned<'a>(
    cx: &'a mut TestAppContext,
    path: Option<&str>,
    text: &str,
    command: CommandId,
    key: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let mut config = text_pane_config();
    let key = ShortcutKey::parse(key).expect("a valid key");
    config.keys.shortcuts.insert(command, vec![key]);
    let shortcuts = config.keys.shortcuts.clone();
    let (host, session) = match path {
        Some(path) => (MemoryHost::default().with_file(path, text), None),
        None => (MemoryHost::default(), Some(untitled_session(text))),
    };
    let (workspace, cx) = open_window(cx, &Arc::new(host), session, config);
    cx.update(|_, cx| crate::shortcuts::apply_shortcuts(&shortcuts, cx));
    if let Some(path) = path {
        open_path(&workspace, cx, path);
    }
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn state(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> BarState {
    tab.read_with(cx, |tab, _| tab.find().machine().state())
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    tab.read_with(cx, |tab, _| tab.mode())
}

/// Normal モードの Ctrl-U（Vim では半画面上へ）を検索に割り当てると、検索バーが開く
#[gpui_kit::test]
fn a_key_given_in_settings_is_taken_by_the_app_in_normal_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open_assigned(cx, None, "one\ntwo\n", CommandId::OpenFind, "ctrl-u");
    keys(cx, "j");
    press(cx, "ctrl-u");
    assert_eq!(state(&tab, cx), BarState::Open, "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// Insert モードでも（Vim では行の頭まで消す）
#[gpui_kit::test]
fn a_key_given_in_settings_is_taken_by_the_app_in_insert_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open_assigned(cx, None, "one\n", CommandId::OpenFind, "ctrl-u");
    keys(cx, "A");
    press(cx, "ctrl-u");
    assert_eq!(state(&tab, cx), BarState::Open, "{}", summary(&tab, cx));
    assert_eq!(text(&tab, cx), "one\n");
}

/// 表でも（Vim の読み替えより先にアプリが受ける）
#[gpui_kit::test]
fn a_key_given_in_settings_is_taken_by_the_app_in_the_table(cx: &mut TestAppContext) {
    let table = "a,b,c\nd,e,f\ng,h,i\n";
    let (tab, cx) = open_assigned(cx, Some("/w/a.csv"), table, CommandId::OpenFind, "ctrl-d");
    press(cx, "ctrl-d");
    assert_eq!(state(&tab, cx), BarState::Open, "{}", summary(&tab, cx));
    let cell = tab.read_with(cx, |tab, cx| {
        tab.table().map(|pane| pane.read(cx).cursor_cell())
    });
    assert_eq!(cell, Some((0, 0)));
}

/// 元に戻すに割り当てたキーは、本文でも Vim のどのモードでも元に戻す（行のキーは表表示の文脈だけに割り当てるが、
/// 本文では横取りする）。割り当て直す前のアプリのショートカット（Cmd-Z。Linux は Ctrl-Z）は、Normal モードでは
/// もう元に戻さない
#[gpui_kit::test]
fn undo_given_in_settings_undoes_in_the_text_in_every_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open_assigned(cx, None, "one\n", CommandId::Undo, "f5");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "ne\n");
    press(cx, "f5");
    assert_eq!(text(&tab, cx), "one\n", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, "x");
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), "ne\n", "{}", summary(&tab, cx));
    keys(cx, "Ab<esc>");
    keys(cx, "A");
    press(cx, "f5");
    assert_eq!(text(&tab, cx), "ne\n", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// 一覧の中だけで効くコマンド（一覧の下へ）に割り当てたキーは、本文では Vim のキーのまま（Ctrl-A で数を足す）
#[gpui_kit::test]
fn a_key_for_a_command_of_other_places_stays_with_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open_assigned(cx, None, "1\n", CommandId::ListSelectDown, "ctrl-a");
    press(cx, "ctrl-a");
    assert_eq!(text(&tab, cx), "2\n", "{}", summary(&tab, cx));
    assert_eq!(state(&tab, cx), BarState::Hidden);
}
