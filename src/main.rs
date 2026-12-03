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

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(primary!("t"), NewTab, None),
        KeyBinding::new(primary!("w"), CloseTab, None),
        KeyBinding::new(primary!("s"), Save, None),
        KeyBinding::new(primary!("shift-]"), NextTab, None),
        KeyBinding::new(primary!("shift-["), PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new(primary!("shift-p"), TogglePin, None),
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
