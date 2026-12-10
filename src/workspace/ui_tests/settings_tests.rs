//! 設定の読み直し（設定ファイルが変わったあとも、動かしている間に切り替えたものが残る・色が届く・構文の誤り）と、
//! テーマを選んだときの書き先（設定ファイルをタブで開いていれば、ディスクでなくそのタブの文）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::Changes;
use zz_core::app::tabs::TabId;
use zz_core::config::{AppConfig, Appearance, KeyStyle};

use super::{
    act, file, input, keymap, last_notice, notices_shown, open, open_with, press, reload_settings,
    selected, selected_document_text, selected_path, session, untitled, without_vim,
};
use crate::actions::{OpenSettings, Save, SelectTheme, ToggleReadOnly};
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
    // テーマを選ぶと設定ファイルに書く。自分が書いた分では読み直さないので、時間が過ぎても知らせはテーマのもの
    act(cx, SelectTheme);
    press(cx, "enter");
    reload_settings(cx);
    let (_, _, name) = host.config_writes().pop().unwrap();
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

/// タブ `id` の画面の中身（まだ画面を作っていないタブは `None`）
fn tab_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        let view = workspace.content(TabId::new(id))?.document()?;
        Some(view.read(cx).text(cx).to_string())
    })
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

/// 設定ファイルをタブで開いていても、保存していない変更がなければ、ディスクの設定ファイルに書く。タブはディスクから
/// 読み直され、変更なしのまま（あとでタブを保存しても、古い値で上書きしない）。zz 自身が書いたので、タブは
/// 「ほかで書き換えられた」と知らせない（テーマを替えたという知らせを隠さない）
#[gpui_kit::test]
fn choosing_a_theme_with_a_clean_settings_tab_writes_the_file(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, preset_only);
    act(cx, OpenSettings);
    assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from(SETTINGS)));
    let id = selected(&workspace, cx);
    let lines = capture_log(|| choose_previous_theme(cx));
    let read: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("external_change."))
        .collect();
    assert_eq!(read, ["external_change.own_write_read"]);
    let told: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.text.strip_prefix("notice.shown "))
        .collect();
    assert!(
        told.iter().all(|notice| !notice.contains("Reloaded")),
        "{told:?}"
    );
    assert_eq!(host.config_text(), Some(preset_only(&chosen)));
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(preset_only(&chosen)),
        "the tab reads the file again"
    );
    assert!(!tab_unsaved(&workspace, cx, id));
    assert_eq!(current_theme(cx), chosen);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!("Theme set to {chosen}"))
    );
    reload_settings(cx);
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
}

/// 書いたあとに時間が過ぎても、自分が書いた分では設定を読み直さない（テーマを替えたという知らせを
/// `Settings reloaded` が上書きしない）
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

/// 設定ファイルのタブに保存していない変更があれば、ディスクではなくタブの文の `preset` の行を書き換える（ディスクに
/// 書くと、あとでタブを保存したときに古い値で上書きしてしまう）。テーマはその場で当て、保存が要ることを知らせる。
/// 保存すると、読み直してもテーマは当たったまま
#[gpui_kit::test]
fn choosing_a_theme_with_unsaved_changes_in_the_settings_tab_rewrites_the_tab(
    cx: &mut TestAppContext,
) {
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, None, preset_only);
    act(cx, OpenSettings);
    let id = selected(&workspace, cx);
    add_a_note(cx);
    choose_previous_theme(cx);
    let edited = format!("{}# note\n", preset_only(&chosen));
    assert_eq!(selected_document_text(&workspace, cx), Some(edited.clone()));
    assert_eq!(host.config_text(), Some(preset_only(&configured)));
    assert_eq!(host.config_writes(), []);
    assert!(tab_unsaved(&workspace, cx, id));
    assert_eq!(current_theme(cx), chosen);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!(
            "Theme set to {chosen} (in the open settings tab: save it to keep the choice)"
        ))
    );
    // 保存すると設定ファイルが変わり、読み直しても選んだテーマのまま
    act(cx, Save);
    reload_settings(cx);
    assert_eq!(host.config_text(), Some(edited));
    assert!(!tab_unsaved(&workspace, cx, id));
    assert_eq!(current_theme(cx), chosen);
    let preset = workspace.read_with(cx, |w, _| w.config.theme.preset.to_string());
    assert_eq!(preset, chosen);
}

/// タブの文の書き換えはふつうの編集なので、元に戻す 1 回で `preset` の行が戻る
#[gpui_kit::test]
fn undo_restores_the_preset_line_in_the_settings_tab(cx: &mut TestAppContext) {
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, None, preset_only);
    act(cx, OpenSettings);
    add_a_note(cx);
    choose_previous_theme(cx);
    let noted = |preset: &str| Some(format!("{}# note\n", preset_only(preset)));
    assert_eq!(selected_document_text(&workspace, cx), noted(&chosen));
    // パレットを閉じると設定ファイルのタブに戻る（Vim の Normal モード）
    press(cx, "u");
    assert_eq!(selected_document_text(&workspace, cx), noted(&configured));
    assert_eq!(host.config_text(), Some(preset_only(&configured)));
    // やり直せば、また選んだテーマの行
    press(cx, "ctrl-r");
    assert_eq!(selected_document_text(&workspace, cx), noted(&chosen));
}

/// タブの文に `preset` の行がない（消した）なら、ディスクに書くときと同じく `[theme]` の見出しの次に足す
#[gpui_kit::test]
fn a_settings_tab_without_the_preset_line_gets_one(cx: &mut TestAppContext) {
    let without = "[theme]\nappearance = \"dark\"\n";
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, |_| without.to_string());
    act(cx, OpenSettings);
    add_a_note(cx);
    choose_previous_theme(cx);
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(format!(
            "[theme]\npreset = \"{chosen}\"\nappearance = \"dark\"\n# note\n"
        ))
    );
    assert_eq!(host.config_text().as_deref(), Some(without));
}

/// `[theme]` もなければ、ディスクに書くときと同じく末尾に節ごと足す（書き換えの計算はディスクのときと同じ関数）
#[gpui_kit::test]
fn a_settings_tab_without_the_theme_section_gets_one(cx: &mut TestAppContext) {
    let without = "[editor]\nfont_size = 14.0\n";
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, |_| without.to_string());
    act(cx, OpenSettings);
    add_a_note(cx);
    choose_previous_theme(cx);
    let noted = format!("{without}# note\n");
    let expected = zz_core::config::edit::set_string(&noted, "theme", "preset", &chosen)
        .text()
        .unwrap();
    assert_eq!(
        expected,
        format!("[editor]\nfont_size = 14.0\n# note\n\n[theme]\npreset = \"{chosen}\"\n")
    );
    assert_eq!(selected_document_text(&workspace, cx), Some(expected));
    assert_eq!(host.config_text().as_deref(), Some(without));
}

/// どのテーマの名前より長い `preset` の値（選ぶと `preset` の行が短くなり、下の行の位置が前へずれる）
const LONG_PRESET: &str = "a placeholder that is longer than the name of any theme";

/// 設定ファイル（`preset` の値は `preset`）のタブで、`preset` の行の下に新しい行を開いて `typed` を打ったまま
/// （Insert モード）、テーマを選ぶ
fn choose_while_typing<'a>(
    cx: &'a mut TestAppContext,
    preset: &'static str,
    typed: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext, String) {
    let (_host, workspace, cx, _, chosen) = open_with_settings(cx, None, |_| preset_only(preset));
    act(cx, OpenSettings);
    press(cx, "G");
    press(cx, "o");
    input(cx, typed);
    choose_previous_theme(cx);
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(format!("{}{typed}\n", preset_only(&chosen)))
    );
    (workspace, cx, chosen)
}

/// Insert モードで打っている途中に選んでも、書き換えは前後に打った分と別の段になる
#[gpui_kit::test]
fn a_theme_chosen_while_typing_is_its_own_undo_step(cx: &mut TestAppContext) {
    let (workspace, cx, chosen) = choose_while_typing(cx, LONG_PRESET, "a");
    // パレットを閉じても Insert モードのまま
    input(cx, "b");
    press(cx, "escape");
    let text = |cx: &mut VisualTestContext| selected_document_text(&workspace, cx);
    assert_eq!(text(cx), Some(format!("{}ab\n", preset_only(&chosen))));
    press(cx, "u");
    assert_eq!(text(cx), Some(format!("{}a\n", preset_only(&chosen))));
    press(cx, "u");
    assert_eq!(text(cx), Some(format!("{}a\n", preset_only(LONG_PRESET))));
    press(cx, "u");
    assert_eq!(text(cx), Some(preset_only(LONG_PRESET)));
}

/// Insert モードで打っている途中に選ぶと、Vim の外でカーソルを動かしたときと同じく、入力はそこで切れる
/// （`Ctrl-U` は行の頭まで消す）。Vim が覚えていた入力の始まり（書き換えの前の位置）のままだと、`preset` の行が
/// 短くなった分だけ始まりが打った文字の中に入り、`Ctrl-U` が打った文字の頭を消し残す
#[gpui_kit::test]
fn ctrl_u_after_a_theme_chosen_while_typing_does_not_use_the_old_position(cx: &mut TestAppContext) {
    let typed = "x".repeat(LONG_PRESET.len());
    let (workspace, cx, chosen) = choose_while_typing(cx, LONG_PRESET, &typed);
    press(cx, "ctrl-u");
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(format!("{}\n", preset_only(&chosen)))
    );
}

/// 設定ファイルを開いていなければ、今までどおりディスクの設定ファイルに書く
#[gpui_kit::test]
fn choosing_a_theme_writes_the_file_when_the_settings_are_not_open(cx: &mut TestAppContext) {
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, None, preset_only);
    choose_previous_theme(cx);
    assert_eq!(host.config_text(), Some(preset_only(&chosen)));
    assert_eq!(selected_path(&workspace, cx), None);
    reload_settings(cx);
    assert_eq!(current_theme(cx), chosen);
    assert_told_only_the_theme(&workspace, cx, &chosen);
}

/// まだ画面を作っていない（セッションから戻して選んでいない）設定ファイルのタブも、保存していない変更（セッションに
/// 残した文）があれば、読み込んでから書き換える（選ばない）。ディスクは変えない
#[gpui_kit::test]
fn a_deferred_settings_tab_with_unsaved_changes_is_loaded_and_rewritten(cx: &mut TestAppContext) {
    const KEPT: &str = "[theme]\nappearance = \"dark\"\npreset = \"kept\"\n# note\n";
    let mut kept = file(2, SETTINGS);
    kept.snapshot.changes = Changes::Unsaved;
    kept.text = Some(KEPT.into());
    let tabs = session(vec![untitled(1, "memo"), kept], 1);
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, Some(tabs), preset_only);
    assert_eq!(tab_text(&workspace, cx, 2), None);
    choose_previous_theme(cx);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(
        tab_text(&workspace, cx, 2),
        Some(KEPT.replace("\"kept\"", &format!("\"{chosen}\"")))
    );
    assert!(tab_unsaved(&workspace, cx, 2));
    assert_eq!(host.config_text(), Some(preset_only(&configured)));
    assert_eq!(current_theme(cx), chosen);
}

/// まだ画面を作っていない設定ファイルのタブに保存していない変更がなければ、ディスクに書く（タブは、開いたときに
/// 新しい中身を読む）
#[gpui_kit::test]
fn a_clean_deferred_settings_tab_leaves_the_writing_to_the_file(cx: &mut TestAppContext) {
    let tabs = session(vec![untitled(1, "memo"), file(2, SETTINGS)], 1);
    let (host, workspace, cx, _, chosen) = open_with_settings(cx, Some(tabs), preset_only);
    choose_previous_theme(cx);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(host.config_text(), Some(preset_only(&chosen)));
    assert!(!tab_unsaved(&workspace, cx, 2));
    assert!(
        tab_text(&workspace, cx, 2).is_none_or(|text| text == preset_only(&chosen)),
        "the tab shows the file as written"
    );
    assert_eq!(current_theme(cx), chosen);
}

/// 読み取り専用のタブで開いていれば、タブもディスクも変えずに知らせる（テーマは今だけ当てる）
#[gpui_kit::test]
fn a_read_only_settings_tab_is_left_alone(cx: &mut TestAppContext) {
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, None, preset_only);
    act(cx, OpenSettings);
    act(cx, ToggleReadOnly);
    choose_previous_theme(cx);
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(preset_only(&configured))
    );
    assert_eq!(host.config_text(), Some(preset_only(&configured)));
    assert_eq!(host.config_writes(), []);
    assert_eq!(current_theme(cx), chosen);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot write the settings file: The settings file is open in a read-only tab")
    );
}

/// 設定ファイルを 2 つのタブで開いていれば（ふつうはないが、セッションには残りうる）、どちらのタブもディスクも
/// 変えずに知らせる（テーマは今だけ当てる）
#[gpui_kit::test]
fn settings_open_in_two_tabs_are_left_alone(cx: &mut TestAppContext) {
    let tabs = session(
        vec![file(1, SETTINGS), file(2, SETTINGS), untitled(3, "memo")],
        3,
    );
    let (host, workspace, cx, configured, chosen) = open_with_settings(cx, Some(tabs), preset_only);
    choose_previous_theme(cx);
    for id in [1, 2] {
        assert!(
            tab_text(&workspace, cx, id).is_none_or(|text| text == preset_only(&configured)),
            "{id}"
        );
        assert!(!tab_unsaved(&workspace, cx, id), "{id}");
    }
    assert_eq!(host.config_text(), Some(preset_only(&configured)));
    assert_eq!(host.config_writes(), []);
    assert_eq!(current_theme(cx), chosen);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot write the settings file: The settings file is open in more than one tab")
    );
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
