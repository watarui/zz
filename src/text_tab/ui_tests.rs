//! テキストのタブの画面を出さないテスト: 設定での切り替え・セッション・閉じる前の確かめ

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Access, Document, Location};
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::AppConfig;

use super::TextTab;
use super::testing::{open_window, selected_tab, text_pane_config};
use crate::actions::CloseTab;
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::test_support::act;
use crate::workspace::Workspace;

/// 中身 `text` の無題のタブ 1 つのセッション
fn untitled_session(text: &str) -> Session {
    Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot: Document::untitled().snapshot(),
            text: Some(text.into()),
            cursor: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    }
}

/// テキストのタブで、中身 `text` の無題のタブを開く
fn open_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (workspace, tab, cx)
}

fn open_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(Path::new(path), window, cx);
        });
    });
    cx.run_until_parked();
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| tab.read(cx).text())
}

fn shown_text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_text())
}

// ---- 切り替え ----

/// 設定を入れなければ、ファイルは今の文書の画面で開く
#[gpui_kit::test]
fn files_open_in_the_document_view_by_default(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let (workspace, cx) = open_window(cx, &host, None, AppConfig::default());
    open_path(&workspace, cx, "/w/a.txt");
    let (document, text_tab) = cx.update(|_, cx| {
        let workspace = workspace.read(cx);
        (
            workspace.selected_document().is_some(),
            workspace.selected_text_tab().is_some(),
        )
    });
    assert!(document && !text_tab);
}

/// 設定を入れると、読み終えたファイルをテキストのタブで開き、本文の画面が行を描く
#[gpui_kit::test]
fn the_setting_opens_files_in_a_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    assert_eq!(text(&tab, cx), "one\ntwo\n");
    assert_eq!(shown_text(&tab, cx)[..2], ["one", "two"]);
    let path = cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf));
    assert_eq!(path.as_deref(), Some(Path::new("/w/a.txt")));
    let title = cx.update(|_, cx| tab.read(cx).title());
    assert_eq!(title, "a.txt");
}

/// 設定を入れても、表で開く CSV は文書の画面で開く
#[gpui_kit::test]
fn a_table_opens_in_the_document_view_even_with_the_setting(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", "a,b\n1,2\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.csv");
    let text_tab = cx.update(|_, cx| workspace.read(cx).selected_text_tab().is_some());
    assert!(!text_tab);
}

/// 読み取り専用で残したタブは、設定を入れても文書の画面で開く（テキストのタブは編集を止められない）
#[gpui_kit::test]
fn a_read_only_tab_opens_in_the_document_view_even_with_the_setting(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut session = untitled_session("memo");
    session.tabs[0].snapshot.access = Access::ReadOnly;
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let (document, text_tab) = cx.update(|_, cx| {
        let workspace = workspace.read(cx);
        (
            workspace.selected_document().is_some(),
            workspace.selected_text_tab().is_some(),
        )
    });
    assert!(document && !text_tab);
}

/// 残した無題のタブはテキストのタブで戻り、本文の画面が描き、本文をセッションに残し直す
#[gpui_kit::test]
fn a_restored_untitled_tab_keeps_its_text_in_the_session(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef");
    assert_eq!(shown_text(&tab, cx)[..2], ["abc", "def"]);
    let (location, kept) = cx.update(|_, cx| {
        let (snapshot, text, _) = tab.read(cx).session_parts().unwrap();
        (snapshot.location, text.map(|text| text.len()))
    });
    assert_eq!(location, Location::Untitled);
    assert_eq!(kept, Some(7));
}

/// 中身のある無題のテキストのタブは、閉じる前に尋ねる
#[gpui_kit::test]
fn closing_a_text_tab_with_text_asks_first(cx: &mut TestAppContext) {
    let (_, _, cx) = open_text(cx, "memo");
    act(cx, CloseTab);
    assert!(cx.has_pending_prompt());
}
