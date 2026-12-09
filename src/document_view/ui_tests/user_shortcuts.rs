//! 設定の `[keys.shortcuts]` で割り当てたキー: Vim のモードの中でも、そのコマンドの効く所ではアプリが受ける。
//! 効かない所（ほかの文脈のコマンドのキー）では、Vim のキーのまま。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::command::CommandId;
use zz_core::config::{AppConfig, ShortcutKey};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{TABLE, cursor, keys, mode, open, press, primary, table, text};

/// `command` に `key` を割り当てる設定
fn assign(config: &mut AppConfig, command: CommandId, key: &str) {
    config
        .keys
        .shortcuts
        .insert(command, vec![ShortcutKey::parse(key).unwrap()]);
}

fn state(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> BarState {
    view.read_with(cx, |view, _| view.find.machine().state())
}

/// Normal モードの Ctrl-U（Vim では半画面上へ）を検索に割り当てると、検索バーが開く
#[gpui_kit::test]
fn a_key_given_in_settings_is_taken_by_the_app_in_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\ntwo\n", |config| {
        assign(config, CommandId::OpenFind, "ctrl-u");
    });
    keys(cx, "j");
    press(cx, "ctrl-u");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// Insert モードでも（Vim では行の頭まで消す）
#[gpui_kit::test]
fn a_key_given_in_settings_is_taken_by_the_app_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\n", |config| {
        assign(config, CommandId::OpenFind, "ctrl-u");
    });
    keys(cx, "A");
    press(cx, "ctrl-u");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(text(&view, cx), "one\n");
}

/// 表でも（Vim の読み替えより先にアプリが受ける）
#[gpui_kit::test]
fn a_key_given_in_settings_is_taken_by_the_app_in_the_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, |config| {
        table(config);
        assign(config, CommandId::OpenFind, "ctrl-d");
    });
    press(cx, "ctrl-d");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(cursor(&view, cx), (0, 0));
}

/// 元に戻すに割り当てたキーは、本文でも Vim のどのモードでも元に戻す（行のキーは表表示の文脈だけに割り当てるが、
/// 本文では横取りする）。割り当て直す前のアプリのショートカット（Cmd-Z。Linux は Ctrl-Z）は、Normal モードでは
/// もう元に戻さない
#[gpui_kit::test]
fn undo_given_in_settings_undoes_in_the_text_in_every_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\n", |config| {
        assign(config, CommandId::Undo, "f5");
    });
    keys(cx, "x");
    assert_eq!(text(&view, cx), "ne\n");
    press(cx, "f5");
    assert_eq!(text(&view, cx), "one\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, "x");
    press(cx, &primary("z"));
    assert_eq!(text(&view, cx), "ne\n");
    keys(cx, "Ab<esc>");
    keys(cx, "A");
    press(cx, "f5");
    assert_eq!(text(&view, cx), "ne\n");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
}

/// 一覧の中だけで効くコマンド（一覧の下へ）に割り当てたキーは、本文では Vim のキーのまま（Ctrl-A で数を足す）
#[gpui_kit::test]
fn a_key_for_a_command_of_other_places_stays_with_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "1\n", |config| {
        assign(config, CommandId::ListSelectDown, "ctrl-a");
    });
    press(cx, "ctrl-a");
    assert_eq!(text(&view, cx), "2\n");
    assert_eq!(state(&view, cx), BarState::Hidden);
}
