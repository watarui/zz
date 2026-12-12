//! Visual モードのまま、Vim の `gt` `gT` 以外の入口（Ctrl-Tab・番号のショートカット・タブバー・パレット・
//! ファイルを開いて新しいタブができる・差分のタブを開く）でタブを移っても、離れた文書は `gt` と同じく
//! Visual モードを抜ける（Normal モードで、カーソルは動かしていた側の端。戻って `gv` で選び直せる）。
//! Insert モードの `Ctrl-O` から入った Visual モードなら、Insert モードへ戻る。
//!
//! 抜けるのは選んでいるタブが替わったときだけ: 同じタブを選び直したとき・ほかのタブを閉じたときは Visual のまま。
//! `gt` の道（Core が抜けてからタブを移る）は `vim_keys_tests` の `visual_gt_ends_the_selection_and_gv_selects_it_again`。
//!
//! 表表示（CSV）のタブも同じく、離れたら表の選択をやめる（表の `gt` と同じく Normal モードで、カーソルは動かした先の
//! セル）。表の `gt` の道は `vim_keys_tests` の `table_visual_gt_selects_the_next_tab`。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::tabs::TabId;
use zz_core::vim::ModeKind;

use super::{
    act, file, input, open_path, open_with, press, selected, selected_diff, session, set_clipboard,
    tab_ids, with_vim,
};
use crate::actions::{
    CloseOtherTabs, CloseTab, CompareWithClipboard, GoToFile, NewTab, SelectTab1, SelectTab2,
};
use crate::document_view::DocumentView;
use crate::host::memory::MemoryHost;
use crate::tab_content::TabContent;
use crate::test_support::keys;
use crate::workspace::Workspace;

/// 1 つ目のタブの中身
const FIRST: &str = "abc def\nghi\n";

/// 1 行目の `b` から 2 行目の `h` まで選んだ Visual モードの選択（エディタの選択は `h` の後ろまで）
const SELECTED: Range<usize> = 1..10;

/// Visual モードを抜けたあとのカーソル（動かしていた側の端の `h`）
const HEAD: Range<usize> = 9..9;

/// `/w/a.txt`（`FIRST`）と `/w/b.txt` の 2 つのタブ。1 つ目を選び、`lvj` で Visual モードにしたところ
fn visual_in_the_first_tab(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", FIRST)
            .with_file("/w/b.txt", "b\n")
            .with_file("/w/c.txt", "c\n"),
    );
    let tabs = vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), with_vim());
    keys(cx, "lvj");
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Visual, SELECTED));
    (workspace, cx)
}

/// タブ `id` の文書の画面
fn document(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: u128,
) -> Entity<DocumentView> {
    workspace
        .read_with(cx, |workspace, _| {
            workspace
                .content(TabId::new(id))
                .and_then(TabContent::document)
                .cloned()
        })
        .expect("the tab shows a document")
}

/// タブ `id` の文書の Vim のモードと、エディタの選択
fn state(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: u128,
) -> (ModeKind, Range<usize>) {
    let view = document(workspace, cx, id);
    view.read_with(cx, |view, cx| {
        (view.vim_mode(), view.editor().read(cx).selected_range())
    })
}

/// 1 つ目のタブから `leave` で離れる。離れた文書は Visual モードを抜けている（カーソルは動かしていた側の端）。
/// 戻って `gv` を打つと、同じ範囲を選び直す
fn leaving_ends_the_selection(cx: &mut TestAppContext, leave: impl FnOnce(&mut VisualTestContext)) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    leave(cx);
    assert_ne!(selected(&workspace, cx), 1);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Normal, HEAD));
    act(cx, SelectTab1);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Normal, HEAD));
    keys(cx, "gv");
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Visual, SELECTED));
}

#[gpui_kit::test]
fn ctrl_tab_ends_the_selection_of_the_tab_left(cx: &mut TestAppContext) {
    leaving_ends_the_selection(cx, |cx| press(cx, "ctrl-tab"));
}

#[gpui_kit::test]
fn a_number_shortcut_ends_the_selection_of_the_tab_left(cx: &mut TestAppContext) {
    leaving_ends_the_selection(cx, |cx| act(cx, SelectTab2));
}

#[gpui_kit::test]
fn clicking_another_tab_ends_the_selection_of_the_tab_left(cx: &mut TestAppContext) {
    leaving_ends_the_selection(cx, |cx| {
        cx.update(|window, cx| window.within("tab-strip").click(1, cx));
        cx.run_until_parked();
    });
}

#[gpui_kit::test]
fn choosing_an_open_file_in_the_palette_ends_the_selection_of_the_tab_left(
    cx: &mut TestAppContext,
) {
    leaving_ends_the_selection(cx, |cx| {
        act(cx, GoToFile);
        input(cx, "b.txt");
        press(cx, "enter");
    });
}

#[gpui_kit::test]
fn opening_a_file_in_a_new_tab_ends_the_selection_of_the_tab_left(cx: &mut TestAppContext) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    open_path(&workspace, cx, "/w/c.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Normal, HEAD));
}

#[gpui_kit::test]
fn a_new_tab_ends_the_selection_of_the_tab_left(cx: &mut TestAppContext) {
    leaving_ends_the_selection(cx, |cx| act(cx, NewTab));
}

/// Insert モードの `Ctrl-O` から入った Visual モードのままタブを移ると、離れた文書は Esc で抜けたときと同じく
/// Insert モードへ戻る（モードの表示に `(insert)` を残さない。カーソルは動かしていた側の端）。戻って打つ字は
/// 本文に入り、抜ける Esc までが 1 段で元に戻る（Neovim の `li<C-o>vj<Esc>X Y<Esc>u` と同じ）。打つ字は、
/// 打鍵の自動のつながりでは 2 段に切れる `X Y`（空白のあとの語の始まり）で、Insert モードの 1 段を確かめる
#[gpui_kit::test]
fn leaving_visual_mode_entered_with_ctrl_o_returns_to_insert_mode(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", FIRST)
            .with_file("/w/b.txt", "b\n"),
    );
    let tabs = vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), with_vim());
    keys(cx, "li<c-o>vj");
    let view = document(&workspace, cx, 1);
    let pending =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.vim_pending_keys());
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Visual, SELECTED));
    assert_eq!(pending(cx), "(insert)");
    press(cx, "ctrl-tab");
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Insert, HEAD));
    assert_eq!(pending(cx), "");
    act(cx, SelectTab1);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Insert, HEAD));
    keys(cx, "X Y<esc>");
    let text = |cx: &mut VisualTestContext| view.read_with(cx, DocumentView::text);
    assert_eq!(&*text(cx), "abc def\ngX Yhi\n");
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Normal, 11..11));
    keys(cx, "u");
    assert_eq!(&*text(cx), FIRST);
}

/// 差分のタブを開いて移っても抜ける
#[gpui_kit::test]
fn opening_a_diff_tab_ends_the_selection_of_the_tab_left(cx: &mut TestAppContext) {
    leaving_ends_the_selection(cx, |cx| {
        set_clipboard(cx, "abc\n");
        act(cx, CompareWithClipboard);
    });
}

/// 差分の一覧の Visual モードも、ほかのタブへ移ったら抜ける（`gt` と同じ）
#[gpui_kit::test]
fn leaving_a_diff_tab_ends_the_selection_of_its_listing(cx: &mut TestAppContext) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    set_clipboard(cx, "abc\nxyz\n");
    act(cx, CompareWithClipboard);
    let diff = selected(&workspace, cx);
    let listing = selected_diff(&workspace, cx)
        .and_then(|view| view.read_with(cx, |view, _| view.listing_views().first().cloned()))
        .expect("the diff is listed");
    let mode = |cx: &mut VisualTestContext| listing.read_with(cx, |view, _| view.vim_mode());
    keys(cx, "vj");
    assert_eq!(mode(cx), ModeKind::Visual);
    act(cx, SelectTab1);
    assert_eq!(mode(cx), ModeKind::Normal);
    let selection = listing.read_with(cx, |view, cx| view.editor().read(cx).selected_range());
    assert!(selection.is_empty(), "{selection:?}");
    // 戻っても Normal モードのまま
    press(cx, "ctrl-tab");
    assert_eq!(selected(&workspace, cx), diff);
    assert_eq!(mode(cx), ModeKind::Normal);
}

/// 同じタブを選び直しても、タブは替わらないので Visual モードのまま
#[gpui_kit::test]
fn selecting_the_same_tab_again_keeps_the_selection(cx: &mut TestAppContext) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    act(cx, SelectTab1);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Visual, SELECTED));
}

/// ほかのタブを閉じても、選んでいるタブは替わらないので Visual モードのまま
#[gpui_kit::test]
fn closing_the_other_tabs_keeps_the_selection(cx: &mut TestAppContext) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    act(cx, CloseOtherTabs);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Visual, SELECTED));
}

/// Visual モードのまま選んでいるタブを閉じると、隣のタブが選ばれ、そのタブはそのまま使える
#[gpui_kit::test]
fn closing_the_selected_tab_in_visual_mode_selects_the_next_one(cx: &mut TestAppContext) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_eq!(state(&workspace, cx, 2), (ModeKind::Normal, 0..0));
    keys(cx, "v");
    assert_eq!(state(&workspace, cx, 2), (ModeKind::Visual, 0..1));
}

// ---- 表表示（CSV）のタブ ----

/// 表で開く CSV の中身（3 列 4 行）
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n";

/// `/w/a.txt` と `/w/b.txt` のタブ（`a` を選んでいる）のあとに CSV を表で開き（並びは `a` 表 `b`）、表のカーソルを
/// 2 行目の 2 列目に動かしてから、`select` で選ぶ。選んだ表のモードが `mode` になったことを確かめて、表の画面を返す
fn table_selected_with<'a>(
    cx: &'a mut TestAppContext,
    select: &str,
    mode: &str,
) -> (
    Entity<Workspace>,
    Entity<DocumentView>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "a\n")
            .with_file("/w/b.txt", "b\n")
            .with_file("/w/t.csv", TABLE),
    );
    let tabs = vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), with_vim());
    open_path(&workspace, cx, "/w/t.csv");
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    assert_eq!(selected(&workspace, cx), 3);
    let table = document(&workspace, cx, 3);
    keys(cx, "jl");
    assert_eq!(
        table_state(&table, cx),
        ("mode=Normal".into(), "table=1:1".into())
    );
    keys(cx, select);
    assert_eq!(
        table_state(&table, cx),
        (mode.into(), "table=2:1".into()),
        "{select}"
    );
    (workspace, table, cx)
}

/// 表のモードとカーソル（`summary` の `mode=` と `table=行:列`）
fn table_state(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, String) {
    let summary = view.read_with(cx, DocumentView::summary);
    let word = |prefix: &str| {
        summary
            .split_whitespace()
            .find(|word| word.starts_with(prefix))
            .unwrap_or_default()
            .to_string()
    };
    (word("mode="), word("table="))
}

/// 表で `select` と選んでから `leave` で離れると、表は選択をやめている（Normal モードで、カーソルは動かした先の
/// セル）。戻っても Normal モードのままで、`j` は選択を広げずにカーソルだけを動かす
fn leaving_ends_the_table_selection(
    cx: &mut TestAppContext,
    select: &str,
    mode: &str,
    leave: impl FnOnce(&mut VisualTestContext),
) {
    let (workspace, table, cx) = table_selected_with(cx, select, mode);
    leave(cx);
    assert_ne!(selected(&workspace, cx), 3);
    assert_eq!(
        table_state(&table, cx),
        ("mode=Normal".into(), "table=2:1".into())
    );
    act(cx, SelectTab2);
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(
        table_state(&table, cx),
        ("mode=Normal".into(), "table=2:1".into())
    );
    keys(cx, "j");
    assert_eq!(
        table_state(&table, cx),
        ("mode=Normal".into(), "table=3:1".into())
    );
}

/// 行ごとの選択（`V`）のまま Ctrl-Tab で移る
#[gpui_kit::test]
fn ctrl_tab_ends_the_row_selection_of_the_table_left(cx: &mut TestAppContext) {
    leaving_ends_the_table_selection(cx, "Vj", "mode=VisualLine", |cx| press(cx, "ctrl-tab"));
}

/// セルの矩形の選択（`v`）のまま、タブバーでほかのタブを押して移る
#[gpui_kit::test]
fn clicking_another_tab_ends_the_cell_selection_of_the_table_left(cx: &mut TestAppContext) {
    leaving_ends_the_table_selection(cx, "vj", "mode=Visual", |cx| {
        cx.update(|window, cx| window.within("tab-strip").click(0, cx));
        cx.run_until_parked();
    });
}

/// 同じタブを選び直しても、タブは替わらないので表の選択はそのまま
#[gpui_kit::test]
fn selecting_the_same_table_tab_again_keeps_the_table_selection(cx: &mut TestAppContext) {
    let (workspace, table, cx) = table_selected_with(cx, "Vj", "mode=VisualLine");
    act(cx, SelectTab2);
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(
        table_state(&table, cx),
        ("mode=VisualLine".into(), "table=2:1".into())
    );
}

/// `gt` 以外で離れても、`gt` と同じく上下に動くときの列を保つ（`vj$` で移り、戻って `k` を打つと行末へ）
#[gpui_kit::test]
fn leaving_by_ctrl_tab_keeps_the_column_like_gt(cx: &mut TestAppContext) {
    let (workspace, cx) = visual_in_the_first_tab(cx);
    keys(cx, "$");
    press(cx, "ctrl-tab");
    act(cx, SelectTab1);
    keys(cx, "k");
    assert_eq!(state(&workspace, cx, 1), (ModeKind::Normal, 6..6));
}
