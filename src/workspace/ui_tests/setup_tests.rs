//! 初期設定（言語・キー・テーマを順に聞く）: パレットを順に開く・決めた値をその場で当てる・終わりに 1 回だけ
//! 設定ファイルへ書く・途中で閉じたら選び終えた分だけ書く・書いたあとに設定を読み直さない。
//!
//! 表示の言語はプロセスに 1 つなので、ここでは日本語を選ばない（並んで走るほかのテストの文が替わる）。日本語に
//! 替わることは場面（`setup-first-run`）で見る。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::setup::{SetupOrigin, SetupStep};
use zz_core::config::KeyStyle;

use super::{
    PaletteScope, act, input, keymap, last_notice, notices_shown, open, palette_open, press,
    reload_settings, selected_document_text, session, shown, untitled,
};
use crate::actions::{OpenSettings, RunSetup, SelectTab1, ToggleCommandPalette, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::test_support::capture_log;
use crate::workspace::Workspace;

const FINISHED: &str = "Setup finished. To run it again: \"zz: setup\" in the command palette";
const CLOSED: &str = "Setup closed. To run it again: \"zz: setup\" in the command palette";

/// 空の設定ファイルがある環境
fn host() -> Arc<MemoryHost> {
    Arc::new(MemoryHost::default().with_config(""))
}

/// 初めての起動として始める
fn start_first_run(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.start_setup(SetupOrigin::FirstRun, window, cx);
    });
    cx.run_until_parked();
}

/// 開いているパレットの見出しの左の文字
fn heading(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        let (left, right) = workspace.palette.as_ref()?.view.read(cx).heading()?;
        assert_eq!(right, "Esc: close");
        Some(left)
    })
}

/// 開いているパレットの行（今の値の行に `<current>`）
fn rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map_or_default(|open| open.view.read(cx).marked_rows())
    })
}

fn theme(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| crate::theme::current(cx).to_string())
}

/// 設定ファイルへの書き込みを `節.キー=値` にしたもの（いちばん上のキーは節が空）
fn writes(host: &MemoryHost) -> Vec<String> {
    host.config_writes()
        .into_iter()
        .map(|(section, key, value)| format!("{section}.{key}={value}"))
        .collect()
}

/// 3 つを順に聞き、決めるたびにその場で当て、設定ファイルへは終わりに 1 回だけ、聞いた順に書く。
/// 初めての起動では、キーの段は「ふつうのキー」を選んだ状態で開く（設定は Vim のまま）
#[gpui_kit::test]
fn the_first_run_asks_three_things_and_writes_them_at_the_end(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
    start_first_run(&workspace, cx);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Setup(SetupStep::Language)
    )));
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 1/3 · Language / 言語")
    );
    assert_eq!(rows(&workspace, cx), ["English <current>", "日本語"]);
    press(cx, "enter");
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 2/3 · Key style")
    );
    assert_eq!(
        rows(&workspace, cx),
        [
            "Standard keys | Type right away, like most editors <current>",
            "Vim keys | Modal editing, for people who use Vim"
        ]
    );
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
    press(cx, "enter");
    // 決めた瞬間に当たる。まだ書いていない
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 3/3 · Theme")
    );
    assert_eq!(writes(&host), [] as [&str; 0]);
    let configured = theme(cx);
    press(cx, "up");
    let chosen = theme(cx);
    assert_ne!(chosen, configured);
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(theme(cx), chosen);
    assert_eq!(
        writes(&host),
        [
            "ui.language=en".to_string(),
            ".keymap=plain".to_string(),
            format!("theme.preset={chosen}")
        ]
    );
    // 3 つを当てた 1 つの文を、1 回で書く（値ごとに切り詰めて書かない）
    assert_eq!(host.config_write_count(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(FINISHED));
    // 書いた設定ファイルを読むと、選んだとおり
    let loaded = crate::config_file::from_text(&host.config_text().unwrap());
    let (config, problems) = loaded.or_defaults();
    assert_eq!(problems, []);
    assert_eq!(config.keymap, KeyStyle::Plain);
    assert_eq!(config.theme.preset.as_str(), chosen);
    // フォーカスは文書に戻っている（ふつうのキーなので、打った字がそのまま入る）
    super::input(cx, "x");
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some("x"));
}

/// コマンドから開き直したときは、どの段も今の値の行から始まる
#[gpui_kit::test]
fn the_command_starts_each_step_at_the_current_value(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    act(cx, RunSetup);
    assert_eq!(rows(&workspace, cx), ["English <current>", "日本語"]);
    press(cx, "enter");
    assert_eq!(
        rows(&workspace, cx),
        [
            "Standard keys | Type right away, like most editors",
            "Vim keys | Modal editing, for people who use Vim <current>"
        ]
    );
    press(cx, "enter");
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
    let configured = theme(cx);
    press(cx, "enter");
    assert_eq!(theme(cx), configured);
    assert_eq!(
        writes(&host),
        [
            "ui.language=en".to_string(),
            ".keymap=vim".to_string(),
            "theme.preset=zz".to_string()
        ]
    );
    // 明暗を OS に合わせる名前のまま（いま当たっている片方の名前では書かない）
    assert_ne!(configured, "zz");
}

/// 1 つ目を決めてから Esc で閉じると、選び終えた分だけを書き、閉じたことと開き直し方を知らせる
#[gpui_kit::test]
fn escape_after_one_choice_writes_only_that_choice(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(writes(&host), ["ui.language=en"]);
    assert_eq!(host.config_write_count(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
    // キーは選んでいないので、そのまま
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
}

/// 何も選ばずに Esc で閉じると、何も書かずに知らせる
#[gpui_kit::test]
fn escape_at_once_writes_nothing(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "escape");
    });
    assert_eq!(writes(&host), [] as [&str; 0]);
    // 書く値が 1 つもなければ、設定ファイルに触らない
    assert_eq!(host.config_write_count(), 0);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
    let setup: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("setup.") && !text.starts_with("setup.handled"))
        .collect();
    assert_eq!(
        setup,
        [
            "setup.started by=first_run",
            "setup.finished by=dismissed chosen=0 written=0"
        ]
    );
}

/// 書いたあとは設定を読み直さない（終わりの知らせを `Settings reloaded` が上書きしない）
#[gpui_kit::test]
fn writing_does_not_reload_the_settings(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(writes(&host).len(), 3);
    assert_eq!(host.config_write_count(), 1);
    let lines = capture_log(|| {
        reload_settings(cx);
        reload_settings(cx);
    });
    let reloaded: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("config.reloaded"))
        .collect();
    assert_eq!(reloaded, [] as [&str; 0]);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(FINISHED));
    assert!(!notices_shown(&workspace, cx).contains(&"Settings reloaded".to_string()));
}

/// テーマの段で候補を動かしてから Esc で閉じると、テーマは設定のものに戻り、先の 2 つだけを書く
#[gpui_kit::test]
fn escape_on_the_theme_step_restores_the_theme(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    let configured = theme(cx);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "up");
    assert_ne!(theme(cx), configured);
    press(cx, "escape");
    assert_eq!(theme(cx), configured);
    assert_eq!(writes(&host), ["ui.language=en", ".keymap=plain"]);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
}

/// キーを書けたら、実行中の切り替えの覚えは残さない: あとで設定ファイルの `keymap` を書き換えると、それに従う
#[gpui_kit::test]
fn the_written_key_style_follows_later_edits_of_the_settings(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "escape");
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    // 書いたものを読み直しても、選んだまま
    host.write_config(&host.config_text().unwrap());
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.write_config("keymap = \"vim\"\n");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
}

/// 聞いている途中でタブを移ると、そこでやめる（選び終えた分だけ書く）
#[gpui_kit::test]
fn switching_tabs_ends_the_setup(cx: &mut TestAppContext) {
    let host = host();
    let tabs = session(vec![untitled(1, "a"), untitled(2, "b")], 2);
    let (workspace, cx) = open(cx, &host, Some(tabs));
    start_first_run(&workspace, cx);
    press(cx, "enter");
    act(cx, SelectTab1);
    assert!(!palette_open(&workspace, cx));
    assert_eq!(writes(&host), ["ui.language=en"]);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
}

/// 聞いている途中でほかのパレットを開くと、そこでやめて、そのパレットが開く
#[gpui_kit::test]
fn opening_another_palette_ends_the_setup(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    act(cx, ToggleCommandPalette);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Commands
    )));
    assert_eq!(writes(&host), ["ui.language=en"]);
    assert!(notices_shown(&workspace, cx).contains(&CLOSED.to_string()));
}

/// 聞いている途中でもう一度始めると、1 つ目からやり直す。選び終えた分は、終わりに書く
#[gpui_kit::test]
fn starting_again_while_asking_goes_back_to_the_first_step(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 3/3 · Theme")
    );
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.start_setup(SetupOrigin::Command, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 1/3 · Language / 言語")
    );
    assert_eq!(writes(&host), [] as [&str; 0]);
    press(cx, "escape");
    assert_eq!(writes(&host), ["ui.language=en", ".keymap=plain"]);
}

/// 設定ファイルをタブで開いていても、保存していない変更がなければ、ディスクの設定ファイルに書く（タブはディスクから
/// 読み直され、変更なしのまま。次の起動から選んだ値で始まる）
#[gpui_kit::test]
fn a_clean_settings_tab_lets_setup_write_the_file(cx: &mut TestAppContext) {
    const SETTINGS: &str = "/settings/zz/config.toml";
    const TEXT: &str = "# mine\n\n[ui]\nlanguage = \"en\"\n";
    let host = Arc::new(MemoryHost::default().with_config_file(SETTINGS, TEXT));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenSettings);
    act(cx, RunSetup);
    press(cx, "enter");
    press(cx, "enter");
    let lines = capture_log(|| press(cx, "enter"));
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(FINISHED));
    // zz 自身が書いたので、タブは「ほかで書き換えられた」と知らせない（初期設定を終えた知らせを隠さない）
    let read: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| {
            text.starts_with("external_change.")
                || (text.starts_with("notice.shown") && text.contains("Reloaded"))
        })
        .collect();
    assert_eq!(read, ["external_change.own_write_read"]);
    assert_eq!(
        writes(&host),
        ["ui.language=en", ".keymap=vim", "theme.preset=zz"]
    );
    let written = host.config_text().unwrap();
    assert!(written.starts_with("# mine\n"), "{written}");
    assert!(written.contains("keymap = \"vim\""), "{written}");
    assert_eq!(
        selected_document_text(&workspace, cx),
        Some(written),
        "the tab reads the file again"
    );
    let unsaved = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).has_unsaved_changes())
    });
    assert!(!unsaved);
}

/// 設定ファイルのタブに保存していない変更があれば、ディスクでなくそのタブの文を書き換え（編集は 1 回: `u` 1 回で
/// 戻る）、保存が要ることを知らせる
#[gpui_kit::test]
fn an_edited_settings_tab_is_rewritten_in_one_edit(cx: &mut TestAppContext) {
    const SETTINGS: &str = "/settings/zz/config.toml";
    const TEXT: &str = "# mine\n\n[ui]\nlanguage = \"en\"\n";
    const EDITED: &str = "# mine\n\n[ui]\nlanguage = \"en\"\n# note\n";
    let host = Arc::new(MemoryHost::default().with_config_file(SETTINGS, TEXT));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenSettings);
    press(cx, "G");
    press(cx, "o");
    input(cx, "# note");
    press(cx, "escape");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(EDITED)
    );
    act(cx, RunSetup);
    press(cx, "enter");
    press(cx, "enter");
    let shown = theme(cx);
    press(cx, "enter");
    assert_eq!(theme(cx), shown);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!(
            "The choices are in the open settings tab: save it to keep them. {FINISHED}"
        ))
    );
    assert_eq!(host.config_text().as_deref(), Some(TEXT));
    assert_eq!(writes(&host), [] as [&str; 0]);
    let text = selected_document_text(&workspace, cx).unwrap();
    let (config, problems) = crate::config_file::from_text(&text).or_defaults();
    assert_eq!(problems, []);
    assert_eq!(config.keymap, KeyStyle::Vim);
    // 今の行のまま決めたテーマは、設定の名前のまま（明暗を OS に合わせる名前）
    assert_eq!(config.theme.preset.as_str(), "zz");
    assert!(text.starts_with("# mine\n"), "{text}");
    assert!(text.contains("keymap = \"vim\""), "{text}");
    assert!(text.contains("\n# note\n"), "{text}");
    press(cx, "u");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(EDITED)
    );
}

/// 設定ファイルを読み取り専用のタブで開いていれば、どこにも書かずにわけを知らせる。選んだキーは、この起動の間は
/// そのまま（設定を読み直しても戻らない）
#[gpui_kit::test]
fn a_read_only_settings_tab_keeps_the_choices_for_this_run_only(cx: &mut TestAppContext) {
    const SETTINGS: &str = "/settings/zz/config.toml";
    const TEXT: &str = "[ui]\nlanguage = \"en\"\n";
    let host = Arc::new(MemoryHost::default().with_config_file(SETTINGS, TEXT));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenSettings);
    act(cx, ToggleReadOnly);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "enter");
        press(cx, "enter");
        press(cx, "escape");
    });
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot write the settings file: The settings file is open in a read-only tab")
    );
    assert_eq!(host.config_text().as_deref(), Some(TEXT));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(TEXT)
    );
    let setup: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("setup.") && !text.starts_with("setup.handled"))
        .collect();
    assert_eq!(
        setup,
        [
            "setup.started by=first_run",
            "setup.chose step=language value=en",
            "setup.chose step=keys value=plain",
            "setup.write_failed reason=read_only_tab",
            "setup.finished by=dismissed chosen=2 written=0"
        ]
    );
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.write_config(TEXT);
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
}

/// Event → Effect の行: 選んだテーマの名前は、伏せた形で書く（同梱のテーマの名前だけ、`setup.chose` に出す）
#[gpui_kit::test]
fn the_handled_lines_follow_the_steps(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "enter");
        press(cx, "escape");
    });
    let handled: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("setup.handled"))
        .map(|text| text.split(" -> ").next().unwrap_or_default())
        .collect();
    assert_eq!(handled.len(), 3, "{handled:?}");
    assert!(
        handled[0].starts_with("setup.handled Started {"),
        "{handled:?}"
    );
    assert_eq!(handled[1], "setup.handled Chose(Language(En))");
    assert_eq!(handled[2], "setup.handled Dismissed");
}

/// 初期設定のログのうち、Event → Effect の行を除いたもの
fn setup_log(lines: &[crate::test_support::LogLine]) -> Vec<&str> {
    lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("setup.") && !text.starts_with("setup.handled"))
        .collect()
}

/// 設定フォルダに書けないときも、3 つとも聞き終えられる。書けなかったことは、わけをログに残して知らせる
#[gpui_kit::test]
fn an_unwritable_settings_folder_does_not_stop_the_setup(cx: &mut TestAppContext) {
    let host = host();
    host.set_config_writable(false);
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "enter");
        press(cx, "enter");
        press(cx, "enter");
    });
    // 3 つとも聞き終えて、パレットは閉じている
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        setup_log(&lines),
        [
            "setup.started by=first_run",
            "setup.chose step=language value=en",
            "setup.chose step=keys value=plain",
            "setup.chose step=theme builtin=false",
            "setup.write_failed reason=io",
            "setup.finished by=done chosen=3 written=0"
        ]
    );
    // 知らせは、書けなかったわけ（OS のエラーの文は知らせにだけ）
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        notice.starts_with("Cannot write the settings file: Cannot write config.toml: "),
        "{notice}"
    );
    // 設定ファイルは変わらないが、選んだキーはこの起動の間はそのまま
    assert_eq!(host.config_text().as_deref(), Some(""));
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
}

/// 途中で閉じたときに書けなかったときも、知らせてわけをログに残す（決めた分は、この起動の間はそのまま）
#[gpui_kit::test]
fn an_unwritable_settings_folder_tells_what_was_lost_when_closing(cx: &mut TestAppContext) {
    let host = host();
    host.set_config_writable(false);
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "enter");
        press(cx, "escape");
    });
    assert!(!palette_open(&workspace, cx));
    assert_eq!(
        setup_log(&lines),
        [
            "setup.started by=first_run",
            "setup.chose step=language value=en",
            "setup.write_failed reason=io",
            "setup.finished by=dismissed chosen=1 written=0"
        ]
    );
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        notice.starts_with("Cannot write the settings file: "),
        "{notice}"
    );
    assert_eq!(host.config_text().as_deref(), Some(""));
}

/// 行の置き換えでは書けない書き方の設定ファイルでは、何も書かずに、そのわけを知らせる
#[gpui_kit::test]
fn a_settings_file_zz_cannot_edit_is_left_alone(cx: &mut TestAppContext) {
    const TEXT: &str = "ui = { language = \"en\" }\n";
    let host = Arc::new(MemoryHost::default().with_config(TEXT));
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "enter");
        press(cx, "escape");
    });
    assert_eq!(
        setup_log(&lines),
        [
            "setup.started by=first_run",
            "setup.chose step=language value=en",
            "setup.write_failed reason=unwritable",
            "setup.finished by=dismissed chosen=1 written=0"
        ]
    );
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some(
            "Cannot write the settings file: The settings file is written in a form zz cannot edit"
        )
    );
    // 設定ファイルは 1 文字も変わらない
    assert_eq!(host.config_text().as_deref(), Some(TEXT));
}

/// 今の行のまま決めたテーマは、設定に書いてある名前（明暗を OS に合わせる名前）のままにするので、その名前が
/// 同梱のテーマの一覧になく、`builtin=false`（名前なし）と書く。同梱のテーマそのものを選んだときは名前も書く
#[gpui_kit::test]
fn choosing_the_theme_of_the_current_row_logs_it_as_not_builtin(cx: &mut TestAppContext) {
    let host = host();
    // 画面は持ったままにする（消えると、聞いている途中の初期設定が終わってしまう）
    let (_workspace, cx) = open(cx, &host, None);
    let themes = |lines: &[crate::test_support::LogLine]| -> Vec<String> {
        lines
            .iter()
            .map(|line| line.text.clone())
            .filter(|text| text.starts_with("setup.chose step=theme"))
            .collect()
    };
    // 今の行のまま決める（設定の `theme.preset` は「zz」= 同梱の組の名前。当たっているのは「zz Dark」など）
    let lines = capture_log(|| {
        act(cx, RunSetup);
        press(cx, "enter");
        press(cx, "enter");
        press(cx, "enter");
    });
    assert_eq!(themes(&lines), ["setup.chose step=theme builtin=false"]);
    assert_eq!(
        writes(&host).last().map(String::as_str),
        Some("theme.preset=zz")
    );
    // 候補を動かして、同梱のテーマそのものを決めたとき
    let lines = capture_log(|| {
        act(cx, RunSetup);
        press(cx, "enter");
        press(cx, "enter");
        press(cx, "up");
        press(cx, "enter");
    });
    let chosen = themes(&lines);
    assert_eq!(chosen.len(), 1, "{chosen:?}");
    assert!(
        chosen[0].starts_with("setup.chose step=theme builtin=true name="),
        "{chosen:?}"
    );
}

/// 聞いている途中で zz が終わるときも、決めた分だけを 1 回で書く（知らせは出さない）
#[gpui_kit::test]
fn quitting_while_asking_writes_what_was_chosen(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(writes(&host), [] as [&str; 0]);
    let lines = capture_log(|| {
        // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
        cx.cx.clone().quit();
    });
    assert_eq!(writes(&host), ["ui.language=en", ".keymap=plain"]);
    assert_eq!(host.config_write_count(), 1);
    assert_eq!(
        setup_log(&lines),
        ["setup.finished by=exited chosen=2 written=2"]
    );
    let text = host.config_text().unwrap_or_default();
    let (config, problems) = crate::config_file::from_text(&text).or_defaults();
    assert_eq!(problems, []);
    assert_eq!(config.keymap, KeyStyle::Plain);
    drop(workspace);
}

/// 聞いている途中で、まだ 1 つも決めていないうちに終わるときは、設定ファイルに触らない
#[gpui_kit::test]
fn quitting_before_choosing_anything_writes_nothing(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    let lines = capture_log(|| {
        cx.cx.clone().quit();
    });
    assert_eq!(writes(&host), [] as [&str; 0]);
    assert_eq!(host.config_write_count(), 0);
    assert_eq!(setup_log(&lines), [] as [&str; 0]);
    drop(workspace);
}

/// ウインドウを閉じたとき（`Workspace` が消えるとき）も、決めた分を書く
#[gpui_kit::test]
fn closing_the_window_while_asking_writes_what_was_chosen(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(writes(&host), ["ui.language=en"]);
    assert_eq!(host.config_write_count(), 1);
}

/// 終わるときに書けなかったら、知らせる先はもうないので、わけと「書けた数 0」をログに残す
#[gpui_kit::test]
fn quitting_when_the_settings_file_cannot_be_written_logs_the_reason(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    host.set_config_writable(false);
    let lines = capture_log(|| {
        cx.cx.clone().quit();
    });
    assert_eq!(
        setup_log(&lines),
        [
            "setup.write_failed reason=io",
            "setup.finished by=exited chosen=1 written=0"
        ]
    );
    assert_eq!(host.config_text().as_deref(), Some(""));
    drop(workspace);
}
