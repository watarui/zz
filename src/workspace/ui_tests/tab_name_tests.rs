//! タブに出す名前（40 桁までに切り詰める。同じファイル名のタブには親フォルダを添える）。
//!
//! 描いた文字そのものは画面を出さないテストでは読めないので、タブに出す名前（描くときに使うのと同じ計算）と、
//! 描いたタブの幅で確かめる。名前の切り詰め方そのものは Core のテストにある。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext};

use super::{act, file, input, open, render, session, untitled};
use crate::actions::{CompareWithSaved, PreviousTab};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

const LONG: &str = "very-long-file-name.rs";
const WIDE: &str = "日本語の長いファイル名.txt";
/// 40 桁を超える名前と、それを 40 桁に切ったもの（拡張子は残す）
const TOO_LONG: &str = "quarterly-sales-report-2026-q4-draft-for-the-board-review-v3.md";
const TOO_LONG_CUT: &str = "quarterly-sales-repo…-board-review-v3.md";

/// タブバーに出ている名前の並び
fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, Workspace::tab_labels)
}

/// 描いたタブの幅（並びの `index` 番目）
fn tab_width(cx: &mut VisualTestContext, index: usize) -> Pixels {
    render(cx);
    cx.update(|window, _| window.within("tab-strip").find(index).bounds().size.width)
}

/// 40 桁に収まる名前は、選んでいてもいなくてもそのまま出す
#[gpui_kit::test]
fn names_that_fit_are_shown_as_they_are(cx: &mut TestAppContext) {
    let host = MemoryHost::default()
        .with_file("/work/very-long-file-name.rs", "")
        .with_file("/work/日本語の長いファイル名.txt", "")
        .with_file("/work/a.md", "");
    let tabs = vec![
        file(1, "/work/very-long-file-name.rs"),
        file(2, "/work/日本語の長いファイル名.txt"),
        file(3, "/work/a.md"),
    ];
    let (workspace, cx) = open(cx, &Arc::new(host), Some(session(tabs, 3)));
    assert_eq!(labels(&workspace, cx), [LONG, WIDE, "a.md"]);
}

/// 40 桁を超える名前は、選んでいてもいなくても 40 桁に切る
#[gpui_kit::test]
fn a_name_over_the_limit_is_cut_whether_selected_or_not(cx: &mut TestAppContext) {
    let path = format!("/work/{TOO_LONG}");
    let host = MemoryHost::default()
        .with_file(&path, "")
        .with_file("/work/a.md", "");
    let tabs = vec![file(1, &path), file(2, "/work/a.md")];
    let (workspace, cx) = open(cx, &Arc::new(host), Some(session(tabs, 2)));
    assert_eq!(labels(&workspace, cx), [TOO_LONG_CUT, "a.md"]);
    act(cx, PreviousTab);
    assert_eq!(labels(&workspace, cx), [TOO_LONG_CUT, "a.md"]);
}

/// 長い先頭の行は、タブバーが幅で末尾を 1 度だけ切る（40 文字に切ってからもう 1 度真ん中を切らない）。
/// 画面を作ったタブ（2）も、まだ作っていないタブ（1）も同じ
#[gpui_kit::test]
fn a_long_untitled_line_is_cut_once_at_the_end(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    // 30 文字で 60 桁の行と、50 文字で 50 桁の行
    let wide = "あ".repeat(30);
    let narrow = "a".repeat(50);
    let tabs = vec![untitled(1, &wide), untitled(2, &wide), untitled(3, &narrow)];
    let (workspace, cx) = open(cx, &host, Some(session(tabs, 2)));
    let cut_wide = format!("{}…", "あ".repeat(19));
    let cut_narrow = format!("{}…", "a".repeat(39));
    assert_eq!(
        labels(&workspace, cx),
        [cut_wide.clone(), cut_wide, cut_narrow]
    );
}

/// 差分のタブの名前は、左右を別々に短くし、間の `↔` は残す。全部（55 桁）は収まらないので、左右をそれぞれ切る。
/// 保存されているほうは名前だけを切り、拡張子と ` (saved)` を残す
#[gpui_kit::test]
fn diff_tab_names_keep_the_arrow_between_both_sides(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/work/very-long-file-name.rs", "a\n"));
    let tabs = vec![file(1, "/work/very-long-file-name.rs")];
    let (workspace, cx) = open(cx, &host, Some(session(tabs, 1)));
    input(cx, "x");
    act(cx, CompareWithSaved);
    assert_eq!(
        labels(&workspace, cx)[1],
        "very-…me.rs (saved) ↔ very-long…-name.rs"
    );
}

// ---- 同じ名前のタブの見分け ----

/// 名前に添える親フォルダの並び
fn parents(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    workspace.read_with(cx, Workspace::tab_parents)
}

/// 同じ名前のファイル 2 つ・ほかのファイル・無題のタブ（`selected` を選んでいる）
fn same_names(selected: u128) -> (Arc<MemoryHost>, Session) {
    let host = MemoryHost::default()
        .with_file("/w/src/a/mod.rs", "")
        .with_file("/w/src/b/mod.rs", "")
        .with_file("/w/src/lib.rs", "");
    let tabs = vec![
        file(1, "/w/src/a/mod.rs"),
        file(2, "/w/src/b/mod.rs"),
        file(3, "/w/src/lib.rs"),
        untitled(4, "mod.rs"),
    ];
    (Arc::new(host), session(tabs, selected))
}

/// 同じファイル名のタブには、違いが分かる親フォルダを添える。名前が 1 つだけのタブと無題のタブには添えない
#[gpui_kit::test]
fn tabs_of_the_same_file_name_show_their_parent_folders(cx: &mut TestAppContext) {
    let (host, session) = same_names(2);
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(
        labels(&workspace, cx),
        ["mod.rs", "mod.rs", "lib.rs", "mod.rs"]
    );
    let a = Some("a".to_string());
    let b = Some("b".to_string());
    assert_eq!(parents(&workspace, cx), [a, b, None, None]);
    // 添えた分だけタブが広い（同じ名前の無題のタブより）
    assert!(tab_width(cx, 0) > tab_width(cx, 3));
    // 片方（選んでいる 2 つ目）を閉じたら、残ったほうには添えない
    act(cx, crate::actions::CloseTab);
    assert_eq!(parents(&workspace, cx), [None, None, None]);
    assert_eq!(tab_width(cx, 0), tab_width(cx, 2));
}

/// 切り詰めるのは名前だけ。添えた親フォルダは 40 桁に数えず、そのまま出す
#[gpui_kit::test]
fn the_parent_folder_stays_when_the_name_is_shortened(cx: &mut TestAppContext) {
    let (first_path, second_path) = (
        format!("/w/first/{TOO_LONG}"),
        format!("/w/second/{TOO_LONG}"),
    );
    let host = MemoryHost::default()
        .with_file(&first_path, "")
        .with_file(&second_path, "")
        .with_file("/w/a.md", "");
    let tabs = vec![
        file(1, &first_path),
        file(2, &second_path),
        file(3, "/w/a.md"),
    ];
    let (workspace, cx) = open(cx, &Arc::new(host), Some(session(tabs, 3)));
    assert_eq!(labels(&workspace, cx), [TOO_LONG_CUT, TOO_LONG_CUT, "a.md"]);
    let first = Some("first".to_string());
    let second = Some("second".to_string());
    assert_eq!(parents(&workspace, cx), [first, second, None]);
}
