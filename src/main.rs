//! zz の画面（Imperative Shell）。
//!
//! - [`workspace`] — ウインドウ（タイトルバーのタブ）
//! - [`document_view`] — タブ 1 つ分の画面（エディタ・Vim・ステータスバー）
//! - [`file`] — ファイルの読み書き
//! - [`session`] — タブの並びとスクラッチパッドの保存・復元
//! - [`config_file`] — 設定ファイルを読む
//! - [`host`] — ウインドウが外界（ファイル・設定・データフォルダ）に頼むことの入口（テストでは差し替える）
//!
//! `cargo run -- <ファイル>...` で、前回のタブを戻したうえでファイルをタブで開く。

mod ai_process;
mod assets;
mod config_file;
mod diff_rows;
mod diff_view;
mod document_view;
mod file;
mod git;
mod highlight;
mod host;
mod i18n;
mod languages;
#[cfg(test)]
#[cfg(any(target_os = "macos", zz_ui_tests))]
mod list_keys_tests;
mod logger;
mod menus;
mod open_urls;
mod palette;
mod palette_view;
mod pane;
mod paths;
mod recent_file;
mod rope_text;
mod session;
mod shell_command;
mod telemetry;
mod theme;
mod workspace;

use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    App, AppContext as _, KeyBinding, WindowBounds, WindowDecorations, WindowOptions, px, size,
};

use document_view::{
    AI_BAR_CONTEXT, COMMAND_LINE_CONTEXT, CancelCommandLine, FILTER_CONTEXT, FIND_BAR_CONTEXT,
    FindNext, FindPrevious, HideAi, HideFilter, HideFind, SelectNextOccurrence, ShowAi, ShowFilter,
    ShowFind, ShowReplace, TABLE_CONTEXT, ToggleInvisibles, ToggleLineNumbers, ToggleTable,
    ToggleWrap, UseSelectionForFind,
};

use workspace::{
    CloseTab, NewTab, NextTab, Open, OpenFile, OpenSettings, PreviousTab, Quit,
    RevealInFileManager, Save, SaveAs, SelectLastTab, SelectTab1, SelectTab2, SelectTab3,
    SelectTab4, SelectTab5, SelectTab6, SelectTab7, SelectTab8, ToggleFileFinder, TogglePalette,
    TogglePin, ToggleVim, Workspace,
};

/// macOS では Cmd、Linux では Ctrl を付けたキー
macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// 主な修飾キーを付けた割り当て。Linux では Ctrl に加えて Super（Cmd キー）でも受ける
/// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）
macro_rules! primary_bindings {
    ($key:literal, $action:expr, $context:expr) => {{
        // あとに足したほうが表示（パレットのキーの欄）に使われるので、Super を先に足す
        let mut bindings = Vec::new();
        if cfg!(target_os = "linux") {
            bindings.push(KeyBinding::new(concat!("super-", $key), $action, $context));
        }
        bindings.push(KeyBinding::new(primary!($key), $action, $context));
        bindings
    }};
}

/// 表示の切り替えに使う修飾キーを付けたキー（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）
macro_rules! toggle {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("ctrl-cmd-", $key)
        } else {
            concat!("ctrl-alt-", $key)
        }
    };
}

/// 置換バーを開くキー（macOS は Cmd-Option-F、Linux は Ctrl-H）
const REPLACE: &str = if cfg!(target_os = "macos") {
    "cmd-alt-f"
} else {
    "ctrl-h"
};

/// 一覧（コマンドパレット・ファイルの検索・テーマ・メニュー）で Ctrl-N / Ctrl-P で上下に選ぶ。
/// 入力欄（文脈 `Input`）にフォーカスがあっても届くよう、その中の文脈にも割り当てる
fn bind_list_keys(cx: &mut App) {
    use gpui_kit::base::actions::{SelectDown, SelectUp};
    for context in [
        "Command",
        "Command > Input",
        "List",
        "List > Input",
        "PopupMenu",
    ] {
        cx.bind_keys([
            KeyBinding::new("ctrl-n", SelectDown, Some(context)),
            KeyBinding::new("ctrl-p", SelectUp, Some(context)),
        ]);
    }
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys(
        [
            primary_bindings!("q", Quit, None),
            primary_bindings!(",", OpenSettings, None),
            primary_bindings!("t", NewTab, None),
            primary_bindings!("w", CloseTab, None),
            primary_bindings!("s", Save, None),
            primary_bindings!("shift-s", SaveAs, None),
            primary_bindings!("o", OpenFile, None),
            primary_bindings!("shift-p", TogglePalette, None),
            primary_bindings!("p", ToggleFileFinder, None),
            primary_bindings!("shift-]", NextTab, None),
            primary_bindings!("shift-[", PreviousTab, None),
            vec![KeyBinding::new("ctrl-tab", NextTab, None)],
            vec![KeyBinding::new("ctrl-shift-tab", PreviousTab, None)],
            // Cmd-K（Linux は Ctrl-K）は AI に使うので、ピン留めは同じ前置きの 2 打鍵にしない
            // （前置きが重なると、Cmd-K だけのときに次のキーを待って遅れる）
            primary_bindings!("alt-p", TogglePin, None),
            primary_bindings!("alt-r", RevealInFileManager, None),
            vec![KeyBinding::new(toggle!("v"), ToggleVim, None)],
            vec![KeyBinding::new(toggle!("w"), ToggleWrap, None)],
            vec![KeyBinding::new(toggle!("l"), ToggleLineNumbers, None)],
            vec![KeyBinding::new(toggle!("i"), ToggleInvisibles, None)],
            vec![KeyBinding::new(toggle!("t"), ToggleTable, None)],
            primary_bindings!("1", SelectTab1, None),
            primary_bindings!("2", SelectTab2, None),
            primary_bindings!("3", SelectTab3, None),
            primary_bindings!("4", SelectTab4, None),
            primary_bindings!("5", SelectTab5, None),
            primary_bindings!("6", SelectTab6, None),
            primary_bindings!("7", SelectTab7, None),
            primary_bindings!("8", SelectTab8, None),
            primary_bindings!("9", SelectLastTab, None),
        ]
        .into_iter()
        .flatten(),
    );
    // エディタコンポーネントにも検索（文脈 `Input`）があるので、同じ文脈にも割り当てて、こちらを優先させる
    for context in [None, Some("Input")] {
        cx.bind_keys(
            [
                primary_bindings!("f", ShowFind, context),
                vec![KeyBinding::new(REPLACE, ShowReplace, context)],
                primary_bindings!("g", FindNext, context),
                primary_bindings!("shift-g", FindPrevious, context),
                primary_bindings!("e", UseSelectionForFind, context),
                primary_bindings!("k", ShowAi, context),
                primary_bindings!("d", SelectNextOccurrence, context),
                // 表表示の絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
                primary_bindings!("shift-f", ShowFilter, context),
            ]
            .into_iter()
            .flatten(),
        );
    }
    bind_list_keys(cx);
    // Cmd-C / V / X を Ctrl-Insert / Shift-Insert / Shift-Delete に割り当て直して使う環境向け。
    // エディタにフォーカスがないとき（Vim の Normal など）にも届くよう、文脈なしにも割り当てる
    {
        use gpui_kit::base::input::{Copy, Cut, Paste};
        for context in [None, Some("Input")] {
            cx.bind_keys([
                KeyBinding::new("ctrl-insert", Copy, context),
                KeyBinding::new("shift-insert", Paste, context),
                KeyBinding::new("shift-delete", Cut, context),
            ]);
        }
    }
    // 表表示（CSV / TSV）では、セルを書いているとき以外はエディタコンポーネントにフォーカスがないので、
    // エディタコンポーネントのショートカットが効かない。メニューバーのない環境でも使えるよう、ここで割り当てる
    {
        use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
        let table = Some(TABLE_CONTEXT);
        cx.bind_keys([
            KeyBinding::new(primary!("c"), Copy, table),
            KeyBinding::new(primary!("x"), Cut, table),
            KeyBinding::new(primary!("v"), Paste, table),
            KeyBinding::new(primary!("a"), SelectAll, table),
            KeyBinding::new(primary!("z"), Undo, table),
            KeyBinding::new(primary!("shift-z"), Redo, table),
        ]);
    }
    // macOS の文字入力で使える Emacs 風のキー（エディタコンポーネントが持つ Ctrl-A / Ctrl-E のほか）。
    // Linux の Ctrl は Cmd の代わりのショートカットに使うので割り当てない
    if cfg!(target_os = "macos") {
        use gpui_kit::base::input::{
            Backspace, Delete, DeleteToEndOfLine, MoveDown, MoveLeft, MoveRight, MoveUp,
        };
        let input = Some("Input");
        cx.bind_keys([
            KeyBinding::new("ctrl-k", DeleteToEndOfLine, input),
            KeyBinding::new("ctrl-d", Delete, input),
            KeyBinding::new("ctrl-h", Backspace, input),
            KeyBinding::new("ctrl-f", MoveRight, input),
            KeyBinding::new("ctrl-b", MoveLeft, input),
            KeyBinding::new("ctrl-n", MoveDown, input),
            KeyBinding::new("ctrl-p", MoveUp, input),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("escape", HideFind, Some(FIND_BAR_CONTEXT)),
        KeyBinding::new("escape", HideFilter, Some(FILTER_CONTEXT)),
        KeyBinding::new("escape", HideAi, Some(AI_BAR_CONTEXT)),
    ]);
    cx.bind_keys([
        KeyBinding::new("escape", CancelCommandLine, Some(COMMAND_LINE_CONTEXT)),
        KeyBinding::new("ctrl-[", CancelCommandLine, Some(COMMAND_LINE_CONTEXT)),
    ]);
}

fn main() {
    logger::init();
    // 読めないファイルは知らせて飛ばす
    let opens: Vec<Open> = std::env::args()
        .skip(1)
        .filter_map(|path| match file::load(Path::new(&path)) {
            Ok((path, loaded)) => Some(Open::File(path, loaded)),
            Err(error) => {
                log::error!("cannot open {path}: {error}");
                eprintln!("zz: {path}: {error}");
                None
            }
        })
        .collect();

    // Finder の「このアプリで開く」などで渡されたファイル。起動の途中でも届くので、ためておいてウインドウで開く
    let (sender, receiver) = smol::channel::unbounded::<Vec<String>>();
    let app = gpui_kit::application().with_assets(assets::AppAssets);
    app.on_open_urls(move |urls| {
        let _ = sender.try_send(urls);
    });
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        bind_keys(cx);
        // 終了するときは Workspace が on_app_quit でセッションを書き出す
        cx.on_action(|_: &Quit, cx| cx.quit());
        // 終わるときに、処理時間の集計をログに残す
        cx.on_app_quit(|_| {
            telemetry::log_report();
            log::logger().flush();
            async {}
        })
        .detach();
        // メニューは Workspace が作る（最近使ったファイルを載せるため）
        // ウインドウをすべて閉じたら終わる（macOS でも残らない）
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let host: Arc<dyn host::Host> = Arc::new(host::Disk);
        // 初めて起動したときは、設定ファイルのひな形を書いておく（書けなくても動く）
        let created = host.ensure_config();
        let mut loaded = host.load_config();
        logger::set_level(loaded.config.log.level);
        i18n::set_language(loaded.config.ui.language);
        if let Err(message) = created {
            loaded.problems.push(message);
        }
        loaded.problems.extend(theme::install_bundled());
        loaded.problems.extend(theme::load(cx));
        // セッションを読む前に（保存した言語の名前を、利用者の定義からも引けるように）
        loaded.problems.extend(languages::load());
        let saved = session::load();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(640.)), cx)),
            // Linux のデスクトップが zz.desktop とアイコンを結びつけるための名前
            app_id: Some("zz".to_string()),
            // Linux でもタイトルバーは自分で描き（タブを並べる）、デスクトップのタイトルバーを重ねない。
            // 閉じる・最小化・最大化のボタンは gpui-component のタイトルバーが描く。デスクトップが応じなければ今までどおり
            window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                let mut workspace =
                    Workspace::new(loaded.config, saved, &loaded.problems, host, window, cx);
                for open in opens {
                    workspace.open(open, window, cx);
                }
                workspace
            })
        });
        let (window, workspace) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                log::error!("cannot open the window: {error}");
                eprintln!("zz: {error}");
                cx.quit();
                return;
            }
        };
        cx.spawn(async move |cx| {
            while let Ok(urls) = receiver.recv().await {
                let paths: Vec<_> = urls
                    .iter()
                    .filter_map(|url| open_urls::file_path(url))
                    .collect();
                let _ = window.update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        for path in &paths {
                            workspace.open_path(path, window, cx);
                        }
                    });
                });
            }
        })
        .detach();
        cx.activate(true);
    });
}
