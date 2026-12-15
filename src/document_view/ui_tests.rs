//! 画面を出さずにウインドウを動かして確かめるテスト。
//!
//! 本物のエディタコンポーネントを見えないウインドウに描き、キーやクリックを送って、テキストや状態を確かめる
//! （状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる）。
//!
//! このファイルには、どのテストも使う補助関数（開く・キーを打つ・知らせを読むなど）だけを置く。
//! テストは機能ごとに `ui_tests/` の下のファイルに分け、補助関数は `super::` で使う。

mod against_core;
mod change_marks;
#[cfg(target_os = "linux")]
mod control_aliases;
mod external_change;
mod read_only_entries;
mod ruler;
mod scroll_margin;

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::ModeKind;

use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, press, summary};

use super::DocumentView;

// MARK: どのテストも使う補助関数

/// ファイルを開いた画面を、見えないウインドウに出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let path = format!("/nonexistent/zz/{name}");
    let host = Arc::new(MemoryHost::default().with_file(&path, text));
    open_in(cx, &host, &path, configure)
}

/// `build` で作った画面を見えないウインドウに出し、前面にして、選んだタブにする
fn show(
    cx: &mut TestAppContext,
    config: AppConfig,
    build: impl FnOnce(
        AppConfig,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<DocumentView>,
    ) -> DocumentView,
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::shortcuts::apply_shortcuts(&config.keys.shortcuts, cx);
        crate::theme::load(cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        crate::theme::apply(&config, window, cx);
        build(config, window, cx)
    });
    // 前面のウインドウにする（前面でないウインドウには、フォーカスが移った知らせが届かない）
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.on_selected(window, cx));
        window.render_frame(cx);
    });
    (view, cx)
}

/// 外界（記憶だけのファイル）の `path` のファイルを開いた画面を、見えないウインドウに出す
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let mut config = AppConfig::default();
    configure(&mut config);
    // 本物の開き方（`Workspace::read_file`）と同じく、ディスクの印は読む前に取る
    let disk = host.stamp(path);
    let (path, loaded) = host.decoded(path).expect("the file is in the memory host");
    let host: Arc<dyn crate::host::Host> = host.clone();
    show(cx, config, |config, window, cx| {
        DocumentView::file(
            config,
            host,
            path,
            loaded,
            zz_core::app::document::KnownDisk::from(disk),
            window,
            cx,
        )
    })
}

/// 外界（記憶だけのファイル）に `path` のファイル 1 つだけを置いて開いた画面を、見えないウインドウに出す。外界も
/// 返す（保存したバイト・ほかのアプリの書き換え・消したファイルを、テストが外界で見たり作ったりするため）
fn open_with_host<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (view, cx) = open_in(cx, &host, path, configure);
    (host, view, cx)
}

/// 無題のタブを見えないウインドウに出す
fn open_untitled<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = host.clone();
    let text = text.to_string();
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::untitled(config, host, text, window, cx)
    })
}

/// Vim を使わない設定
fn without_vim(config: &mut AppConfig) {
    config.keymap = KeyStyle::Plain;
}

/// ステータスバーの知らせ（文と、エラーの色か）
fn message(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, bool) {
    view.read_with(cx, |view, _| {
        (
            view.notices.text().unwrap_or_default().to_string(),
            view.notices.shows_error(),
        )
    })
}

/// 本文のカーソル（バイトオフセット）
fn text_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.editor.read(cx).cursor())
}

/// 表で開く設定（既定）
fn table(config: &mut AppConfig) {
    config.csv.table = true;
}

/// 表で開き、Vim は使わない設定
fn plain_table(config: &mut AppConfig) {
    config.csv.table = true;
    config.keymap = KeyStyle::Plain;
}

fn text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::text).to_string()
}

fn mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, DocumentView::shown_mode)
}

// MARK: 検索バーを使うテストの補助関数

/// バーを開いているか
fn find_bar_state(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> zz_core::app::find::BarState {
    view.read_with(cx, |view, _| view.find.machine().state())
}
