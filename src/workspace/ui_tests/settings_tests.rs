//! 設定の読み直し（設定ファイルが変わったあとも、動かしている間に切り替えたものが残る・色が届く・構文の誤り）と、
//! テーマを選んだとき（その場で当て、設定ファイルの `preset` に書く。書けなければ知らせて元に戻す）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::tabs::TabId;
use zz_core::config::{AppConfig, Appearance, KeyStyle};

use super::{
    act, input, keymap, last_notice, notices_shown, open, open_with, press, reload_settings,
    selected, selected_document_text, selected_path, untitled, without_vim,
};
use crate::actions::{OpenSettings, SelectTheme};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::test_support::{LogLine, capture_log};
use crate::workspace::Workspace;

#[gpui_kit::test]
fn vim_toggled_at_runtime_stays_after_the_settings_are_reloaded(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let session = Session {
        tabs: vec![untitled(1, "abc")],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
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
    let host = Arc::new(MemoryHost::default().with_config_path(SETTINGS));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, crate::actions::ToggleVim);
    // 書いたテーマで設定を読み直しても、知らせはテーマのもので、Vim は OFF のまま
    act(cx, SelectTheme);
    press(cx, "enter");
    reload_settings(cx);
    let name = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(
        notices_shown(&workspace, cx).last().cloned(),
        Some(format!("Theme set to {name}"))
    );
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    // もう一度切り替えれば ON に戻る
    act(cx, crate::actions::ToggleVim);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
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

// ---- テーマを選んだとき ----

/// テストの設定ファイルの場所
const SETTINGS: &str = "/settings/zz/config.toml";

/// 暗いテーマにした設定（タブはテキストのタブで開く）
fn dark() -> AppConfig {
    let mut config = crate::text_tab::testing::text_pane_config();
    config.theme.appearance = Appearance::Dark;
    config
}

/// 選んでいるテキストのタブの中身
fn selected_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.selected_text_tab().map(|tab| tab.read(cx).text())
    })
}

/// 今当たっているテーマと、テーマの一覧でその前の行のテーマ（パレットを開いて `up` 1 回で移る先）。
/// 一覧は暗いもの・明るいものの順に名前で並び、組み込みの `zz` はそれぞれの最後なので、前の行は同じ明るさのテーマ
fn current_and_previous(cx: &mut VisualTestContext) -> (String, String) {
    cx.update(|_, cx| {
        let current = crate::theme::current(cx);
        let names = crate::theme::names(cx);
        let index = names.iter().position(|name| *name == current).unwrap();
        assert!(index > 0, "{current} is the first theme");
        (current.to_string(), names[index - 1].to_string())
    })
}

fn current_theme(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| crate::theme::current(cx).to_string())
}

/// テーマのパレットで、今のテーマの前の行を選んで決める
fn choose_previous_theme(cx: &mut VisualTestContext) {
    act(cx, SelectTheme);
    press(cx, "up");
    press(cx, "enter");
}

/// タブ `id` に保存していない変更があるか
fn tab_unsaved(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots
            .get(&TabId::new(id))
            .is_some_and(|slot| slot.has_unsaved_changes(cx))
    })
}

/// 設定ファイルを置いた環境で、暗いテーマのウインドウを開く。設定ファイルの中身は、そのときのテーマの名前から
/// `text` で作って読み直す。読み直したあとのテーマと、一覧でその前の行のテーマ（選ぶテーマ）を返す
fn open_with_settings(
    cx: &mut TestAppContext,
    session: Option<Session>,
    text: impl FnOnce(&str) -> String,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    &mut VisualTestContext,
    String,
    String,
) {
    let host = Arc::new(MemoryHost::default().with_config_file(SETTINGS, ""));
    let (workspace, cx) = open_with(cx, &host, session, dark());
    let configured = current_theme(cx);
    host.write_config(&text(&configured));
    reload_settings(cx);
    let (configured, chosen) = current_and_previous(cx);
    (host, workspace, cx, configured, chosen)
}

/// 設定ファイルのタブで、`preset` の行の下に `# note` の行を足す（保存していない変更にする）
fn add_a_note(cx: &mut VisualTestContext) {
    press(cx, "G");
    press(cx, "o");
    input(cx, "# note");
    press(cx, "escape");
}

/// テーマを替えたという知らせが、最後の知らせ（時間が過ぎても `Settings reloaded` が上書きしない）
fn assert_told_only_the_theme(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    chosen: &str,
) {
    assert_eq!(
        last_notice(workspace, cx),
        Some(format!("Theme set to {chosen}"))
    );
}

/// `[theme]` の明暗だけを書いた設定ファイル（`preset` は書かない。タブはテキストのタブで開く）
fn appearance_only(_: &str) -> String {
    "[editor]\ntext_pane = true\n[theme]\nappearance = \"dark\"\n".to_string()
}

/// 選んだテーマはその場で当て、設定ファイルの `[theme]` に `preset` の行を足す（ほかの行は変えない）。書いた設定
/// ファイルを読み直しても選んだテーマのままで、テーマを替えたという知らせを `Settings reloaded` が上書きしない。
/// そのあと設定ファイルを書き換えて読み直すと、設定ファイルのテーマに戻り、`Settings reloaded` と知らせる
#[gpui_kit::test]
fn a_chosen_theme_is_written_to_the_settings_file(cx: &mut TestAppContext) {
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, None, appearance_only);
    choose_previous_theme(cx);
    assert_eq!(
        host.config_text(),
        Some(format!("{}preset = \"{chosen}\"\n", appearance_only("")))
    );
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
    reload_settings(cx);
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
    host.write_config(&appearance_only(""));
    reload_settings(cx);
    assert_eq!(current_theme(cx), configured);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Settings reloaded")
    );
}

/// 設定ファイルに書けなければ（読み取り専用の場所へのリンクなど）、知らせて元のテーマに戻す。設定ファイルは変わらない
#[gpui_kit::test]
fn a_theme_that_cannot_be_written_is_told_and_undone(cx: &mut TestAppContext) {
    let (host, workspace, cx, configured, _) = open_with_settings(cx, None, appearance_only);
    let preset = workspace.read_with(cx, |workspace, _| workspace.config.theme.preset.to_string());
    host.set_config_writable(false);
    choose_previous_theme(cx);
    assert_eq!(current_theme(cx), configured);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!(
            "Theme not saved (back to {preset}): Cannot write {SETTINGS}: permission denied"
        ))
    );
    assert_eq!(host.config_text(), Some(appearance_only("")));
}

/// キー・テーマを設定ファイルに読めない値で書くと、名前を並べてステータスバーで知らせる
#[gpui_kit::test]
fn unreadable_choices_in_the_settings_file_are_told(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (workspace, cx) = open(cx, &host, None);
    host.write_config("keymap = \"emacs\"\n[theme]\npreset = \"\"\n");
    reload_settings(cx);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    for key in ["keymap", "theme.preset"] {
        assert!(
            notice.contains(&format!("config.toml: {key}: ")),
            "{key} が知らせにない: {notice}"
        );
    }
}

/// 設定ファイルをテキストのタブで開いていれば、書いたテーマの行がタブにも出る（保存していない変更はないまま）
#[gpui_kit::test]
fn an_open_settings_tab_shows_the_written_theme(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, appearance_only);
    act(cx, OpenSettings);
    assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from(SETTINGS)));
    let id = selected(&workspace, cx);
    choose_previous_theme(cx);
    reload_settings(cx);
    assert_eq!(selected_text(&workspace, cx), host.config_text());
    assert!(!tab_unsaved(&workspace, cx, id));
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
}

/// 設定ファイルのタブに保存していない変更があれば、タブの文は書き換えない（ディスクにはテーマを書く）
#[gpui_kit::test]
fn an_open_settings_tab_with_changes_keeps_them_when_a_theme_is_written(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, appearance_only);
    act(cx, OpenSettings);
    let id = selected(&workspace, cx);
    add_a_note(cx);
    choose_previous_theme(cx);
    reload_settings(cx);
    assert_eq!(
        selected_text(&workspace, cx),
        Some(format!("{}# note\n", appearance_only("")))
    );
    assert!(tab_unsaved(&workspace, cx, id));
    assert_eq!(
        host.config_text(),
        Some(format!("{}preset = \"{chosen}\"\n", appearance_only("")))
    );
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
}

// ---- ログ ----

/// `config.` と `notice.` の行のうち、`trace` でないもの
fn config_lines(lines: &[LogLine]) -> Vec<(log::Level, &str)> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("config.") || line.text.starts_with("notice."))
        .filter(|line| line.level != log::Level::Trace)
        .map(|line| (line.level, line.text.as_str()))
        .collect()
}

/// `trace` でない行に、`text` が 1 つも出ていない
fn assert_not_logged_above_trace(lines: &[LogLine], text: &str) {
    let leaks: Vec<_> = lines
        .iter()
        .filter(|line| line.level != log::Level::Trace && line.text.contains(text))
        .collect();
    assert!(leaks.is_empty(), "{text:?} が出た: {leaks:#?}");
}

/// 読み直した設定は `config.reloaded` の行に、設定ファイルの問題の数と変わったものと細かさを書く。
/// 問題の知らせの行はひな形だけで、キーの名前と値は `trace` の行にだけ出る
#[gpui_kit::test]
fn reloaded_settings_log_what_changed_without_the_values(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (_workspace, cx) = open(cx, &host, None);
    host.write_config(
        "keymap = \"plain\"\n[theme]\npreset = \"ayu\"\n[editor]\nfont_size = \"secret-value\"\n",
    );
    let lines = capture_log(|| reload_settings(cx));
    assert_eq!(
        config_lines(&lines),
        [
            (
                log::Level::Info,
                "config.reloaded problems=1 theme_changed=true keymap_changed=true log_level=info"
            ),
            (
                log::Level::Warn,
                r#"notice.shown kind=error template="config.toml: {}: {}""#
            ),
        ]
    );
    assert!(
        lines.iter().any(|line| line.level == log::Level::Trace
            && line.text.starts_with("notice.shown kind=error text=")
            && line.text.contains("editor.font_size")),
        "{lines:#?}"
    );
    assert_not_logged_above_trace(&lines, "secret-value");
    assert_not_logged_above_trace(&lines, "font_size");
}

/// 何も変わらなければ、変わったものはどれも `false`
#[gpui_kit::test]
fn reloaded_settings_without_changes_log_false(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (_workspace, cx) = open(cx, &host, None);
    host.write_config("[editor]\n");
    let lines = capture_log(|| reload_settings(cx));
    assert_eq!(
        config_lines(&lines).first(),
        Some(&(
            log::Level::Info,
            "config.reloaded problems=0 theme_changed=false keymap_changed=false log_level=info"
        ))
    );
}

/// 使えない設定（構文の誤り）を読み直したときは、`config.reload_failed` に誤りの行と列だけを書く
/// （TOML の誤りの文は、誤った所の値を引くことがあるので、知らせの文にだけ入る）
#[gpui_kit::test]
fn an_unusable_reload_logs_the_line_and_column_only(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (workspace, cx) = open(cx, &host, None);
    host.write_config("[editor]\nsecret-key = = 1\n");
    let lines = capture_log(|| reload_settings(cx));
    assert_eq!(
        config_lines(&lines),
        [
            (
                log::Level::Warn,
                "config.reload_failed reason=syntax line=2 column=14"
            ),
            (
                log::Level::Warn,
                r#"notice.shown kind=error template="Settings not reloaded (keeping the current ones): {}""#
            ),
        ]
    );
    assert!(
        last_notice(&workspace, cx)
            .is_some_and(|notice| notice.starts_with("Settings not reloaded")),
    );
    assert_not_logged_above_trace(&lines, "secret");
}
