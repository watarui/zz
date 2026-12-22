//! 表の右クリックメニュー（Linux で描くメニューを読む）。
//!
//! 並びと名前はコマンドの表から作る（[`table_pane::table_menu`] の単体テストで確かめる）。ここでは、テキストのタブで
//! 表を出したとき、描いたメニューがその並びどおりで、選べない項目が表の今の様子に合っていることと、表のセルのない
//! 所でも、そこに当たる項目のメニューが出ること、メニューから開いたバーにキーが届くことを見る。本文のメニューは
//! `menu.rs`。

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::{ClickOptions, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use zz_core::app::document::{Document, KnownDisk};
use zz_core::sheet::CellPos;
use zz_core::text::RopeText;

use super::super::testing::{summary, vim_config};
use super::super::{Opened, TextTab};
use crate::actions::{FilterByCellValue, FreezeColumns, NoHeaderRow, ToggleReadOnly, ToggleTable};
use crate::host::memory::MemoryHost;
use crate::menu_parts::{Entry, Look};
use crate::table_pane::{
    self, MenuContext, MenuScope, TableOwner as _, TablePane, cell_id, column_label_id,
    row_number_id,
};
use crate::test_support::{act, keys, set_clipboard};

/// 中身 `text` のファイル `/w/<name>` を表で開いたテキストのタブを、根の画面（`Root`）の中に置いて見えないウインドウに
/// 出す。Linux の右クリックメニュー（OS のメニューの代わりに描くもの）は `Root` が出す
fn open_in_root<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let path = format!("/w/{name}");
    let host = Arc::new(MemoryHost::default().with_file(&path, text));
    let (path, loaded) = host.decoded(&path).expect("the file is in the memory host");
    let language = crate::languages::detect(&path, &loaded.text);
    let opened = Opened {
        text: RopeText::new(&loaded.text),
        document: Document::from_file(path, &loaded, language, KnownDisk::Unknown),
        cursor: 0,
        top_line: 0,
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let host: Arc<dyn crate::host::Host> = host;
        let tab = cx.new(|cx| TextTab::new(vim_config(), host, opened, window, cx));
        *slot.borrow_mut() = Some(tab.clone());
        gpui_kit::base::Root::new(tab, window, cx)
    });
    let tab = built.borrow_mut().take().expect("the window built the tab");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| tab.on_selected(window, cx));
        window.render_frame(cx);
    });
    assert!(
        tab.read_with(cx, |tab, _| tab.shows_table()),
        "{}",
        summary(&tab, cx)
    );
    (tab, cx)
}

/// 表の今の様子を、表（[`TablePane`]）の読み口で読む。表を出していなければ `None`
fn read_table<R>(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&TablePane, &App) -> R,
) -> Option<R> {
    tab.read_with(cx, |tab, cx| {
        tab.table().map(|pane| read(pane.read(cx), cx))
    })
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

/// 表のカーソル（行・列）
fn cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (usize, usize) {
    read_table(tab, cx, |pane, _| pane.cursor_cell()).expect("the table is shown")
}

/// 表で選んでいる四角（上の行・左の列・下の行・右の列）
fn selection(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize, usize)> {
    read_table(tab, cx, |pane, _| pane.selected_rect()).flatten()
}

/// 書いているセルの入力欄の中身（書いていなければ `None`）
fn draft(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    read_table(tab, cx, TablePane::draft).flatten()
}

fn cell(row: usize, column: usize) -> gpui_kit::ElementId {
    cell_id(CellPos::new(row, column))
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
    read_menu(cx)
}

/// ウインドウの `position`（表の中）を右クリックする
fn right_click_at(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.update(|window, cx| {
        let origin = window.find(table_pane::TABLE_ID).bounds().origin;
        let options = ClickOptions::new()
            .with_button(MouseButton::Right)
            .with_offset(position - origin);
        window.click_with_options(table_pane::TABLE_ID, options, cx);
    });
    cx.run_until_parked();
}

/// 開いているメニューの並びを読み、閉じる（書き方は [`line`]）
fn read_menu(cx: &mut VisualTestContext) -> Vec<String> {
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
            Entry::Item { label, look, .. } => line(label, look == Look::Disabled),
            Entry::Submenu { label, .. } => line(label, false),
            Entry::Separator => "—".to_string(),
        })
        .collect()
}

/// 表のセルのメニューは表のセルの並びどおりに出て、選べない項目は右クリックしたときの表の様子
/// （読み取り専用か・絞り込んでいるか・見出しの行の上か・見出しの行があるか・列を固定しているか）に合う
#[gpui_kit::test]
fn the_table_menu_follows_the_clicked_table(cx: &mut TestAppContext) {
    let (_tab, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\nc,e\n");
    let expected = |read_only, filtering, on_header_row, has_header_row, has_frozen_columns| {
        lines(table_pane::table_menu(
            MenuContext {
                read_only,
                filtering,
                on_header_row,
                has_header_row,
                has_frozen_columns,
            },
            MenuScope::Cell,
        ))
    };
    assert_eq!(
        right_click_menu(cx, cell(1, 1)),
        expected(false, false, false, true, false)
    );
    // 見出しの行の上
    assert_eq!(
        right_click_menu(cx, cell(0, 1)),
        expected(false, false, true, true, false)
    );
    // 絞り込んでいる
    let _ = right_click_menu(cx, cell(1, 0));
    act(cx, FilterByCellValue);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(false, true, false, true, false)
    );
    // 見出しの行がない
    act(cx, NoHeaderRow);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(false, true, false, false, false)
    );
    // 列を固定している
    act(cx, FreezeColumns);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(false, true, false, false, true)
    );
    act(cx, ToggleReadOnly);
    assert_eq!(
        right_click_menu(cx, cell(1, 0)),
        expected(true, true, false, false, true)
    );
}

/// `target` を右クリックして開いたメニューで、`label` の項目をマウスで押す
fn choose(cx: &mut VisualTestContext, target: gpui_kit::ElementId, label: &str) {
    cx.update(|window, cx| window.right_click(target, cx));
    cx.run_until_parked();
    press_item(cx, label);
}

/// 開いているメニューで、`label` の項目をマウスで押す
fn press_item(cx: &mut VisualTestContext, label: &str) {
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

/// 読み取り専用でも絞り込んでもおらず、列を固定していない、見出しの行がある表の、`scope` のメニューの並び
fn table_lines(scope: MenuScope, on_header_row: bool) -> Vec<String> {
    lines(table_pane::table_menu(
        MenuContext {
            read_only: false,
            filtering: false,
            on_header_row,
            has_header_row: true,
            has_frozen_columns: false,
        },
        scope,
    ))
}

/// `id` の要素の右 40 ピクセル（行の、最後の列より右）
fn right_of(cx: &mut VisualTestContext, id: gpui_kit::ElementId) -> Point<Pixels> {
    cx.update(|window, _| {
        let bounds = window.find(id).bounds();
        point(bounds.right() + px(40.), bounds.center().y)
    })
}

/// 表のセルのない所の右クリックメニュー: 行の、最後の列より右（固定した見出しの行でも）は、行に当てる項目と
/// セルによらない項目。行もない所（最後の行より下・左上の角・列の名前の段の、最後の列より右）は、セルによらない
/// 項目だけ。行の右ではその行を選び、行のない所では選択を変えない
#[gpui_kit::test]
fn menus_without_a_cell_show_what_applies_there(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\ne,f\n");
    let beside_row = right_of(cx, cell(1, 1));
    right_click_at(cx, beside_row);
    assert_eq!(read_menu(cx), table_lines(MenuScope::Row, false));
    assert_eq!(selection(&tab, cx), Some((1, 0, 1, 1)), "その行を選ぶ");
    let beside_header = right_of(cx, cell(0, 1));
    right_click_at(cx, beside_header);
    assert_eq!(read_menu(cx), table_lines(MenuScope::Row, true));
    assert_eq!(selection(&tab, cx), Some((0, 0, 0, 1)));
    let (below, corner) = cx.update(|window, _| {
        let last = window.find(cell(2, 1)).bounds();
        let number = window.find(row_number_id(1)).bounds();
        let band = window.find(column_label_id(0)).bounds();
        (
            point(last.center().x, last.bottom() + px(40.)),
            point(number.center().x, band.center().y),
        )
    });
    let band_end = right_of(cx, column_label_id(1));
    for (place, position) in [("下", below), ("角", corner), ("番号の段の右", band_end)] {
        right_click_at(cx, position);
        assert_eq!(
            read_menu(cx),
            table_lines(MenuScope::Outside, true),
            "{place}"
        );
        assert_eq!(selection(&tab, cx), Some((0, 0, 0, 1)), "{place}");
        assert_eq!(cursor(&tab, cx), (0, 0), "{place}");
    }
}

/// 行の、最後の列より右のメニューは、その行に当てる（絞り込んで隠した行があっても）
#[gpui_kit::test]
fn the_menu_beside_a_row_acts_on_that_row(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\ne,f\nc,g\n");
    let _ = right_click_menu(cx, cell(1, 0));
    act(cx, FilterByCellValue);
    let beside = right_of(cx, cell(3, 1));
    right_click_at(cx, beside);
    press_item(cx, "Delete Rows");
    assert_eq!(text(&tab, cx), "a,b\nc,d\ne,f\n");
}

/// 書いているセルの右クリックでは、表のメニュー（セルのない所のものも）を出さず、入力欄のメニューを出す
#[gpui_kit::test]
fn right_clicking_the_cell_being_written_shows_the_input_menu(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\ne,f\n");
    keys(cx, "jli");
    assert_eq!(draft(&tab, cx).as_deref(), Some("d"));
    let shown = right_click_menu(cx, cell(1, 1));
    assert!(shown.contains(&"Select All".to_string()), "{shown:?}");
    let row_menu = table_lines(MenuScope::Row, false);
    assert!(
        !shown
            .iter()
            .any(|line| line != "—" && row_menu.contains(line)),
        "{shown:?}"
    );
}

/// 表のセルのメニューから絞り込み・並べ替えのバーを開くと、その入力欄にフォーカスが移って打てる
/// （クリップボードに文字があっても。項目を押したあとでクリップボードを読み直すが、フォーカスは動かさない）
#[gpui_kit::test]
fn bars_opened_from_the_table_menu_take_the_keys(cx: &mut TestAppContext) {
    let csv = "name,city\nann,tokyo\nbob,osaka\n";
    let (tab, cx) = open_in_root(cx, "p.csv", csv);
    set_clipboard(cx, "copied");
    choose(cx, cell(2, 1), "Filter…");
    keys(cx, "osaka");
    assert_eq!(
        read_table(&tab, cx, |pane, _| pane.filter_query()).as_deref(),
        Some("osaka")
    );
    keys(cx, "<esc>");
    choose(cx, cell(2, 1), "Sort…");
    keys(cx, "-name");
    assert_eq!(
        read_table(&tab, cx, TablePane::sort_query).as_deref(),
        Some("-name")
    );
    assert_eq!(text(&tab, cx), csv, "打った文字は表に届かない");
}

/// メニューからテキストに戻したあとも、キーは本文に届き、もう一度表にすると表に届く（メニューは、開く前に
/// フォーカスのあった所へフォーカスを戻す）
#[gpui_kit::test]
fn keys_reach_the_text_after_the_menu_shows_the_text_view(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\n");
    // 行のない所のメニューは項目が少なく、下の項目までウインドウに収まる
    let below = cx.update(|window, _| {
        let last = window.find(cell(1, 0)).bounds();
        point(last.center().x, last.bottom() + px(40.))
    });
    right_click_at(cx, below);
    press_item(cx, "Show as Text View");
    assert!(!tab.read_with(cx, |tab, _| tab.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&tab, cx), ",b\nc,d\n", "{}", summary(&tab, cx));
    act(cx, ToggleTable);
    keys(cx, "j");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(text(&tab, cx), ",b\nc,d\n");
}
