//! 初期設定（言語・キー・テーマを順に聞く）: パレットを順に開く・決めた値をその場で当てる・終わりに 1 回だけ
//! 状態ファイルへ書く（済ませた印も）・途中で閉じたら選び終えた分と印を書く（ほかの事情で閉じたら印は書かない）・
//! 設定ファイルには書かない・設定ファイルに書いてあるキーが勝つ。起動のときの設定（状態ファイルの値を重ねる・最初の
//! 値を入れる）もここで見る。
//!
//! 表示の言語はプロセスに 1 つなので、ここでは日本語を選ばない（並んで走るほかのテストの文が替わる）。日本語に
//! 替わることは場面（`setup-first-run`）で見る。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::setup::{self, SetupChoice, SetupOrigin, SetupStep};
use zz_core::app::state_file::{SetupMark, StateFile};
use zz_core::cli::Launch;
use zz_core::config::KeyStyle;
use zz_core::i18n::UiLanguage;

use super::{
    PaletteScope, act, input, keymap, last_notice, notices_shown, open, open_arguments, open_with,
    palette_open, press, reload_settings, selected_document_text, session, shown, untitled,
};
use crate::actions::{OpenSettings, RunSetup, SelectTab1, ToggleCommandPalette};
use crate::host::memory::MemoryHost;
use crate::test_support::capture_log;
use crate::workspace::Workspace;
use crate::workspace::config_watch::choice_name;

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

/// 状態ファイルの中身を `キー=値` にしたもの（ファイルがなければ空。済ませた印は `setup=done`）
fn saved(host: &MemoryHost) -> Vec<String> {
    let Some(state) = host.state() else {
        return Vec::new();
    };
    let mut saved = Vec::new();
    if state.setup == SetupMark::Done {
        saved.push("setup=done".to_string());
    }
    if let Some(language) = state.choices.language {
        saved.push(format!("ui.language={}", choice_name(language)));
    }
    if let Some(keymap) = state.choices.keymap {
        saved.push(format!("keymap={}", choice_name(keymap)));
    }
    if let Some(theme) = &state.choices.theme {
        saved.push(format!("theme.preset={theme}"));
    }
    saved
}

/// 3 つを順に聞き、決めるたびにその場で当て、状態ファイルへは終わりに 1 回だけ、済ませた印と一緒に書く。設定
/// ファイルには書かない。初めての起動では、キーの段は「ふつうのキー」を選んだ状態で開く（設定は Vim のまま）
#[gpui_kit::test]
fn the_first_run_asks_three_things_and_saves_them_at_the_end(cx: &mut TestAppContext) {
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
    assert_eq!(saved(&host), [] as [&str; 0]);
    let configured = theme(cx);
    press(cx, "up");
    let chosen = theme(cx);
    assert_ne!(chosen, configured);
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(theme(cx), chosen);
    assert_eq!(
        saved(&host),
        [
            "setup=done".to_string(),
            "ui.language=en".to_string(),
            "keymap=plain".to_string(),
            format!("theme.preset={chosen}")
        ]
    );
    // 3 つと印を、1 回で書く（値ごとに書かない）。設定ファイルは 1 文字も変わらない
    assert_eq!(host.state_write_count(), 1);
    assert_eq!(host.config_text().as_deref(), Some(""));
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(FINISHED));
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
        saved(&host),
        [
            "setup=done",
            "ui.language=en",
            "keymap=vim",
            "theme.preset=zz"
        ]
    );
    // 明暗を OS に合わせる名前のまま（いま当たっている片方の名前では書かない）
    assert_ne!(configured, "zz");
}

/// 1 つ目を決めてから Esc で閉じると、選び終えた分と済ませた印を書き、閉じたことと開き直し方を知らせる
#[gpui_kit::test]
fn escape_after_one_choice_saves_only_that_choice(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(saved(&host), ["setup=done", "ui.language=en"]);
    assert_eq!(host.state_write_count(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
    // キーは選んでいないので、そのまま
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
}

/// 何も選ばずに Esc で閉じると、済ませた印だけを書いて知らせる（次の起動では出さない）
#[gpui_kit::test]
fn escape_at_once_saves_only_the_mark(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        start_first_run(&workspace, cx);
        press(cx, "escape");
    });
    assert_eq!(saved(&host), ["setup=done"]);
    assert_eq!(host.state_write_count(), 1);
    assert_eq!(host.config_text().as_deref(), Some(""));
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

/// 書いたあとも設定を読み直さない（設定ファイルは変わらないので、終わりの知らせを `Settings reloaded` が
/// 上書きしない）
#[gpui_kit::test]
fn saving_does_not_reload_the_settings(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(saved(&host).len(), 4);
    assert_eq!(host.state_write_count(), 1);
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
    assert_eq!(
        saved(&host),
        ["setup=done", "ui.language=en", "keymap=plain"]
    );
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
}

/// キーを書けたら、実行中の切り替えの覚えは残さない: 設定を読み直すと、状態ファイルのキーになる。あとで設定ファイルに
/// `keymap` を書くとそちらが勝ち、消すと状態ファイルのキーに戻る
#[gpui_kit::test]
fn the_saved_key_style_yields_to_the_settings_file(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "escape");
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.write_config("");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.write_config("keymap = \"vim\"\n");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Vim);
    host.write_config("");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
}

/// 聞いている途中でタブを移ると、そこでやめる（選び終えた分だけ書き、済ませた印は書かない）
#[gpui_kit::test]
fn switching_tabs_ends_the_setup(cx: &mut TestAppContext) {
    let host = host();
    let tabs = session(vec![untitled(1, "a"), untitled(2, "b")], 2);
    let (workspace, cx) = open(cx, &host, Some(tabs));
    start_first_run(&workspace, cx);
    press(cx, "enter");
    act(cx, SelectTab1);
    assert!(!palette_open(&workspace, cx));
    assert_eq!(saved(&host), ["ui.language=en"]);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
}

/// 聞いている途中でほかのパレットを開くと、そこでやめて、そのパレットが開く（選び終えた分だけ書き、済ませた印は
/// 書かない）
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
    assert_eq!(saved(&host), ["ui.language=en"]);
    assert!(notices_shown(&workspace, cx).contains(&CLOSED.to_string()));
}

/// 初めての起動で聞いている途中に、ほかの zz から渡されたファイルのタブが開いてパレットが閉じても、済ませた印は
/// 書かない。次の起動で、初期設定がもう 1 度出る
#[gpui_kit::test]
fn a_file_handed_over_while_asking_leaves_the_setup_for_the_next_launch(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_file("/w/two.txt", "two\n"),
    );
    let settings = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert!(setup::offers(
        settings.setup,
        &settings.written,
        Launch::Normal
    ));
    let (workspace, cx) = open_with(cx, &host, None, settings.config);
    start_first_run(&workspace, cx);
    open_arguments(&workspace, cx, &["/w/two.txt"]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("two\n")
    );
    assert!(!palette_open(&workspace, cx));
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLOSED));
    // 最初の値だけが残り、済ませた印はない
    assert_eq!(saved(&host), ["ui.language=en", "keymap=plain"]);
    let again = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert!(setup::offers(again.setup, &again.written, Launch::Normal));
}

/// 初めての起動に渡したファイルを、パレットを出したあとで読み終えても、表はフォーカスを取らず、キーはパレットに
/// 届く。閉じると、読み終えたタブにフォーカスが戻る
#[gpui_kit::test]
fn a_file_read_while_asking_leaves_the_keys_in_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_file("/w/t.csv", "id,name\n1,apple\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    host.hold_background();
    open_arguments(&workspace, cx, &["/w/t.csv"]);
    start_first_run(&workspace, cx);
    while host.release_background() > 0 {
        cx.run_until_parked();
    }
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("id,name\n1,apple\n")
    );
    press(cx, "enter");
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 2/3 · Key style")
    );
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(saved(&host), ["setup=done", "ui.language=en"]);
    let view = workspace.read_with(cx, |workspace, _| workspace.selected_document().cloned());
    let view = view.expect("the file tab is selected");
    assert!(cx.update(|window, cx| view.read(cx).has_focus(window, cx)));
}

/// 初めての起動に渡したファイルを、パレットを出したあとで読めずに閉じ、ほかのタブを選び直しても、初期設定は
/// 終わらない（何も書かない）。開けなかったことは知らせ、キーはパレットに届く
#[gpui_kit::test]
fn a_file_that_cannot_be_read_while_asking_keeps_the_setup(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_file("/w/t.csv", "id,name\n1,apple\n"),
    );
    host.set_readable("/w/t.csv", false);
    let (workspace, cx) = open(cx, &host, None);
    host.hold_background();
    open_arguments(&workspace, cx, &["/w/t.csv"]);
    start_first_run(&workspace, cx);
    while host.release_background() > 0 {
        cx.run_until_parked();
    }
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 1/3 · Language / 言語")
    );
    assert_eq!(saved(&host), [] as [&str; 0]);
    assert_eq!(
        notices_shown(&workspace, cx),
        ["Cannot open /w/t.csv: permission denied"]
    );
    press(cx, "enter");
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 2/3 · Key style")
    );
    press(cx, "escape");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(saved(&host), ["setup=done", "ui.language=en"]);
    let view = workspace.read_with(cx, |workspace, _| workspace.selected_document().cloned());
    let view = view.expect("the untitled tab is selected");
    assert!(cx.update(|window, cx| view.read(cx).has_focus(window, cx)));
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
    assert_eq!(saved(&host), [] as [&str; 0]);
    press(cx, "escape");
    assert_eq!(
        saved(&host),
        ["setup=done", "ui.language=en", "keymap=plain"]
    );
}

/// 設定ファイルをタブで開いて、保存していない変更があっても、初期設定はタブにもディスクの設定ファイルにも書かない
/// （状態ファイルに書く）。タブは変更ありのまま、中身も変わらない
#[gpui_kit::test]
fn an_open_settings_tab_is_left_alone(cx: &mut TestAppContext) {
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
    act(cx, RunSetup);
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(FINISHED));
    assert_eq!(
        saved(&host),
        [
            "setup=done",
            "ui.language=en",
            "keymap=vim",
            "theme.preset=zz"
        ]
    );
    assert_eq!(host.config_text().as_deref(), Some(TEXT));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(EDITED)
    );
    let unsaved = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).has_unsaved_changes())
    });
    assert!(unsaved);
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

/// 状態フォルダに書けないときも、3 つとも聞き終えられる。書けなかったことは、ログに残して知らせる
#[gpui_kit::test]
fn an_unwritable_state_folder_does_not_stop_the_setup(cx: &mut TestAppContext) {
    let host = host();
    host.set_state_writable(false);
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
            "setup.finished by=done chosen=3 written=0"
        ]
    );
    assert!(
        lines
            .iter()
            .any(|line| line.text == "state.write_failed by=setup"),
        "{lines:?}"
    );
    // 知らせは、書けなかったわけ（OS のエラーの文は知らせにだけ）
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot write state.toml: "), "{notice}");
    // 設定ファイルは変わらない。選んだキーは、この起動の間はそのまま（設定を読み直しても戻らない）
    assert_eq!(host.config_text().as_deref(), Some(""));
    assert_eq!(host.state(), None);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    host.write_config("");
    reload_settings(cx);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
}

/// 途中で閉じたときに書けなかったときも、知らせてログに残す（決めた分は、この起動の間はそのまま）
#[gpui_kit::test]
fn an_unwritable_state_folder_tells_what_was_lost_when_closing(cx: &mut TestAppContext) {
    let host = host();
    host.set_state_writable(false);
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
            "setup.finished by=dismissed chosen=1 written=0"
        ]
    );
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot write state.toml: "), "{notice}");
    assert_eq!(host.config_text().as_deref(), Some(""));
}

/// 自動で出したときは、設定ファイルに書いてあるキーの段を尋ねずに飛ばす（どんな書き方でも。設定ファイルは
/// 1 文字も変わらない）。見出しの数も、尋ねる段だけで数える
#[gpui_kit::test]
fn the_first_run_skips_the_keys_the_settings_file_writes(cx: &mut TestAppContext) {
    const TEXT: &str = "keymap = \"vim\"\ntheme = { preset = \"zz\" }\n";
    let host = Arc::new(MemoryHost::default().with_config(TEXT));
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 1/1 · Language / 言語")
    );
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(FINISHED));
    assert_eq!(saved(&host), ["setup=done", "ui.language=en"]);
    assert_eq!(host.config_text().as_deref(), Some(TEXT));
}

/// コマンドで開き直したときは 3 つとも聞く。選んだ値が設定ファイルの値に負けるときは、設定ファイルの値に当て直し、
/// 終わりの知らせにそのキーを並べる（選んだ値は状態ファイルに残る。設定ファイルから消すと効く）
#[gpui_kit::test]
fn the_settings_file_wins_over_what_the_setup_chose(cx: &mut TestAppContext) {
    const TEXT: &str = "[theme]\npreset = \"zz\"\n";
    let host = Arc::new(MemoryHost::default().with_config(TEXT));
    let (workspace, cx) = open(cx, &host, None);
    let configured = theme(cx);
    act(cx, RunSetup);
    assert_eq!(
        heading(&workspace, cx).as_deref(),
        Some("Setup 1/3 · Language / 言語")
    );
    press(cx, "enter");
    press(cx, "enter");
    press(cx, "up");
    let chosen = theme(cx);
    assert_ne!(chosen, configured);
    press(cx, "enter");
    assert_eq!(theme(cx), configured);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!(
            "{FINISHED} / theme.preset in the settings file takes precedence"
        ))
    );
    assert_eq!(
        saved(&host).last().cloned(),
        Some(format!("theme.preset={chosen}"))
    );
    assert_eq!(host.config_text().as_deref(), Some(TEXT));
    host.write_config("");
    reload_settings(cx);
    assert_eq!(theme(cx), chosen);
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
        saved(&host).last().map(String::as_str),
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

/// 聞いている途中で zz が終わるときも、決めた分と済ませた印を 1 回で書く（知らせは出さない）
#[gpui_kit::test]
fn quitting_while_asking_saves_what_was_chosen(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(saved(&host), [] as [&str; 0]);
    let lines = capture_log(|| {
        // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
        cx.cx.clone().quit();
    });
    assert_eq!(
        saved(&host),
        ["setup=done", "ui.language=en", "keymap=plain"]
    );
    assert_eq!(host.state_write_count(), 1);
    assert_eq!(
        setup_log(&lines),
        ["setup.finished by=exited chosen=2 written=2"]
    );
    assert_eq!(host.config_text().as_deref(), Some(""));
    drop(workspace);
}

/// 聞いている途中で、まだ 1 つも決めていないうちに終わるときも、済ませた印は書く（次の起動では出さない）
#[gpui_kit::test]
fn quitting_before_choosing_anything_saves_the_mark(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    let lines = capture_log(|| {
        cx.cx.clone().quit();
    });
    assert_eq!(saved(&host), ["setup=done"]);
    assert_eq!(host.state_write_count(), 1);
    assert_eq!(
        setup_log(&lines),
        ["setup.finished by=exited chosen=0 written=0"]
    );
    drop(workspace);
}

/// ウインドウを閉じたとき（`Workspace` が消えるとき）も、決めた分と印を書く
#[gpui_kit::test]
fn closing_the_window_while_asking_saves_what_was_chosen(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(saved(&host), ["setup=done", "ui.language=en"]);
    assert_eq!(host.state_write_count(), 1);
}

/// 終わるときに書けなかったら、知らせる先はもうないので、書けなかったことと「書けた数 0」をログに残す
#[gpui_kit::test]
fn quitting_when_the_state_file_cannot_be_written_logs_it(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    start_first_run(&workspace, cx);
    press(cx, "enter");
    host.set_state_writable(false);
    let lines = capture_log(|| {
        cx.cx.clone().quit();
    });
    assert_eq!(
        setup_log(&lines),
        ["setup.finished by=exited chosen=1 written=0"]
    );
    assert!(
        lines
            .iter()
            .any(|line| line.text == "state.write_failed by=setup"),
        "{lines:?}"
    );
    assert_eq!(host.state(), None);
    drop(workspace);
}

// ---- 起動のときの設定（状態ファイルの値を重ねる・最初の値を入れる） ----

/// 状態ファイルの値
fn state(mark: SetupMark, choices: &[SetupChoice]) -> StateFile {
    let state = StateFile::default().with_choices(choices);
    StateFile {
        setup: mark,
        ..state
    }
}

/// 初めての起動（印がない）では、状態ファイルに最初の値（言語は OS の言語から、キーは「ふつうのキー」）を入れて
/// から重ねる。印はまだ付けない（初期設定を出す）
#[gpui_kit::test]
fn the_first_launch_seeds_the_state_file(cx: &mut TestAppContext) {
    let host = host();
    let lines = capture_log(|| {
        let settings = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
        assert!(settings.first_run);
        assert_eq!(settings.setup, SetupMark::NotDone);
        assert_eq!(settings.config.keymap, KeyStyle::Plain);
        assert!(setup::offers(
            settings.setup,
            &settings.written,
            Launch::Normal
        ));
    });
    assert_eq!(saved(&host), ["ui.language=en", "keymap=plain"]);
    assert!(
        lines
            .iter()
            .any(|line| line.text == "setup.seeded language=en keymap=plain"),
        "{lines:?}"
    );
    // もう入っていれば、書き直さない
    crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert_eq!(host.state_write_count(), 1);
    // 状態ファイルのキーで開く
    let config = crate::load_settings(host.as_ref(), crate::FirstRun::Detect).config;
    let (workspace, cx) = open_with(cx, &host, None, config);
    assert_eq!(keymap(&workspace, cx), KeyStyle::Plain);
    assert_eq!(host.config_text().as_deref(), Some(""));
}

/// 最初の値は、設定ファイルに書いてあるキーには入れない（そちらが勝つ）
#[gpui_kit::test]
fn the_seed_skips_the_keys_the_settings_file_writes(_: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config("keymap = \"vim\"\n"));
    let settings = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert_eq!(settings.config.keymap, KeyStyle::Vim);
    assert_eq!(saved(&host), ["ui.language=en"]);
}

/// 次の起動では、状態ファイルに保存した言語・キー・テーマで始まり、初期設定は出さない（最初の値も入れ直さない）
#[gpui_kit::test]
fn the_next_launch_restores_what_was_saved(_: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config("").with_state(state(
        SetupMark::Done,
        &[
            SetupChoice::Language(UiLanguage::Ja),
            SetupChoice::Keys(KeyStyle::Plain),
            SetupChoice::Theme("Ayu Dark".into()),
        ],
    )));
    let settings = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert!(!settings.first_run);
    assert_eq!(settings.config.ui.language, UiLanguage::Ja);
    assert_eq!(settings.config.keymap, KeyStyle::Plain);
    assert_eq!(settings.config.theme.preset.as_str(), "Ayu Dark");
    assert!(!setup::offers(
        settings.setup,
        &settings.written,
        Launch::Normal
    ));
    assert_eq!(host.state_write_count(), 0);
}

/// 設定ファイルに書いてあるキーは、状態ファイルの値より勝つ（読めない値は書いていないのと同じ）
#[gpui_kit::test]
fn the_settings_file_wins_over_the_saved_values_at_launch(_: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_config("keymap = \"emacs\"\n[theme]\npreset = \"zz\"\n")
            .with_state(state(
                SetupMark::Done,
                &[
                    SetupChoice::Keys(KeyStyle::Plain),
                    SetupChoice::Theme("Ayu Dark".into()),
                ],
            )),
    );
    let settings = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert_eq!(settings.config.theme.preset.as_str(), "zz");
    assert_eq!(settings.config.keymap, KeyStyle::Plain);
    assert_eq!(settings.problems.len(), 1, "読めない値は知らせる");
}

/// ほかの zz がセッションを持っているときは、初期設定を出さず、済ませた印も付けない（セッションを持つ zz として
/// 起動したときに出る）
#[gpui_kit::test]
fn a_launch_without_the_session_leaves_the_setup_for_later(_: &mut TestAppContext) {
    let host = host();
    let settings = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert!(settings.first_run);
    assert!(!setup::offers(
        settings.setup,
        &settings.written,
        Launch::SessionHeld
    ));
    assert_eq!(
        host.state().map(|state| state.setup),
        Some(SetupMark::NotDone)
    );
    let again = crate::load_settings(host.as_ref(), crate::FirstRun::Detect);
    assert!(setup::offers(again.setup, &again.written, Launch::Normal));
}
