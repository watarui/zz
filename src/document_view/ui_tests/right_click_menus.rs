//! 本文と表のセルの右クリックメニューの中身（Linux で描くメニューを読む）。
//!
//! 並びと名前はコマンドの表から作る（[`context_menu::entries`]・[`grid::cell_menu`] の単体テストで確かめる）。
//! ここでは、描いたメニューがその並びどおりで、選べない項目がタブと表の今の様子に合っていることを見る。

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::context_menu::{self, Entry};
use super::super::grid::{self, Clicked};
use super::{act, cell, keys, mode, painted, selected, table, text};
use crate::actions::{FilterByCell, NoHeaderRow, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::test_support::set_clipboard;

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

/// 項目は名前（選べなければ後ろに ` (disabled)`）、区切りは `—`
fn line(label: &str, disabled: bool) -> String {
    if disabled {
        format!("{label} (disabled)")
    } else {
        label.to_string()
    }
}

/// `target` を右クリックして開いたメニューの並びを読み、閉じる（書き方は [`line`]）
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
                Some(label) => line(label, element.disabled() == Some(true)),
                None => "—".to_string(),
            })
            .collect();
        window.within("popup-menu").press("escape", cx);
        shown
    });
    cx.run_until_parked();
    shown
}

/// 並びを、描いたメニューと同じ書き方にする（入れ子のメニューは名前だけが見える）
fn lines(entries: Vec<Entry>) -> Vec<String> {
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Item {
                label, disabled, ..
            } => line(label, disabled),
            Entry::Submenu { label, .. } => line(label, false),
            Entry::Separator => "—".to_string(),
        })
        .collect()
}

/// 本文のメニューは本文の並びどおりに出て、読み取り専用のタブではテキストを変える項目を選べない
#[gpui_kit::test]
fn the_text_menu_follows_the_command_table(cx: &mut TestAppContext) {
    let (_view, cx) = open_in_root(cx, "a.txt", "abc\n", |_| {});
    assert_eq!(
        right_click_menu(cx, "input-state".into()),
        lines(context_menu::entries(false))
    );
    act(cx, ToggleReadOnly);
    assert_eq!(
        right_click_menu(cx, "input-state".into()),
        lines(context_menu::entries(true))
    );
}

/// 表のセルのメニューは表のセルの並びどおりに出て、選べない項目は右クリックしたときの表の様子
/// （読み取り専用か・絞り込んでいるか・見出しの行の上か・見出しの行があるか）に合う
#[gpui_kit::test]
fn the_table_menu_follows_the_clicked_table(cx: &mut TestAppContext) {
    let (_view, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\nc,e\n", table);
    let expected = |read_only, filtering, on_header_row, has_header_row| {
        lines(grid::cell_menu(Clicked {
            read_only,
            filtering,
            on_header_row,
            has_header_row,
        }))
    };
    assert_eq!(
        right_click_menu(cx, cell(1, 1)),
        expected(false, false, false, true)
    );
    // 見出しの行の上
    assert_eq!(
        right_click_menu(cx, cell(0, 1)),
        expected(false, false, true, true)
    );
    // 絞り込んでいる
    let _ = right_click_menu(cx, cell(1, 0));
    act(cx, FilterByCell);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(false, true, false, true)
    );
    // 見出しの行がない
    act(cx, NoHeaderRow);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(false, true, false, false)
    );
    act(cx, ToggleReadOnly);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(true, true, false, false)
    );
}

/// `target` を右クリックして開いたメニューで、`label` の項目をマウスで押す
fn choose(cx: &mut VisualTestContext, target: gpui_kit::ElementId, label: &str) {
    cx.update(|window, cx| window.right_click(target, cx));
    cx.run_until_parked();
    let item = cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        window
            .within("popup-menu")
            .find_by_label(label)
            .bounds()
            .center()
    });
    cx.simulate_click(item, Modifiers::none());
    cx.run_until_parked();
}

/// 表のセルのメニューから絞り込み・並べ替えのバーを開くと、その入力欄にフォーカスが移って打てる
/// （クリップボードに文字があっても。項目を押したあとでクリップボードを読み直すが、フォーカスは動かさない）
#[gpui_kit::test]
fn bars_opened_from_the_table_menu_take_the_keys(cx: &mut TestAppContext) {
    let csv = "name,city\nann,tokyo\nbob,osaka\n";
    let (view, cx) = open_in_root(cx, "p.csv", csv, table);
    set_clipboard(cx, "copied");
    choose(cx, cell(2, 1), "Filter…");
    keys(cx, "osaka");
    assert_eq!(
        view.read_with(cx, DocumentView::grid_filter).as_deref(),
        Some("osaka")
    );
    keys(cx, "<esc>");
    choose(cx, cell(2, 1), "Sort…");
    keys(cx, "-name");
    assert_eq!(
        view.read_with(cx, DocumentView::grid_sort_query).as_deref(),
        Some("-name")
    );
    assert_eq!(text(&view, cx), csv, "打った文字は表に届かない");
}

/// Normal モードで本文のメニューの「すべてを選択」を押すと、全文を選んで Visual モードに入り、選択を塗る。
/// メニューを閉じたあとも、選んだ範囲（`v`・Shift + 矢印・ドラッグ）を塗る（エディタコンポーネントはメニューを開くと、
/// 選択を塗るフォーカスの置き場所をメニューに付け替える。閉じたら置き場所に戻す）
#[gpui_kit::test]
fn selections_are_painted_after_the_text_menu(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.txt", "abc def\nghi\n", |_| {});
    choose(cx, "input-state".into(), "Select All");
    assert_eq!(selected(&view, cx), 0..12);
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(0..12));
    keys(cx, "<esc>");
    let _ = right_click_menu(cx, "input-state".into());
    keys(cx, "ggvl");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(0..2));
    keys(cx, "<esc>");
    let _ = right_click_menu(cx, "input-state".into());
    keys(cx, "gg<s-right><s-right>");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(0..3));
    keys(cx, "<esc>");
    let _ = right_click_menu(cx, "input-state".into());
    super::normal_mode_selection::drag_across_the_first_line(&view, cx);
    let chosen = selected(&view, cx);
    assert!(!chosen.is_empty(), "{chosen:?}");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(painted(&view, cx), Some(chosen));
}
