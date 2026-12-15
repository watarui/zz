//! 差分のタブ: 比べて開いた差分のタブとしての動き（確かめずに閉じる・セッションに残さない・`:q`・設定の読み直し・
//! ウインドウからの知らせ・パレット・裏での計算）を確かめる。
//!
//! 差分ビューアの中の切り替え（並べ方・向き・折り返し）は `diff_view::ui_tests` にある。何と比べるか・比べられない
//! ときの知らせ（比べる操作）は、テキストのタブの `text_tab::ui_tests::compare` にある。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::DiffLayout;

use super::{
    act, input, notices_shown, open, open_vim, press, reload_settings, select_tab, selected,
    selected_diff, session, set_clipboard, tab_ids, untitled, wait_for_persist,
};
use crate::actions::{CloseTab, CompareWithClipboard, ReopenClosedTab, ToggleSearchEverywhere};
use crate::host::memory::MemoryHost;
use crate::test_support::click;
use crate::workspace::Workspace;

/// 中身が `abc` の無題のタブを、クリップボードの `abd` と比べたところ（タブは 1・2、2 が差分）
fn open_clipboard_diff<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open(cx, host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    (workspace, cx)
}

/// 差分のタブには失うものがないので、確かめずに閉じる
#[gpui_kit::test]
fn a_diff_tab_closes_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected(&workspace, cx), 1);
}

/// 差分のタブはセッションに残さない（次に起動したときは開かない）。差分のタブを選んでいたら、
/// 次に起動したときは、その左（なければ右）の文書のタブを選ぶ
#[gpui_kit::test]
fn diff_tabs_are_left_out_of_the_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "abc"), untitled(2, "def")], 2);
    let (workspace, cx) = open(cx, &host, Some(session));
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    let diff = selected(&workspace, cx);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, diff]);
    wait_for_persist(cx);
    let session = host.sessions().pop().expect("the session is written");
    assert_eq!(session.tabs, [1, 2]);
    assert_eq!(session.selected, Some(2));
}

/// 差分のタブの中で Vim の `:q` を打つと、そのタブを閉じる
#[gpui_kit::test]
fn vim_quit_in_a_diff_tab_closes_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    assert_eq!(selected(&workspace, cx), 2);
    press(cx, ":");
    input(cx, "q");
    press(cx, "enter");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// 差分のタブの `:q!` も、そのタブを閉じる（捨てる変更はない）
#[gpui_kit::test]
fn vim_quit_with_a_bang_in_a_diff_tab_closes_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    assert_eq!(selected(&workspace, cx), 2);
    press(cx, ":");
    input(cx, "q!");
    press(cx, "enter");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// 読み直した設定は、開いている差分のタブにも当たる
#[gpui_kit::test]
fn reloaded_settings_reach_an_open_diff_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    let soft_wraps = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let view = selected_diff(workspace, cx).expect("the diff tab is selected");
        view.read_with(cx, |view, cx| {
            view.listing_views()
                .iter()
                .map(|listing| listing.read(cx).soft_wraps())
                .collect::<Vec<_>>()
        })
    };
    // 既定の設定は折り返す
    assert_eq!(soft_wraps(&workspace, cx), [true]);
    host.write_config("[editor]\nsoft_wrap = false\n");
    reload_settings(cx);
    assert_eq!(soft_wraps(&workspace, cx), [false]);
}

// ---- 差分のタブでのウインドウからの知らせ ----

/// 閉じたタブがないときの知らせ（ウインドウから出す知らせの例）
const NO_CLOSED_TAB: &str = "No closed tab to reopen";

/// 選んでいる差分のタブの、一覧の画面ごとの知らせ（上下なら 1 つ、左右なら左・右）
fn listing_notices(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<Option<String>> {
    let Some(view) = selected_diff(workspace, cx) else {
        return Vec::new();
    };
    view.read_with(cx, |view, cx| {
        view.listing_views()
            .iter()
            .map(|listing| listing.read(cx).notice_text().map(str::to_string))
            .collect()
    })
}

/// 左右に並べ、右の一覧をクリックしてフォーカスを置く
fn split_and_focus_the_right(cx: &mut VisualTestContext) {
    click(cx, "diff-split");
    cx.update(|window, cx| window.within("diff-right").click("input-state", cx));
    cx.run_until_parked();
}

/// 上下の一覧なら、ウインドウからの知らせ（閉じたタブがない）はその一覧のステータスバーに出す
#[gpui_kit::test]
fn a_notice_on_a_unified_diff_is_shown_in_its_listing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    act(cx, ReopenClosedTab);
    assert_eq!(
        listing_notices(&workspace, cx),
        [Some(NO_CLOSED_TAB.to_string())]
    );
}

/// 左右に並べているなら、フォーカスのある側（ステータスバーを出している側）に出す
#[gpui_kit::test]
fn a_notice_on_a_split_diff_goes_to_the_focused_side(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    split_and_focus_the_right(cx);
    act(cx, ReopenClosedTab);
    assert_eq!(
        listing_notices(&workspace, cx),
        [None, Some(NO_CLOSED_TAB.to_string())]
    );
}

/// パレットを閉じると左の一覧にフォーカスが戻るので、パレットで選んだコマンドの知らせは、描き直す前に出しても
/// 左（このあとステータスバーを出す側）に出す
#[gpui_kit::test]
fn a_notice_from_the_palette_on_a_split_diff_goes_to_the_side_focused_on_return(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    split_and_focus_the_right(cx);
    act(cx, ToggleSearchEverywhere);
    input(cx, ">tab: reopen closed");
    press(cx, "enter");
    assert_eq!(
        listing_notices(&workspace, cx),
        [Some(NO_CLOSED_TAB.to_string()), None]
    );
}

/// 開いているすべてを検索に並ぶコマンドの名前
fn palette_commands(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette_view()
            .map_or_else(Vec::new, |view| view.read(cx).command_names())
    })
}

/// パレットには、選んでいるタブで効くコマンドだけを並べる。差分のタブでは文書への操作（折り返し・保存）を
/// 出さず、文書のタブでは差分の見せ方の切り替えを出さない。タブの操作はどちらにも出す
#[gpui_kit::test]
fn the_palette_offers_only_commands_that_work_on_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    act(cx, ToggleSearchEverywhere);
    input(cx, ">");
    let on_diff = palette_commands(&workspace, cx);
    press(cx, "escape");
    select_tab(&workspace, cx, 1);
    act(cx, ToggleSearchEverywhere);
    input(cx, ">");
    let on_document = palette_commands(&workspace, cx);
    let offers = |names: &[String], name: &str| names.iter().any(|offered| offered == name);
    assert!(offers(&on_diff, "diff: toggle split / unified"));
    assert!(!offers(&on_diff, "edit: toggle soft wrap"));
    assert!(!offers(&on_diff, "file: save"));
    assert!(!offers(&on_diff, "diff: compare with clipboard"));
    assert!(offers(&on_document, "edit: toggle soft wrap"));
    assert!(offers(&on_document, "diff: compare with clipboard"));
    assert!(!offers(&on_document, "diff: toggle split / unified"));
    assert!(offers(&on_diff, "tab: close") && offers(&on_document, "tab: close"));
}

/// パレットの「差分: 上下 / 左右」は、選んでいる差分のタブに届く
#[gpui_kit::test]
fn the_palette_switches_the_layout_of_the_selected_diff(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    act(cx, ToggleSearchEverywhere);
    input(cx, ">diff: toggle split");
    press(cx, "enter");
    let view = selected_diff(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(
        view.read_with(cx, |view, _| view.diff().layout()),
        DiffLayout::Split
    );
}

// ---- 裏での計算 ----

/// 比べる操作を送るだけ（裏の計算は進めない）
fn dispatch(cx: &mut VisualTestContext, action: impl gpui_kit::Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
}

/// 差分のタブは計算を待たずに開いて選び、「計算中」を出す。計算が済むと一覧に替わる
#[gpui_kit::test]
fn the_diff_tab_opens_before_the_diff_is_computed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd");
    dispatch(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
    let view = selected_diff(&workspace, cx).expect("the diff tab is selected");
    assert!(view.read_with(cx, |view, _| view.is_computing()));
    assert!(view.read_with(cx, |view, _| view.listing_views().is_empty()));
    assert_eq!(
        view.read_with(cx, |view, _| view.title()),
        "Clipboard ↔ abc"
    );
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.is_computing()));
    assert_eq!(view.read_with(cx, |view, _| view.listing_views().len()), 1);
}

/// 計算中にタブを閉じたら、計算の結果は当てずに捨てる（差分ビューアは残らず、知らせも出ない）
#[gpui_kit::test]
fn closing_the_diff_tab_while_computing_drops_the_result(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd");
    dispatch(cx, CompareWithClipboard);
    // 強い参照を残さない（残すと、閉じても差分ビューアが捨てられない）
    let view = selected_diff(&workspace, cx)
        .expect("the diff tab is selected")
        .downgrade();
    let computing = view
        .upgrade()
        .map(|view| view.read_with(cx, |view, _| view.is_computing()));
    assert_eq!(computing, Some(true));
    dispatch(cx, CloseTab);
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
    assert!(view.upgrade().is_none(), "the diff view is released");
}

/// 計算中にほかのタブを選んだら、計算が済んでもフォーカスを差分のタブへ奪わない
#[gpui_kit::test]
fn a_diff_finished_in_the_background_does_not_take_the_focus(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd");
    dispatch(cx, CompareWithClipboard);
    let view = selected_diff(&workspace, cx).expect("the diff tab is selected");
    select_tab(&workspace, cx, 1);
    cx.run_until_parked();
    assert_eq!(selected(&workspace, cx), 1);
    assert!(!view.read_with(cx, |view, _| view.is_computing()));
    let focused = cx.update(|window, cx| {
        view.read(cx)
            .listing_views()
            .iter()
            .any(|listing| listing.read(cx).has_focus(window, cx))
    });
    assert!(!focused);
    // フォーカスは選んだ文書のタブにある
    let document = cx.update(|window, cx| {
        workspace
            .read(cx)
            .selected_document()
            .is_some_and(|view| view.read(cx).has_focus(window, cx))
    });
    assert!(document);
}
