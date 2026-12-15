//! キーの一覧のタブ（パレットの `zz: show keys` と Vim の `:help`）。
//!
//! キーの一覧の中身（章・行）は Core の `app::key_list` のテストにある。ここでは、開くと読むだけの Markdown の
//! タブになり（知らせは出さない）、もう開いていればそのタブへ移り、閉じるときに確かめず、セッションに残らない
//! ことを確かめる。テキストのタブで開くときも同じことと、プレビューの `q` で閉じることを確かめる。文書の画面で
//! 開くときのテストは、設定 `text_pane = false` で開く（[`document_view_config`]）。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Access, Override};
use zz_core::app::tabs::TabId;
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, KeyStyle, ShortcutKey};

use super::{
    act, input, open_with, press, select_tab, selected, selected_document_text, tab_ids,
    wait_for_persist, without_vim,
};
use crate::actions::{CloseTab, ShowKeys, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::test_support::document_view_config;
use crate::workspace::Workspace;

/// キーの一覧の見出し（テストは英語で動く）
const HEADING: &str = "# Keys\n";

/// 文書の画面で開き、Vim を使わない設定
fn plain_document_view() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Plain,
        ..document_view_config()
    }
}

/// 選んでいる文書の画面のタブが、読むだけの Markdown のキーの一覧で、ステータスバーに知らせが出ていないか
fn assert_keys_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let text = selected_document_text(workspace, cx).unwrap_or_default();
    assert!(text.starts_with(HEADING), "{}", &text[..text.len().min(80)]);
    let (language, access, preview, notice) = workspace.read_with(cx, |workspace, cx| {
        let view = workspace
            .selected_document()
            .expect("a document tab")
            .read(cx);
        let (snapshot, ..) = view.session_parts(cx);
        (
            snapshot.language.name().to_string(),
            snapshot.access,
            snapshot.options.preview,
            view.notice_text().map(str::to_string),
        )
    });
    assert_eq!(language, "Markdown");
    assert_eq!(access, Access::ReadOnly);
    assert_eq!(preview, Override::On, "キーの一覧はプレビューで開く");
    assert_eq!(notice, None, "開いただけで知らせない");
}

/// パレットの `zz: show keys` は、キーの一覧を読むだけの Markdown の新しいタブで開く（読み取り専用にした知らせは
/// 出さない）。打っても書き換わらない
#[gpui_kit::test]
fn show_keys_opens_the_key_list_read_only_without_a_notice(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, plain_document_view());
    act(cx, ToggleSearchEverywhere);
    input(cx, ">zz: show keys");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_keys_tab(&workspace, cx);
    let before = selected_document_text(&workspace, cx);
    input(cx, "typed");
    assert_eq!(selected_document_text(&workspace, cx), before);
}

/// Vim の `:help` と `:h` もキーの一覧を開く（引数は見ない）。もう開いていれば、新しく開かずにそのタブへ移る
#[gpui_kit::test]
fn colon_help_goes_to_the_open_key_list(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, document_view_config());
    press(cx, ":");
    input(cx, "help");
    press(cx, "enter");
    cx.run_until_parked();
    assert_keys_tab(&workspace, cx);
    let keys = selected(&workspace, cx);
    select_tab(&workspace, cx, 1);
    assert_ne!(selected(&workspace, cx), keys);
    press(cx, ":");
    input(cx, "h dd");
    press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(selected(&workspace, cx), keys);
    assert_keys_tab(&workspace, cx);
    // パレットからも同じタブ
    select_tab(&workspace, cx, 1);
    act(cx, ShowKeys);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(selected(&workspace, cx), keys);
}

/// キーの一覧のタブは作り直せるので、セッションに残さない（選んでいても、近くの残すタブを選んだことにする）。
/// 閉じるときも確かめない
#[gpui_kit::test]
fn the_key_list_is_not_saved_and_closes_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, plain_document_view());
    let first = tab_ids(&workspace, cx)[0];
    act(cx, ShowKeys);
    assert_keys_tab(&workspace, cx);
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

// MARK: テキストのタブ

/// テキストのタブで開く設定（Vim のキーか、使わないか）
fn text_pane(keymap: KeyStyle) -> AppConfig {
    AppConfig {
        keymap,
        ..crate::text_tab::testing::text_pane_config()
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

/// テキストのタブで開くときも、`zz: show keys` はキーの一覧を読むだけの使い捨てのテキストのタブで、プレビューで
/// 開く（文書の画面は作らない）。打っても書き換わらない
#[gpui_kit::test]
fn show_keys_opens_the_key_list_in_a_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, text_pane(KeyStyle::Plain));
    act(cx, ToggleSearchEverywhere);
    input(cx, ">zz: show keys");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_keys_text_tab(&workspace, cx);
    let before = text_tab_text(&workspace, cx);
    input(cx, "typed");
    assert_eq!(text_tab_text(&workspace, cx), before);
}

/// テキストのタブでも、`:help` はもう開いているキーの一覧のテキストのタブへ移る（新しく開かない）。パレットから
/// も同じタブ
#[gpui_kit::test]
fn colon_help_goes_to_the_open_key_list_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, text_pane(KeyStyle::Vim));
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

/// テキストのタブのキーの一覧も、セッションに残さず、閉じるときに確かめない
#[gpui_kit::test]
fn the_key_list_text_tab_is_not_saved_and_closes_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, text_pane(KeyStyle::Plain));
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

/// テキストのタブのキーの一覧は、プレビューの `q` で閉じる（確かめない）
#[gpui_kit::test]
fn q_closes_the_key_list_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, text_pane(KeyStyle::Vim));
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
