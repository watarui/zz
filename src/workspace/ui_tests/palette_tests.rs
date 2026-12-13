//! パレットの開閉と実行（コマンド・ファイルの検索・テーマ・Vim の `:`・常に出す入力欄）。
//!
//! パレットそのもの（打った文字で絞り込む・選んだ行で返すイベント）は `palette_view` のテストにある。
//! ここでは、ウインドウがパレットを出し入れし、選ばれたことを今のタブへの操作に直すことを確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Background, Bounds, Entity, Quad, ScaledPixels, SharedString, TestAppContext,
    VisualTestContext, px,
};
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::app::tabs::TabId;
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, Appearance};
use zz_core::encoding::FileMode;
use zz_core::syntax::{LanguageDefinition, Languages};

use super::{
    PaletteScope, act, file, input, last_notice, open, open_path, open_vim, open_with,
    palette_open, press, primary, render, selected, selected_document_text, selected_path, session,
    shown, tab_ids, untitled, with_vim, without_vim,
};
use crate::actions::{CloseTab, GoToFile, OpenFind, SelectTheme, ToggleCommandPalette};
use crate::host::Host as _;
use crate::host::memory::MemoryHost;
use crate::session::{Session, SessionText, TextFile, TextRef};
use crate::test_support::{LogLine, capture_log};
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

/// 読めないファイル `path` だけを置いた環境
fn unreadable(path: &str) -> Arc<MemoryHost> {
    let host = Arc::new(MemoryHost::default().with_file(path, "abc\n"));
    host.set_readable(path, false);
    host
}

/// テーマのパレットを出している間に、開いている途中のファイルを読めずにタブを選び直しても、パレットは閉じず、
/// キーはパレットに届く（テーマはどのタブにもよらない）
#[gpui_kit::test]
fn a_file_that_cannot_be_read_keeps_the_theme_palette(cx: &mut TestAppContext) {
    let host = unreadable("/w/a.txt");
    let session = session(vec![untitled(1, "")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), dark_theme());
    let configured = theme(cx);
    host.hold_background();
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, SelectTheme);
    while host.release_background() > 0 {
        cx.run_until_parked();
    }
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Themes
    )));
    press(cx, "down");
    assert_eq!(theme(cx), next_theme(cx, &configured));
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(theme(cx), configured);
}

/// コマンドパレットを出している間に、開いている途中のファイルを読めずにタブを選び直したら、パレットを閉じる
/// （並べたコマンドは、閉じたタブのもの）。選び直したタブで打てる
#[gpui_kit::test]
fn a_file_that_cannot_be_read_closes_the_command_palette(cx: &mut TestAppContext) {
    let host = unreadable("/w/a.txt");
    let session = session(vec![untitled(1, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    host.hold_background();
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, ToggleCommandPalette);
    while host.release_background() > 0 {
        cx.run_until_parked();
    }
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(!palette_open(&workspace, cx));
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xabc")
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

// ---- 重ねて描く ----

/// 検索バーを開いたままパレットを開くと、パレットを検索バーの上に描く（検索バーはパレットの下に隠れ、検索バーの
/// ものはパレットの上に出ない）。
///
/// 描いた画素を読む口はないので、描いた四角形の重なる順（`painted_quads`。重なるものは描いた順に並ぶ）で見る:
/// 検索バーの帯の地はパレットの地より先に描き、パレットの地よりあとに描いてパレットに重なるのは、パレット自身の
/// 枠と、パレットの枠で切られる中身だけ。狭いウインドウにして、検索バーの欄もパレットの下に入れる。
/// 文字は四角形ではないので見ていない（重ねる順は四角形と同じく描いた順で決まる）
#[gpui_kit::test]
fn the_palette_is_drawn_over_the_find_bar(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "one two\n")], 1);
    let (_workspace, cx) = open(cx, &host, Some(session));
    cx.simulate_resize(gpui_kit::size(px(800.), px(600.)));
    act(cx, OpenFind);
    act(cx, ToggleCommandPalette);
    render(cx);
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        let bounds = |id: &'static str| window.find(id).bounds().scale(scale);
        let (palette, field) = (bounds("palette"), bounds("find-pattern"));
        assert!(field.intersects(&palette), "検索欄がパレットの下にない");
        // 描く前に画素へ寄せるので、1 画素までのずれは同じとみなす
        let inside = |inner: &Bounds<ScaledPixels>, outer: &Bounds<ScaledPixels>| {
            inner.left().0 >= outer.left().0 - 1.
                && inner.top().0 >= outer.top().0 - 1.
                && inner.right().0 <= outer.right().0 + 1.
                && inner.bottom().0 <= outer.bottom().0 + 1.
        };
        let same =
            |a: &Bounds<ScaledPixels>, b: &Bounds<ScaledPixels>| inside(a, b) && inside(b, a);
        let over_palette = |quad: &Quad| {
            let shown = quad.bounds.intersect(&quad.content_mask.bounds);
            let shown = shown.intersect(&palette);
            shown.size.width.0 > 0. && shown.size.height.0 > 0.
        };
        let quads = window.painted_quads();
        let popover = Background::from(cx.theme().popover);
        let palette_index = quads
            .iter()
            .position(|quad| quad.background == popover && same(&quad.bounds, &palette))
            .expect("パレットの地");
        // 検索バーの帯の地（検索欄を囲む、タブバーと同じ色の四角形）
        let tab_bar = Background::from(cx.theme().tab_bar);
        let band_index = quads
            .iter()
            .position(|quad| quad.background == tab_bar && inside(&field, &quad.bounds))
            .expect("検索バーの帯の地");
        assert!(over_palette(&quads[band_index]), "帯がパレットの下にない");
        assert!(band_index < palette_index, "帯をパレットよりあとに描いた");
        let over: Vec<&Quad> = quads[palette_index + 1..]
            .iter()
            .filter(|quad| over_palette(quad))
            .filter(|quad| {
                !inside(&quad.content_mask.bounds, &palette) && !same(&quad.bounds, &palette)
            })
            .collect();
        assert!(over.is_empty(), "パレットの上に出るもの: {over:?}");
    });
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
fn choosing_a_theme_saves_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, SelectTheme);
    assert!(workspace.read_with(cx, |w, _| w.palette.is_some()));
    cx.update(|window, cx| window.press("enter", cx));
    cx.run_until_parked();
    assert!(workspace.read_with(cx, |w, _| w.palette.is_none()));
    // 開いたときに選ばれている行（今のテーマ）を、状態ファイルに書く（1 回）
    assert_eq!(host.state_write_count(), 1);
    let name = host
        .state()
        .and_then(|state| state.choices.theme)
        .map(|name| name.to_string());
    let current = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(Some(current), name);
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
        save_temporaries: Vec::new(),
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

/// 機微なタブは、ファイルの検索のプレビューに中身を出さない（素の本文には、伏せる項目の値も出る）
#[gpui_kit::test]
fn go_to_file_shows_no_preview_of_a_sensitive_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = Session {
        tabs: vec![untitled(1, "memo text"), untitled(2, "")],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    let preview = |cx: &mut VisualTestContext| {
        act(cx, GoToFile);
        input(cx, "memo");
        let preview = workspace.read_with(cx, |workspace, cx| {
            let open = workspace.palette.as_ref()?;
            open.view.read(cx).preview_text(cx)
        });
        press(cx, "escape");
        preview
    };
    assert_eq!(preview(cx).as_deref(), Some("memo text"));
    // 選んでいるタブを機微な言語にする（言語のメニューで選ぶのと同じ道）
    let mut languages = Languages::builtin();
    languages
        .add(LanguageDefinition::parse("name = \"Sample Secret\"\nsensitive = true\n").unwrap());
    let choice = LanguageChoice::of(&languages.by_name("Sample Secret").unwrap(), false);
    cx.update(|window, cx| {
        let view = workspace.read(cx).selected_document().cloned().unwrap();
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    // 同じ候補を選んでも、プレビューは空のまま
    assert_eq!(preview(cx).as_deref(), Some(""));
}

/// リンクの先だけが機微な定義に当たるファイルは、ファイルの検索のプレビューにも中身を出さない。候補の一覧は
/// 字面だけで当てるが（打つたびに何十件も引く）、プレビューは選んだ 1 件なのでリンクを解いて当てる。
///
/// リンクのフォルダは本物の一時フォルダに作り（判定はファイルシステムに問うので）、ファイルの中身は
/// `MemoryHost` が持つ。定義を足すのは一覧を読み終えたあと（起動のときに足すと、最近使ったファイルの
/// 見直しがこのパスを落とすので、候補そのものがなくなる）
#[cfg(unix)]
#[gpui_kit::test]
fn go_to_file_shows_no_preview_of_a_file_sensitive_only_through_a_link(cx: &mut TestAppContext) {
    // ほかのテストに当たらないよう、このテストだけの名前にする
    let folder = format!("zzpalette-{}", std::process::id());
    let dir = std::env::temp_dir().join(format!("zz-palette-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(&folder)).expect("the temporary folder is made");
    std::os::unix::fs::symlink(dir.join(&folder), dir.join("link")).expect("the link is made");
    let path = dir.join("link").join("secret.txt");
    let name = path
        .to_str()
        .expect("the temporary path is UTF-8")
        .to_string();
    let host = Arc::new(MemoryHost::default().with_file(&name, "secret text\n"));
    host.save_recent(&zz_core::app::recent_files::RecentFiles::from_saved(
        [path.clone()],
        10,
    ))
    .expect("the memory host saves");
    let (workspace, cx) = open(cx, &host, None);
    let preview = |cx: &mut VisualTestContext| {
        act(cx, GoToFile);
        input(cx, "secret");
        let preview = workspace.read_with(cx, |workspace, cx| {
            let open = workspace.palette.as_ref()?;
            open.view.read(cx).preview_text(cx)
        });
        press(cx, "escape");
        preview
    };
    // 定義を足す前は、ふつうのファイルとして中身が出る
    assert_eq!(preview(cx).as_deref(), Some("secret text"));
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(&format!(
            "name = \"Sample Palette Vault\"\npaths = [\"{folder}/*\"]\nsensitive = true\n"
        ))
        .expect("the definition is valid"),
    );
    assert_eq!(preview(cx).as_deref(), Some(""));
    std::fs::remove_dir_all(&dir).expect("the temporary folder is removed");
}

/// 1 行目（`first_line`）だけで機微な定義に当たるファイルは、タブで開いていなくても、ファイルの検索のプレビューに
/// 中身を出さない（タブで開けば機微なタブになるのと同じ）。定義を足すのは一覧を読み終えたあと（起動のときに
/// 足すと、最近使ったファイルの見直しがこのパスを落とすので、候補そのものがなくなる）
#[gpui_kit::test]
fn go_to_file_shows_no_preview_of_a_file_sensitive_only_by_its_first_line(cx: &mut TestAppContext) {
    let path = PathBuf::from("/w/zzfirstline-memo.txt");
    let host = Arc::new(
        MemoryHost::default().with_file("/w/zzfirstline-memo.txt", "ZZFIRSTLINE secret\n"),
    );
    host.save_recent(&zz_core::app::recent_files::RecentFiles::from_saved(
        [path],
        10,
    ))
    .expect("the memory host saves");
    let (workspace, cx) = open(cx, &host, None);
    let preview = |cx: &mut VisualTestContext| {
        act(cx, GoToFile);
        input(cx, "zzfirstline");
        let preview = workspace.read_with(cx, |workspace, cx| {
            let open = workspace.palette.as_ref()?;
            open.view.read(cx).preview_text(cx)
        });
        press(cx, "escape");
        preview
    };
    // 定義を足す前は、ふつうのファイルとして中身が出る
    assert_eq!(preview(cx).as_deref(), Some("ZZFIRSTLINE secret"));
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(
            "name = \"Sample First Line Secret\"\nfirst_line = '^ZZFIRSTLINE'\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    assert_eq!(preview(cx).as_deref(), Some(""));
}

/// 開いているタブの候補を `query` で選んだときの、ファイルの検索のプレビュー（パレットは閉じて返す）
fn tab_preview(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    query: &str,
) -> Option<String> {
    act(cx, GoToFile);
    input(cx, query);
    let preview = workspace.read_with(cx, |workspace, cx| {
        let open = workspace.palette.as_ref()?;
        open.view.read(cx).preview_text(cx)
    });
    press(cx, "escape");
    preview
}

/// セッションから戻して、まだ画面を作っていないタブも、本文の 1 行目だけで機微な定義に当たれば、ファイルの検索の
/// プレビューに中身を出さない（画面を作れば、1 行目で機微なタブになるのと同じ）。ディスクのファイルはふつうの
/// 中身にしておき、プレビューがディスクに回って出すのでもないことを見る
#[gpui_kit::test]
fn go_to_file_shows_no_preview_of_a_restored_tab_sensitive_only_by_its_first_line(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/zzdeferred-memo.txt", "plain\n"));
    let mut restored = file(2, "/w/zzdeferred-memo.txt");
    restored.text = Some("ZZDEFERRED secret\n".into());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, ""), restored], 1)));
    // 定義を足す前は、ふつうのタブとして保存前の本文が出る
    assert_eq!(
        tab_preview(&workspace, cx, "zzdeferred").as_deref(),
        Some("ZZDEFERRED secret")
    );
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(
            "name = \"Sample Deferred Secret\"\nfirst_line = '^ZZDEFERRED'\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    assert_eq!(
        tab_preview(&workspace, cx, "zzdeferred").as_deref(),
        Some("")
    );
}

/// 機微なタブとして開こうとして本文を読めず、画面を作らないまま残したタブは、ファイルの検索のプレビューに、
/// 読んでおいた本文の先頭を出さない（パスは機微な定義に当たらず、言語だけが機微なタブ）
#[gpui_kit::test]
fn go_to_file_shows_no_preview_of_a_sensitive_tab_kept_unread(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut kept = file(2, "/w/zzkept-memo.txt");
    kept.snapshot.language = super::sensitive_tests::sample_secret();
    // 本文のファイル（/s/2.txt）は host にないので、見直しで開こうとしても読めない
    kept.text = Some(SessionText::File(TextFile::new(
        PathBuf::from("/s/2.txt"),
        TextRef::new("/s/2.txt".to_string(), 14),
        "ZZKEPT secret\n",
    )));
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, ""), kept], 1)));
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(tab_preview(&workspace, cx, "zzkept").as_deref(), Some(""));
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
    assert_eq!(host.state_write_count(), 0);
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

/// `:` のパレットで一覧の行と同じ名前の `:set` を打って Enter を押すと、打ったとおりに切り替わる
/// （`:set nowrap` で折り返しが切れる。`:set syntax`・`:set nosyntax`・`:set list`・`:set number` では、
/// 一覧の先頭の `:set wrap` を走らせて折り返しを入れたりしない）
#[gpui_kit::test]
fn vim_colon_palette_runs_the_set_command_as_typed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    assert_eq!(soft_wraps(&workspace, cx), [true]);
    let run = |cx: &mut VisualTestContext, command: &str| {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
        assert!(!palette_open(&workspace, cx), "{command}");
    };
    run(cx, "set nowrap");
    assert_eq!(soft_wraps(&workspace, cx), [false], "set nowrap");
    for command in ["set syntax", "set nosyntax", "set list", "set number"] {
        run(cx, command);
        assert_eq!(soft_wraps(&workspace, cx), [false], "{command}");
    }
    run(cx, "set wrap");
    assert_eq!(soft_wraps(&workspace, cx), [true], "set wrap");
}

/// `:` のパレットの頭に、最近実行した Ex コマンドを新しい順に並べる。何も打たずに Enter でいちばん新しいものを、
/// 下へ 1 つ動いてから Enter でその前のものを、もう 1 度実行する
#[gpui_kit::test]
fn vim_colon_palette_lists_recent_commands_first(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    for command in ["s/a/x/", "s/b/y/"] {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
    }
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xyc")
    );
    press(cx, "u");
    press(cx, "u");
    press(cx, ":");
    press(cx, "enter");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ayc")
    );
    press(cx, ":");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xyc")
    );
}

/// Visual モードから開いた `:` のパレットは、入力欄に `'<,'>` を入れて開く。範囲が入っていても一覧の行は出て、
/// 選んだ行（`:sort`）は範囲を残して選んだ行に当たる。打った文字は `'<,'>` の付いたまま、最近実行した Ex コマンドに
/// 並ぶ
#[gpui_kit::test]
fn vim_colon_palette_from_visual_mode_starts_with_the_selection_range(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "c\nb\na\nz")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    press(cx, "V");
    press(cx, "j");
    press(cx, "j");
    press(cx, ":");
    let query = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace
                .palette
                .as_ref()
                .map(|open| open.view.read(cx).query_text(cx))
        })
    };
    assert_eq!(query(&workspace, cx).as_deref(), Some("'<,'>"));
    // 先頭は打ったものをそのまま実行する行、2 行目が一覧の `:sort`
    input(cx, "sor");
    press(cx, "down");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("a\nb\nc\nz")
    );
    let recent: Vec<String> = cx.update(|_, cx| {
        crate::recent_ex_commands::current(cx)
            .iter()
            .map(|text| text.as_str().to_string())
            .collect()
    });
    assert_eq!(recent, ["'<,'>sort"]);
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

// ---- ログ ----

/// 捕まえた行のうち、debug の `palette.` の行（Event → Effect の行 `palette.handled` は除く）
fn palette_lines(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| {
            line.level == log::Level::Debug
                && line.text.starts_with("palette.")
                && !line.text.starts_with("palette.handled ")
        })
        .map(|line| line.text.clone())
        .collect()
}

/// パレットを開いた（種類）・閉じた（わけ: 同じ操作・ほかのパレット・Esc・選んだ・タブを移った）を debug の行に書く
#[gpui_kit::test]
fn opening_and_closing_the_palette_are_logged_with_the_reason(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, ""), untitled(2, "")], 1);
    let (_workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    let toggled = capture_log(|| {
        act(cx, ToggleCommandPalette);
        act(cx, GoToFile);
        act(cx, GoToFile);
    });
    assert_eq!(
        palette_lines(&toggled),
        [
            "palette.opened kind=commands",
            "palette.closed by=replaced",
            "palette.opened kind=files",
            "palette.closed by=toggle",
        ]
    );
    let dismissed = capture_log(|| {
        act(cx, SelectTheme);
        press(cx, "escape");
    });
    assert_eq!(
        palette_lines(&dismissed),
        ["palette.opened kind=themes", "palette.closed by=dismissed"]
    );
    act(cx, ToggleCommandPalette);
    let switched = capture_log(|| press(cx, &primary("2")));
    assert_eq!(palette_lines(&switched), ["palette.closed by=tab_switch"]);
}

/// パレットで選んだものを debug の行に書く: コマンドは ID（ID のない項目は、することの種類）、開いているタブは
/// タブの ID、ファイルは選んだことだけ（名前は書かない）。打った文字も書かない
#[gpui_kit::test]
fn what_was_chosen_in_the_palette_is_logged_without_names(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/secret.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    let command = capture_log(|| run_from_palette(cx, "workspace: new tab"));
    assert_eq!(
        palette_lines(&command),
        [
            "palette.opened kind=commands",
            "palette.chose kind=command id=workspace.new_tab",
            "palette.closed by=chosen",
        ]
    );
    act(cx, CloseTab);
    let valued = capture_log(|| run_from_palette(cx, "permissions: toggle executable"));
    assert_eq!(
        palette_lines(&valued)[1..],
        [
            "palette.chose kind=command run=file",
            "palette.closed by=chosen"
        ]
    );
    let file = capture_log(|| {
        act(cx, GoToFile);
        input(cx, "secret.txt");
        press(cx, "enter");
    });
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/secret.txt"))
    );
    assert_eq!(
        palette_lines(&file),
        [
            "palette.opened kind=files",
            "palette.chose kind=file",
            "palette.closed by=chosen",
        ]
    );
    let tab = capture_log(|| {
        act(cx, GoToFile);
        input(cx, "a.txt");
        press(cx, "enter");
    });
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(
        palette_lines(&tab),
        [
            "palette.opened kind=files",
            "palette.chose kind=tab tab=2",
            "palette.closed by=chosen",
        ]
    );
    for line in command.iter().chain(&valued).chain(&file).chain(&tab) {
        if line.level <= log::Level::Debug {
            assert!(!line.text.contains("secret"), "{line:?}");
        }
    }
}

/// 自分で置いたテーマの名前（同梱でないテーマ）
const SECRET_THEME: &str = r#"{
  "name": "Secret",
  "themes": [{ "name": "My Secret Dark", "mode": "dark", "highlight": { "syntax": {} } }]
}"#;

/// テーマを決めたときの行: 同梱のテーマは名前を書き、利用者が置いたテーマは名前を書かない
#[gpui_kit::test]
fn a_chosen_theme_is_named_only_when_it_is_bundled(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_with(cx, &host, None, dark_theme());
    let configured = theme(cx);
    let bundled = capture_log(|| {
        act(cx, SelectTheme);
        press(cx, "enter");
    });
    assert_eq!(
        palette_lines(&bundled),
        [
            "palette.opened kind=themes".to_string(),
            format!(
                "palette.chose kind=theme builtin=true name={}",
                crate::logger::value(&configured)
            ),
            "palette.closed by=chosen".to_string(),
        ]
    );
    cx.update(|_, cx| crate::theme::register(SECRET_THEME, cx).unwrap());
    let user = capture_log(|| {
        act(cx, SelectTheme);
        let names = theme_names(cx);
        let at = |name: &str| {
            names
                .iter()
                .position(|shown| shown.as_ref() == name)
                .unwrap()
        };
        let (from, to) = (at(&configured), at("My Secret Dark"));
        let key = if to < from { "up" } else { "down" };
        for _ in 0..from.abs_diff(to) {
            press(cx, key);
        }
        assert_eq!(theme(cx).as_ref(), "My Secret Dark");
        press(cx, "enter");
    });
    assert_eq!(
        palette_lines(&user),
        [
            "palette.opened kind=themes",
            "palette.chose kind=theme builtin=false",
            "palette.closed by=chosen",
        ]
    );
    assert!(
        user.iter()
            .all(|line| !line.text.contains("Secret") || line.level == log::Level::Trace),
        "{user:#?}"
    );
}

/// 固定長のレコードの項目の入力欄は、パレットから開いても入力欄にフォーカスが残る（パレットがタブへフォーカスを
/// 戻したあとに開くので、開いた直後にフォーカスが外れて閉じることはない）。打って Enter で確定できる
#[gpui_kit::test]
fn the_record_field_input_opened_from_the_palette_keeps_the_focus(cx: &mut TestAppContext) {
    use zz_core::app::document::DocumentEvent;
    use zz_core::cli::Position;
    use zz_core::syntax::{LanguageDefinition, Languages};

    let mut languages = Languages::builtin();
    languages.add(
        LanguageDefinition::parse(
            "name = \"Sample Records\"\nextensions = [\"smp\"]\n\n[records]\nwidth = 8\n\
             encoding = \"UTF-8\"\n\n\
             [[records.kind]]\nname = \"Detail\"\nwhen = [{ at = 1, len = 2, is = [\"02\"] }]\n\
             fields = [{ name = \"Amount\", at = 3, len = 6, align = \"right\", pad = \"0\" }]\n",
        )
        .unwrap(),
    );
    let language = languages.by_name("Sample Records").unwrap();
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "02000012\n")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    let view = workspace.read_with(cx, |workspace, _| workspace.selected_document().cloned());
    let view = view.expect("a document tab");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
            view.go_to_position(Position { line: 1, column: 5 }, window, cx);
        });
    });
    cx.run_until_parked();
    run_from_palette(cx, "edit record field");
    assert!(!palette_open(&workspace, cx));
    render(cx);
    assert!(cx.update(|window, cx| view.read(cx).field_edit_focused(window, cx)));
    input(cx, "3");
    press(cx, "enter");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("02000123\n")
    );
    assert!(!cx.update(|window, cx| view.read(cx).field_edit_focused(window, cx)));
}
