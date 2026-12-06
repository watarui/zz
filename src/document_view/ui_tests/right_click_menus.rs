//! 本文と表のセルの右クリックメニューの中身（Linux で描くメニューを読む）。

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{act, cell, table};
use crate::actions::{FilterByCell, NoHeaderRow, ToggleReadOnly};
use crate::host::memory::MemoryHost;

/// ファイルを開いた画面を、根の画面（`Root`）の中に置いて見えないウインドウに出す。Linux の右クリックメニュー
/// （OS のメニューの代わりに描くもの）は `Root` が出す
fn open_in_root<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let path = format!("/nonexistent/zz/{name}");
    let host = Arc::new(MemoryHost::default().with_file(&path, text));
    let mut config = AppConfig::default();
    configure(&mut config);
    let (path, loaded) = crate::host::Host::load_file(host.as_ref(), std::path::Path::new(&path))
        .expect("the file is in the memory host");
    let host: Arc<dyn crate::host::Host> = host;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::bind(cx);
        crate::theme::load(cx);
    });
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        crate::theme::apply(&config, window, cx);
        let view = cx.new(|cx| DocumentView::file(config, host, path, loaded, window, cx));
        *slot.borrow_mut() = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = built
        .borrow_mut()
        .take()
        .expect("the window built the view");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.activate(window, cx));
        window.render_frame(cx);
    });
    (view, cx)
}

/// `target` を右クリックして開いたメニューの並びを読み、閉じる。項目は名前（選べなければ後ろに ` (disabled)`）、
/// 区切りは `—`
fn right_click_menu(cx: &mut VisualTestContext, target: gpui_kit::ElementId) -> Vec<String> {
    cx.update(|window, cx| window.right_click(target, cx));
    cx.run_until_parked();
    let shown = cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        let shown = window
            .within("popup-menu")
            .elements()
            .iter()
            .map(|element| match element.label() {
                Some(label) if element.disabled() == Some(true) => format!("{label} (disabled)"),
                Some(label) => label.to_string(),
                None => "—".to_string(),
            })
            .collect();
        window.within("popup-menu").press("escape", cx);
        shown
    });
    cx.run_until_parked();
    shown
}

/// 本文のメニューの今の並び（コマンドの表へ移す前に留める）
#[gpui_kit::test]
fn the_text_menu_keeps_its_items(cx: &mut TestAppContext) {
    let (_view, cx) = open_in_root(cx, "a.txt", "abc\n", |_| {});
    assert_eq!(
        right_click_menu(cx, "input-state".into()),
        [
            "Undo",
            "Redo",
            "—",
            "Cut",
            "Copy",
            "Paste",
            "Select All",
            "—",
            "Find",
            "Replace",
            "Ask AI",
            "—",
            "Command Palette…",
        ]
    );
    act(cx, ToggleReadOnly);
    assert_eq!(
        right_click_menu(cx, "input-state".into()),
        [
            "Undo (disabled)",
            "Redo (disabled)",
            "—",
            "Cut (disabled)",
            "Copy",
            "Paste (disabled)",
            "Select All",
            "—",
            "Find",
            "Replace (disabled)",
            "Ask AI (disabled)",
            "—",
            "Command Palette…",
        ]
    );
}

/// 表のセルのメニューの今の並び（コマンドの表へ移す前に留める）
#[gpui_kit::test]
fn the_table_menu_keeps_its_items(cx: &mut TestAppContext) {
    let (_view, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\nc,e\n", table);
    let editable = [
        "Cut",
        "Copy",
        "Copy as Markdown",
        "Paste",
        "—",
        "Insert Row Above",
        "Insert Row Below",
        "Delete Rows",
        "—",
        "Insert Column Left",
        "Insert Column Right",
        "Delete Columns",
        "—",
        "Sort by This Column",
        "Sort…",
        "—",
        "Filter by This Cell's Value",
        "Filter…",
        "Clear Filter (disabled)",
        "—",
        "Use This Row as Header",
        "No Header Row",
        "—",
        "Show as Colored Text",
    ];
    assert_eq!(right_click_menu(cx, cell(1, 1)), editable);
    // 見出しの行の上では、見出しにする項目を選べない
    let on_header = right_click_menu(cx, cell(0, 1));
    assert_eq!(on_header[20], "Use This Row as Header (disabled)");
    // 絞り込んでいれば、やめる項目を選べる
    let _ = right_click_menu(cx, cell(1, 0));
    act(cx, FilterByCell);
    let filtered = right_click_menu(cx, cell(1, 0));
    assert_eq!(filtered[18], "Clear Filter");
    // 見出しの行がなければ、見出しをなくす項目を選べない
    act(cx, NoHeaderRow);
    let headerless = right_click_menu(cx, cell(1, 0));
    assert_eq!(headerless[21], "No Header Row (disabled)");
    act(cx, ToggleReadOnly);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        [
            "Cut (disabled)",
            "Copy",
            "Copy as Markdown",
            "Paste (disabled)",
            "—",
            "Insert Row Above (disabled)",
            "Insert Row Below (disabled)",
            "Delete Rows (disabled)",
            "—",
            "Insert Column Left (disabled)",
            "Insert Column Right (disabled)",
            "Delete Columns (disabled)",
            "—",
            "Sort by This Column",
            "Sort… (disabled)",
            "—",
            "Filter by This Cell's Value",
            "Filter…",
            "Clear Filter",
            "—",
            "Use This Row as Header",
            "No Header Row (disabled)",
            "—",
            "Show as Colored Text",
        ]
    );
}
