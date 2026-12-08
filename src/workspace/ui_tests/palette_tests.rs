//! パレットの開閉と実行（コマンド・ファイルの検索・テーマ・Vim の `:`・常に出す入力欄）。
//!
//! パレットそのもの（打った文字で絞り込む・選んだ行で返すイベント）は `palette_view` のテストにある。
//! ここでは、ウインドウがパレットを出し入れし、選ばれたことを今のタブへの操作に直すことを確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext, px};
use zz_core::app::tabs::TabId;
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, Appearance};
use zz_core::encoding::FileMode;

use super::{
    PaletteScope, act, file, input, last_notice, open, open_path, open_vim, open_with,
    palette_open, press, primary, render, selected, selected_document_text, selected_path, session,
    shown, tab_ids, untitled, with_vim, without_vim,
};
use crate::actions::{CloseTab, GoToFile, SelectTheme, ToggleCommandPalette};
use crate::host::Host as _;
use crate::host::memory::MemoryHost;
use crate::session::Session;
use crate::workspace::Workspace;

/// 今当たっているテーマの名前
fn theme(cx: &mut VisualTestContext) -> SharedString {
    cx.update(|_, cx| crate::theme::current(cx))
}

/// テーマの一覧に並ぶ名前（並べる順）
fn theme_names(cx: &mut VisualTestContext) -> Vec<SharedString> {
    cx.update(|_, cx| crate::theme::names(cx))
}

/// 一覧で `current` の次の行のテーマ（一覧は今のテーマの行から始まるので、`down` 1 回で移る先）
fn next_theme(cx: &mut VisualTestContext, current: &SharedString) -> SharedString {
    let names = theme_names(cx);
    let index = names.iter().position(|name| name == current).unwrap();
    names[index + 1].clone()
}

/// 明るさを決めた設定。一覧は暗いテーマが先なので、明るいなら今のテーマは先頭でない行
fn appearance(appearance: Appearance) -> AppConfig {
    let mut config = AppConfig::default();
    config.theme.appearance = appearance;
    config
}

fn dark_theme() -> AppConfig {
    appearance(Appearance::Dark)
}

/// コマンドパレットを開き、`command` を打って実行する
fn run_from_palette(cx: &mut VisualTestContext, command: &str) {
    act(cx, ToggleCommandPalette);
    input(cx, command);
    press(cx, "enter");
}

/// 文書のタブごとの折り返し（並びの順）
fn soft_wraps(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<bool> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .documents()
            .map(|(_, view)| view.read(cx).soft_wraps())
            .collect()
    })
}

// ---- 開く・閉じる ----

/// 別のパレットを開くと、開いていたものと入れ替える。同じ操作をもう一度すると閉じる
#[gpui_kit::test]
fn another_palette_replaces_the_open_one_and_the_same_one_closes_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleCommandPalette);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Commands
    )));
    act(cx, GoToFile);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Files
    )));
    act(cx, SelectTheme);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Themes
    )));
    act(cx, SelectTheme);
    assert!(!palette_open(&workspace, cx));
}

/// パレットを閉じると、選んでいるタブにフォーカスが戻る（そのまま打てる）
#[gpui_kit::test]
fn closing_the_palette_returns_the_focus_to_the_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    act(cx, ToggleCommandPalette);
    press(cx, "escape");
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xabc")
    );
}

// ---- 開いたままタブを移る ----

/// パレットを開いたままキーでタブを移ると、パレットを閉じる（移った先のタブで打てる）
#[gpui_kit::test]
fn switching_tabs_closes_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, ""), untitled(2, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    act(cx, ToggleCommandPalette);
    press(cx, &primary("2"));
    assert_eq!(selected(&workspace, cx), 2);
    assert!(!palette_open(&workspace, cx));
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xabc")
    );
}

/// `:` のパレットを開いたままタブを移っても、`:` を押したタブの Vim はコマンドラインに残らない
#[gpui_kit::test]
fn switching_tabs_from_the_vim_command_palette_leaves_its_command_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc"), untitled(2, "")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    press(cx, ":");
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Ex(_)
    )));
    press(cx, &primary("2"));
    assert!(!palette_open(&workspace, cx));
    press(cx, &primary("1"));
    // Normal モードに戻っている（`x` で 1 文字消える）
    press(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc")
    );
}

/// テーマを試しているときにタブを移ると、パレットを閉じて設定のテーマに戻す
#[gpui_kit::test]
fn switching_tabs_while_previewing_a_theme_restores_the_configured_one(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, ""), untitled(2, "")], 1);
    let (_workspace, cx) = open_with(cx, &host, Some(session), dark_theme());
    let configured = theme(cx);
    act(cx, SelectTheme);
    press(cx, "down");
    assert_ne!(theme(cx), configured);
    press(cx, &primary("2"));
    assert_eq!(theme(cx), configured);
}

// ---- コマンドの実行 ----

/// タブの中で働くコマンド（検索）も、パレットから選べばタブに届く
#[gpui_kit::test]
fn a_command_for_the_inside_of_the_tab_reaches_it_from_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc")], 1);
    let (_workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    run_from_palette(cx, "find: open");
    render(cx);
    let find_bar = cx.update(|window, _| {
        window
            .try_find("find-pattern")
            .is_some_and(|field| field.visible())
    });
    assert!(find_bar);
}

/// 文書への操作（折り返し）は、選んでいるタブにだけ当たる
#[gpui_kit::test]
fn a_document_command_from_the_palette_changes_only_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc"), untitled(2, "def")], 2);
    let (workspace, cx) = open(cx, &host, Some(session));
    // 選んでいないタブは選ばれるまで画面を作らないので、一度選んで作っておく
    act(cx, crate::workspace::SelectTab1);
    act(cx, crate::workspace::SelectLastTab);
    assert_eq!(soft_wraps(&workspace, cx), [true, true]);
    run_from_palette(cx, "edit: toggle soft wrap");
    assert_eq!(soft_wraps(&workspace, cx), [true, false]);
}

/// ファイルへの操作（実行権）は、選んでいるタブのファイルに当たる
#[gpui_kit::test]
fn a_file_command_from_the_palette_changes_the_file_of_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    run_from_palette(cx, "permissions: toggle executable");
    let mode = host
        .file_mode(Path::new("/w/a.txt"))
        .ok()
        .map(FileMode::bits);
    assert_eq!(mode, Some(0o755));
}

/// Vim の `:` のパレットでふつうのコマンドを選ぶと実行し、Vim はコマンドラインを抜ける
#[gpui_kit::test]
fn an_ordinary_command_from_the_vim_command_palette_runs_and_leaves_the_command_line(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    press(cx, ":");
    input(cx, "toggle soft wrap");
    // 先頭の行は打ったものを Vim のコマンドとして実行する行なので、次の行のふつうのコマンドを選ぶ
    press(cx, "down");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(soft_wraps(&workspace, cx), [false]);
    press(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc")
    );
}

/// 読み取り専用のタブで、`:` のパレットから編集するコマンドを実行すると、止めてパレットを閉じ、Normal モードに戻る
/// （コマンドラインに残ると、見えない入力欄にキーが取られる）
#[gpui_kit::test]
fn an_editing_vim_command_in_a_read_only_tab_is_refused_and_leaves_the_command_line(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    run_from_palette(cx, "edit: toggle read only");
    press(cx, ":");
    input(cx, "s/a/z/");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc")
    );
    // Normal モードなので、`:` でまたパレットが開く
    press(cx, ":");
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Ex(_)
    )));
}

// ---- テーマ ----

/// テーマの一覧で行を移ると、そのテーマを試しに当てる。Esc で閉じると設定のテーマに戻す
#[gpui_kit::test]
fn the_theme_picker_previews_the_selected_theme_and_escape_restores_the_configured_one(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(cx, &host, None, dark_theme());
    let configured = theme(cx);
    act(cx, SelectTheme);
    let next = next_theme(cx, &configured);
    press(cx, "down");
    assert_eq!(theme(cx), next);
    press(cx, "escape");
    assert_eq!(theme(cx), configured);
}

/// テーマを決めると、そのテーマを当てたまま閉じて、決めたことを知らせる
#[gpui_kit::test]
fn choosing_a_theme_keeps_it_applied_and_says_so(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, dark_theme());
    let configured = theme(cx);
    act(cx, SelectTheme);
    let next = next_theme(cx, &configured);
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(theme(cx), next);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!("Theme set to {next}"))
    );
}

/// テーマの一覧は今のテーマの行から始まるので、開いてすぐ決めてもテーマは変わらない
/// （先頭の行でない明るいテーマで確かめる）
#[gpui_kit::test]
fn choosing_right_after_opening_keeps_the_current_theme(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(cx, &host, None, appearance(Appearance::Light));
    let configured = theme(cx);
    act(cx, SelectTheme);
    assert_ne!(theme_names(cx).first(), Some(&configured));
    press(cx, "enter");
    assert_eq!(theme(cx), configured);
}

// ---- ファイルの検索 ----

/// 最近使ったファイルがもうなければ、開けないと知らせてタブは増やさない
#[gpui_kit::test]
fn a_recent_file_that_is_gone_is_reported_from_go_to_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    host.remove_file("/w/a.txt");
    act(cx, GoToFile);
    input(cx, "a.txt");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    let message = last_notice(&workspace, cx).unwrap_or_default();
    assert!(message.starts_with("Cannot open /w/a.txt: "), "{message}");
}

// ---- 常に出す入力欄 ----

/// 設定の `window.command_bar` が OFF（既定）なら、タブバーの下に入力欄は出さない
#[gpui_kit::test]
fn the_command_bar_is_hidden_by_default(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, None);
    render(cx);
    let found = cx.update(|window, _| window.try_find("command-bar").is_some());
    assert!(!found);
}

/// 入力欄を押すとコマンドパレットを開き、入力欄にちょうど重ねる（その場で入力欄に変わったように見せる）
#[gpui_kit::test]
fn clicking_the_command_bar_opens_the_command_palette_over_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = AppConfig::default();
    config.window.command_bar = true;
    let (workspace, cx) = open_with(cx, &host, None, config);
    render(cx);
    let bar = cx.update(|window, _| window.find("command-bar").bounds());
    cx.update(|window, cx| window.click("command-bar", cx));
    cx.run_until_parked();
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Commands
    )));
    render(cx);
    let palette = cx.update(|window, _| window.find("palette").bounds());
    assert_eq!(
        (palette.origin.x, palette.size.width),
        (bar.origin.x, bar.size.width)
    );
    // パレットの検索欄は枠の分だけ 1px 下に出るので、入力欄はパレットの上端より 1px 下に置いてある
    assert_eq!(bar.origin.y - palette.origin.y, px(1.));
}

#[gpui_kit::test]
fn escape_closes_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleCommandPalette);
    assert!(palette_open(&workspace, cx));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    // もう一度開いて、同じ操作で閉じる
    act(cx, ToggleCommandPalette);
    act(cx, ToggleCommandPalette);
    assert!(!palette_open(&workspace, cx));
    // パレットの外を押しても閉じる
    act(cx, ToggleCommandPalette);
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
    act(cx, ToggleCommandPalette);
    input(cx, "workspace: new tab");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
}

/// 開いているコマンドパレットに並ぶ名前（並べる順）
fn palette_names(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map_or_else(Vec::new, |open| open.view.read(cx).command_names())
    })
}

/// パレットから実行したコマンドを保存し、次に開いたときは入力が空なら一番上に出す
#[gpui_kit::test]
fn a_command_run_from_the_palette_comes_first_next_time(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    run_from_palette(cx, "workspace: new tab");
    run_from_palette(cx, "tab bar: cycle style");
    assert_eq!(
        host.recent_commands(),
        [CommandId::CycleTabStyle, CommandId::NewTab]
    );
    act(cx, ToggleCommandPalette);
    assert_eq!(
        palette_names(&workspace, cx)[..2],
        ["tab bar: cycle style", "workspace: new tab"]
    );
}

/// 保存しておいた最近のコマンドを起動のときに読み、パレットの上に出す
#[gpui_kit::test]
fn saved_recent_commands_come_first(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_recent_commands(&[CommandId::TogglePin]));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ToggleCommandPalette);
    assert_eq!(
        palette_names(&workspace, cx).first().map(String::as_str),
        Some("tab: toggle pin")
    );
}

#[gpui_kit::test]
fn go_to_file_selects_an_open_tab_and_previews_its_unsaved_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = Session {
        tabs: vec![
            untitled(1, "memo text"),
            file(2, "/w/a.txt"),
            untitled(3, ""),
        ],
        selected: Some(TabId::new(3)),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, GoToFile);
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
fn go_to_file_opens_a_file_from_the_same_folder(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, GoToFile);
    input(cx, "b.txt");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("beta\n")
    );
}

/// 開いているパレットの行の文字（強調する文字を `[…]` で囲み、添え書きは ` | ` のあと。並べる順）
fn palette_marked(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map_or_else(Vec::new, |open| open.view.read(cx).marked_rows())
    })
}

/// ウインドウから開いたどのパレット（コマンド・ファイルの検索・テーマ）も、本物の一覧で一致した文字を強調する
#[gpui_kit::test]
fn every_palette_marks_the_matched_characters(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, ToggleCommandPalette);
    input(cx, "tab cy");
    assert_eq!(
        palette_marked(&workspace, cx).first().map(String::as_str),
        Some("[tab] bar: [cy]cle style | Cycle Tab Bar Style")
    );
    press(cx, "escape");
    act(cx, GoToFile);
    input(cx, "btx");
    assert_eq!(palette_marked(&workspace, cx), ["[b].[tx]t | /w/"]);
    press(cx, "escape");
    act(cx, SelectTheme);
    input(cx, "zz d");
    assert_eq!(palette_marked(&workspace, cx), ["[zz] [D]ark"]);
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
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("bc")
    );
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
