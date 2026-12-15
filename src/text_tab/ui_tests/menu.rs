//! 本文の右クリックメニュー（Linux で描くメニューを読む）: 文書の画面と同じ並びで出し、読み取り専用のタブでは
//! テキストを変える項目を選べない。選んだ項目は、テキストのタブに届く。行番号の左の帯の変更箇所の印の上では、
//! 本文のメニューの代わりに、押した印のメニューを出す

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext,
};
use zz_core::app::change_marks::{COMPUTE_DELAY, RowHalf};
use zz_core::app::document::{Access, Document, KnownDisk};
use zz_core::vim::ModeKind;

use super::super::testing::text_pane_config;
use super::super::{Opened, TextTab, TextTabEvent};
use crate::actions::ToggleReadOnly;
use crate::body_menu;
use crate::host::memory::MemoryHost;
use crate::menu_parts::{Entry, Look};
use crate::registry::Compare;
use crate::test_support::{act, clipboard, keys, render};

/// 中身 `text` のテキストのタブを、根の画面（`Root`）の中に置いて見えないウインドウに出す。Linux の右クリック
/// メニュー（OS のメニューの代わりに描くもの）は `Root` が出す
fn open_in_root<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    access: Access,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let mut snapshot = Document::untitled().snapshot();
    snapshot.access = access;
    let opened = Opened {
        document: Document::restore(snapshot, text),
        text: zz_core::text::RopeText::new(text),
        cursor: 0,
        top_line: 0,
    };
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
        let tab = cx.new(|cx| TextTab::new(text_pane_config(), host, opened, window, cx));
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
    (tab, cx)
}

/// 本文の真ん中を右クリックする
fn right_click(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    let position = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).point_of(0))
        .expect("the text is drawn");
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Right,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    cx.run_until_parked();
}

/// 項目は名前（選べなければ後ろに ` (disabled)`）、区切りは `—`
fn line(label: &str, disabled: bool) -> String {
    if disabled {
        format!("{label} (disabled)")
    } else {
        label.to_string()
    }
}

/// 開いているメニューの並び（書き方は [`line`]）
fn shown_menu(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        window
            .within("popup-menu")
            .elements()
            .iter()
            .map(|element| match element.label() {
                Some(label) => line(label, element.disabled() == Some(true)),
                None => "—".to_string(),
            })
            .collect()
    })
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

/// 本文を右クリックすると、文書の画面と同じ本文のメニューが出る
#[gpui_kit::test]
fn the_text_menu_follows_the_command_table(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::Editable);
    right_click(&tab, cx);
    assert_eq!(shown_menu(cx), lines(body_menu::entries(false)));
}

/// 読み取り専用のタブでは、テキストを変える項目を選べない
#[gpui_kit::test]
fn a_read_only_tab_disables_the_editing_items(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::ReadOnly);
    right_click(&tab, cx);
    assert_eq!(shown_menu(cx), lines(body_menu::entries(true)));
}

/// 選んだ項目（コピー）は、テキストのタブに届く
#[gpui_kit::test]
fn a_chosen_item_reaches_the_text_tab(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::Editable);
    keys(cx, "vl");
    assert_eq!(cx.update(|_, cx| tab.read(cx).mode()), ModeKind::Visual);
    right_click(&tab, cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let item = window.within("popup-menu").find_by_label("Copy");
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("ab"));
}

/// 右クリックメニューの `label` の項目を選ぶ
fn choose(label: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let item = window.within("popup-menu").find_by_label(label);
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
}

/// 検索を選ぶと、検索バーを開いて検索欄にフォーカスする
#[gpui_kit::test]
fn choosing_find_opens_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::Editable);
    right_click(&tab, cx);
    choose("Find", cx);
    assert_eq!(
        cx.update(|window, cx| tab.read(cx).find().pattern_field(window, cx)),
        (String::new(), true)
    );
}

/// 置換を選んでも、同じ検索バーを開いて検索欄にフォーカスする
#[gpui_kit::test]
fn choosing_replace_opens_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::Editable);
    right_click(&tab, cx);
    choose("Replace", cx);
    assert_eq!(
        cx.update(|window, cx| tab.read(cx).find().pattern_field(window, cx)),
        (String::new(), true)
    );
}

// ---- 変更箇所の印の右クリックメニュー ----

/// 中身 `text` のファイル `/w/a.txt`（git の外）のテキストのタブを、根の画面（`Root`）の中に置いて見えないウインドウに
/// 出す
fn open_file_in_root<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (path, loaded) = host
        .decoded("/w/a.txt")
        .expect("the file is in the memory host");
    let language = crate::languages::detect(&path, &loaded.text);
    let opened = Opened {
        text: zz_core::text::RopeText::new(&loaded.text),
        document: Document::from_file(path, &loaded, language, KnownDisk::Unknown),
        cursor: 0,
        top_line: 0,
    };
    let built = Rc::new(RefCell::new(None));
    let slot = built.clone();
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let host: Arc<dyn crate::host::Host> = host;
        let tab = cx.new(|cx| TextTab::new(text_pane_config(), host, opened, window, cx));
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
    (tab, cx)
}

/// 打つのが止まってから、変更箇所の印を計算し終えるまで待って描く
fn wait_for_marks(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
}

/// 帯の `line` 行目（0 始まり）の上半分の、押す所（ウインドウの座標）
fn strip_point(tab: &Entity<TextTab>, cx: &mut VisualTestContext, line: usize) -> Point<Pixels> {
    render(cx);
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .strip_point(line, RowHalf::Upper)
    })
    .expect("the strip is drawn")
}

/// 帯の `line` 行目（0 始まり）の上半分を右クリックする
fn right_click_strip(tab: &Entity<TextTab>, cx: &mut VisualTestContext, line: usize) {
    let at = strip_point(tab, cx, line);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// 開いているメニューの並びを読み、閉じる（書き方は [`line`]）
fn read_menu(cx: &mut VisualTestContext) -> Vec<String> {
    let shown = shown_menu(cx);
    cx.update(|window, cx| window.within("popup-menu").press("escape", cx));
    cx.run_until_parked();
    shown
}

/// 描いたメニューの数
fn menus_shown(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        window.find_all("popup-menu").len()
    })
}

/// 描いているメニューのうち、`label` の項目を持つものの数
fn menus_with(cx: &mut VisualTestContext, label: &str) -> usize {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
        window.find_all_by_label(label).len()
    })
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

/// このタブが頼んだ「印を押した」（比べる相手と行）を貯める
fn record_compare_at(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<(Compare, usize)>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(tab, move |_, event: &TextTabEvent, _| {
            if let TextTabEvent::CompareAt { with, line } = event {
                sink.borrow_mut().push((*with, *line));
            }
        })
        .detach();
    });
    asked
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| tab.read(cx).text())
}

fn text_cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).text_cursor())
}

/// 変更箇所の印の上の右クリックは、本文のメニューの代わりに、押した印の差分を開く・戻すのメニューを出す（本文の
/// メニューは出ない。カーソルは動かない）。読み取り専用のタブでは戻すを選べない。帯の上でも印のない行なら、今までどおり
/// 本文のメニュー
#[gpui_kit::test]
fn right_clicking_a_mark_shows_the_mark_menu_instead_of_the_text_menu(cx: &mut TestAppContext) {
    let (tab, cx) = open_file_in_root(cx, "a\nb\nc\n");
    keys(cx, "jrXgg");
    wait_for_marks(cx);
    right_click_strip(&tab, cx, 1);
    assert_eq!(menus_shown(cx), 1);
    assert_eq!(
        read_menu(cx),
        lines(body_menu::change_mark_entries(1, RowHalf::Upper, false))
    );
    assert_eq!(text_cursor(&tab, cx), 0);
    act(cx, ToggleReadOnly);
    right_click_strip(&tab, cx, 1);
    assert_eq!(
        read_menu(cx),
        ["Open Diff Here", "Revert This Change (disabled)"]
    );
    act(cx, ToggleReadOnly);
    right_click_strip(&tab, cx, 2);
    assert_eq!(read_menu(cx), lines(body_menu::entries(false)));
}

/// 印のメニューの「この変更を戻す」は、押した印（カーソルの行ではない）を比べる相手の行に戻し、カーソルは動かさない
/// （`u` 1 回で戻る）。「ここの差分を開く」は、押した印の差分のタブを頼む
#[gpui_kit::test]
fn the_mark_menu_acts_on_the_pressed_mark(cx: &mut TestAppContext) {
    let (tab, cx) = open_file_in_root(cx, "a\nb\nc\nd\ne\n");
    keys(cx, "jrX2jrY");
    wait_for_marks(cx);
    let asked = record_compare_at(&tab, cx);
    right_click_strip(&tab, cx, 1);
    press_item(cx, "Revert This Change");
    assert_eq!(text(&tab, cx), "a\nb\nc\nY\ne\n");
    assert_eq!(text_cursor(&tab, cx), 6, "Y の上のまま");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "a\nX\nc\nY\ne\n");
    wait_for_marks(cx);
    right_click_strip(&tab, cx, 1);
    press_item(cx, "Open Diff Here");
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(text(&tab, cx), "a\nX\nc\nY\ne\n");
}

/// ほかのメニュー（ステータスバーの改行コードのメニュー・本文の右クリックメニュー）を開いたまま印を右クリックすると、
/// 開いていたメニューは閉じ、印のメニューが 1 つだけ出る（重ならない）
#[gpui_kit::test]
fn right_clicking_a_mark_closes_the_open_menu_first(cx: &mut TestAppContext) {
    let (tab, cx) = open_file_in_root(cx, "a\nb\nc\n");
    keys(cx, "jrXgg");
    wait_for_marks(cx);
    cx.update(|window, cx| window.click("line-ending", cx));
    cx.run_until_parked();
    assert_eq!((menus_shown(cx), menus_with(cx, "CRLF")), (1, 1));
    right_click_strip(&tab, cx, 1);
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
    right_click(&tab, cx);
    assert_eq!((menus_shown(cx), menus_with(cx, "Select All")), (1, 1));
    right_click_strip(&tab, cx, 1);
    assert_eq!(
        (
            menus_shown(cx),
            menus_with(cx, "Select All"),
            menus_with(cx, "Open Diff Here")
        ),
        (1, 0, 1),
        "本文のメニュー"
    );
    right_click_strip(&tab, cx, 1);
    assert_eq!(
        (menus_shown(cx), menus_with(cx, "Open Diff Here")),
        (1, 1),
        "印のメニュー"
    );
}

/// 印のメニューが下の行の帯の印に重なっているとき、そこを押すとメニューが受ける（帯の印は受けない）
#[gpui_kit::test]
fn a_menu_over_a_mark_takes_the_click(cx: &mut TestAppContext) {
    let (tab, cx) = open_file_in_root(cx, "a\nb\nc\nd\ne\n");
    keys(cx, "jrX2jrYgg");
    wait_for_marks(cx);
    let asked = record_compare_at(&tab, cx);
    right_click_strip(&tab, cx, 1);
    let under = strip_point(&tab, cx, 3);
    let menu = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("popup-menu").bounds()
    });
    assert!(menu.contains(&under), "{menu:?} {under:?}");
    cx.simulate_click(under, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*asked.borrow(), []);
    assert_eq!(text(&tab, cx), "a\nX\nc\nY\ne\n");
}
