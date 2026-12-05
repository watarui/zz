//! パレットの開閉と実行（コマンド・ファイルの検索・テーマ・Vim の `:`・常に出す入力欄）。
//!
//! パレットそのもの（打った文字で絞り込む・選んだ行で返すイベント）は `palette_view` のテストにある。
//! ここでは、ウインドウがパレットを出し入れし、選ばれたことを今のタブへの操作に直すことを確かめる。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext, px};
use zz_core::config::{AppConfig, Appearance};
use zz_core::encoding::FileMode;

use super::{
    Shown, act, active_text, input, last_told, open, open_path, open_vim, open_with, press,
    primary, render, scratch, selected, session, shown, tab_ids, with_vim, without_vim,
};
use crate::actions::{CloseTab, SelectTheme, ToggleFileFinder, TogglePalette};
use crate::host::Host as _;
use crate::host::memory::MemoryHost;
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
    act(cx, TogglePalette);
    input(cx, command);
    press(cx, "enter");
}

/// 文書のタブごとの折り返し（並びの順）
fn wraps(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<bool> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .documents()
            .map(|(_, view)| view.read(cx).wraps())
            .collect()
    })
}

// ---- 開く・閉じる ----

/// 別のパレットを開くと、開いていたものと入れ替える。同じ操作をもう一度すると閉じる
#[gpui_kit::test]
fn another_palette_replaces_the_open_one_and_the_same_one_closes_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, TogglePalette);
    assert_eq!(shown(&workspace, cx), Some(Shown::Commands));
    act(cx, ToggleFileFinder);
    assert_eq!(shown(&workspace, cx), Some(Shown::Files));
    act(cx, SelectTheme);
    assert_eq!(shown(&workspace, cx), Some(Shown::Themes));
    act(cx, SelectTheme);
    assert_eq!(shown(&workspace, cx), None);
}

/// パレットを閉じると、選んでいるタブにフォーカスが戻る（そのまま打てる）
#[gpui_kit::test]
fn closing_the_palette_returns_the_focus_to_the_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let saved = session(vec![scratch(1, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
    act(cx, TogglePalette);
    press(cx, "escape");
    input(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("xabc"));
}

// ---- 開いたままタブを移る ----

/// パレットを開いたままキーでタブを移ると、パレットを閉じる（移った先のタブで打てる）
#[gpui_kit::test]
fn switching_tabs_closes_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let saved = session(vec![scratch(1, ""), scratch(2, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
    act(cx, TogglePalette);
    press(cx, &primary("2"));
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(shown(&workspace, cx), None);
    input(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("xabc"));
}

/// `:` のパレットを開いたままタブを移っても、`:` を押したタブの Vim はコマンドラインに残らない
#[gpui_kit::test]
fn switching_tabs_from_the_vim_command_palette_leaves_its_command_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let saved = session(vec![scratch(1, "abc"), scratch(2, "")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(saved), with_vim());
    press(cx, ":");
    assert_eq!(shown(&workspace, cx), Some(Shown::Ex));
    press(cx, &primary("2"));
    assert_eq!(shown(&workspace, cx), None);
    press(cx, &primary("1"));
    // Normal モードに戻っている（`x` で 1 文字消える）
    press(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("bc"));
}

/// テーマを試しているときにタブを移ると、パレットを閉じて設定のテーマに戻す
#[gpui_kit::test]
fn switching_tabs_while_previewing_a_theme_restores_the_configured_one(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let saved = session(vec![scratch(1, ""), scratch(2, "")], 1);
    let (_workspace, cx) = open_with(cx, &host, Some(saved), dark_theme());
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
    let saved = session(vec![scratch(1, "abc")], 1);
    let (_workspace, cx) = open_with(cx, &host, Some(saved), without_vim());
    run_from_palette(cx, "search: find");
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
    let saved = session(vec![scratch(1, "abc"), scratch(2, "def")], 2);
    let (workspace, cx) = open(cx, &host, Some(saved));
    // 選んでいないタブは選ばれるまで画面を作らないので、一度選んで作っておく
    act(cx, crate::workspace::SelectTab1);
    act(cx, crate::workspace::SelectLastTab);
    assert_eq!(wraps(&workspace, cx), [true, true]);
    run_from_palette(cx, "editor: toggle soft wrap");
    assert_eq!(wraps(&workspace, cx), [true, false]);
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
    assert_eq!(shown(&workspace, cx), None);
    assert_eq!(wraps(&workspace, cx), [false]);
    press(cx, "x");
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("bc"));
}

/// 読み取り専用のタブで、`:` のパレットから編集するコマンドを実行すると、止めてパレットを閉じ、Normal モードに戻る
/// （コマンドラインに残ると、見えない入力欄にキーが取られる）
#[gpui_kit::test]
fn an_editing_vim_command_in_a_read_only_tab_is_refused_and_leaves_the_command_line(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    run_from_palette(cx, "editor: toggle read only");
    press(cx, ":");
    input(cx, "s/a/z/");
    press(cx, "enter");
    assert_eq!(shown(&workspace, cx), None);
    assert_eq!(active_text(&workspace, cx).as_deref(), Some("abc"));
    // Normal モードなので、`:` でまたパレットが開く
    press(cx, ":");
    assert_eq!(shown(&workspace, cx), Some(Shown::Ex));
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
        last_told(&workspace, cx),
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
fn a_recent_file_that_is_gone_is_reported_from_the_file_finder(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    host.remove_file("/w/a.txt");
    act(cx, ToggleFileFinder);
    input(cx, "a.txt");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    let message = last_told(&workspace, cx).unwrap_or_default();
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
    assert_eq!(shown(&workspace, cx), Some(Shown::Commands));
    render(cx);
    let palette = cx.update(|window, _| window.find("palette").bounds());
    assert_eq!(
        (palette.origin.x, palette.size.width),
        (bar.origin.x, bar.size.width)
    );
    // パレットの検索欄は枠の分だけ 1px 下に出るので、入力欄はパレットの上端より 1px 下に置いてある
    assert_eq!(bar.origin.y - palette.origin.y, px(1.));
}
