//! ウインドウ（タブの並び・パレット・閉じる前の確認・セッション）を、画面を出さずに確かめるテスト。
//!
//! 外界には記憶だけの [`MemoryHost`] を渡すので、利用者の設定フォルダやデータフォルダには触らない。
//! タブの並びの決まりそのものは `zz-core` の `app::tabs` のテストにある。ここでは画面とのつなぎ込みを確かめる。
//!
//! 機能ごとのテストは子のモジュールに分ける。どれも、このファイルの「補助」の関数（ウインドウを出す `open`・
//! Action を送る `act`・キーの `press`・文字の `input`・知らせた文の `notices_shown` など）を `super::` から使う。
//! 子のモジュールのファイル名は `_tests.rs` で終える。
//!
//! | モジュール | 確かめること |
//! |---|---|
//! | このファイル | 起動と復元・開く・閉じる前の確認・フォルダとファイルマネージャ・差分ビューアでの Vim の `:`・同じファイル・アプリのショートカット |
//! | [`tabs_tests`] | タブの操作の Action（番号・次 / 前・ピン留め・まとめて閉じる・パスのコピー・開く・落とす・Vim の `:wa` など） |
//! | [`tab_bar_tests`] | タブバーのマウスの操作（選ぶ・閉じる・ピンを外す・中ボタン・右クリックとそのメニュー・並べ替え・左右のスクロール） |
//! | [`palette_tests`] | パレットの開閉と実行（コマンド・ファイルの検索・テーマ・Vim の `:`・常に出す入力欄） |
//! | [`everywhere_tests`] | すべてを検索の開閉（同じ操作で閉じる・Normal の Space 2 回）と選んだ行の実行、`>` の `recently used`、パレットの Undo / Redo |
//! | [`double_shift_tests`] | Shift 2 回ですべてを検索を開く・閉じる（時刻・挟んだキー・マウス・スクロール・設定・変換中・前面でないとき・タブがいくつでも 1 回） |
//! | [`arguments_tests`] | 起動の引数（`--diff`・`パス:行:列`・`+行`。開けないときの知らせ・始めの無題のタブを閉じるか） |
//! | [`handoff_tests`] | 端末の `zz` が動いている zz に渡した頼み（開く・位置・開いていれば選ぶ・始めの無題のタブを閉じない・`--wait` の返事） |
//! | [`compare_tests`] | 比べて開いた差分のタブとしての動き（比べる操作そのものは、テキストのタブの `text_tab::ui_tests::compare`） |
//! | [`change_mark_press_tests`] | 変更箇所の印を押して開く差分のタブ（相手は保存されているファイルか HEAD。カーソルは変更の頭。元のタブのカーソルは動かない） |
//! | [`table_focus_tests`] | 表表示（CSV）のタブのフォーカス（タブを替えて戻る・パレットを閉じる）と、そのあとの表のキー |
//! | [`vim_keys_tests`] | キーの表（モード × キー → 起きること）を macOS と Linux で固定する。表表示（CSV）のタブの `gt` `gT` |
//! | [`deferred_tests`] | セッションから戻したタブの遅延（選ぶまで読まない・作らない、書き出し・同じファイル・閉じる前の確認） |
//! | [`text_pane_entries_tests`] | テキストのタブ（設定 `text_pane`）で開くとき、どの開き方でも文書の画面を作らない（開き方ごとの `#[test]`） |
//! | [`text_pane_loading_tests`] | テキストのタブ（設定 `text_pane`）で、ファイルを開く途中と戻したタブを読む途中（読み終えてから書く・比べる） |
//! | [`clipboard_keys_tests`] | 本物のアプリと同じく `Root` で包んだウインドウで、コピー・カット・貼り付けのキー |
//! | [`settings_tests`] | 設定の読み直し（動かしている間に切り替えた Vim が残る・モードの色・構文の誤り）と、テーマを選んだときの書き先（開いている設定ファイルのタブ・後回しのタブ・読み取り専用・2 つのタブ・Insert モード） |
//! | [`reopen_tests`] | 閉じたタブを開き直す（覚えるタブ・まとめて閉じたときの順・開けないときの知らせ・キー） |
//! | [`session_tests`] | セッションの書き出し（まとめて書く・保存していない本文・写しの使い回し・書けないときの知らせ） |
//! | [`keys_tests`] | キーの一覧のタブ（パレットの `zz: show keys` と Vim の `:help`。読むだけの Markdown のタブ・開いていれば移る・確かめずに閉じる・セッションに残さない） |
//! | [`cursor_blink_tests`] | カーソルの点滅（ウインドウやタブに戻ってきたら始めから数え直す） |
//! | [`huge_line_tests`] | いちばん長い行がとても長いファイルを開く前に尋ねる（やめる・開く・1 つずつ・同じファイルは 1 回・引数と起動のときの無題のタブ・セッションと `:e!` では尋ねない） |
//! | [`external_change_tests`] | ほかのアプリが書き換えたファイルを黙って上書きしない（Vim を使わないときの保存のキーとメニュー・パレットの上書きと読み直し・`:wa`・戻したタブ） |
//! | [`visual_tab_switch_tests`] | Visual モードのまま `gt` 以外の入口（Ctrl-Tab・番号・タブバー・パレット・新しいタブ・差分のタブ）でタブを移ると、離れた文書は Visual モードを抜ける（同じタブ・ほかのタブを閉じたときは抜けない） |
//! | [`zz_command_tests`] | パレットの `zz: install shell command`（外界に 1 回頼む・結果ごとの知らせとログ・キーもメニューもない） |
//! | [`prompt_tests`] | zz のコンポーネントの問いの窓（キーで答える・後ろの本文とタブとパレットと Shift 2 回にキーもクリックも届かない・答えたら本文に戻る・`Root` で包んだウインドウの Tab と取り消しのキー）。このモジュールだけが窓を入れる |

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    AppContext as _, Context, Entity, Render, TestAppContext, VisualTestContext, Window,
};
use zz_core::app::document::{Document, Location};
use zz_core::app::tabs::{Pin, Tab, TabId, TabsEvent};
use zz_core::cli::Launch;
use zz_core::config::{AppConfig, KeyStyle};

use super::palette_control::PaletteScope;
use super::{Remembered, Workspace};
use crate::actions::{CloseOtherTabs, CloseTab, NewTab, TogglePin};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::tab_content::TabContent;
use crate::test_support::{act, input, press, primary, render, set_clipboard};

mod arguments_tests;
mod background_io_tests;
mod clipboard_keys_tests;
mod compare_tests;
mod cursor_blink_tests;
mod data_lane_tests;
mod deferred_loading_tests;
mod deferred_tests;
mod double_shift_tests;
mod everywhere_tests;
mod exit_writes_tests;
mod external_change_tests;
mod handoff_tests;
mod held_lane_tests;
mod huge_line_tests;
mod keys_tests;
mod measure_tests;
mod new_file_tests;
mod notice_log_tests;
mod palette_tests;
mod populate_tests;
mod prompt_tests;
mod reopen_tests;
mod session_tests;
mod settings_tests;
mod tab_bar_tests;
mod tab_name_tests;
mod table_focus_tests;
mod tabs_tests;
mod text_pane_entries_tests;
mod text_pane_loading_tests;
mod vim_keys_tests;
mod visual_tab_switch_tests;
mod zz_command_tests;

// ---- 補助（子のモジュールからも使う） ----

/// 書き出しを待つ時間より少し長く
const AFTER_PERSIST: Duration = Duration::from_millis(600);

/// ウインドウを見えない画面に出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_with(cx, host, session, AppConfig::default())
}

/// 設定を指定してウインドウを見えない画面に出す
fn open_with<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    config: AppConfig,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_launched(cx, host, session, config, Launch::Normal)
}

/// 起動の種類も指定してウインドウを見えない画面に出す
fn open_launched<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    config: AppConfig,
    launch: Launch,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let remembered = Remembered::read(session, host.as_ref());
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        Workspace::new(config, remembered, launch, &[], host, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (workspace, cx)
}

/// 本物のアプリ（`gpui_kit::open_window`）と同じく、`Workspace` を `Root` で包んで見えない画面に出す
/// （`Root` も自分の文脈で Cmd-C を受ける。Linux の右クリックのメニューも `Root` の上に出る）
fn open_in_root<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    config: AppConfig,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_wrapped(cx, host, None, config, gpui_kit::base::Root::new)
}

/// `Workspace` を、`wrap` で作る根の画面の中に置いて見えない画面に出す。根の画面が `Workspace` でないので、
/// フォーカスが画面に見つからない Action は（本物のアプリと同じく）`Workspace` に届かない
fn open_wrapped<'a, V: Render>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    config: AppConfig,
    wrap: impl FnOnce(Entity<Workspace>, &mut Window, &mut Context<V>) -> V + 'static,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let remembered = Remembered::read(session, host.as_ref());
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let workspace =
            cx.new(|cx| Workspace::new(config, remembered, Launch::Normal, &[], host, window, cx));
        *slot.borrow_mut() = Some(workspace.clone());
        wrap(workspace, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let workspace = built
        .borrow_mut()
        .take()
        .expect("the window built the workspace");
    (workspace, cx)
}

/// Vim を ON にして、中身が `abc` の無題のタブ 1 つで始める
fn open_vim<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let session = Session {
        tabs: vec![untitled(1, "abc")],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    open_with(cx, host, Some(session), with_vim())
}

/// Vim を ON にした設定（デフォルトも ON だが、Vim のキーを使うテストでは明示する）
fn with_vim() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    }
}

/// Vim を OFF にした設定（デフォルトは ON）
fn without_vim() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Plain,
        ..AppConfig::default()
    }
}

fn open_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(Path::new(path), window, cx);
        });
    });
    cx.run_until_parked();
}

/// 並びの `number` 番目（1 始まり。Vim の `{N}gt` と同じ数え方）のタブを選ぶ（タブバーで押したのと同じ）
fn select_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, number: usize) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.send(TabsEvent::SelectIndex(number - 1), window, cx);
    });
    cx.run_until_parked();
}

/// 最後のタブを選ぶ（Vim の `]B` と同じ）
fn select_last_tab(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.send(TabsEvent::SelectLast, window, cx);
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
fn selected_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    workspace.read_with(cx, Workspace::selected_path)
}

/// 選んでいるタブの本文（テキストのタブか文書の画面。読み込み中と差分のタブは `None`）
fn selected_document_text(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| match workspace.selected_content()? {
        TabContent::Text(tab) => Some(tab.read(cx).text()),
        TabContent::Document(view) => Some(view.read(cx).text(cx).to_string()),
        TabContent::Diff(_) | TabContent::Loading(_) => None,
    })
}

/// 選んでいるタブの、裏のスレッドでしている読み書き
fn selected_file_work(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<zz_core::app::document::FileWork> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.selected_content()?.file_work(cx)
    })
}

/// 選んでいるタブが、読み込み中の表示（`LoadingView`）か
fn selected_is_loading(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| {
        matches!(workspace.selected_content(), Some(TabContent::Loading(_)))
    })
}

/// 選んでいるタブのカーソル（テキストのタブは描く位置、文書の画面はエディタのカーソル。読み込み中と差分のタブは
/// `None`）
fn selected_cursor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
    workspace.read_with(cx, |workspace, cx| match workspace.selected_content()? {
        TabContent::Text(tab) => Some(tab.read(cx).text_cursor()),
        TabContent::Document(view) => Some(view.read(cx).editor().read(cx).cursor()),
        TabContent::Diff(_) | TabContent::Loading(_) => None,
    })
}

/// 選んでいるタブのステータスバーに出ている知らせ（テキストのタブは本文の画面で打っているコマンドラインも。差分の
/// タブは `None`）
fn selected_notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| match workspace.selected_content()? {
        TabContent::Text(tab) => tab.read(cx).message(),
        TabContent::Loading(view) => view
            .read(cx)
            .shown_notice()
            .map(|(text, _)| text.to_string()),
        TabContent::Document(view) => view.read(cx).notice_text().map(str::to_string),
        TabContent::Diff(_) => None,
    })
}

/// 選んでいるタブが差分ビューアなら、その画面
fn selected_diff(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<DiffView>> {
    workspace.read_with(cx, |workspace, _| match workspace.selected_content()? {
        TabContent::Diff(view) => Some(view.clone()),
        TabContent::Document(_) | TabContent::Text(_) | TabContent::Loading(_) => None,
    })
}

/// 選んでいる差分のタブの一覧で、変わった所として強調する文字列（一覧の行の順。差分のタブでなければ空）
fn diff_highlights(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    let Some(view) = selected_diff(workspace, cx) else {
        return Vec::new();
    };
    view.read_with(cx, |view, cx| {
        view.text_listings()
            .iter()
            .flat_map(|listing| {
                let listing = listing.read(cx);
                let text = listing.text();
                let lines = listing.listing_lines().unwrap_or_default();
                lines
                    .iter()
                    .flat_map(|line| &line.changed)
                    .map(|range| text[range.clone()].to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    })
}

fn palette_open(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.palette.is_some())
}

/// 開いているパレットの種類が `scope` に当たるか（開いていなければ `false`）
fn shown(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    scope: impl FnOnce(&PaletteScope) -> bool,
) -> bool {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .palette
            .as_ref()
            .is_some_and(|open| scope(&open.scope))
    })
}

/// ステータスバーで知らせたこと（古い順）
fn notices_shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, _| workspace.notices_shown.borrow().clone())
}

/// 最後に知らせたこと
fn last_notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    notices_shown(workspace, cx).pop()
}

/// 捕まえたログのうち、`:wa` が飛ばしたタブの行（書いた順）
fn save_skipped_lines(logged: &[crate::test_support::LogLine]) -> Vec<&str> {
    logged
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("file.save_skipped"))
        .collect()
}

/// 無題のタブ（`text` を持つ）
fn untitled(id: u128, text: &str) -> SessionTab {
    SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot: Document::untitled().snapshot(),
        text: Some(text.into()),
        cursor: 0,
        top_line: 0,
    }
}

/// 保存済みのファイルのタブ（中身は開き直す）
fn file(id: u128, path: &str) -> SessionTab {
    let mut snapshot = Document::untitled().snapshot();
    snapshot.location = Location::File(PathBuf::from(path));
    SessionTab {
        tab: Tab {
            id: TabId::new(id),
            pin: Pin::Unpinned,
        },
        snapshot,
        text: None,
        cursor: 0,
        top_line: 0,
    }
}

/// ピン留めしたタブにする
fn pinned(mut session_tab: SessionTab) -> SessionTab {
    session_tab.tab.pin = Pin::Pinned;
    session_tab
}

/// 保存しておいたセッション（`selected` を選んでいる）
fn session(tabs: Vec<SessionTab>, selected: u128) -> Session {
    Session {
        tabs,
        selected: Some(TabId::new(selected)),
        save_temporaries: Vec::new(),
    }
}

/// 中身のない無題のタブ `1`〜`count` を並べ、`selected` を選んでいるセッション
fn empty_tabs(count: u128, selected: u128) -> Session {
    session((1..=count).map(|id| untitled(id, "")).collect(), selected)
}

/// 設定ファイルが変わったと気づくまで時間を進める
fn reload_settings(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(super::config_watch::CONFIG_POLL + Duration::from_millis(100));
    cx.run_until_parked();
}

fn keymap(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> KeyStyle {
    workspace.read_with(cx, |workspace, _| workspace.config.keymap)
}

fn wait_for_persist(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
}

// ---- 起動と復元・開く ----

#[gpui_kit::test]
fn starts_with_one_empty_untitled_tab_without_a_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_path(&workspace, cx), None);
}

#[gpui_kit::test]
fn restores_tabs_from_the_session_and_skips_files_that_are_gone(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = Session {
        tabs: vec![
            untitled(4, "memo"),
            file(7, "/w/a.txt"),
            file(9, "/w/gone.txt"),
        ],
        selected: Some(TabId::new(7)),
        save_temporaries: Vec::new(),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    // 選ぶまで読まないので、消えたファイルのタブもまだある
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 9]);
    assert_eq!(selected(&workspace, cx), 7);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    // 新しいタブの ID は、戻したタブの ID とぶつからない
    act(cx, NewTab);
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 10, 9]);
    // 選ぶと読めないので閉じ、次に選ばれたタブで知らせる
    select_last_tab(&workspace, cx);
    assert_eq!(tab_ids(&workspace, cx), [4, 7, 10]);
    assert_eq!(selected(&workspace, cx), 10);
    assert!(
        notices_shown(&workspace, cx)
            .iter()
            .any(|text| text.contains("/w/gone.txt"))
    );
}

/// 起動のときに渡された引数（コマンドラインに書いたまま）を開く
fn open_arguments(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, arguments: &[&str]) {
    let arguments: Vec<_> = arguments.iter().map(std::ffi::OsString::from).collect();
    let parsed = zz_core::cli::parse(&arguments).expect("the arguments are valid");
    let zz_core::cli::Invocation::Run(zz_core::cli::Run { requests, .. }) = parsed else {
        unreachable!("the arguments open a window: {arguments:?}");
    };
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_arguments(&requests, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 起動引数のファイルがセッションにもあれば、戻したタブを選ぶだけで、ファイルは 1 回しか読まない
#[gpui_kit::test]
fn a_startup_file_already_in_the_session_is_read_only_once(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_file("/w/gone.txt", "locked\n"),
    );
    // 読めないファイル（ない名前は新しいファイルとして開くので）
    host.set_readable("/w/gone.txt", false);
    let session = session(vec![file(3, "/w/a.txt"), untitled(5, "memo")], 5);
    let (workspace, cx) = open(cx, &host, Some(session));
    open_arguments(&workspace, cx, &["/w/a.txt", "/w/b.txt", "/w/gone.txt"]);
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
    assert_eq!(host.loads(Path::new("/w/b.txt")), 1);
    // セッションのタブを選び直し、セッションになかったファイルは新しいタブで開く（選んでいるタブの右）
    assert_eq!(tab_ids(&workspace, cx), [3, 6, 5]);
    assert_eq!(selected(&workspace, cx), 6);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    // 読めなかったものはウインドウで知らせ、端末には返さない
    assert!(
        notices_shown(&workspace, cx)
            .iter()
            .any(|text| text.contains("/w/gone.txt")),
        "{:?}",
        notices_shown(&workspace, cx)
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
    select_tab(&workspace, cx, 1);
    assert_eq!(selected(&workspace, cx), 1);
    select_last_tab(&workspace, cx);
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

/// テキストのタブ（設定 `text_pane`）で開いたファイルも、最近使ったファイルの先頭に出す
#[gpui_kit::test]
fn a_file_opened_as_a_text_tab_is_remembered_as_recent(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let config = crate::text_tab::testing::text_pane_config();
    let (workspace, cx) = open_with(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    assert!(workspace.read_with(cx, |workspace, _| workspace.selected_text_tab().is_some()));
    let recent = workspace.read_with(cx, |workspace, _| workspace.recent.paths().to_vec());
    assert_eq!(
        recent,
        [PathBuf::from("/w/b.txt"), PathBuf::from("/w/a.txt")]
    );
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
fn empty_untitled_tab_closes_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

#[gpui_kit::test]
fn untitled_tab_with_text_asks_before_closing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![untitled(1, ""), untitled(2, "memo")],
        selected: Some(TabId::new(2)),
        save_temporaries: Vec::new(),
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
    select_last_tab(&workspace, cx);
    act(cx, CloseOtherTabs);
    assert_eq!(tab_ids(&workspace, cx), [2, 1]);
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

/// 「Finder で表示」は、選んでいるタブのファイルを親のフォルダで選ぶ（無題のタブでは何もしない）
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
    select_last_tab(&workspace, cx);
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
        selected_path(&workspace, cx),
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
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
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
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc\n")
    );
    press(cx, &primary("s"));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    // 新しいタブ・タブを閉じる
    press(cx, &primary("t"));
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    press(cx, &primary("w"));
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
}
