//! キーの一覧のタブ（パレットの `zz: show keys` と Vim の `:help`）。
//!
//! キーの一覧の中身（章・行）は Core の `app::key_list` のテストにある。ここでは、開くと読むだけの Markdown の
//! タブになり（知らせは出さない）、もう開いていればそのタブへ移り、閉じるときに確かめず、セッションに残らない
//! ことと、プレビューの `q` で閉じることを確かめる。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::tabs::TabId;
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, KeyStyle, ShortcutKey};

use super::{
    act, input, open_with, press, select_tab, selected, tab_ids, wait_for_persist, without_vim,
};
use crate::actions::{CloseTab, ShowKeys, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// キーの一覧の見出し（テストは英語で動く）
const HEADING: &str = "# Keys\n";

/// キーの流儀 `keymap`（Vim のキーか、使わないか）の設定
fn keymap_config(keymap: KeyStyle) -> AppConfig {
    AppConfig {
        keymap,
        ..AppConfig::default()
    }
}

/// 選んでいるタブが、キーの一覧を読むだけの使い捨てのテキストのタブで、プレビューで見せ、知らせを出していないか
fn assert_keys_text_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let tab = crate::text_tab::testing::selected_tab(workspace, cx);
    let (text, disposable, read_only, preview, notice) = tab.read_with(cx, |tab, _| {
        (
            tab.text(),
            tab.is_disposable(),
            tab.is_read_only(),
            tab.shows_preview(),
            tab.message(),
        )
    });
    assert!(text.starts_with(HEADING), "{}", &text[..text.len().min(80)]);
    assert!(disposable, "使い捨てのタブ");
    assert!(read_only, "読み取り専用");
    assert!(preview, "キーの一覧はプレビューで開く（Markdown）");
    assert_eq!(notice, None, "開いただけで知らせない");
}

/// テキストのタブの中身
fn text_tab_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let tab = crate::text_tab::testing::selected_tab(workspace, cx);
    tab.read_with(cx, |tab, _| tab.text())
}

/// パレットの `zz: show keys` は、キーの一覧を読むだけの使い捨てのテキストのタブで、プレビューで開く（読み取り専用に
/// した知らせは出さない）。打っても書き換わらない
#[gpui_kit::test]
fn show_keys_opens_the_key_list_in_a_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, keymap_config(KeyStyle::Plain));
    act(cx, ToggleSearchEverywhere);
    input(cx, ">zz: show keys");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_keys_text_tab(&workspace, cx);
    let before = text_tab_text(&workspace, cx);
    input(cx, "typed");
    assert_eq!(text_tab_text(&workspace, cx), before);
}

/// Vim の `:help` と `:h` もキーの一覧を開く（引数は見ない）。もう開いていれば、新しく開かずにそのタブへ移る。
/// パレットからも同じタブ
#[gpui_kit::test]
fn colon_help_goes_to_the_open_key_list_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, keymap_config(KeyStyle::Vim));
    press(cx, ":");
    input(cx, "help");
    press(cx, "enter");
    cx.run_until_parked();
    assert_keys_text_tab(&workspace, cx);
    let keys = selected(&workspace, cx);
    select_tab(&workspace, cx, 1);
    assert_ne!(selected(&workspace, cx), keys);
    press(cx, ":");
    input(cx, "h dd");
    press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(selected(&workspace, cx), keys);
    select_tab(&workspace, cx, 1);
    act(cx, ShowKeys);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(selected(&workspace, cx), keys);
}

/// キーの一覧のタブは作り直せるので、セッションに残さない（選んでいても、近くの残すタブを選んだことにする）。
/// 閉じるときも確かめない
#[gpui_kit::test]
fn the_key_list_text_tab_is_not_saved_and_closes_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, keymap_config(KeyStyle::Plain));
    let first = tab_ids(&workspace, cx)[0];
    act(cx, ShowKeys);
    assert_keys_text_tab(&workspace, cx);
    wait_for_persist(cx);
    let session = host.last_session().expect("the session is written");
    let ids: Vec<u128> = session
        .tabs
        .iter()
        .map(|session_tab| session_tab.tab.id.get())
        .collect();
    assert_eq!(ids, [first]);
    assert_eq!(session.selected.map(TabId::get), Some(first));
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [first]);
}

/// キーの一覧のタブは、プレビューの `q` で閉じる（確かめない）
#[gpui_kit::test]
fn q_closes_the_key_list_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, keymap_config(KeyStyle::Vim));
    let first = tab_ids(&workspace, cx)[0];
    act(cx, ShowKeys);
    assert_keys_text_tab(&workspace, cx);
    press(cx, "q");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [first]);
}

/// キーの一覧は今の設定のキーで作る: 割り当て直したショートカットと、足した `<Leader>` のあとのキーに印が付く
/// （`zz --keys` が既定のキーを出すことは `main` が既定の設定を渡すだけ）
#[gpui_kit::test]
fn the_key_list_shows_the_keys_of_the_settings(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = without_vim();
    config
        .keys
        .shortcuts
        .insert(CommandId::Save, vec![ShortcutKey::parse("f2").unwrap()]);
    config.keys.leader.insert('w', Some(CommandId::Save));
    let (workspace, cx) = open_with(cx, &host, None, config);
    act(cx, ShowKeys);
    assert_keys_text_tab(&workspace, cx);
    let text = text_tab_text(&workspace, cx);
    for row in [
        "| Save `file.save` (changed in settings) | `f2` | `f2` |",
        "| `<Leader>w` | Save `file.save` (changed in settings) |",
        "| `<Leader>f` | Go to File `palette.go_to_file` |",
    ] {
        assert!(text.contains(row), "{row}");
    }
}
