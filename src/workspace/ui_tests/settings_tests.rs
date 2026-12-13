//! 設定の読み直し（設定ファイルが変わったあとも、動かしている間に切り替えたものが残る・色が届く・構文の誤り）と、
//! テーマを選んだときの書き先（状態ファイル。設定ファイルは、タブで開いていても書き換えない）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::setup::SetupChoice;
use zz_core::app::state_file::StateFile;
use zz_core::app::tabs::TabId;
use zz_core::config::{AppConfig, Appearance, KeyStyle};

use super::{
    act, input, keymap, last_notice, notices_shown, open, open_with, press, reload_settings,
    selected, selected_document_text, selected_path, untitled, without_vim,
};
use crate::actions::{OpenSettings, SelectTheme};
use crate::host::memory::MemoryHost;
use crate::session::Session;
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
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, crate::actions::ToggleVim);
    // テーマを選ぶと状態ファイルに書く。設定ファイルは変わらないので、時間が過ぎても知らせはテーマのもの
    act(cx, SelectTheme);
    press(cx, "enter");
    reload_settings(cx);
    let name = host
        .state()
        .and_then(|state| state.choices.theme)
        .unwrap()
        .to_string();
    assert_eq!(
        notices_shown(&workspace, cx).last().cloned(),
        Some(format!("Theme set to {name}"))
    );
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    // テーマは選んだもの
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

// ---- テーマを選んだときの書き先 ----

/// テストの設定ファイルの場所
const SETTINGS: &str = "/settings/zz/config.toml";

/// 暗いテーマにした設定
fn dark() -> AppConfig {
    let mut config = AppConfig::default();
    config.theme.appearance = Appearance::Dark;
    config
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

/// `[theme]` の `preset` だけを書いた設定ファイル（暗いテーマ）
fn preset_only(preset: &str) -> String {
    format!("[theme]\nappearance = \"dark\"\npreset = \"{preset}\"\n")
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

/// `[theme]` の明暗だけを書いた設定ファイル（`preset` は書かない）
fn appearance_only(_: &str) -> String {
    "[theme]\nappearance = \"dark\"\n".to_string()
}

/// 状態ファイルに保存したテーマ
fn saved_theme(host: &MemoryHost) -> Option<String> {
    host.state()
        .and_then(|state| state.choices.theme)
        .map(|name| name.to_string())
}

/// 選んだテーマは状態ファイルに書き、設定ファイルには書かない。設定を読み直しても（設定ファイルに `preset` が
/// なければ）選んだテーマのまま。設定ファイルは変わらないので、テーマを替えたという知らせを `Settings reloaded` が
/// 上書きしない
#[gpui_kit::test]
fn choosing_a_theme_saves_it_and_leaves_the_settings_file_alone(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, appearance_only);
    let lines = capture_log(|| choose_previous_theme(cx));
    assert_eq!(saved_theme(&host), Some(chosen.clone()));
    assert_eq!(host.config_text(), Some(appearance_only("")));
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
    assert!(
        lines
            .iter()
            .any(|line| line.text == "state.written by=theme count=1"),
        "{lines:?}"
    );
    reload_settings(cx);
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
    host.write_config(&appearance_only(""));
    reload_settings(cx);
    assert_eq!(current_theme(cx), chosen);
}

/// 設定ファイルに `preset` が書いてあれば、そちらが勝つ: テーマは設定ファイルのものに戻り、そのことを知らせる。
/// 選んだテーマは状態ファイルに残るので、設定ファイルから `preset` を消すと効く
#[gpui_kit::test]
fn a_theme_written_in_the_settings_file_wins_over_the_choice(cx: &mut TestAppContext) {
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, None, preset_only);
    choose_previous_theme(cx);
    assert_eq!(current_theme(cx), configured);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("theme.preset in the settings file takes precedence")
    );
    let preset = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(preset, configured);
    assert_eq!(saved_theme(&host), Some(chosen.clone()));
    assert_eq!(host.config_text(), Some(preset_only(&configured)));
    host.write_config(&appearance_only(""));
    reload_settings(cx);
    assert_eq!(current_theme(cx), chosen);
}

/// アプリの中でも選べるキー（言語・キー・テーマ）を設定ファイルに読めない値で書くと、書いていないのと同じに扱い、
/// 状態ファイルの値を使う。読めないキーは、名前を並べてステータスバーで知らせる（表示の言語はプロセスに 1 つなので、
/// 状態ファイルには言語を入れない）
#[gpui_kit::test]
fn unreadable_choices_in_the_settings_file_yield_to_the_saved_values_and_are_told(
    cx: &mut TestAppContext,
) {
    let saved = StateFile::default().with_choices(&[
        SetupChoice::Keys(KeyStyle::Plain),
        SetupChoice::Theme("Ayu Dark".into()),
    ]);
    let host = Arc::new(MemoryHost::default().with_config("").with_state(saved));
    let (workspace, cx) = open(cx, &host, None);
    host.write_config("keymap = \"emacs\"\n[ui]\nlanguage = \"fr\"\n[theme]\npreset = \"\"\n");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    let preset = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(preset, "Ayu Dark");
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    for key in ["keymap", "ui.language", "theme.preset"] {
        assert!(
            notice.contains(&format!("config.toml: {key}: ")),
            "{key} が知らせにない: {notice}"
        );
    }
}

/// 設定ファイルをタブで開いて、保存していない変更があっても、タブの文もディスクも書き換えない（状態ファイルに書く）
#[gpui_kit::test]
fn an_open_settings_tab_is_not_rewritten_by_a_theme_choice(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, appearance_only);
    act(cx, OpenSettings);
    assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from(SETTINGS)));
    let id = selected(&workspace, cx);
    add_a_note(cx);
    choose_previous_theme(cx);
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(format!("{}# note\n", appearance_only("")))
    );
    assert!(tab_unsaved(&workspace, cx, id));
    assert_eq!(host.config_text(), Some(appearance_only("")));
    assert_eq!(saved_theme(&host), Some(chosen.clone()));
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
}

/// 状態フォルダに書けなければ、知らせる。テーマは、この起動の間だけ当てる
#[gpui_kit::test]
fn a_theme_that_cannot_be_saved_applies_for_this_run_only(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, appearance_only);
    host.set_state_writable(false);
    choose_previous_theme(cx);
    assert_eq!(current_theme(cx), chosen);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot write state.toml: "), "{notice}");
    assert_eq!(host.state(), None);
    assert_eq!(host.config_text(), Some(appearance_only("")));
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
                "config.reloaded problems=1 theme_changed=true language_changed=false keymap_changed=true log_level=info"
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
            "config.reloaded problems=0 theme_changed=false language_changed=false keymap_changed=false log_level=info"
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
