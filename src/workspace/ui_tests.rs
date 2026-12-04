//! ウインドウ（タブの並び・パレット・閉じる前の確認・セッション）を、画面を出さずに確かめるテスト。
//!
//! 外界には記憶だけの [`MemoryHost`] を渡すので、利用者の設定フォルダやデータフォルダには触らない。
//! タブの並びの決まりそのものは `zz-core` の `app::tabs` のテストにある。ここでは画面とのつなぎ込みを確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Action, Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, Location};
use zz_core::app::tabs::{DocumentId, Pin, Tab};
use zz_core::config::AppConfig;

use super::{
    CloseOtherTabs, CloseTab, NewTab, SelectLastTab, SelectTab1, SelectTheme, TogglePalette,
    TogglePin, Workspace,
};
use crate::host::memory::{MemoryHost, SavedSession};
use crate::session::{SavedTab, Session};

/// 書き出しを待つ時間より少し長く
const AFTER_PERSIST: Duration = Duration::from_millis(600);

/// ウインドウを見えない画面に出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    saved: Option<Session>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::bind_keys(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        Workspace::new(AppConfig::default(), saved, &[], host, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (workspace, cx)
}

fn act(cx: &mut VisualTestContext, action: impl Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    cx.run_until_parked();
}

/// タブの ID の並び
fn tab_ids(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u128> {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.id.get())
            .collect()
    })
}

fn selected(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> u128 {
    workspace.read_with(cx, |workspace, _| workspace.tabs.selected().get())
}

/// 選んでいるタブのファイルの場所
fn active_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    workspace.read_with(cx, Workspace::active_path)
}

fn open_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(Path::new(path), window, cx);
        });
    });
    cx.run_until_parked();
}

/// スクラッチパッドのタブ（`text` を持つ）
fn scratch(id: u128, text: &str) -> SavedTab {
    SavedTab {
        tab: Tab {
            id: DocumentId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot: Document::scratch().snapshot(),
        text: Some(text.to_string()),
        cursor: 0,
    }
}

/// 保存済みのファイルのタブ（中身は開き直す）
fn file(id: u128, path: &str) -> SavedTab {
    let mut snapshot = Document::scratch().snapshot();
    snapshot.location = Location::File(PathBuf::from(path));
    SavedTab {
        tab: Tab {
            id: DocumentId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot,
        text: None,
        cursor: 0,
    }
}

#[gpui_kit::test]
fn starts_with_one_empty_scratchpad_without_a_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(active_path(&workspace, cx), None);
}

#[gpui_kit::test]
fn restores_tabs_from_the_session_and_skips_files_that_are_gone(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = Session {
        tabs: vec![
            scratch(4, "memo"),
            file(7, "/w/a.txt"),
            file(9, "/w/gone.txt"),
        ],
        selected: Some(DocumentId::new(7)),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(tab_ids(&workspace, cx), [4, 7]);
    assert_eq!(selected(&workspace, cx), 7);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a.txt")));
    // 新しいタブの ID は、戻したタブの ID とぶつからない
    act(cx, NewTab);
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 8]);
}

#[gpui_kit::test]
fn new_tab_is_added_and_selected(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, NewTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 3);
    act(cx, SelectTab1);
    assert_eq!(selected(&workspace, cx), 1);
    act(cx, SelectLastTab);
    assert_eq!(selected(&workspace, cx), 3);
}

#[gpui_kit::test]
fn opening_the_same_file_again_selects_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, NewTab);
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 2);
    // 開いたファイルは最近使ったファイルに残る
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
}

#[gpui_kit::test]
fn a_file_that_cannot_be_read_does_not_open_a_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/missing.txt");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(host.recent(), Vec::<PathBuf>::new());
}

#[gpui_kit::test]
fn empty_scratchpad_closes_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

#[gpui_kit::test]
fn scratchpad_with_text_asks_before_closing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![scratch(1, ""), scratch(2, "memo")],
        selected: Some(DocumentId::new(2)),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    // 取り消せば残る
    act(cx, CloseTab);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    // 閉じると答えれば閉じる
    act(cx, CloseTab);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

#[gpui_kit::test]
fn pinned_tab_is_not_closed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, TogglePin);
    // ピン留めしたタブは並びの先頭に移る
    assert_eq!(tab_ids(&workspace, cx), [2, 1]);
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [2, 1]);
    // ほかのタブを閉じても、ピン留めしたタブは残る
    act(cx, SelectLastTab);
    act(cx, CloseOtherTabs);
    assert_eq!(tab_ids(&workspace, cx), [2, 1]);
}

#[gpui_kit::test]
fn session_is_written_shortly_after_tabs_change(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, NewTab);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    // 続けて変わったぶんは、まとめて 1 回書く
    assert_eq!(
        host.sessions().last(),
        Some(&SavedSession {
            tabs: vec![1, 2, 3],
            selected: Some(3),
        })
    );
    let count = host.sessions().len();
    act(cx, SelectTab1);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(host.sessions().len(), count + 1);
    assert_eq!(
        host.sessions().last().and_then(|saved| saved.selected),
        Some(1)
    );
}

#[gpui_kit::test]
fn escape_closes_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let palette_open =
        |cx: &mut VisualTestContext| workspace.read_with(cx, |w, _| w.palette.is_some());
    act(cx, TogglePalette);
    assert!(palette_open(cx));
    cx.update(|window, cx| window.press("escape", cx));
    cx.run_until_parked();
    assert!(!palette_open(cx));
    // もう一度開いて、同じ操作で閉じる
    act(cx, TogglePalette);
    act(cx, TogglePalette);
    assert!(!palette_open(cx));
}

#[gpui_kit::test]
fn choosing_a_theme_writes_it_to_the_settings(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, SelectTheme);
    assert!(workspace.read_with(cx, |w, _| w.palette.is_some()));
    cx.update(|window, cx| window.press("enter", cx));
    cx.run_until_parked();
    assert!(workspace.read_with(cx, |w, _| w.palette.is_none()));
    // 一覧の先頭（暗いテーマの名前順で最初のもの）を、設定ファイルの `theme.preset` に書く
    let writes = host.config_writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    let (section, key, name) = &writes[0];
    assert_eq!((section.as_str(), key.as_str()), ("theme", "preset"));
    let current = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(&current, name);
}
