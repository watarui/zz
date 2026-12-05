//! ウインドウ（タブの並び・パレット・閉じる前の確認・セッション）を、画面を出さずに確かめるテスト。
//!
//! 外界には記憶だけの [`MemoryHost`] を渡すので、利用者の設定フォルダやデータフォルダには触らない。
//! タブの並びの決まりそのものは `zz-core` の `app::tabs` のテストにある。ここでは画面とのつなぎ込みを確かめる。
//!
//! 機能ごとのテストは子のモジュールに分ける。どれも、このファイルの「補助」の関数（ウインドウを出す `open`・
//! Action を送る `act`・キーの `press`・文字の `input`・知らせた文の `told` など）を `super::` から使う。
//! 子のモジュールのファイル名は `_tests.rs` で終える（対訳表の照合 `catalog_tests` が、テストのファイルとして読み飛ばす）。
//!
//! | モジュール | 確かめること |
//! |---|---|
//! | このファイル | 起動と復元・開く・閉じる前の確認・パレットの基本・設定の読み直し・セッション・同じファイル |
//! | [`tabs_tests`] | タブの操作の Action（番号・次 / 前・ピン留め・まとめて閉じる・パスのコピー・開く・落とす・Vim の `:wa` など） |
//! | [`tab_bar_tests`] | タブバーのマウスの操作（選ぶ・閉じる・中ボタン・右クリック・並べ替え・左右のスクロール） |
//! | [`palette_tests`] | パレットの開閉と実行（コマンド・ファイルの検索・テーマ・Vim の `:`・常に出す入力欄） |
//! | [`compare_tests`] | 比較（保存されているファイル・HEAD・クリップボード・ほかのタブ・選んだファイル）と差分のタブ |
//! | [`vim_keys_tests`] | キーの表（モード × キー → 起きること）を macOS と Linux で固定する |
//! | [`deferred_tests`] | セッションから戻したタブの遅延（選ぶまで読まない・作らない、書き出し・同じファイル・閉じる前の確認） |
//! | [`git_tests`] | ステータスバーの git の表示（読み直すとき）と HEAD との比較（git は `MemoryHost` から渡す） |
//! | [`clipboard_keys_tests`] | 本物のアプリと同じく `Root` で包んだウインドウで、コピー・カット・貼り付けのキー |

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, DocumentEvent, Location};
use zz_core::app::tabs::{DocumentId, Pin, Tab};
use zz_core::config::AppConfig;

use super::Workspace;
use super::palette_host::Purpose;
use crate::actions::{
    CloseOtherTabs, CloseTab, NewTab, SelectLastTab, SelectTab1, SelectTheme, ToggleFileFinder,
    TogglePalette, TogglePin,
};
use crate::diff_view::DiffView;
use crate::host::memory::{MemoryHost, SavedSession};
use crate::pane::Pane;
use crate::session::{SavedTab, Session};
use crate::test_support::{act, input, press, primary, render};

mod clipboard_keys_tests;
mod compare_tests;
mod deferred_tests;
mod git_tests;
mod measure_tests;
mod palette_tests;
mod tab_bar_tests;
mod tabs_tests;
mod vim_keys_tests;

// ---- 補助（子のモジュールからも使う） ----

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

/// Vim を ON にして、中身が `abc` のスクラッチパッド 1 つで始める
fn open_vim<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let session = Session {
        tabs: vec![scratch(1, "abc")],
        selected: Some(DocumentId::new(1)),
    };
    open_with(cx, host, Some(session), with_vim())
}

/// Vim を ON にした設定（デフォルトも ON だが、Vim のキーを使うテストでは明示する）
fn with_vim() -> AppConfig {
    let mut config = AppConfig::default();
    config.vim.enabled = true;
    config
}

/// Vim を OFF にした設定（デフォルトは ON）
fn without_vim() -> AppConfig {
    let mut config = AppConfig::default();
    config.vim.enabled = false;
    config
}

fn open_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(Path::new(path), window, cx);
        });
    });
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

/// 選んでいるタブの中身
fn active_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .active()
            .map(|view| view.read(cx).text(cx).to_string())
    })
}

/// 選んでいるタブが差分ビューアなら、その画面
fn active_diff(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<DiffView>> {
    workspace.read_with(cx, |workspace, _| match workspace.active_pane()? {
        Pane::Diff(view) => Some(view.clone()),
        Pane::Document(_) => None,
    })
}

fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.palette.is_some())
}

/// 開いているパレットの種類
#[derive(Debug, PartialEq, Eq)]
enum Shown {
    Commands,
    Files,
    Themes,
    Ex,
}

fn shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Shown> {
    workspace.read_with(cx, |workspace, _| {
        workspace.palette.as_ref().map(|open| match open.purpose {
            Purpose::Commands => Shown::Commands,
            Purpose::Files => Shown::Files,
            Purpose::Themes => Shown::Themes,
            Purpose::Ex(_) => Shown::Ex,
        })
    })
}

/// ステータスバーで知らせたこと（古い順）
fn told(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, _| workspace.told.borrow().clone())
}

/// 最後に知らせたこと
fn last_told(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    told(workspace, cx).pop()
}

fn write_clipboard(cx: &mut VisualTestContext, text: &str) {
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_string())));
}

/// スクラッチパッドのタブ（`text` を持つ）
fn scratch(id: u128, text: &str) -> SavedTab {
    SavedTab {
        tab: Tab {
            id: DocumentId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot: Document::scratch().snapshot(),
        text: Some(text.into()),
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

/// ピン留めしたタブにする
fn pinned(mut saved: SavedTab) -> SavedTab {
    saved.tab.pin = Pin::Pinned;
    saved
}

/// 保存しておいたセッション（`selected` を選んでいる）
fn session(tabs: Vec<SavedTab>, selected: u128) -> Session {
    Session {
        tabs,
        selected: Some(DocumentId::new(selected)),
    }
}

/// 中身のないスクラッチパッド `1`〜`count` を並べ、`selected` を選んでいるセッション
fn empty_tabs(count: u128, selected: u128) -> Session {
    session((1..=count).map(|id| scratch(id, "")).collect(), selected)
}

/// 設定ファイルが変わったと気づくまで時間を進める
fn reload_settings(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(super::config_watch::CONFIG_POLL + Duration::from_millis(100));
    cx.run_until_parked();
}

fn vim_enabled(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.config.vim.enabled)
}

fn wait_for_persist(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
}

// ---- 起動と復元・開く ----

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
    // 選ぶまで読まないので、消えたファイルのタブもまだある
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 9]);
    assert_eq!(selected(&workspace, cx), 7);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a.txt")));
    // 新しいタブの ID は、戻したタブの ID とぶつからない
    act(cx, NewTab);
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 10, 9]);
    // 選ぶと読めないので閉じ、次に選ばれたタブで知らせる
    act(cx, SelectLastTab);
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 10]);
    assert_eq!(selected(&workspace, cx), 10);
    assert!(
        told(&workspace, cx)
            .iter()
            .any(|text| text.contains("/w/gone.txt"))
    );
}

/// 起動のときに渡されたファイルを開く
fn open_arguments(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    paths: &[&str],
) -> Vec<String> {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let failures = cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_arguments(&paths, window, cx)
        })
    });
    cx.run_until_parked();
    failures
}

/// 起動引数のファイルがセッションにもあれば、戻したタブを選ぶだけで、ファイルは 1 回しか読まない
#[gpui_kit::test]
fn a_startup_file_already_in_the_session_is_read_only_once(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let session = session(vec![file(3, "/w/a.txt"), scratch(5, "memo")], 5);
    let (workspace, cx) = open(cx, &host, Some(session));
    let failures = open_arguments(&workspace, cx, &["/w/a.txt", "/w/b.txt", "/w/gone.txt"]);
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
    assert_eq!(host.loads(Path::new("/w/b.txt")), 1);
    // セッションのタブを選び直し、セッションになかったファイルは新しいタブで開く（選んでいるタブの右）
    assert_eq!(tab_ids(&workspace, cx), [3, 6, 5]);
    assert_eq!(selected(&workspace, cx), 6);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/b.txt")));
    // 読めなかったものは知らせて、端末に出す文面も返す
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("/w/gone.txt"), "{failures:?}");
    assert!(
        told(&workspace, cx)
            .iter()
            .any(|text| text.contains("/w/gone.txt")),
        "{:?}",
        told(&workspace, cx)
    );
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

// ---- 閉じる前の確認 ----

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

// ---- パレット ----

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
    // 開いたときに選ばれている行（今のテーマ）を、設定ファイルの `theme.preset` に書く
    let writes = host.config_writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    let (section, key, name) = &writes[0];
    assert_eq!((section.as_str(), key.as_str()), ("theme", "preset"));
    let current = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(&current, name);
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

// ---- フォルダ・ファイルマネージャ ----

/// テーマと言語の定義を置くフォルダは、なければ作ってから開く
#[gpui_kit::test]
fn plugin_folders_are_created_before_opening(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, None);
    act(cx, crate::actions::OpenThemesFolder);
    act(cx, crate::actions::OpenSyntaxFolder);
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
    act(cx, crate::actions::RevealInFileManager);
    assert_eq!(host.revealed(), []);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, crate::actions::RevealInFileManager);
    assert_eq!(
        host.revealed(),
        [(PathBuf::from("/w/a.txt"), crate::host::Reveal::Select)]
    );
}

// ---- 設定の読み直し ----

#[gpui_kit::test]
fn vim_toggled_at_runtime_stays_after_the_settings_are_reloaded(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let session = Session {
        tabs: vec![scratch(1, "abc")],
        selected: Some(DocumentId::new(1)),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    // デフォルトは ON
    act(cx, crate::actions::ToggleVim);
    assert!(!vim_enabled(&workspace, cx));
    // 設定ファイルを書き換えた（Vim のことは書いていない）
    host.write_config("[editor]\n");
    reload_settings(cx);
    assert_eq!(
        told(&workspace, cx).last().map(String::as_str),
        Some("Settings reloaded")
    );
    assert!(!vim_enabled(&workspace, cx));
    // タブにも当たっている（`x` はそのまま入る）
    input(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("xabc"));
}

#[gpui_kit::test]
fn choosing_a_theme_keeps_vim_toggled_at_runtime(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, crate::actions::ToggleVim);
    // テーマを選ぶと設定ファイルに書くので、少しあとに設定を読み直す
    act(cx, SelectTheme);
    press(cx, "enter");
    reload_settings(cx);
    assert_eq!(
        told(&workspace, cx).last().map(String::as_str),
        Some("Settings reloaded")
    );
    assert!(!vim_enabled(&workspace, cx));
    // テーマは読み直した設定のもの（選んだテーマ）
    let (_, _, name) = host.config_writes().pop().unwrap();
    let current = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(current, name);
    // もう一度切り替えれば ON に戻る
    act(cx, crate::actions::ToggleVim);
    assert!(vim_enabled(&workspace, cx));
}

#[gpui_kit::test]
fn reloaded_mode_colors_reach_the_mode_indicator(cx: &mut TestAppContext) {
    use zz_core::config::Color;
    use zz_core::vim::ModeKind;
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (_workspace, cx) = open(cx, &host, None);
    let background = |mode, cx: &mut VisualTestContext| {
        cx.update(|_, cx| crate::theme::mode_badge(mode, cx).map(|badge| badge.background))
    };
    let normal = background(ModeKind::Normal, cx);
    assert!(normal.is_some());
    // 書いたモードだけ変わる
    host.write_config("[vim]\ninsert_color = \"#203050\"\n");
    reload_settings(cx);
    assert_eq!(background(ModeKind::Insert, cx), Color::parse("#203050"));
    assert_eq!(background(ModeKind::Normal, cx), normal);
    // 色を付けない
    host.write_config("[vim]\nmode_colors = false\n");
    reload_settings(cx);
    assert_eq!(background(ModeKind::Normal, cx), None);
}

#[gpui_kit::test]
fn a_syntax_error_on_reload_keeps_the_current_settings(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config("[vim]\nenabled = false\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    // 書いている途中で、構文の誤りがある（デフォルト値に戻すと Vim が ON になる）
    host.write_config("[vim]\nenabled = \n");
    reload_settings(cx);
    assert!(!vim_enabled(&workspace, cx));
    let message = told(&workspace, cx).pop().unwrap_or_default();
    assert!(message.contains("config.toml"), "{message}");
    // 直せば読み直す
    host.write_config("[vim]\nenabled = true\n");
    reload_settings(cx);
    assert!(vim_enabled(&workspace, cx));
}

// ---- セッション ----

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

/// 保存していないファイルの本文はセッションに書き出され、そのセッションから戻すと同じ本文で開く
/// （ディスクのファイルは古いまま）。カーソルを動かしただけでは書き出さない
#[gpui_kit::test]
fn unsaved_text_is_written_to_the_session_and_restored(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let saved = {
        let (workspace, cx) = open_with(
            cx,
            &host,
            Some(session(vec![file(1, "/w/a.txt")], 1)),
            without_vim(),
        );
        wait_for_persist(cx);
        let written = host.sessions().len();
        press(cx, "right");
        wait_for_persist(cx);
        assert_eq!(host.sessions().len(), written, "カーソルだけで書き出した");
        input(cx, "X");
        wait_for_persist(cx);
        assert_eq!(active_text(&workspace, cx).as_deref(), Some("aXlpha\n"));
        host.last_session().expect("the session is written")
    };
    let texts: Vec<Option<&str>> = saved.tabs.iter().map(|tab| tab.text.as_deref()).collect();
    assert_eq!(texts, [Some("aXlpha\n")]);
    assert_eq!(saved.tabs[0].cursor, 2);
    let (workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("aXlpha\n"));
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a.txt")));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"alpha\n"[..]));
    // 本文はセッションにあるので、ファイルは最初に開いたときの 1 回しか読まない
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
}

/// Excel 型の CSV（行は CRLF・セルの中は LF）を開いてから言語をプレーンテキストに変え、保存していない変更の
/// あるままセッションから戻しても、セルの中の改行は読み込んだときのまま LF で保存する（改行の見分けは読み込んだ
/// ときの言語の区切り文字でして、あとで言語を変えても判定し直さない。セッションをまたいでも同じ）
#[gpui_kit::test]
fn an_excel_style_csv_turned_into_plain_text_keeps_its_line_endings_after_a_restore(
    cx: &mut TestAppContext,
) {
    let on_disk = b"a,\"x\ny\"\r\nb,c\r\n";
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.csv", on_disk));
    let saved = {
        let (workspace, cx) = open_with(cx, &host, None, without_vim());
        open_path(&workspace, cx, "/w/a.csv");
        let plain = crate::languages::current().plain();
        cx.update(|window, cx| {
            let view = workspace
                .read(cx)
                .active()
                .cloned()
                .expect("a document tab");
            view.update(cx, |view, cx| {
                view.send_document(DocumentEvent::SetLanguage(plain), window, cx);
            });
        });
        cx.run_until_parked();
        input(cx, "X");
        wait_for_persist(cx);
        assert_eq!(
            active_text(&workspace, cx).as_deref(),
            Some("Xa,\"x\ny\"\nb,c\n")
        );
        host.last_session().expect("the session is written")
    };
    let (workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
    assert_eq!(
        active_text(&workspace, cx).as_deref(),
        Some("Xa,\"x\ny\"\nb,c\n")
    );
    press(cx, &primary("s"));
    assert_eq!(
        host.bytes("/w/a.csv").as_deref(),
        Some(&b"Xa,\"x\ny\"\r\nb,c\r\n"[..])
    );
}

/// 書き出すたびに、変わっていないタブの本文は前に書き出したときの写し（同じ `Arc`）を渡し、写さない。
/// 変わったタブだけ新しい版の本文になり、そのセッションから戻すとどのタブの本文も戻る
#[gpui_kit::test]
fn unchanged_tabs_reuse_the_copy_written_last_time(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let saved = session(vec![scratch(1, "one\n"), scratch(2, "two\n")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
    // 選んでいないタブは画面を作っていないので、選んで作ってから元のタブに戻って打つ
    act(cx, SelectLastTab);
    act(cx, SelectTab1);
    input(cx, "a");
    wait_for_persist(cx);
    let first = host.last_session().expect("the session is written");
    input(cx, "b");
    wait_for_persist(cx);
    let second = host.last_session().expect("the session is written");
    let text = |session: &Session, index: usize| session.tabs[index].text.clone().unwrap();
    assert_eq!(&*text(&first, 0), "aone\n");
    assert_eq!(&*text(&second, 0), "abone\n");
    assert!(
        Arc::ptr_eq(&text(&first, 1), &text(&second, 1)),
        "変わっていないタブを写した"
    );
    // 書き出したものと、タブが今貸す写しも同じ
    let lent = workspace.read_with(cx, |workspace, cx| {
        workspace
            .documents()
            .find(|(tab, _)| tab.id == DocumentId::new(2))
            .map(|(_, view)| view.read(cx).text(cx))
    });
    assert!(lent.is_some_and(|lent| Arc::ptr_eq(&lent, &text(&second, 1))));
    let (workspace, cx) = open_with(cx, &host, Some(second), without_vim());
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("abone\n"));
    act(cx, SelectLastTab);
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("two\n"));
}

/// セッションを書き出せなかったと知らせた回数
fn session_failures(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    told(workspace, cx)
        .iter()
        .filter(|text| text.contains("session"))
        .count()
}

#[gpui_kit::test]
fn a_session_that_cannot_be_written_is_reported_once(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    host.set_session_writable(false);
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        session_failures(&workspace, cx),
        1,
        "{:?}",
        told(&workspace, cx)
    );
    // 続けて書けなくても、もう知らせない
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        session_failures(&workspace, cx),
        1,
        "{:?}",
        told(&workspace, cx)
    );
    // 書けるようになってから、また書けなくなったら知らせる
    host.set_session_writable(true);
    act(cx, SelectTab1);
    wait_for_persist(cx);
    assert_eq!(host.sessions().len(), 1);
    host.set_session_writable(false);
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        session_failures(&workspace, cx),
        2,
        "{:?}",
        told(&workspace, cx)
    );
}

// ---- 差分ビューア ----

#[gpui_kit::test]
fn vim_tab_commands_work_in_the_diff_viewer(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("abd".into())));
    act(cx, crate::actions::CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
    press(cx, ":");
    input(cx, "bn");
    press(cx, "enter");
    assert_eq!(selected(&workspace, cx), 1);
}

// ---- 同じファイル ----

#[gpui_kit::test]
fn a_file_opened_by_another_name_selects_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, NewTab);
    open_path(&workspace, cx, "/w/sub/../a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 2);
    act(cx, SelectLastTab);
    open_path(&workspace, cx, "/w/link.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 2);
    // 最近使ったファイルにも、別の名前は増えない
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
}

#[gpui_kit::test]
fn a_symlink_keeps_its_own_path_and_saves_to_the_target(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/link.txt");
    assert_eq!(
        active_path(&workspace, cx),
        Some(PathBuf::from("/w/link.txt"))
    );
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    input(cx, "x");
    act(cx, crate::actions::Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xalpha\n"[..]));
}

#[gpui_kit::test]
fn reopening_an_open_file_selects_its_tab_without_reading_it_again(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, NewTab);
    // ほかのアプリが消した。開いているタブの中身はまだある
    host.remove_file("/w/a.txt");
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(told(&workspace, cx), Vec::<String>::new());
}

// ---- アプリのショートカットと Vim ----

/// Vim の Normal モードでも、保存などのアプリのショートカットが効く。
/// Linux では修飾キーが Ctrl なので、Vim が使わない Ctrl のキーまで Vim が受け取ると効かなくなる
#[gpui_kit::test]
fn app_shortcuts_work_in_vim_normal_mode(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    // Normal モードの `x` で 1 文字消して、保存のショートカット
    input(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("bc\n"));
    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    // 新しいタブ・タブを閉じる
    press(cx, &primary("t"));
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    press(cx, &primary("w"));
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
}
