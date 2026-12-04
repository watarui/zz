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
    CloseOtherTabs, CloseTab, NewTab, SelectLastTab, SelectTab1, SelectTheme, ToggleFileFinder,
    TogglePalette, TogglePin, Workspace,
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
    open_with(cx, host, saved, AppConfig::default())
}

/// 設定を指定してウインドウを見えない画面に出す
fn open_with<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    saved: Option<Session>,
    config: AppConfig,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let (workspace, cx) =
        cx.add_window_view(|window, cx| Workspace::new(config, saved, &[], host, window, cx));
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
    act(cx, TogglePalette);
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    // もう一度開いて、同じ操作で閉じる
    act(cx, TogglePalette);
    act(cx, TogglePalette);
    assert!(!palette_open(&workspace, cx));
    // パレットの外を押しても閉じる
    act(cx, TogglePalette);
    // 左上の角（パレットはタイトルバーより下に出るので、そこはパレットの外）
    cx.simulate_click(
        gpui_kit::point(gpui_kit::px(2.), gpui_kit::px(2.)),
        gpui_kit::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(!palette_open(&workspace, cx));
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

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.update(|window, cx| window.press(keys, cx));
    cx.run_until_parked();
}

fn input(cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| window.input(text, cx));
    cx.run_until_parked();
}

fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.palette.is_some())
}

/// 選んでいるタブの中身
fn active_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.active().map(|view| view.read(cx).text(cx))
    })
}

#[gpui_kit::test]
fn command_palette_runs_the_chosen_command(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, TogglePalette);
    input(cx, "workspace: new tab");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
}

#[gpui_kit::test]
fn file_finder_selects_an_open_tab_and_previews_its_unsaved_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = Session {
        tabs: vec![scratch(1, "memo text"), file(2, "/w/a.txt"), scratch(3, "")],
        selected: Some(DocumentId::new(3)),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, ToggleFileFinder);
    // 先頭の候補（並びの最初のタブ）の、保存していない中身を出す
    let preview = workspace.read_with(cx, |workspace, cx| {
        let open = workspace.palette.as_ref()?;
        open.view.read(cx).preview_text(cx)
    });
    assert_eq!(preview.as_deref(), Some("memo text"));
    input(cx, "a.txt");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 2);
}

#[gpui_kit::test]
fn file_finder_opens_a_file_from_the_same_folder(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, ToggleFileFinder);
    input(cx, "b.txt");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/b.txt")));
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("beta\n"));
}

#[gpui_kit::test]
fn escape_on_the_theme_picker_writes_nothing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let before = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    act(cx, SelectTheme);
    press(cx, "down");
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(host.config_writes(), Vec::<(String, String, String)>::new());
    let after = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(after, before);
}

/// Vim を ON にして、中身が `abc` のスクラッチパッド 1 つで始める
fn open_vim<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let mut config = AppConfig::default();
    config.vim.enabled = true;
    let session = Session {
        tabs: vec![scratch(1, "abc")],
        selected: Some(DocumentId::new(1)),
    };
    open_with(cx, host, Some(session), config)
}

#[gpui_kit::test]
fn vim_colon_opens_the_palette_and_escape_also_closes_the_command_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    press(cx, ":");
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    // Vim はノーマルモードに戻っている（`x` で 1 文字消える）
    press(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("bc"));
}

#[gpui_kit::test]
fn vim_colon_palette_hands_the_command_to_vim(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    press(cx, ":");
    input(cx, "enew");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
}

/// テーマと言語の定義を置くフォルダは、なければ作ってから開く
#[gpui_kit::test]
fn plugin_folders_are_created_before_opening(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, None);
    act(cx, super::OpenThemesFolder);
    act(cx, super::OpenSyntaxFolder);
    let folders = host.created_folders();
    assert_eq!(folders.len(), 2, "{folders:?}");
    assert!(folders[0].ends_with("zz/themes"), "{folders:?}");
    assert!(folders[1].ends_with("zz/syntax"), "{folders:?}");
    assert_eq!(
        host.revealed(),
        folders
            .into_iter()
            .map(|folder| (folder, crate::host::Reveal::Open))
            .collect::<Vec<_>>()
    );
}

/// 「Finder で表示」は、選んでいるタブのファイルを親のフォルダで選ぶ（スクラッチパッドでは何もしない）
#[gpui_kit::test]
fn reveal_selects_the_file_of_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, super::RevealInFileManager);
    assert_eq!(host.revealed(), []);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, super::RevealInFileManager);
    assert_eq!(
        host.revealed(),
        [(PathBuf::from("/w/a.txt"), crate::host::Reveal::Select)]
    );
}
