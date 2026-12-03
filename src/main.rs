//! zz の画面（Imperative Shell）。
//!
//! - [`workspace`] — ウインドウ（タイトルバーのタブ）
//! - [`document_view`] — タブ 1 つ分の画面（エディタ・Vim・ステータスバー）
//! - [`file`] — ファイルの読み書き
//!
//! `cargo run -- <ファイル>...` でファイルをタブで開く。引数がなければ空のスクラッチパッド。

mod csv_highlight;
mod document_view;
mod file;
mod rope_text;
mod workspace;

use std::path::Path;

use gpui_kit::assets::Assets;
use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, KeyBinding, WindowBounds, WindowOptions, px, size};
use zz_core::config::AppConfig;

use document_view::{
    FIND_BAR_CONTEXT, FindNext, FindPrevious, HideFind, ShowFind, ShowReplace, UseSelectionForFind,
};

use workspace::{
    CloseTab, NewTab, NextTab, Open, PreviousTab, Save, SelectLastTab, SelectTab1, SelectTab2,
    SelectTab3, SelectTab4, SelectTab5, SelectTab6, SelectTab7, SelectTab8, TogglePin, Workspace,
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

/// 置換バーを開くキー（macOS は Cmd-Option-F、Linux は Ctrl-H）
const REPLACE: &str = if cfg!(target_os = "macos") {
    "cmd-alt-f"
} else {
    "ctrl-h"
};

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(primary!("t"), NewTab, None),
        KeyBinding::new(primary!("w"), CloseTab, None),
        KeyBinding::new(primary!("s"), Save, None),
        KeyBinding::new(primary!("shift-]"), NextTab, None),
        KeyBinding::new(primary!("shift-["), PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new(primary!("k p"), TogglePin, None),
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
        ]);
    }
    cx.bind_keys([KeyBinding::new("escape", HideFind, Some(FIND_BAR_CONTEXT))]);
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

    gpui_kit::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            bind_keys(cx);
            let config = AppConfig::default();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(640.)), cx)),
                ..TitleBar::window_options()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| {
                    let mut opens = opens.into_iter();
                    let first = opens.next().unwrap_or(Open::Scratch);
                    let mut workspace = Workspace::new(config, first, window, cx);
                    for open in opens {
                        workspace.open(open, window, cx);
                    }
                    workspace
                })
            });
            if let Err(error) = opened {
                eprintln!("ウインドウを開けません: {error}");
                cx.quit();
                return;
            }
            cx.activate(true);
        });
}
