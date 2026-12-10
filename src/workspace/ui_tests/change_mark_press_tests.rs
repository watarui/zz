//! 変更箇所の印を押す: 行番号の左の帯の印を押すと、印と同じ相手（保存されているファイルか HEAD）との差分のタブを
//! 新しく開き、計算が済んだら、その変更の頭（上下の一覧では消した行の頭）にカーソルを置く。元のタブのカーソルは
//! 動かさない。
//!
//! 押した所から当たる印を探すこと・印のない行や行番号の上では頼まないこと・押してもカーソルや選択が動かないことは、
//! `document_view` の `ui_tests::change_marks` にある。

use std::sync::Arc;

use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::app::diff::LineKind;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};
use zz_core::vim::ModeKind;

use super::{open_path, open_with, selected, selected_diff, tab_ids, with_vim};
use crate::document_view::DocumentView;
use crate::host::memory::MemoryHost;
use crate::test_support::{LogLine, act, capture_log, keys, render};
use crate::workspace::Workspace;
use crate::workspace::actions::SelectTab2;

/// 保存済みの中身
const SAVED: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
/// [`SAVED`] の 2 行目を変え、5 行目と終わりの 9 行目を消したもの。印は `X` の行・`6` の行の上・終わり
const EDITED: &str = "1\nX\n3\n4\n6\n7\n8\n";

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
fn in_head() -> GitInfo {
    GitInfo {
        root: "/w".into(),
        head: Head::Branch("main".to_string()),
        file: FileStatus::Unmodified,
        last_commit: Some(Commit {
            hash: "abc1234".to_string(),
            author: "Alice".to_string(),
            when: "2 days ago".to_string(),
            subject: "Add lines".to_string(),
        }),
    }
}

/// 選んでいる文書のタブ
fn document(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<DocumentView> {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .selected_document()
            .cloned()
            .expect("a document tab is selected")
    })
}

/// 文書のタブの、帯の `row` 行目（0 始まり）の上半分を押す
fn click_strip(view: &Entity<DocumentView>, row: usize, cx: &mut VisualTestContext) {
    render(cx);
    let at = view.read_with(cx, |view, cx| view.change_mark_point(row, cx));
    cx.simulate_click(at.expect("the strip is laid out"), Modifiers::none());
    cx.run_until_parked();
}

/// 選んでいる差分のタブの、カーソルのある一覧の行の種類と、変更前・変更後の行番号（左右なら側ごと）
fn diff_cursor(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(LineKind, Option<usize>, Option<usize>)> {
    let view = selected_diff(workspace, cx).expect("a diff tab is selected");
    view.read_with(cx, |view, cx| {
        view.listing_views()
            .iter()
            .map(|listing| {
                let listing = listing.read(cx);
                let lines = listing.listing_lines().unwrap_or_default();
                let line = &lines[listing.cursor_row(cx)];
                (line.kind, line.old, line.new)
            })
            .collect()
    })
}

/// 押したこと・差分を開いたことのログ（debug の `change_marks.pressed` と `diff.opened`）
fn pressed_and_opened(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.level == log::Level::Debug)
        .filter(|line| {
            line.text.starts_with("change_marks.pressed") || line.text.starts_with("diff.opened")
        })
        .map(|line| line.text.clone())
        .collect()
}

/// git の外のファイルを Vim で [`EDITED`] にして、印を計算し終えたところ（タブは 1 が始めの無題、2 がこのファイル）
fn edited_outside_git(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", SAVED));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    keys(cx, "jrX3jddGddgg");
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    (workspace, cx)
}

/// git の外のファイルの印を押すと、保存されているファイルとの差分のタブを開き、その変更の頭へ: 変えた行は消した
/// 行の頭、途中で消した所と終わりで消した所は、消した行の頭。元のタブのカーソルは動かない
#[gpui_kit::test]
fn clicking_a_mark_opens_the_diff_with_the_saved_file_at_the_change(cx: &mut TestAppContext) {
    let (workspace, cx) = edited_outside_git(cx);
    keys(cx, "6G");
    let view = document(&workspace, cx);
    let cursor = view.read_with(cx, DocumentView::cursor_row);
    let logged = capture_log(|| click_strip(&view, 1, cx));
    assert_eq!(
        pressed_and_opened(&logged),
        [
            "change_marks.pressed line=2 with=saved",
            "diff.opened old=saved granularity=characters",
        ]
    );
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(
        diff_cursor(&workspace, cx),
        [(LineKind::Removed, Some(2), None)]
    );
    assert_eq!(view.read_with(cx, DocumentView::cursor_row), cursor);
    // `6` の行の上で消した所（`6` の行の上半分）と、終わりで消した所（後ろの空の行の上半分）
    for (row, removed) in [(4, 5), (7, 9)] {
        act(cx, SelectTab2);
        click_strip(&view, row, cx);
        assert_eq!(
            diff_cursor(&workspace, cx),
            [(LineKind::Removed, Some(removed), None)],
            "{row} 行目"
        );
        assert_eq!(view.read_with(cx, DocumentView::cursor_row), cursor);
    }
    // 押すたびに新しいタブ（元のタブのすぐ右に開く）
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 5, 4, 3]);
}

/// HEAD にあるファイルの印を押すと、HEAD との差分のタブを開く
#[gpui_kit::test]
fn clicking_a_mark_of_a_file_in_head_opens_the_diff_with_head(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", EDITED)
            .with_git_status("/w/a.txt", in_head())
            .with_git_head("/w/a.txt", SAVED.as_bytes()),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    let view = document(&workspace, cx);
    let logged = capture_log(|| click_strip(&view, 1, cx));
    assert_eq!(
        pressed_and_opened(&logged),
        [
            "change_marks.pressed line=2 with=head",
            "diff.opened old=head granularity=characters",
        ]
    );
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(
        diff_cursor(&workspace, cx),
        [(LineKind::Removed, Some(2), None)]
    );
    assert_eq!(view.read_with(cx, DocumentView::cursor_row), 0);
}

/// Visual モードで印を押しても、差分のタブを開く。離れた元のタブは、ほかの入口で差分のタブを開いたときと同じく
/// Visual モードを抜けて Normal モードになる（カーソルは動かしていた側の端）。戻って `gv` で選び直せる
#[gpui_kit::test]
fn clicking_a_mark_in_visual_mode_leaves_visual_mode_like_other_ways_out(cx: &mut TestAppContext) {
    let (workspace, cx) = edited_outside_git(cx);
    keys(cx, "5GVj");
    let view = document(&workspace, cx);
    let state = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.vim_mode(), view.editor().read(cx).selected_range())
        })
    };
    let (mode, chosen) = state(&view, cx);
    assert_eq!(mode, ModeKind::VisualLine);
    click_strip(&view, 1, cx);
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(state(&view, cx), (ModeKind::Normal, 10..10));
    act(cx, SelectTab2);
    assert_eq!(state(&view, cx), (ModeKind::Normal, 10..10));
    keys(cx, "gv");
    assert_eq!(state(&view, cx), (ModeKind::VisualLine, chosen));
}
