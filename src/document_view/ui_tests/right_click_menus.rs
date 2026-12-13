//! 本文と表の右クリックメニューの中身（Linux で描くメニューを読む）。
//!
//! 並びと名前はコマンドの表から作る（[`body_menu::entries`]・[`table::table_menu`] の単体テストで確かめる）。
//! ここでは、描いたメニューがその並びどおりで、選べない項目がタブと表の今の様子に合っていることと、
//! 表のセルのない所でも、そこに当たる項目のメニューが出ることを見る。

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::{ClickOptions, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use zz_core::app::change_marks::{COMPUTE_DELAY, RowHalf};
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::super::body_menu;
use super::super::change_marks;
use super::super::table::{self, MenuContext, MenuScope, column_label_id, row_number_id};
use super::super::{DocumentView, DocumentViewEvent};
use super::{
    act, cell, cursor, draft, keys, mode, painted, selected, selection, table, text, text_cursor,
    without_vim,
};
use crate::actions::{FilterByCellValue, FreezeColumns, NoHeaderRow, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::menu_parts::{Entry, Look};
use crate::registry::Compare;
use crate::test_support::{render, set_clipboard};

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
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        crate::theme::apply(&config, window, cx);
        let view = cx.new(|cx| {
            DocumentView::file(
                config,
                host,
                path,
                loaded,
                zz_core::app::document::KnownDisk::Unknown,
                window,
                cx,
            )
        });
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
        view.update(cx, |view, cx| view.on_selected(window, cx));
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
    read_menu(cx)
}

/// ウインドウの `position`（表の中）を右クリックする
fn right_click_at(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.update(|window, cx| {
        let origin = window.find(table::TABLE_ID).bounds().origin;
        let options = ClickOptions::new()
            .with_button(MouseButton::Right)
            .with_offset(position - origin);
        window.click_with_options(table::TABLE_ID, options, cx);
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

/// 本文のメニューは本文の並びどおりに出て、読み取り専用のタブではテキストを変える項目を選べない
#[gpui_kit::test]
fn the_text_menu_follows_the_command_table(cx: &mut TestAppContext) {
    let (_view, cx) = open_in_root(cx, "a.txt", "abc\n", |_| {});
    assert_eq!(
        right_click_menu(cx, "input-state".into()),
        lines(body_menu::entries(false))
    );
    act(cx, ToggleReadOnly);
    assert_eq!(
        right_click_menu(cx, "input-state".into()),
        lines(body_menu::entries(true))
    );
}

/// 表のセルのメニューは表のセルの並びどおりに出て、選べない項目は右クリックしたときの表の様子
/// （読み取り専用か・絞り込んでいるか・見出しの行の上か・見出しの行があるか・列を固定しているか）に合う
#[gpui_kit::test]
fn the_table_menu_follows_the_clicked_table(cx: &mut TestAppContext) {
    let (_view, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\nc,e\n", table);
    let expected = |read_only, filtering, on_header_row, has_header_row, has_frozen_columns| {
        lines(table::table_menu(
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
    lines(table::table_menu(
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
    let (view, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\ne,f\n", table);
    let beside_row = right_of(cx, cell(1, 1));
    right_click_at(cx, beside_row);
    assert_eq!(read_menu(cx), table_lines(MenuScope::Row, false));
    assert_eq!(selection(&view, cx), Some((1, 0, 1, 1)), "その行を選ぶ");
    let beside_header = right_of(cx, cell(0, 1));
    right_click_at(cx, beside_header);
    assert_eq!(read_menu(cx), table_lines(MenuScope::Row, true));
    assert_eq!(selection(&view, cx), Some((0, 0, 0, 1)));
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
        assert_eq!(selection(&view, cx), Some((0, 0, 0, 1)), "{place}");
        assert_eq!(cursor(&view, cx), (0, 0), "{place}");
    }
}

/// 行の、最後の列より右のメニューは、その行に当てる（絞り込んで隠した行があっても）
#[gpui_kit::test]
fn the_menu_beside_a_row_acts_on_that_row(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\ne,f\nc,g\n", table);
    let _ = right_click_menu(cx, cell(1, 0));
    act(cx, FilterByCellValue);
    let beside = right_of(cx, cell(3, 1));
    right_click_at(cx, beside);
    press_item(cx, "Delete Rows");
    assert_eq!(text(&view, cx), "a,b\nc,d\ne,f\n");
}

/// 書いているセルの右クリックでは、表のメニュー（セルのない所のものも）を出さず、入力欄のメニューを出す
#[gpui_kit::test]
fn right_clicking_the_cell_being_written_shows_the_input_menu(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.csv", "a,b\nc,d\ne,f\n", table);
    keys(cx, "jli");
    assert_eq!(draft(&view, cx).as_deref(), Some("d"));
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
    let (view, cx) = open_in_root(cx, "p.csv", csv, table);
    set_clipboard(cx, "copied");
    choose(cx, cell(2, 1), "Filter…");
    keys(cx, "osaka");
    assert_eq!(
        view.read_with(cx, DocumentView::table_filter).as_deref(),
        Some("osaka")
    );
    keys(cx, "<esc>");
    choose(cx, cell(2, 1), "Sort…");
    keys(cx, "-name");
    assert_eq!(
        view.read_with(cx, DocumentView::table_sort_query)
            .as_deref(),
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

// MARK: 変更箇所の印の右クリックメニュー

/// 打つのが止まってから、変更箇所の印を計算し終えるまで待つ
fn wait_for_marks(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
}

/// 本文の `row` 行目（0 始まり）の、行番号の左の帯（変更箇所の印の列）の上半分を右クリックする
fn right_click_strip(view: &Entity<DocumentView>, cx: &mut VisualTestContext, row: usize) {
    render(cx);
    let at = view
        .read_with(cx, |view, cx| view.change_mark_point(row, cx))
        .expect("the strip is laid out");
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// 描いたメニューの数
fn menus_shown(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        window.find_all("popup-menu").len()
    })
}

/// 変更箇所の印の上の右クリックは、本文のメニューの代わりに、押した印の差分を開く・戻すのメニューを出す（本文の
/// メニューは出ない。カーソルは動かない）。読み取り専用のタブでは戻すを選べない。帯の上でも印のない行なら、今までどおり
/// 本文のメニュー
#[gpui_kit::test]
fn right_clicking_a_mark_shows_the_mark_menu_instead_of_the_text_menu(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.txt", "a\nb\nc\n", |_| {});
    keys(cx, "jrXgg");
    wait_for_marks(cx);
    right_click_strip(&view, cx, 1);
    assert_eq!(menus_shown(cx), 1);
    assert_eq!(
        read_menu(cx),
        lines(change_marks::menu_entries(1, RowHalf::Upper, false))
    );
    assert_eq!(text_cursor(&view, cx), 0);
    act(cx, ToggleReadOnly);
    right_click_strip(&view, cx, 1);
    assert_eq!(
        read_menu(cx),
        ["Open Diff Here", "Revert This Change (disabled)"]
    );
    act(cx, ToggleReadOnly);
    right_click_strip(&view, cx, 2);
    assert_eq!(read_menu(cx), lines(body_menu::entries(false)));
}

/// 印のメニューの「この変更を戻す」は、押した印（カーソルの行ではない）を比べる相手の行に戻し、カーソルは動かさない
/// （`u` 1 回で戻る）。「ここの差分を開く」は、押した印の差分のタブを頼む
#[gpui_kit::test]
fn the_mark_menu_acts_on_the_pressed_mark(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.txt", "a\nb\nc\nd\ne\n", |_| {});
    keys(cx, "jrX2jrY");
    wait_for_marks(cx);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &DocumentViewEvent, _| {
            if let DocumentViewEvent::CompareAt { with, line } = event {
                sink.borrow_mut().push((*with, *line));
            }
        })
        .detach();
    });
    right_click_strip(&view, cx, 1);
    press_item(cx, "Revert This Change");
    assert_eq!(text(&view, cx), "a\nb\nc\nY\ne\n");
    assert_eq!(text_cursor(&view, cx), 6, "Y の上のまま");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "a\nX\nc\nY\ne\n");
    wait_for_marks(cx);
    right_click_strip(&view, cx, 1);
    press_item(cx, "Open Diff Here");
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(text(&view, cx), "a\nX\nc\nY\ne\n");
}

/// 描いているメニューのうち、`label` の項目を持つものの数
fn menus_with(cx: &mut VisualTestContext, label: &str) -> usize {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        window.find_all_by_label(label).len()
    })
}

/// ほかのメニュー（ステータスバーの改行コードのメニュー・本文の右クリックメニュー）を開いたまま印を右クリックすると、
/// 開いていたメニューは閉じ、印のメニューが 1 つだけ出る（重ならない）
#[gpui_kit::test]
fn right_clicking_a_mark_closes_the_open_menu_first(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.txt", "a\nb\nc\n", |_| {});
    keys(cx, "jrXgg");
    wait_for_marks(cx);
    cx.update(|window, cx| window.click("line-ending", cx));
    cx.run_until_parked();
    assert_eq!((menus_shown(cx), menus_with(cx, "CRLF")), (1, 1));
    right_click_strip(&view, cx, 1);
    assert_eq!(
        (
            menus_shown(cx),
            menus_with(cx, "CRLF"),
            menus_with(cx, "Open Diff Here")
        ),
        (1, 0, 1),
        "ステータスバーのメニュー"
    );
    let _ = read_menu(cx);
    cx.update(|window, cx| window.right_click("input-state", cx));
    cx.run_until_parked();
    assert_eq!((menus_shown(cx), menus_with(cx, "Select All")), (1, 1));
    right_click_strip(&view, cx, 1);
    assert_eq!(
        (
            menus_shown(cx),
            menus_with(cx, "Select All"),
            menus_with(cx, "Open Diff Here")
        ),
        (1, 0, 1),
        "本文のメニュー"
    );
    right_click_strip(&view, cx, 1);
    assert_eq!(
        (menus_shown(cx), menus_with(cx, "Open Diff Here")),
        (1, 1),
        "印のメニュー"
    );
}

/// 印のメニューが下の行の帯の印に重なっているとき、そこを押すとメニューが受ける（帯の印は受けない）
#[gpui_kit::test]
fn a_menu_over_a_mark_takes_the_click(cx: &mut TestAppContext) {
    let (view, cx) = open_in_root(cx, "a.txt", "a\nb\nc\nd\ne\n", |_| {});
    keys(cx, "jrX2jrYgg");
    wait_for_marks(cx);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &DocumentViewEvent, _| {
            if let DocumentViewEvent::CompareAt { with, line } = event {
                sink.borrow_mut().push((*with, *line));
            }
        })
        .detach();
    });
    right_click_strip(&view, cx, 1);
    let under = view
        .read_with(cx, |view, cx| view.change_mark_point(3, cx))
        .expect("the strip is laid out");
    let menu = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("popup-menu").bounds()
    });
    assert!(menu.contains(&under), "{menu:?} {under:?}");
    cx.simulate_click(under, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*asked.borrow(), []);
    assert_eq!(text(&view, cx), "a\nX\nc\nY\ne\n");
}

/// 本文の右クリックメニューを開いたまま、ルーラー（スクロールバーの溝）の一致のマークを押すと、メニューは閉じ、
/// 一致へ移る（メニューの「外を押したら閉じる」は、マークが押したのを止めても届く）
#[gpui_kit::test]
fn pressing_a_ruler_mark_closes_the_menu(cx: &mut TestAppContext) {
    let text: String = (0..400)
        .map(|line| {
            if line == 5 || line == 300 {
                "a\n"
            } else {
                "x\n"
            }
        })
        .collect();
    let (view, cx) = open_in_root(cx, "a.txt", &text, without_vim);
    act(cx, crate::actions::OpenFind);
    keys(cx, "a");
    cx.run_until_parked();
    render(cx);
    let line_start = cx.update(|_, cx| {
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(0..1))
            .expect("the line is laid out")
            .center()
    });
    cx.simulate_mouse_move(line_start, None, Modifiers::none());
    cx.simulate_mouse_down(line_start, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(line_start, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(menus_shown(cx), 1);
    let mark = cx.update(|window, _| window.find("ruler-match-1").bounds().center());
    cx.simulate_mouse_move(mark, None, Modifiers::none());
    cx.simulate_mouse_down(mark, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(mark, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(menus_shown(cx), 0);
    assert_eq!(
        view.read_with(cx, |view, _| view.find.machine().current()),
        Some(1)
    );
}
