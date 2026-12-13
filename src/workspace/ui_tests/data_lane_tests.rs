//! 設定・状態・データのフォルダの仕事（I/O ワーカーの、パスごとのレーン）を止めている間も、画面は止まらず、本文の
//! 編集が進む。止めたレーンには、確かめるだけの仕事は 1 つだけ並び、置き換える書き出しは、あとで頼んだ中身に
//! まとまる。レーンを流すと、届いた結果を画面に反映する。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::KeyStyle;

use super::{
    act, input, keymap, last_notice, open_path, open_with, palette_open, press, reload_settings,
    selected_document_text, session, untitled, wait_for_persist, without_vim,
};
use crate::actions::{NewTab, SelectTheme, ToggleCommandPalette};
use crate::host::memory::MemoryHost;
use crate::host::{DataKind, JobKind};
use crate::workspace::Workspace;
use crate::workspace::config_watch::CONFIG_POLL;

fn plain_host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_config("keymap = \"plain\"\n")
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    )
}

/// 無題のタブ 1 つ（中身 `abc`）を、キーの流儀を「ふつうのキー」にして開く
fn open_plain<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_with(
        cx,
        host,
        Some(session(vec![untitled(1, "abc")], 1)),
        without_vim(),
    )
}

/// 本文を打ち、選んでいるタブに入ったことを確かめる（画面が止まっていない）
fn typing_goes_on(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
    input(cx, text);
    let shown = selected_document_text(workspace, cx).unwrap_or_default();
    assert!(shown.contains(text), "{shown:?}");
}

/// 設定ファイルのレーンを止めている間、更新日時を確かめる仕事は 1 つだけ並ぶ（返事を待つ間、次の回を頼まない）。
/// 本文の編集は進み、流すと、変わった設定を読み直す
#[gpui_kit::test]
fn checking_the_config_waits_on_its_lane_while_editing_goes_on(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let lane = host.data_lane(DataKind::ConfigModified);
    host.hold_lane(&lane);
    host.write_config("keymap = \"vim\"\n");
    cx.executor().advance_clock(CONFIG_POLL * 5);
    cx.run_until_parked();
    assert_eq!(
        host.queued(&lane),
        [JobKind::Data(DataKind::ConfigModified)]
    );
    typing_goes_on(&workspace, cx, "x");
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.release_lane(&lane);
    cx.run_until_parked();
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
}

/// 設定フォルダ（テーマと言語の定義）のレーンを止めている間、読み直した設定はまだ当てない。本文の編集は進み、流すと
/// 当てる
#[gpui_kit::test]
fn rereading_the_definitions_waits_on_their_lane_while_editing_goes_on(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let lane = host.data_lane(DataKind::ReadDefinitions);
    host.hold_lane(&lane);
    host.write_config("keymap = \"vim\"\n");
    reload_settings(cx);
    assert_eq!(
        host.queued(&lane),
        [JobKind::Data(DataKind::ReadDefinitions)]
    );
    typing_goes_on(&workspace, cx, "x");
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.release_lane(&lane);
    cx.run_until_parked();
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
}

/// 状態ファイルのレーンを止めている間、選んだテーマはまだ書かず、知らせない。本文の編集は進み、流すと書いて知らせる
#[gpui_kit::test]
fn choosing_a_theme_waits_on_the_state_lane_while_editing_goes_on(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let lane = host.data_lane(DataKind::ChangeState);
    host.hold_lane(&lane);
    act(cx, SelectTheme);
    press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(host.queued(&lane), [JobKind::Data(DataKind::ChangeState)]);
    assert_eq!(host.state().and_then(|state| state.choices.theme), None);
    typing_goes_on(&workspace, cx, "x");
    host.release_lane(&lane);
    cx.run_until_parked();
    let name = host
        .state()
        .and_then(|state| state.choices.theme)
        .map(|theme| theme.to_string());
    assert!(name.is_some());
    assert_eq!(
        last_notice(&workspace, cx),
        name.map(|name| format!("Theme set to {name}"))
    );
}

/// 最近使ったファイルのレーンを止めている間に 2 つ開くと、書き出しは最後の一覧 1 つにまとまる。本文の編集は進む
#[gpui_kit::test]
fn recent_files_wait_on_their_lane_and_only_the_last_list_is_written(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let lane = host.data_lane(DataKind::SaveRecent);
    host.hold_lane(&lane);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    assert_eq!(host.queued(&lane), [JobKind::Data(DataKind::SaveRecent)]);
    assert_eq!(host.recent(), Vec::<PathBuf>::new());
    typing_goes_on(&workspace, cx, "x");
    host.release_lane(&lane);
    cx.run_until_parked();
    assert_eq!(
        host.recent(),
        [PathBuf::from("/w/b.txt"), PathBuf::from("/w/a.txt")]
    );
}

/// パレットで最近使ったコマンドのレーンを止めている間も、コマンドを実行でき、本文の編集は進む
#[gpui_kit::test]
fn recent_commands_wait_on_their_lane_while_editing_goes_on(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let lane = host.data_lane(DataKind::SaveRecentCommands);
    host.hold_lane(&lane);
    act(cx, ToggleCommandPalette);
    input(cx, "New Tab");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        host.queued(&lane),
        [JobKind::Data(DataKind::SaveRecentCommands)]
    );
    assert_eq!(host.recent_commands(), []);
    typing_goes_on(&workspace, cx, "x");
    host.release_lane(&lane);
    cx.run_until_parked();
    assert_eq!(host.recent_commands().len(), 1);
}

/// データフォルダのレーンを止めている間に 2 度変えると、セッションの書き出しは新しい中身 1 つにまとまる（古い中身で
/// 上書きしない）。本文の編集は進む
#[gpui_kit::test]
fn the_session_waits_on_the_data_lane_and_only_the_newest_is_written(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    wait_for_persist(cx);
    let written = host.sessions().len();
    let lane = host.data_lane(DataKind::PersistSession);
    host.hold_lane(&lane);
    act(cx, NewTab);
    wait_for_persist(cx);
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        host.queued(&lane),
        [JobKind::Data(DataKind::PersistSession)]
    );
    assert_eq!(host.sessions().len(), written);
    typing_goes_on(&workspace, cx, "x");
    host.release_lane(&lane);
    cx.run_until_parked();
    let sessions = host.sessions();
    assert_eq!(sessions.len(), written + 1);
    assert_eq!(sessions.last().map(|session| session.tabs.len()), Some(3));
}

/// 使用回数のファイルのレーンを止めている間、表はまだ開かない。本文の編集は進み、流すと開く
#[gpui_kit::test]
fn the_usage_table_waits_on_its_lane_while_editing_goes_on(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let tabs = |cx: &mut VisualTestContext| super::tab_ids(&workspace, cx).len();
    let before = tabs(cx);
    let lane = host.data_lane(DataKind::AddUsage);
    host.hold_lane(&lane);
    act(cx, ToggleCommandPalette);
    input(cx, "zz: show usage");
    press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(host.queued(&lane), [JobKind::Data(DataKind::AddUsage)]);
    assert_eq!(tabs(cx), before);
    typing_goes_on(&workspace, cx, "x");
    host.release_lane(&lane);
    cx.run_until_parked();
    assert_eq!(tabs(cx), before + 1);
}

/// 入力の記録のフォルダのレーンを止めている間、記録はまだ始まらない。本文の編集は進み、流すと始まる
#[gpui_kit::test]
fn a_recording_starts_after_its_lane_is_released(cx: &mut TestAppContext) {
    let host = plain_host();
    let (workspace, cx) = open_plain(cx, &host);
    let recording = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, _| workspace.recording.is_some())
    };
    let lane = host.data_lane(DataKind::SaveRecording);
    host.hold_lane(&lane);
    act(cx, ToggleCommandPalette);
    input(cx, "zz: record a scene");
    press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(host.queued(&lane), [JobKind::Data(DataKind::SaveRecording)]);
    assert!(!recording(cx));
    typing_goes_on(&workspace, cx, "x");
    host.release_lane(&lane);
    cx.run_until_parked();
    assert!(recording(cx));
    assert_eq!(host.recordings().len(), 1);
}
