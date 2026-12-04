//! zz の画面（Imperative Shell）。
//!
//! - [`workspace`] — ウインドウ（タイトルバーのタブ）
//! - [`document_view`] — タブ 1 つ分の画面（エディタ・Vim・ステータスバー）
//! - [`file`] — ファイルの読み書き
//! - [`session`] — タブの並びとスクラッチパッドの保存・復元
//! - [`config_file`] — 設定ファイルを読む
//!
//! `cargo run -- <ファイル>...` で、前回のタブを戻したうえでファイルをタブで開く。

mod ai_process;
mod assets;
mod config_file;
mod csv_highlight;
mod debug_log;
mod diff_rows;
mod diff_view;
mod document_view;
mod file;
mod git;
#[cfg(test)]
#[cfg(target_os = "macos")]
mod list_keys_tests;
mod menus;
mod open_urls;
mod palette;
mod pane;
mod paths;
mod recent_file;
mod rope_text;
mod session;
mod shell_command;
mod theme;
mod workspace;

use std::path::Path;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, KeyBinding, WindowBounds, WindowOptions, px, size};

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
    cx.bind_keys([
        KeyBinding::new(primary!("q"), Quit, None),
        KeyBinding::new(primary!(","), OpenSettings, None),
        KeyBinding::new(primary!("t"), NewTab, None),
        KeyBinding::new(primary!("w"), CloseTab, None),
        KeyBinding::new(primary!("s"), Save, None),
        KeyBinding::new(primary!("shift-s"), SaveAs, None),
        KeyBinding::new(primary!("o"), OpenFile, None),
        KeyBinding::new(primary!("shift-p"), TogglePalette, None),
        KeyBinding::new(primary!("p"), ToggleFileFinder, None),
        KeyBinding::new(primary!("shift-]"), NextTab, None),
        KeyBinding::new(primary!("shift-["), PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        // Cmd-K（Linux は Ctrl-K）は AI に使うので、ピン留めは同じ前置きの 2 打鍵にしない
        // （前置きが重なると、Cmd-K だけのときに次のキーを待って遅れる）
        KeyBinding::new(primary!("alt-p"), TogglePin, None),
        KeyBinding::new(primary!("alt-r"), RevealInFileManager, None),
        KeyBinding::new(toggle!("v"), ToggleVim, None),
        KeyBinding::new(toggle!("w"), ToggleWrap, None),
        KeyBinding::new(toggle!("l"), ToggleLineNumbers, None),
        KeyBinding::new(toggle!("i"), ToggleInvisibles, None),
        KeyBinding::new(toggle!("t"), ToggleTable, None),
        KeyBinding::new(primary!("1"), SelectTab1, None),
        KeyBinding::new(primary!("2"), SelectTab2, None),
        KeyBinding::new(primary!("3"), SelectTab3, None),
        KeyBinding::new(primary!("4"), SelectTab4, None),
        KeyBinding::new(primary!("5"), SelectTab5, None),
        KeyBinding::new(primary!("6"), SelectTab6, None),
        KeyBinding::new(primary!("7"), SelectTab7, None),
        KeyBinding::new(primary!("8"), SelectTab8, None),
        KeyBinding::new(primary!("9"), SelectLastTab, None),
    ]);
    // エディタ部品にも検索（文脈 `Input`）があるので、同じ文脈にも割り当てて、こちらを優先させる
    for context in [None, Some("Input")] {
        cx.bind_keys([
            KeyBinding::new(primary!("f"), ShowFind, context),
            KeyBinding::new(REPLACE, ShowReplace, context),
            KeyBinding::new(primary!("g"), FindNext, context),
            KeyBinding::new(primary!("shift-g"), FindPrevious, context),
            KeyBinding::new(primary!("e"), UseSelectionForFind, context),
            KeyBinding::new(primary!("k"), ShowAi, context),
            KeyBinding::new(primary!("d"), SelectNextOccurrence, context),
            // 表表示の絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
            KeyBinding::new(primary!("shift-f"), ShowFilter, context),
        ]);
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
    // 表表示（CSV / TSV）では、セルを書いているとき以外は文字入力の部品にフォーカスがないので、
    // 部品のショートカットが効かない。メニューバーのない環境でも使えるよう、ここで割り当てる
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
    // macOS の文字入力で使える Emacs 風のキー（部品が持つ Ctrl-A / Ctrl-E のほか）。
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
    // 読めないファイルは知らせて飛ばす
    let opens: Vec<Open> = std::env::args()
        .skip(1)
        .filter_map(|path| match file::load(Path::new(&path)) {
            Ok((path, loaded)) => Some(Open::File(path, loaded)),
            Err(error) => {
                eprintln!("{path} を開けません: {error}");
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
        // メニューは Workspace が作る（最近使ったファイルを載せるため）
        // ウインドウをすべて閉じたら終わる（macOS でも残らない）
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // 初めて起動したときは、設定ファイルのひな形を書いておく（書けなくても動く）
        let created = config_file::ensure();
        let mut loaded = config_file::load();
        if let Err(message) = created {
            loaded.problems.push(message);
        }
        loaded.problems.extend(theme::load(cx));
        let saved = session::load();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(640.)), cx)),
            // Linux のデスクトップが zz.desktop とアイコンを結びつけるための名前
            app_id: Some("zz".to_string()),
            ..TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                let mut workspace =
                    Workspace::new(loaded.config, saved, &loaded.problems, window, cx);
                for open in opens {
                    workspace.open(open, window, cx);
                }
                workspace
            })
        });
        let (window, workspace) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                eprintln!("ウインドウを開けません: {error}");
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
