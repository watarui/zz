//! 変更箇所の印: 比べる相手と比べた、足した・変えた・消した行の印を、行番号の左の帯とルーラーに描く。
//!
//! 比べる相手は、ファイルが HEAD にあれば HEAD の中身、なければ開いた・保存した・読み直した時点のテキスト（保存済みの
//! 中身）。git の情報と HEAD の中身は `MemoryHost` に置く（`with_git_status`・`with_git_head`。置かなければ
//! リポジトリの外）。

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::{COMPUTE_DELAY, ChangeMarksDisplay, Withheld};
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::config::AppConfig;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};
use zz_core::layout::view::ChangeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::{message, open_path, open_text};
use crate::actions::{NextDiffChange, PreviousDiffChange, RevertChange};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, render};

/// `text` のファイルを、設定 `config` のテキストのタブで開く
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    config: AppConfig,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (tab, cx)
}

/// 打つのが止まるまで待ってから描く
fn pause(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
}

fn marks(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<(ChangeKind, Range<usize>)> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_change_marks())
}

fn ruler(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<ChangeKind> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).ruler_changes())
}

fn gutter_width(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).gutter_width())
        .unwrap_or_default()
}

/// 変えた行に印が付く。打つのが止まってから計算するので、すぐには出ない。ルーラーにも同じ印を出す
#[gpui_kit::test]
fn a_changed_line_is_marked_after_a_pause(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\nc\n", text_pane_config());
    keys(cx, "jx");
    render(cx);
    assert_eq!(marks(&tab, cx), []);
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
    assert_eq!(ruler(&tab, cx), [ChangeKind::Modified]);
}

/// 足した行は行の高さの印、消した所は行の境目の印
#[gpui_kit::test]
fn added_and_removed_lines_are_marked(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\nc\nd\n", text_pane_config());
    keys(cx, "ddjjonew<esc>");
    pause(cx);
    assert_eq!(
        marks(&tab, cx),
        [(ChangeKind::Removed, 0..0), (ChangeKind::Added, 3..4)]
    );
    assert_eq!(ruler(&tab, cx), [ChangeKind::Removed, ChangeKind::Added]);
}

/// 元に戻して開いた時点と同じテキストになれば、印は消える
#[gpui_kit::test]
fn undoing_the_change_clears_the_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\n", text_pane_config());
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 0..1)]);
    keys(cx, "u");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(ruler(&tab, cx), []);
}

/// 設定を切れば、帯の場所を取らず、印も出さない
#[gpui_kit::test]
fn the_setting_turns_the_strip_off(cx: &mut TestAppContext) {
    let mut off = text_pane_config();
    off.editor.change_marks = false;
    let (tab, cx) = open_file(cx, "a\nb\n", off);
    let narrow = gutter_width(&tab, cx);
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    let (on, cx) = open_file(&mut cx.cx, "a\nb\n", text_pane_config());
    assert!(gutter_width(&on, cx) > narrow);
}

/// 無題のタブは比べる相手がないので印を出さない（帯の場所は取る）
#[gpui_kit::test]
fn an_untitled_tab_has_no_marks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\nb\n");
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
}

// ---- 比べる相手を差し替える ----

/// `text` のファイルを開き、外界も返す
fn open_file_with_host<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (host, tab, cx)
}

/// 保存したら、保存した中身と比べ直すので、印は消える
#[gpui_kit::test]
fn saving_clears_the_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\n", text_pane_config());
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 0..1)]);
    keys(cx, ":w<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(ruler(&tab, cx), []);
}

/// 読み直したら（`:e!`）、読んだ中身と比べ直す（開いた時点の中身とは比べない）
#[gpui_kit::test]
fn reading_again_compares_with_the_read_text(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_file_with_host(cx, "a\nb\n");
    host.write_file("/w/a.txt", "z\nb\n");
    keys(cx, ":e!<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
}

/// 無題のタブを保存してファイルにしたら、保存した中身と比べ始める
#[gpui_kit::test]
fn saving_an_untitled_tab_starts_comparing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\nb\n");
    crate::test_support::act(cx, crate::actions::Save);
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/new.txt")));
    cx.run_until_parked();
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 0..1)]);
}

// ---- HEAD と比べる ----

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
fn in_head() -> GitInfo {
    GitInfo {
        root: PathBuf::from("/w"),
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

/// `text` のファイル `/w/a.txt` を、HEAD にあるファイル（HEAD の中身は `head`。`None` なら git が読めない）として
/// テキストのタブで開き、git の情報と HEAD の中身を読み終えるまで待つ
fn open_in_head<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    head: Option<&str>,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = MemoryHost::default()
        .with_file("/w/a.txt", text)
        .with_git_status("/w/a.txt", in_head());
    let host = Arc::new(match head {
        Some(head) => host.with_git_head("/w/a.txt", head.as_bytes()),
        None => host,
    });
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (tab, cx)
}

fn display(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ChangeMarksDisplay {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).change_marks_display())
}

/// 設定の `[editor] change_marks` を替えて、開いているタブに当てる（設定を読み直したのと同じ）
fn set_change_marks(tab: &Entity<TextTab>, on: bool, cx: &mut VisualTestContext) {
    let mut config = text_pane_config();
    config.editor.change_marks = on;
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    cx.run_until_parked();
    render(cx);
}

/// HEAD と比べた HEAD → 今: 先頭に足した行・変えた行・終わりで消した行
const HEAD: &str = "one\ntwo\nthree\nfour\n";
const NOW: &str = "zero\none\nTWO\nthree\n";

/// HEAD にあるファイルは、開いたら（打たなくても）HEAD と比べた印を出す。足した行・変えた行は行の高さ、消した所は
/// 行の境目の印。ルーラーにも同じ印を出す
#[gpui_kit::test]
fn a_file_in_head_shows_marks_against_head_when_opened(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, NOW, Some(HEAD));
    assert_eq!(
        marks(&tab, cx),
        [
            (ChangeKind::Added, 0..1),
            (ChangeKind::Modified, 2..3),
            (ChangeKind::Removed, 4..4)
        ]
    );
    assert_eq!(
        ruler(&tab, cx),
        [ChangeKind::Added, ChangeKind::Modified, ChangeKind::Removed]
    );
    assert_eq!(display(&tab, cx), ChangeMarksDisplay::Marked);
}

/// HEAD と比べているなら、保存しても印は残る（HEAD の中身は変わらない）
#[gpui_kit::test]
fn saving_a_file_in_head_keeps_the_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, HEAD, Some(HEAD));
    assert_eq!(marks(&tab, cx), []);
    keys(cx, "jccTWO<esc>");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
    keys(cx, ":w<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
}

/// 設定を切ると帯ごと印を捨て、入れ直すと HEAD の中身を読み直して出す
#[gpui_kit::test]
fn turning_the_setting_off_and_on_reads_again(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, NOW, Some(HEAD));
    set_change_marks(&tab, false, cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::Disabled)
    );
    set_change_marks(&tab, true, cx);
    assert_eq!(marks(&tab, cx).len(), 3);
    assert_eq!(display(&tab, cx), ChangeMarksDisplay::Marked);
}

/// 比べる相手（HEAD の中身）が大きいテキストの上限を超えたら、印を出さない
#[gpui_kit::test]
fn a_base_over_the_limit_shows_no_marks(cx: &mut TestAppContext) {
    let head = "x\n".repeat(LARGE_TEXT_BYTES / 2 + 1);
    let (tab, cx) = open_in_head(cx, "x\n", Some(&head));
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::LargeText)
    );
}

/// HEAD の中身を読めなかったら、印を出さない（保存済みの中身とも比べない。知らせも出さない）
#[gpui_kit::test]
fn an_unreadable_head_shows_no_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, "a\n", None);
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::Unreadable)
    );
    assert_eq!(message(&tab, cx), None);
}

// ---- まだ使えない操作 ----

/// `text` のファイルを開き、`action` を送って、出した知らせを返す
fn notice_after(cx: &mut TestAppContext, action: impl gpui_kit::Action) -> Option<String> {
    let (tab, cx) = open_file(cx, "a\nb\n", text_pane_config());
    keys(cx, "x");
    pause(cx);
    act(cx, action);
    message(&tab, cx)
}

/// パレットの「次の変更」は、テキストのタブではまだ使えないと知らせる（黙って何もしない形にしない）
#[gpui_kit::test]
fn next_change_tells_it_is_not_available_yet(cx: &mut TestAppContext) {
    assert_eq!(
        notice_after(cx, NextDiffChange).as_deref(),
        Some("Not available in this view yet: Next Change")
    );
}

/// パレットの「前の変更」も、まだ使えないと知らせる
#[gpui_kit::test]
fn previous_change_tells_it_is_not_available_yet(cx: &mut TestAppContext) {
    assert_eq!(
        notice_after(cx, PreviousDiffChange).as_deref(),
        Some("Not available in this view yet: Previous Change")
    );
}

/// パレットの「この変更を戻す」も、まだ使えないと知らせる（テキストは変えない）
#[gpui_kit::test]
fn revert_change_tells_it_is_not_available_yet(cx: &mut TestAppContext) {
    assert_eq!(
        notice_after(cx, RevertChange).as_deref(),
        Some("Not available in this view yet: Revert This Change")
    );
}
