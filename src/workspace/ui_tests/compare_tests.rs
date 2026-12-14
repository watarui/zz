//! 比較: 選んでいるタブ（変更後）をほかのもの（変更前）と比べて、差分のタブを開く。
//!
//! 差分ビューアの中の切り替え（並べ方・向き・折り返し）は `diff_view::ui_tests` にある。
//! ここでは、何と比べるか・比べられないときの知らせ・差分のタブとしての動きを確かめる。
//!
//! HEAD との比較で開くところは `git_tests` にある（`HEAD` の中身は `MemoryHost` から渡す）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::{DiffInput, DiffLayout};
use zz_core::app::tab_title::SideTitle;
use zz_core::app::tabs::TabId;

use super::{
    act, diff_highlights, file, input, last_notice, notices_shown, open, open_path, open_vim,
    open_with, press, reload_settings, select_tab, selected, selected_diff, session, set_clipboard,
    tab_ids, untitled, wait_for_persist, without_vim,
};
use crate::actions::{
    CloseTab, CompareWithClipboard, CompareWithFile, CompareWithHead, CompareWithSaved,
    ReopenClosedTab, ToggleSearchEverywhere,
};
use crate::host::memory::MemoryHost;
use crate::registry::Compare;
use crate::test_support::{LogLine, capture_log, click};
use crate::workspace::Workspace;

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.into(),
        text: text.into(),
    }
}

/// 版の目印（`version`）を添えた名前の片側
fn versioned(name: &str, version: &str, text: &str) -> DiffInput {
    DiffInput {
        title: SideTitle::versioned(name, version),
        text: text.into(),
    }
}

/// 選んでいる差分のタブの、変更前と変更後
fn compared(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(DiffInput, DiffInput)> {
    let view = selected_diff(workspace, cx)?;
    Some(view.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    }))
}

/// 比べる相手にできるほかのタブ（ID と名前）
fn others(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(u128, String)> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .other_documents(cx)
            .into_iter()
            .map(|(id, title)| (id.get(), title))
            .collect()
    })
}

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

// ---- 保存されているファイル ----

#[gpui_kit::test]
fn comparing_with_the_saved_file_shows_unsaved_edits_in_a_new_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 3);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (saved)", "alpha\n"));
    assert_eq!(new, side("a.txt", "xalpha\n"));
}

/// 差分のタブは、比べたタブのすぐ右に開く
#[gpui_kit::test]
fn the_diff_tab_opens_right_after_the_compared_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = session(
        vec![untitled(1, ""), file(2, "/w/a.txt"), untitled(3, "")],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4, 3]);
    assert_eq!(selected(&workspace, cx), 4);
}

#[gpui_kit::test]
fn an_untitled_tab_cannot_be_compared_with_a_saved_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "memo")], 1)));
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot compare: the tab has not been saved")
    );
}

#[gpui_kit::test]
fn a_saved_file_that_is_gone_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    host.remove_file("/w/a.txt");
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    let message = last_notice(&workspace, cx).unwrap_or_default();
    assert!(message.starts_with("Cannot read /w/a.txt: "), "{message}");
}

// ---- 最後のコミット（HEAD） ----

#[gpui_kit::test]
fn an_untitled_tab_cannot_be_compared_with_head(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "memo")], 1)));
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot compare: the tab has not been saved")
    );
}

/// git が HEAD を読めなければ（`HEAD` にないファイル）、理由を知らせてタブは開かない
#[gpui_kit::test]
fn a_head_that_git_cannot_read_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithHead);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    let message = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        message.starts_with("Cannot compare with HEAD: "),
        "{message}"
    );
}

// ---- クリップボード ----

/// クリップボードの改行（CRLF・CR）は LF にそろえて比べる（テキストは LF で持つので、そろえないと全行が違って見える）
#[gpui_kit::test]
fn comparing_with_the_clipboard_reads_its_text_with_lf_line_endings(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd\r\nx\ry");
    act(cx, CompareWithClipboard);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("Clipboard", "abd\nx\ny"));
    assert_eq!(new, side("abc", "abc"));
}

#[gpui_kit::test]
fn an_empty_clipboard_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("No text on the clipboard")
    );
}

// ---- ほかのタブ ----

/// パレットの「比べる」からほかのタブを選ぶと、そのタブの保存していない中身と比べる
#[gpui_kit::test]
fn comparing_with_another_tab_uses_its_unsaved_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, "first memo"), untitled(2, "second memo")],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, ToggleSearchEverywhere);
    input(cx, ">compare with tab");
    press(cx, "enter");
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("first memo", "first memo"));
    assert_eq!(new, side("second memo", "second memo"));
}

/// 比べる相手に並べるのは、選んでいるタブ以外の文書のタブ（差分のタブは並べない）
#[gpui_kit::test]
fn tabs_offered_for_comparison_are_the_other_documents(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, "first memo"), untitled(2, "second memo")],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(others(&workspace, cx), [(1, "first memo".to_string())]);
    set_clipboard(cx, "x");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    // 差分のタブを選んでいるときは、文書のタブがどれも相手になる
    assert_eq!(
        others(&workspace, cx),
        [
            (1, "first memo".to_string()),
            (2, "second memo".to_string())
        ]
    );
    select_tab(&workspace, cx, 1);
    assert_eq!(others(&workspace, cx), [(2, "second memo".to_string())]);
}

// ---- 選んだファイル ----

/// 比べるファイルを 1 つだけ尋ね、選んだファイルを変更前にして比べる
#[gpui_kit::test]
fn comparing_with_a_chosen_file_asks_for_one_file(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithFile);
    assert!(cx.did_prompt_for_paths());
    let mut asked = None;
    cx.simulate_path_prompt_response(|options| {
        asked = Some((options.files, options.directories, options.multiple));
        Some(vec![PathBuf::from("/w/b.txt")])
    });
    cx.run_until_parked();
    // ファイルを 1 つ（フォルダは選ばせない）
    assert_eq!(asked, Some((true, false, false)));
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("b.txt", "beta\n"));
    assert_eq!(new, side("a.txt", "alpha\n"));
}

#[gpui_kit::test]
fn cancelling_the_file_dialog_compares_nothing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithFile);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
}

#[gpui_kit::test]
fn a_chosen_file_that_cannot_be_read_is_reported_instead_of_compared(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CompareWithFile);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/w/missing.txt")]));
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    let message = last_notice(&workspace, cx).unwrap_or_default();
    assert!(
        message.starts_with("Cannot read /w/missing.txt: "),
        "{message}"
    );
}

// ---- 差分のタブ ----

/// 差分のタブを選んでいるときは、比べる操作は何もしない（比べるのは文書のタブ）
#[gpui_kit::test]
fn nothing_is_compared_while_a_diff_tab_is_selected(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_clipboard_diff(cx, &host);
    act(cx, CompareWithClipboard);
    act(cx, CompareWithSaved);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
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

/// 保存されているファイルは裏で読み（大きいファイルでも画面を止めない）、読めてから差分のタブを開く
#[gpui_kit::test]
fn the_saved_file_is_read_in_the_background(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    dispatch(cx, CompareWithSaved);
    assert_eq!(
        tab_ids(&workspace, cx),
        [1, 2],
        "読み終えるまでタブは開かない"
    );
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    let (old, _) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, versioned("a.txt", " (saved)", "alpha\n"));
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

// ---- CSV / TSV どうしは、行の中の変わった所をセルごとに ----

const OLD_CSV: &str = "id,name,city\n1,alice,tokyo\n";
const NEW_CSV: &str = "id,name,city\n1,alike,tokyo\n";

/// 2 つのファイルを開き、`new`（選んでいるタブ）を `old` のタブと比べたときに強調する文字列
fn highlights_between_tabs(
    cx: &mut TestAppContext,
    (old, old_text): (&str, &str),
    (new, new_text): (&str, &str),
) -> Vec<String> {
    let host = Arc::new(
        MemoryHost::default()
            .with_file(old, old_text)
            .with_file(new, new_text),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, old);
    open_path(&workspace, cx, new);
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.compare(Compare::Tab(TabId::new(2)), window, cx);
        });
    });
    cx.run_until_parked();
    diff_highlights(&workspace, cx)
}

/// CSV のタブどうしを比べると、変わったセルを丸ごと強調する
#[gpui_kit::test]
fn comparing_csv_tabs_highlights_whole_cells(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.csv", OLD_CSV), ("/w/new.csv", NEW_CSV)),
        ["alice", "alike"]
    );
}

/// 列を足した行は、足したセルと区切り文字だけを強調する（後ろのセルは強調しない）
#[gpui_kit::test]
fn comparing_csv_tabs_highlights_only_an_added_column(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(
            cx,
            ("/w/old.csv", "id,name,city\n1,alice,tokyo\n"),
            ("/w/new.csv", "id,name,age,city\n1,alice,30,tokyo\n"),
        ),
        ["age,", "30,"]
    );
}

/// TSV のタブどうしも、セル（タブ区切り）ごと
#[gpui_kit::test]
fn comparing_tsv_tabs_highlights_whole_cells(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(
            cx,
            ("/w/old.tsv", "id\tname\n1\talice\n"),
            ("/w/new.tsv", "id\tname\n1\talike\n"),
        ),
        ["alice", "alike"]
    );
}

/// ふつうのテキストどうしは、今までどおり文字ごと（中身が CSV の形でも）
#[gpui_kit::test]
fn comparing_text_tabs_highlights_characters(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.txt", OLD_CSV), ("/w/new.txt", NEW_CSV)),
        ["c", "k"]
    );
}

/// 片方がふつうのテキストなら、文字ごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_a_text_tab_highlights_characters(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.txt", OLD_CSV), ("/w/new.csv", NEW_CSV)),
        ["c", "k"]
    );
}

/// 区切り文字が違う 2 つも、文字ごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_a_tsv_tab_highlights_characters(cx: &mut TestAppContext) {
    assert_eq!(
        highlights_between_tabs(cx, ("/w/old.tsv", OLD_CSV), ("/w/new.csv", NEW_CSV)),
        ["c", "k"]
    );
}

/// 保存されているファイルとの比較: CSV のタブなら、相手も同じファイルなのでセルごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_its_saved_file_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", OLD_CSV));
    let mut config = without_vim();
    // テキストで開いて、先頭に 1 文字打つ
    config.csv.table = false;
    let (workspace, cx) = open_with(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.csv");
    input(cx, "x");
    act(cx, CompareWithSaved);
    cx.run_until_parked();
    assert_eq!(diff_highlights(&workspace, cx), ["id", "xid"]);
}

/// 保存されているファイルとの比較は、同じファイルの別の版なので、タブの言語で決める:
/// 拡張子が `.txt` でも、タブの言語を CSV にしていればセルごと
#[gpui_kit::test]
fn comparing_a_tab_set_to_csv_with_its_saved_file_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", OLD_CSV));
    let mut config = without_vim();
    config.csv.table = false;
    let (workspace, cx) = open_with(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    super::set_language(&workspace, cx, "CSV");
    input(cx, "x");
    act(cx, CompareWithSaved);
    cx.run_until_parked();
    assert_eq!(diff_highlights(&workspace, cx), ["id", "xid"]);
}

/// 逆に、`.csv` のタブの言語をふつうのテキストにしていれば、保存されているファイルとの比較も文字ごと
#[gpui_kit::test]
fn comparing_a_csv_file_set_to_plain_text_with_its_saved_file_highlights_characters(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", OLD_CSV));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.csv");
    super::set_language(&workspace, cx, "Plain Text");
    input(cx, "x");
    act(cx, CompareWithSaved);
    cx.run_until_parked();
    assert_eq!(diff_highlights(&workspace, cx), ["x"]);
}

/// 選んだファイルとの比較: どちらも CSV ならセルごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_a_chosen_csv_file_highlights_whole_cells(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/old.csv", OLD_CSV)
            .with_file("/w/new.csv", NEW_CSV),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/new.csv");
    act(cx, CompareWithFile);
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/w/old.csv")]));
    cx.run_until_parked();
    assert_eq!(diff_highlights(&workspace, cx), ["alice", "alike"]);
}

/// クリップボードには言語がないので、CSV のタブと比べても文字ごと
#[gpui_kit::test]
fn comparing_a_csv_tab_with_the_clipboard_highlights_characters(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/new.csv", NEW_CSV));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/new.csv");
    set_clipboard(cx, OLD_CSV);
    act(cx, CompareWithClipboard);
    cx.run_until_parked();
    assert_eq!(diff_highlights(&workspace, cx), ["c", "k"]);
}

// ---- ログ ----

/// 捕まえた行のうち、debug の `diff.` の行
fn diff_lines(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.level == log::Level::Debug && line.text.starts_with("diff."))
        .map(|line| line.text.clone())
        .collect()
}

/// 差分を開いたこと（変更前の種類と、行の中を比べる細かさ）と、計算し終えたこと（増えた行・減った行・変更の
/// まとまりの数・打ち切ったか）を debug の行に書く。名前と中身は書かない
#[gpui_kit::test]
fn opening_and_computing_a_diff_are_logged(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.csv", "id,name\n1,alice\n")
            .with_file("/w/b.txt", "beta\n")
            .with_git_head("/w/a.csv", b"id,name\n1,alike\n2,bob\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.csv");
    let saved = capture_log(|| {
        act(cx, CompareWithSaved);
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&saved),
        [
            "diff.opened old=saved granularity=cells",
            "diff.computed added=0 removed=0 hunks=0 partial_marks=false",
        ]
    );
    select_tab(&workspace, cx, 2);
    let head = capture_log(|| {
        act(cx, CompareWithHead);
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&head),
        [
            "diff.opened old=head granularity=cells",
            "diff.computed added=1 removed=2 hunks=1 partial_marks=false",
        ]
    );
    select_tab(&workspace, cx, 2);
    set_clipboard(cx, "x");
    let clipboard = capture_log(|| {
        act(cx, CompareWithClipboard);
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&clipboard).first().map(String::as_str),
        Some("diff.opened old=clipboard granularity=characters")
    );
    select_tab(&workspace, cx, 2);
    let file = capture_log(|| {
        act(cx, CompareWithFile);
        cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/w/b.txt")]));
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&file).first().map(String::as_str),
        Some("diff.opened old=file granularity=characters")
    );
    select_tab(&workspace, cx, 2);
    let tab = capture_log(|| {
        cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.compare(Compare::Tab(TabId::new(1)), window, cx);
            });
        });
        cx.run_until_parked();
    });
    assert_eq!(
        diff_lines(&tab).first().map(String::as_str),
        Some("diff.opened old=tab granularity=characters")
    );
    for line in saved
        .iter()
        .chain(&head)
        .chain(&clipboard)
        .chain(&file)
        .chain(&tab)
    {
        if line.text.starts_with("diff.") {
            assert!(
                !["alice", "beta", "a.csv", "b.txt"]
                    .iter()
                    .any(|text| line.text.contains(text)),
                "{line:?}"
            );
        }
    }
}
