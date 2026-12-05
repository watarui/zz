//! zz の画面（Imperative Shell）。
//!
//! - [`workspace`] — ウインドウ（タイトルバーのタブ）
//! - [`document_view`] — タブ 1 つ分の画面（エディタ・Vim・ステータスバー）
//! - [`mod@file`] — ファイルの読み書き
//! - [`session`] — タブの並びとスクラッチパッドの保存・復元
//! - [`config_file`] — 設定ファイルを読む
//! - [`keymap`] — キーの割り当て
//! - [`host`] — ウインドウが外界（ファイル・設定・データフォルダ）に頼むことの入口（テストでは差し替える）
//!
//! `cargo run -- <ファイル>...` で、前回のタブを戻したうえでファイルをタブで開く。

mod ai_process;
mod assets;
mod config_file;
mod diff_rows;
mod diff_toolbar;
mod diff_view;
mod document_view;
mod file;
mod git;
mod highlight;
mod host;
mod i18n;
mod keymap;
mod languages;
#[cfg(test)]
mod list_keys_tests;
mod logger;
mod login_path;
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
#[cfg(test)]
mod test_support;
mod theme;
mod workspace;

use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{App, AppContext as _, WindowBounds, WindowDecorations, WindowOptions, px, size};

use workspace::{Open, Quit, Workspace};

fn main() {
    telemetry::started();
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
        keymap::bind(cx);
        // 終了するときは Workspace が on_app_quit でセッションを書き出す
        cx.on_action(|_: &Quit, cx| cx.quit());
        // 終わるときに、処理時間の集計をログに残す
        cx.on_app_quit(|_| {
            telemetry::log_report();
            telemetry::write_report_json();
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
        let host: Arc<dyn host::Host> = Arc::new(host::Disk::new());
        // 初めて起動したときは、設定ファイルのひな形を書いておく（書けなくても動く）
        let created = host.ensure_config();
        // 構文の誤りなどで読めなければ、デフォルト値で始めて知らせる
        let (config, mut problems) = host.load_config().or_defaults();
        logger::set_level(config.log.level);
        i18n::set_language(config.ui.language);
        if let Err(message) = created {
            problems.push(message);
        }
        problems.extend(theme::install_bundled());
        problems.extend(theme::load(cx));
        // セッションを読む前に（保存した言語の名前を、利用者の定義からも引けるように）
        problems.extend(languages::load());
        // 読めなかったセッションは、別の名前で残したことを知らせて空で始める
        let saved = session::load().unwrap_or_else(|broken| {
            problems.push(broken.to_string());
            None
        });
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
                let mut workspace = Workspace::new(config, saved, &problems, host, window, cx);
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
