//! タブバーのマウスの操作（選ぶ・閉じる・ピンを外す・中ボタン・右クリック・並べ替え・左右のスクロール）。
//!
//! タブの要素は、タブの並び（`tab-strip`）の中で並びの番号（0 始まり）を ID に持つ。
//! ツールチップの見た目は、シナリオ `tab-marks` で撮って見る。
//!
//! 右クリックのメニューは、macOS と Windows では OS が出す（画面を出さないテストでは出ない）。そこで、OS のメニューが
//! 選んだ項目を送る順に Action を送って確かめる。Linux のメニューは `Root` の上に描くので、`Root` で包んだウインドウで
//! 項目を押して確かめる（Linux だけ）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{ClickOptions, ElementSnapshot, TestWindowExt as _};
use gpui_kit::{
    Action, Context, ElementId, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    ParentElement as _, Pixels, PlatformInput, Point, Render, ScrollDelta, ScrollEvent,
    Styled as _, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use zz_core::app::tabs::Pin;
use zz_core::config::AppConfig;

use super::super::Workspace;
use super::{
    act, empty_tabs, open, open_path, open_wrapped, pinned, render, select_last_tab, select_tab,
    selected, selected_path, session, tab_ids, untitled, wait_for_persist,
};
use crate::actions::{CloseTab, CopyPath, NewTab, ReopenClosedTab, TogglePin, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::test_support::{click, clipboard, press, set_clipboard};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use {super::open_in_root, crate::actions::CompareWithClipboard};

/// タブの並びの `index` 番目（0 始まり）のタブ
fn tab(cx: &mut VisualTestContext, index: usize) -> ElementSnapshot {
    cx.update(|window, _| window.within("tab-strip").find(index))
}

fn click_tab(cx: &mut VisualTestContext, index: usize) {
    cx.update(|window, cx| window.within("tab-strip").click(index, cx));
    cx.run_until_parked();
}

/// タブ `id`（文書の ID）の閉じるボタン
fn close_button(id: u64) -> ElementId {
    ElementId::from(("close", id))
}

/// ボタンが押せるか（押せないボタンだけが、押せないことを示す）
fn enabled(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.find(id).disabled() != Some(true))
}

/// ウインドウを狭くして、タブが収まらないようにする
fn narrow_window(cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(420.), px(400.)));
    // 並びの幅が決まってから、矢印の押せる / 押せないを描く
    render(cx);
    render(cx);
}

// ---- 選ぶ ----

#[gpui_kit::test]
fn clicking_a_tab_selects_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 3)));
    click_tab(cx, 0);
    assert_eq!(selected(&workspace, cx), 1);
    click_tab(cx, 1);
    assert_eq!(selected(&workspace, cx), 2);
}

/// タブバーで強調するタブは、選んでいるタブ（キーで選んでも、ピン留めで並びが変わっても）
#[gpui_kit::test]
fn the_tab_bar_marks_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 1)));
    select_tab(&workspace, cx, 2);
    render(cx);
    let marked = |cx: &mut VisualTestContext| {
        (0..3)
            .map(|index| tab(cx, index).selected())
            .collect::<Vec<_>>()
    };
    assert_eq!(marked(cx), [Some(false), Some(true), Some(false)]);
    select_last_tab(&workspace, cx);
    act(cx, TogglePin);
    render(cx);
    assert_eq!(marked(cx), [Some(true), Some(false), Some(false)]);
}

// ---- 閉じる ----

/// 後ろのタブの閉じるボタンは、そのタブだけを閉じる（選んでいるタブは変えない）
#[gpui_kit::test]
fn the_close_button_closes_its_tab_and_keeps_the_selection(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 3)));
    render(cx);
    click(cx, close_button(1));
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(selected(&workspace, cx), 3);
}

/// 中身のあるタブの閉じるボタンは、閉じる前に確かめる
#[gpui_kit::test]
fn the_close_button_asks_before_closing_a_tab_with_content(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "memo"), untitled(2, "")], 2);
    let (workspace, cx) = open(cx, &host, Some(session));
    render(cx);
    click(cx, close_button(1));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
}

/// ピン留めしたタブには閉じるボタンがない
#[gpui_kit::test]
fn a_pinned_tab_has_no_close_button(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![pinned(untitled(1, "")), untitled(2, "")], 2);
    let (_workspace, cx) = open(cx, &host, Some(session));
    render(cx);
    let found = cx.update(|window, _| [1, 2].map(|id| window.try_find(close_button(id)).is_some()));
    assert_eq!(found, [false, true]);
}

/// ピン留めしたタブはピンのアイコンを出さず、左上の隅の三角で示す。押せる所は、その隅の小さな三角のあたり
#[gpui_kit::test]
fn a_pinned_tab_is_marked_in_its_top_left_corner(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![pinned(untitled(1, "")), untitled(2, "")], 2);
    let (_workspace, cx) = open(cx, &host, Some(session));
    render(cx);
    let tab = tab(cx, 0).bounds();
    let mark = cx.update(|window, _| window.find(ElementId::from(("unpin", 1u64))).bounds());
    // タブの枠線（1 px）の内側の隅
    let gap = mark.origin - tab.origin;
    assert!(
        gap.x <= px(1.) && gap.y <= px(1.) && gap.x >= px(0.) && gap.y >= px(0.),
        "{mark:?} {tab:?}"
    );
    assert!(
        mark.size.width <= px(16.) && mark.size.height <= px(16.),
        "{mark:?}"
    );
}

/// 2 つ目のタブをピン留めしても、三角はそのタブの左上の隅に付く（1 つ目のタブの位置からずれない）
#[gpui_kit::test]
fn a_second_pinned_tab_is_marked_in_its_own_top_left_corner(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            pinned(untitled(1, "")),
            pinned(untitled(2, "")),
            untitled(3, ""),
        ],
        3,
    );
    let (_workspace, cx) = open(cx, &host, Some(session));
    render(cx);
    let first = tab(cx, 0).bounds();
    let second = tab(cx, 1).bounds();
    assert!(second.origin.x > first.origin.x, "{first:?} {second:?}");
    let mark = cx.update(|window, _| window.find(ElementId::from(("unpin", 2u64))).bounds());
    // タブの枠線（1 px）の内側の隅
    let gap = mark.origin - second.origin;
    assert!(
        gap.x <= px(1.) && gap.y <= px(1.) && gap.x >= px(0.) && gap.y >= px(0.),
        "{mark:?} {second:?}"
    );
}

/// ピン留めしたタブの左上の三角を押すと、そのタブのピンを外す（選んでいるタブは変えない）。外したタブは閉じるボタン
/// に戻る
#[gpui_kit::test]
fn the_pin_mark_unpins_its_tab_and_keeps_the_selection(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            pinned(untitled(1, "")),
            pinned(untitled(2, "")),
            untitled(3, ""),
        ],
        3,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    render(cx);
    click(cx, ElementId::from(("unpin", 1u64)));
    // 外したタブは、ピン留めの列のすぐ右へ
    assert_eq!(tab_ids(&workspace, cx), [2, 1, 3]);
    let pins = workspace.read_with(cx, |workspace, _| {
        workspace
            .tabs
            .tabs()
            .iter()
            .map(|tab| tab.pin == Pin::Pinned)
            .collect::<Vec<_>>()
    });
    assert_eq!(pins, [true, false, false]);
    assert_eq!(selected(&workspace, cx), 3);
    render(cx);
    let found = cx.update(|window, _| {
        [
            window.try_find(close_button(1)).is_some(),
            window.try_find(ElementId::from(("unpin", 1u64))).is_some(),
        ]
    });
    assert_eq!(found, [true, false]);
}

// ---- 隅の印の説明 ----

/// 出ているツールチップの文（出ていなければ `None`）
fn tooltip(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        let tooltip = window.try_find("tab-tooltip")?;
        tooltip.label().map(str::to_string)
    })
}

/// マウスを `at` に載せて、ツールチップが出るまで待つ
fn hover(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    render(cx);
}

/// タブの隅（枠線の内側から 4 px 入った所）
#[derive(Clone, Copy)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
}

fn hover_corner(cx: &mut VisualTestContext, corner: Corner) {
    let tab = tab(cx, 0).bounds();
    let inset = px(4.);
    let at = match corner {
        Corner::TopLeft => tab.origin + point(inset, inset),
        Corner::TopRight => tab.top_right() + point(-inset, inset),
        Corner::BottomLeft => tab.bottom_left() + point(inset, -inset),
    };
    hover(cx, at);
}

/// 保存していない変更のある、読み取り専用のファイルのタブ 1 つ（タブ自身にも、パスのツールチップがある）
fn open_marked_tab(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let host = Arc::new(MemoryHost::default().with_file(MARKED_FILE, "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, MARKED_FILE);
    // 最初からある無題のタブは閉じる
    select_tab(&workspace, cx, 1);
    act(cx, CloseTab);
    press(cx, "x");
    act(cx, ToggleReadOnly);
    render(cx);
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    cx
}

const MARKED_FILE: &str = "/w/a.txt";

/// 右上の印にマウスを載せると、タブのパスでなく、その印の説明が出る
#[gpui_kit::test]
fn hovering_the_unsaved_mark_explains_it(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    hover_corner(cx, Corner::TopRight);
    assert_eq!(tooltip(cx).as_deref(), Some("Unsaved changes"));
}

/// 左下の印にマウスを載せると、読み取り専用と説明する
#[gpui_kit::test]
fn hovering_the_read_only_mark_explains_it(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    hover_corner(cx, Corner::BottomLeft);
    assert_eq!(tooltip(cx).as_deref(), Some("Read-only"));
}

/// 左上の印にマウスを載せると、ピン留めと、押すと外れることを説明する
#[gpui_kit::test]
fn hovering_the_pin_mark_explains_it(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    act(cx, TogglePin);
    render(cx);
    hover_corner(cx, Corner::TopLeft);
    assert_eq!(tooltip(cx).as_deref(), Some("Pinned (click to unpin)"));
}

/// 印のない隅では、タブのほかの所と同じく、パスが出る
#[gpui_kit::test]
fn a_corner_without_a_mark_shows_the_tooltip_of_the_tab(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    hover_corner(cx, Corner::TopLeft);
    assert_eq!(tooltip(cx).as_deref(), Some(MARKED_FILE));
}

/// 印からタブの真ん中へマウスを動かすと、印の説明が消えて、パスが出る
#[gpui_kit::test]
fn leaving_a_mark_shows_the_tooltip_of_the_tab(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    hover_corner(cx, Corner::TopRight);
    let center = tab(cx, 0).bounds().center();
    hover(cx, center);
    assert_eq!(tooltip(cx).as_deref(), Some(MARKED_FILE));
}

/// タブの真ん中から印へマウスを動かすと、パスに代わって、印の説明が出る
#[gpui_kit::test]
fn entering_a_mark_from_the_tab_explains_it(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    let center = tab(cx, 0).bounds().center();
    hover(cx, center);
    hover_corner(cx, Corner::TopRight);
    assert_eq!(tooltip(cx).as_deref(), Some("Unsaved changes"));
}

/// 印の上を押しても、タブのほかの所と同じく、そのタブを選ぶ
#[gpui_kit::test]
fn clicking_the_unsaved_mark_selects_the_tab(cx: &mut TestAppContext) {
    let cx = open_marked_tab(cx);
    act(cx, NewTab);
    render(cx);
    assert_eq!(tab(cx, 0).selected(), Some(false));
    let at = tab(cx, 0).bounds().top_right() + point(px(-4.), px(4.));
    cx.simulate_click(at, Modifiers::none());
    render(cx);
    assert_eq!(tab(cx, 0).selected(), Some(true));
}

/// 中ボタン（ホイール）のクリックで閉じる。ピン留めしたタブは閉じない
#[gpui_kit::test]
fn a_middle_click_closes_the_tab_unless_it_is_pinned(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![pinned(untitled(1, "")), untitled(2, ""), untitled(3, "")],
        3,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    let middle_click = |cx: &mut VisualTestContext, index: usize| {
        let options = ClickOptions::new().with_button(MouseButton::Middle);
        cx.update(|window, cx| {
            window
                .within("tab-strip")
                .click_with_options(index, options, cx);
        });
        cx.run_until_parked();
    };
    middle_click(cx, 1);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    // 中ボタンでは選ばない
    assert_eq!(selected(&workspace, cx), 3);
    middle_click(cx, 0);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
}

// ---- 右クリック ----

/// 右クリックしたタブを選ぶ（メニューの操作は、選んでいるタブが対象になる）
#[gpui_kit::test]
fn right_clicking_a_tab_selects_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 3)));
    cx.update(|window, cx| window.within("tab-strip").right_click(0usize, cx));
    cx.run_until_parked();
    assert_eq!(selected(&workspace, cx), 1);
}

/// macOS と Windows のアプリの代わりの根の画面。右クリックのメニューは OS が出すので画面には描かない
/// （`Root` で包まないので、Linux のメニューも出ない）。`Workspace` は、本物と同じく根の画面の中に置く
struct OsMenuWindow(Entity<Workspace>);

impl Render for OsMenuWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// 始めの無題のタブの右に `/w/a.txt` と `/w/b.txt` を開いて、`/w/a.txt` のタブ（1 番目）を選ぶ
fn open_two_files(cx: &mut VisualTestContext, workspace: &Entity<Workspace>) {
    open_path(workspace, cx, "/w/a.txt");
    open_path(workspace, cx, "/w/b.txt");
    click_tab(cx, 1);
    assert_eq!(tab_ids(workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_path(workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// タブ `index` を右クリックして、出たメニューで `action` を選ぶ（macOS と Windows の、OS のメニューと同じ順で）。
///
/// OS のメニューは、出ている間は画面を描かず、閉じるとすぐ、選んだ項目の Action をウインドウのフォーカスへ送る。
/// フォーカスは最後に描いた画面の中で探す（見つからなければ根の画面へ送る）。テストのウインドウは出来事を
/// 片付けるたびに描き直すので、メニューを出したのと同じ `update` の中で選ぶ。次の画面でメニューを出すと
/// 頼まれていれば、本物と同じく、その画面（頼まれたことをしてから描く）を進めてから選ぶ
fn choose_from_os_tab_menu(cx: &mut VisualTestContext, index: usize, action: &dyn Action) {
    let position = tab(cx, index).bounds().center();
    cx.simulate_mouse_move(position, None, Modifiers::default());
    cx.update(|window, cx| {
        let right_click = MouseDownEvent {
            button: MouseButton::Right,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        window.dispatch_event(PlatformInput::MouseDown(right_click), cx);
        if window.simulate_next_frame(cx) > 0 {
            window.render_frame(cx);
        }
        window.dispatch_action(action.boxed_clone(), cx);
    });
    cx.run_until_parked();
}

/// 選んでいないタブを右クリックして OS のメニューで「Copy Path」を選ぶと、そのタブのパスをコピーする
/// （メニューを出す前に、右クリックで選んだタブを描いておく。描く前に出すと、Action が `Workspace` に届かない）。
/// 選んでいるタブのメニューでも同じ
#[gpui_kit::test]
fn the_os_menu_of_another_tab_copies_its_path(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open_wrapped(cx, &host, None, AppConfig::default(), |workspace, _, _| {
        OsMenuWindow(workspace)
    });
    open_two_files(cx, &workspace);
    set_clipboard(cx, "old");
    choose_from_os_tab_menu(cx, 1, &CopyPath);
    assert_eq!(clipboard(cx).as_deref(), Some("/w/a.txt"));
    choose_from_os_tab_menu(cx, 2, &CopyPath);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert_eq!(clipboard(cx).as_deref(), Some("/w/b.txt"));
}

/// 選んでいないタブを右クリックして OS のメニューで「Close Tab」を選ぶと、そのタブを閉じる
/// （メニューのほかの項目も、届く道は同じ）
#[gpui_kit::test]
fn the_os_menu_of_another_tab_closes_it(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open_wrapped(cx, &host, None, AppConfig::default(), |workspace, _, _| {
        OsMenuWindow(workspace)
    });
    open_two_files(cx, &workspace);
    choose_from_os_tab_menu(cx, 2, &CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    // どのタブのメニューからでも、閉じたタブを戻せる
    choose_from_os_tab_menu(cx, 0, &ReopenClosedTab);
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
}

/// タブ `index` を右クリックして、Linux のメニュー（`Root` の上に描く）を出す
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn open_tab_menu(cx: &mut VisualTestContext, index: usize) {
    cx.update(|window, cx| window.within("tab-strip").right_click(index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
}

/// 開いているメニューの `label` の項目
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn menu_item(cx: &mut VisualTestContext, label: &str) -> ElementSnapshot {
    cx.update(|window, _| window.within("popup-menu").find_by_label(label))
}

/// Linux のメニューで選んでも、右クリックしたタブのパスをコピーする
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_tab_menu_copies_the_path_of_the_right_clicked_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    open_two_files(cx, &workspace);
    set_clipboard(cx, "old");
    open_tab_menu(cx, 2);
    let item = menu_item(cx, "Copy Path");
    assert_ne!(item.disabled(), Some(true));
    let id = item.path().last().cloned().expect("a menu item has an id");
    cx.update(|window, cx| window.within("popup-menu").click(id, cx));
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("/w/b.txt"));
}

/// ファイルを持たないタブ（無題のタブ・差分）のメニューでは、パスのコピーとファイルマネージャで
/// 見せる項目を選べない（Linux のメニューで確かめる）
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_tab_menu_has_no_path_for_a_tab_without_a_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc")], 1);
    let (workspace, cx) = open_wrapped(
        cx,
        &host,
        Some(session),
        AppConfig::default(),
        gpui_kit::base::Root::new,
    );
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    for index in [0, 1] {
        open_tab_menu(cx, index);
        assert_eq!(selected(&workspace, cx), index as u128 + 1);
        assert_eq!(menu_item(cx, "Copy Path").disabled(), Some(true));
        assert_eq!(
            menu_item(cx, "Reveal in File Manager").disabled(),
            Some(true)
        );
        press(cx, "escape");
    }
    assert_eq!(clipboard(cx).as_deref(), Some("abd"));
}

/// ピン留めしたタブのメニューでは「Close Tab」を選べない（項目はコマンドの表から作る。Linux のメニューで確かめる）
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_tab_menu_of_a_pinned_tab_cannot_close_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![pinned(untitled(1, "")), untitled(2, "")], 1);
    let (workspace, cx) = open_wrapped(
        cx,
        &host,
        Some(session),
        AppConfig::default(),
        gpui_kit::base::Root::new,
    );
    open_tab_menu(cx, 0);
    assert_eq!(menu_item(cx, "Close Tab").disabled(), Some(true));
    press(cx, "escape");
    open_tab_menu(cx, 1);
    assert_eq!(selected(&workspace, cx), 2);
    assert_ne!(menu_item(cx, "Close Tab").disabled(), Some(true));
}

// ---- 並べ替え ----

/// タブを別のタブの上へドラッグすると、その位置へ動かし、セッションにも残す
#[gpui_kit::test]
fn dragging_a_tab_onto_another_moves_it_there(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 3)));
    cx.update(|window, cx| window.within("tab-strip").drag_to(0usize, 2usize, cx));
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2, 3, 1]);
    assert_eq!(selected(&workspace, cx), 3);
    wait_for_persist(cx);
    let session = host.sessions().pop().map(|session| session.tabs);
    assert_eq!(session, Some(vec![2, 3, 1]));
}

/// ピン留めしていないタブを、ピン留めしたタブの間へは動かせない（ピン留めの並びのすぐ右で止まる）
#[gpui_kit::test]
fn an_unpinned_tab_dragged_onto_a_pinned_one_stops_after_the_pinned_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![pinned(untitled(1, "")), untitled(2, ""), untitled(3, "")],
        3,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    cx.update(|window, cx| window.within("tab-strip").drag_to(2usize, 0usize, cx));
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
}

// ---- 新しいタブ ----

#[gpui_kit::test]
fn the_new_tab_button_opens_an_untitled_tab_and_selects_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(2, 1)));
    click(cx, "new-tab");
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    assert_eq!(selected(&workspace, cx), 3);
}

// ---- アプリのメニュー（Linux） ----

/// 描いたメニューを出したあと、次の画面まで進める（メニューは `Root` の上に描く）
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn settle_menu(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
}

/// 描いたメニューが出ているか
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn menu_is_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find("popup-menu").is_some())
}

/// メニューの `label` の項目を押す。`scope` は、いちばん外のメニューなら `popup-menu`、
/// 入れ子のメニュー（開いているのは 1 つだけ）なら `submenu`
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn click_menu_item(cx: &mut VisualTestContext, scope: &'static str, label: &str) {
    let item = cx.update(|window, _| window.within(scope).find_by_label(label));
    let id = item.path().last().cloned().expect("a menu item has an id");
    cx.update(|window, cx| window.within(scope).click(id, cx));
    settle_menu(cx);
}

/// ≡ ボタンを押すと、メニューバーと同じ 6 つのメニューが、入れ子のメニューの名前として並ぶ
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_menu_button_shows_the_menus_of_the_menu_bar(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    assert!(!menu_is_open(cx));
    click(cx, "app-menu");
    settle_menu(cx);
    for label in ["zz", "File", "Edit", "View", "Tab", "Help"] {
        assert!(menu_item(cx, label).visible(), "{label}");
    }
}

/// メニューの項目を選ぶと、その Action が届く（File の中の New Tab で、タブが 1 つ増える）
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn an_item_of_the_app_menu_sends_its_action(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    click(cx, "app-menu");
    settle_menu(cx);
    click_menu_item(cx, "popup-menu", "File");
    click_menu_item(cx, "submenu", "New Tab");
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert!(!menu_is_open(cx));
}

/// F10 は Vim の Normal でもメニューを開く。Esc で閉じると、キーはまた本文に届く
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn f10_opens_the_app_menu_and_escape_gives_the_keys_back(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    open_path(&workspace, cx, "/w/a.txt");
    press(cx, "f10");
    settle_menu(cx);
    assert!(menu_is_open(cx));
    assert!(menu_item(cx, "File").visible());
    press(cx, "escape");
    settle_menu(cx);
    assert!(!menu_is_open(cx));
    press(cx, "x");
    assert_eq!(
        super::selected_document_text(&workspace, cx).as_deref(),
        Some("lpha\n")
    );
}

/// キーを順に押し、押すたびにメニューを描き直す
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn press_in_menu(cx: &mut VisualTestContext, keys: &[&str]) {
    for key in keys {
        press(cx, key);
        settle_menu(cx);
    }
}

/// 開いている入れ子のメニューの `label` の項目
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn submenu_item(cx: &mut VisualTestContext, label: &str) -> Option<ElementSnapshot> {
    cx.update(|window, _| {
        window
            .try_find("submenu")
            .and_then(|_| window.within("submenu").try_find_by_label(label))
    })
}

/// F10 で開いたメニューは矢印で動ける: ↓ で項目を選び（1 つめは zz、2 つめは File）、→ で入れ子のメニューを開いて
/// その先頭（New Tab）へ入り、Enter で選ぶ。← で外のメニューへ戻れる
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_arrows_open_a_nested_menu_and_enter_chooses_its_item(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    press_in_menu(cx, &["f10", "down", "down"]);
    assert!(submenu_item(cx, "New Tab").is_some(), "File を選ぶと開く");
    // 入れ子へ入って戻る。戻ったあとの ↓ は外のメニューで Edit を選ぶ（File の中身は閉じる）
    press_in_menu(cx, &["right", "left", "down"]);
    assert!(
        submenu_item(cx, "New Tab").is_none(),
        "外のメニューに戻っていない"
    );
    press_in_menu(cx, &["up", "right"]);
    assert!(submenu_item(cx, "New Tab").is_some());
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    press_in_menu(cx, &["enter"]);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert!(!menu_is_open(cx));
}

/// 外のメニューの Enter でも入れ子のメニューが開く。入れ子のメニューの中で Esc を押すと、外のメニューごと閉じて、
/// キーはまた本文に届く
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn escape_in_a_nested_menu_closes_all_and_gives_the_keys_back(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    open_path(&workspace, cx, "/w/a.txt");
    press_in_menu(cx, &["f10", "down", "down", "enter"]);
    assert!(submenu_item(cx, "New Tab").is_some());
    press_in_menu(cx, &["escape"]);
    assert!(!menu_is_open(cx));
    assert!(submenu_item(cx, "New Tab").is_none());
    press(cx, "x");
    assert_eq!(
        super::selected_document_text(&workspace, cx).as_deref(),
        Some("lpha\n")
    );
}

/// マウスを載せるだけでも入れ子のメニューが開く（押さなくてよい）
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn hovering_opens_a_nested_menu(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_in_root(cx, &host, AppConfig::default());
    click(cx, "app-menu");
    settle_menu(cx);
    assert!(submenu_item(cx, "New Tab").is_none());
    let file = menu_item(cx, "File");
    let id = file.path().last().cloned().expect("a menu item has an id");
    cx.update(|window, cx| window.within("popup-menu").hover(id, cx));
    settle_menu(cx);
    assert!(submenu_item(cx, "New Tab").is_some());
}

// ---- 左右のスクロール ----

/// タブが収まっていれば、左右の矢印は押せない
#[gpui_kit::test]
fn the_arrows_are_disabled_while_all_tabs_fit(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, Some(empty_tabs(2, 1)));
    render(cx);
    assert!(!enabled(cx, "tabs-left"));
    assert!(!enabled(cx, "tabs-right"));
}

/// 収まらないタブは、右の矢印で送り、左の矢印で戻す。端ではその向きの矢印を押せない
#[gpui_kit::test]
fn the_arrows_scroll_tabs_that_do_not_fit(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, Some(empty_tabs(20, 1)));
    narrow_window(cx);
    assert!(!enabled(cx, "tabs-left"));
    assert!(enabled(cx, "tabs-right"));
    let start = tab(cx, 0).bounds().origin.x;
    click(cx, "tabs-right");
    render(cx);
    assert!(tab(cx, 0).bounds().origin.x < start);
    assert!(enabled(cx, "tabs-left"));
    // 右の端まで送ると、右の矢印は押せない
    for _ in 0..20 {
        if !enabled(cx, "tabs-right") {
            break;
        }
        click(cx, "tabs-right");
        render(cx);
    }
    assert!(!enabled(cx, "tabs-right"));
    assert!(tab(cx, 19).visible());
    // 左の端まで戻す
    for _ in 0..20 {
        if !enabled(cx, "tabs-left") {
            break;
        }
        click(cx, "tabs-left");
        render(cx);
    }
    assert_eq!(tab(cx, 0).bounds().origin.x, start);
    assert!(enabled(cx, "tabs-right"));
}

/// トラックパッドの横の送りは、収まらないタブを横に送る（選ぶタブは変えない）
#[gpui_kit::test]
fn the_horizontal_trackpad_scroll_scrolls_tabs_that_do_not_fit(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(20, 1)));
    narrow_window(cx);
    let start = tab(cx, 0).bounds().origin.x;
    let position = tab(cx, 0).bounds().center();
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(-60.), px(0.))),
        ..Default::default()
    });
    render(cx);
    assert!(tab(cx, 0).bounds().origin.x < start);
    assert!(enabled(cx, "tabs-left"));
    assert_eq!(selected(&workspace, cx), 1);
}

/// タブの並びの上でマウスのホイールを縦に回すと、選ぶタブを移す（下へ回すと右、上へ回すと左。端では止まる）。
/// 並びは、選んだタブが見える所まで送るだけ（ホイールそのものでは送らない）
#[gpui_kit::test]
fn the_mouse_wheel_on_the_tabs_switches_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 1)));
    render(cx);
    let start = tab(cx, 0).bounds().origin.x;
    let wheel = |cx: &mut VisualTestContext, lines: f32| {
        let position = tab(cx, 0).bounds().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., lines)),
            ..Default::default()
        });
        render(cx);
    };
    wheel(cx, -1.);
    assert_eq!(selected(&workspace, cx), 2);
    // 1 回に何行ぶん回っても、移すのは 1 つ
    wheel(cx, -3.);
    assert_eq!(selected(&workspace, cx), 3);
    wheel(cx, -1.);
    assert_eq!(selected(&workspace, cx), 3);
    wheel(cx, 1.);
    wheel(cx, 1.);
    wheel(cx, 1.);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(tab(cx, 0).bounds().origin.x, start);
}

/// 本文の上のホイールではタブを移さない
#[gpui_kit::test]
fn the_mouse_wheel_on_the_text_does_not_switch_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 1)));
    render(cx);
    let below = tab(cx, 0).bounds().bottom_left() + point(px(40.), px(80.));
    cx.simulate_event(ScrollEvent {
        position: below,
        delta: ScrollDelta::Lines(point(0., -1.)),
        ..Default::default()
    });
    render(cx);
    assert_eq!(selected(&workspace, cx), 1);
}

/// 見えていないタブを（キーなどで）選ぶと、見える位置まで送る
#[gpui_kit::test]
fn selecting_a_tab_out_of_view_scrolls_it_into_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(20, 1)));
    narrow_window(cx);
    assert!(!tab(cx, 19).visible());
    select_last_tab(&workspace, cx);
    render(cx);
    render(cx);
    assert!(tab(cx, 19).visible());
    assert!(!tab(cx, 0).visible());
}

/// 枠を自分で描くとき（Linux）、ウインドウの枠（影とリサイズの縁）は 1 重だけ: 並べたウインドウでは影 20px と
/// 線 1px の内側に中身があり、四方を並べたウインドウでは端まで中身がある（2 重に包むと、中身がさらに内側へずれる）。
/// 影を付けるのは Linux だけ
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn a_client_decorated_window_has_one_frame(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc")], 1);
    let (_workspace, cx) = open_wrapped(
        cx,
        &host,
        Some(session),
        AppConfig::default(),
        gpui_kit::base::Root::new,
    );
    let handle = cx.update(|window, _| window.window_handle());
    for (tiling, inset) in [
        (gpui_kit::Tiling::default(), px(21.)),
        (gpui_kit::Tiling::tiled(), px(0.)),
    ] {
        cx.simulate_window_decorations_change(handle, gpui_kit::Decorations::Client { tiling });
        render(cx);
        cx.update(|window, _| {
            let width = window.viewport_size().width;
            // ステータスバーは中身の幅いっぱいなので、その左右の端で、中身がどこまであるかを見る
            let bar = window.find("status-bar").bounds();
            assert_eq!(
                (bar.left(), bar.right()),
                (inset, width - inset),
                "{tiling:?}"
            );
        });
    }
}
