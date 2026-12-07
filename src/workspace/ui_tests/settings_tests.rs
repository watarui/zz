//! 設定の読み直し（設定ファイルが変わったあとも、動かしている間に切り替えたものが残る・色が届く・構文の誤り）。

use std::sync::Arc;

use gpui_kit::{TestAppContext, VisualTestContext};
use zz_core::app::tabs::TabId;
use zz_core::config::KeyStyle;

use super::{
    act, input, keymap, notices_shown, open, open_with, press, reload_settings, scratch,
    selected_document_text, without_vim,
};
use crate::actions::SelectTheme;
use crate::host::memory::MemoryHost;
use crate::session::Session;

#[gpui_kit::test]
fn vim_toggled_at_runtime_stays_after_the_settings_are_reloaded(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let session = Session {
        tabs: vec![scratch(1, "abc")],
        selected: Some(TabId::new(1)),
    };
    let (workspace, cx) = open(cx, &host, Some(session));
    // デフォルトは ON
    act(cx, crate::actions::ToggleVim);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    // 設定ファイルを書き換えた（Vim のことは書いていない）
    host.write_config("[editor]\n");
    reload_settings(cx);
    assert_eq!(
        notices_shown(&workspace, cx).last().map(String::as_str),
        Some("Settings reloaded")
    );
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    // タブにも当たっている（`x` はそのまま入る）
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xabc")
    );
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
        notices_shown(&workspace, cx).last().map(String::as_str),
        Some("Settings reloaded")
    );
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    // テーマは読み直した設定のもの（選んだテーマ）
    let (_, _, name) = host.config_writes().pop().unwrap();
    let current = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(current, name);
    // もう一度切り替えれば ON に戻る
    act(cx, crate::actions::ToggleVim);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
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
    let host = Arc::new(MemoryHost::default().with_config("keymap = \"plain\"\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    // 書いている途中で、構文の誤りがある（デフォルト値に戻すと Vim が ON になる）
    host.write_config("keymap = \n");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    let message = notices_shown(&workspace, cx).pop().unwrap_or_default();
    assert!(message.contains("config.toml"), "{message}");
    // 直せば読み直す
    host.write_config("keymap = \"vim\"\n");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
}

/// 読み直した `[keys.shortcuts]` のキーがすぐ効き、消せば効かなくなる。知らない ID は知らせる
#[gpui_kit::test]
fn reloaded_shortcuts_take_effect(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (workspace, cx) = open(cx, &host, None);
    let shows_keys = |cx: &mut VisualTestContext| {
        selected_document_text(&workspace, cx).is_some_and(|text| text.contains("# Keys"))
    };
    host.write_config("[keys.shortcuts]\n\"zz.show_keys\" = \"f1\"\n\"zz.show_key\" = \"f2\"\n");
    reload_settings(cx);
    let message = notices_shown(&workspace, cx).pop().unwrap_or_default();
    assert!(
        message.contains("\"zz.show_key\" is not a command"),
        "{message}"
    );
    press(cx, "f1");
    assert!(shows_keys(cx));
    act(cx, crate::actions::CloseTab);
    host.write_config("");
    reload_settings(cx);
    press(cx, "f1");
    assert!(!shows_keys(cx));
}
