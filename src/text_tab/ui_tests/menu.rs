//! 本文の右クリックメニュー（Linux で描くメニューを読む）: 文書の画面と同じ並びで出し、読み取り専用のタブでは
//! テキストを変える項目を選べない。選んだ項目は、テキストのタブに届く

#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext,
};
use zz_core::app::document::{Access, Document};
use zz_core::vim::ModeKind;

use super::super::testing::text_pane_config;
use super::super::{Opened, TextTab};
use crate::body_menu;
use crate::host::memory::MemoryHost;
use crate::menu_parts::{Entry, Look};
use crate::test_support::{clipboard, keys};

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

/// 検索バーのないテキストのタブでは、検索を選ぶと、まだこの画面では使えないと知らせる（黙って何もしない、にしない）
#[gpui_kit::test]
fn choosing_find_says_it_is_not_available_yet(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::Editable);
    right_click(&tab, cx);
    choose("Find", cx);
    assert_eq!(
        cx.update(|_, cx| tab.read(cx).message()).as_deref(),
        Some("Not available in this view yet: Find")
    );
}

/// 置換も同じく知らせる
#[gpui_kit::test]
fn choosing_replace_says_it_is_not_available_yet(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_root(cx, "abc\n", Access::Editable);
    right_click(&tab, cx);
    choose("Replace", cx);
    assert_eq!(
        cx.update(|_, cx| tab.read(cx).message()).as_deref(),
        Some("Not available in this view yet: Replace")
    );
}
