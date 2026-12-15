//! ステータスバー: 文書の画面と同じく、モード・位置・選択の要約・打ちかけのキーと知らせ・改行コードなどを出し、
//! 右側のメニューで選んだものは付帯情報に渡す

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::status_notice::Severity;
use zz_core::encoding::LineEnding;

use super::super::TextTab;
use super::super::status_bar::{NEW_FILE_ID, POSITION_ID, SUMMARY_ID};
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_file, untitled_session};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::status_parts::MODE_BADGE_ID;
use crate::test_support::{act, keys, render};

fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

fn selection_summary(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    tab.read_with(cx, TextTab::selection_summary)
}

fn status_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, cx| tab.status_line(cx).0)
}

/// ステータスバーを、モード表示・位置・改行コードのメニューと一緒に描く
#[gpui_kit::test]
fn the_status_bar_is_drawn(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx, "abc\n");
    assert!(drawn(cx, MODE_BADGE_ID));
    assert!(drawn(cx, POSITION_ID));
    assert!(drawn(cx, "line-ending"));
    assert!(drawn(cx, "encoding"));
    assert!(drawn(cx, "language"));
    assert!(drawn(cx, "read-only"));
    assert!(drawn(cx, "wrap"));
}

/// 位置は `行:列`（どちらも 1 始まり、列はタブを次のタブの位置まで進めて数える）
#[gpui_kit::test]
fn the_position_follows_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n\tde\n");
    assert_eq!(position(&tab, cx), "1:1");
    keys(cx, "jl");
    assert_eq!(position(&tab, cx), "2:5", "{}", summary(&tab, cx));
}

/// 選んでいる間だけ選択の要約を出す
#[gpui_kit::test]
fn selecting_text_shows_the_selection_summary(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "hello world\nsecond\n");
    assert_eq!(selection_summary(&tab, cx), None);
    assert!(!drawn(cx, SUMMARY_ID));
    keys(cx, "ve");
    assert_eq!(selection_summary(&tab, cx).as_deref(), Some("5 characters"));
    assert!(drawn(cx, SUMMARY_ID));
}

/// 描き直しても、テキストとカーソル・選択が同じなら、位置と選択の要約を数え直さない
#[gpui_kit::test]
fn redrawing_does_not_count_again(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "hello world\n");
    keys(cx, "ve");
    let counted = |cx: &mut VisualTestContext| {
        tab.read_with(cx, |tab, _| {
            (tab.status.position.counted(), tab.status.summary.counted())
        })
    };
    let before = counted(cx);
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    assert_eq!(counted(cx), before);
    keys(cx, "l");
    let after = counted(cx);
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "{after:?} {before:?}"
    );
}

/// 矩形選択の間は、選択の要約を出さない
#[gpui_kit::test]
fn block_selection_hides_the_selection_summary(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\ndef\n");
    keys(cx, "<c-v>jl");
    assert_eq!(selection_summary(&tab, cx), None, "{}", summary(&tab, cx));
}

/// 打ちかけのキーを、モード表示の右に出す（`:` は、パレットの入力欄に見えているので出さない）
#[gpui_kit::test]
fn pending_keys_are_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    keys(cx, "2d");
    assert_eq!(status_line(&tab, cx), "2d");
    keys(cx, "<esc>:se");
    assert_eq!(status_line(&tab, cx), "");
}

/// マクロを記録している間は、そう出す
#[gpui_kit::test]
fn recording_a_macro_is_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    keys(cx, "qa");
    assert_eq!(status_line(&tab, cx), "Recording @a");
}

/// 読み取り専用の切り替えを押すと、読み取り専用になる
#[gpui_kit::test]
fn clicking_the_read_only_icon_makes_the_tab_read_only(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    cx.update(|window, cx| window.click("read-only", cx));
    cx.run_until_parked();
    assert!(tab.read_with(cx, |tab, _| tab.is_read_only()));
}

/// 改行コードのメニューで選んだ改行コードを付帯情報に渡し、保存するとその改行コードで書く
#[gpui_kit::test]
fn the_line_ending_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "a\nb\n", text_pane_config());
    let crlf = LineEnding::ALL
        .iter()
        .position(|ending| *ending == LineEnding::Crlf)
        .unwrap();
    cx.update(|window, cx| window.click("line-ending", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(crlf, cx));
    cx.run_until_parked();
    assert!(
        tab.read_with(cx, |tab, _| tab.has_unsaved_changes()),
        "ファイルと違う形になったので、保存し直す"
    );
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\n".to_vec()));
}

/// 知らせは、描いてからしばらくしたら消す（いつ消すかは Core が決める。文書の画面と同じ）
#[gpui_kit::test]
fn a_notice_goes_away_after_a_while(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    act(cx, ToggleReadOnly);
    render(cx);
    let switched = Some(("Switched to read-only".to_string(), Severity::Info));
    assert_eq!(notice(&tab, cx), switched);
    cx.executor().advance_clock(
        Severity::Info
            .duration()
            .saturating_sub(Duration::from_millis(1)),
    );
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), switched);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), None);
}

/// 誤りの知らせは、ほかの知らせより長く出す
#[gpui_kit::test]
fn an_error_notice_stays_longer(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    act(cx, ToggleReadOnly);
    keys(cx, "x");
    render(cx);
    let blocked = Some((
        "Cannot edit: the tab is read-only".to_string(),
        Severity::Error,
    ));
    assert_eq!(notice(&tab, cx), blocked);
    cx.executor().advance_clock(Severity::Info.duration());
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), blocked);
    cx.executor().advance_clock(
        Severity::Error
            .duration()
            .saturating_sub(Severity::Info.duration()),
    );
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), None);
}

/// 消す前に次の知らせを出したら、前の知らせのタイマーでは消さない（次の知らせを、その知らせの時間だけ出す）
#[gpui_kit::test]
fn a_newer_notice_is_not_cleared_by_the_older_timer(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    act(cx, ToggleReadOnly);
    render(cx);
    cx.executor().advance_clock(Severity::Info.duration() / 2);
    act(cx, ToggleReadOnly);
    render(cx);
    let editable = Some(("Switched to editable".to_string(), Severity::Info));
    assert_eq!(notice(&tab, cx), editable);
    cx.executor().advance_clock(Severity::Info.duration() / 2);
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), editable);
    cx.executor().advance_clock(Severity::Info.duration() / 2);
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), None);
}

fn notice(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<(String, Severity)> {
    tab.read_with(cx, |tab, _| tab.message_text())
}

/// 無題のタブは新しいファイルではないので、新しいファイルの印を出さない
#[gpui_kit::test]
fn an_untitled_tab_has_no_new_file_mark(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx, "abc\n");
    assert!(!drawn(cx, NEW_FILE_ID));
}

/// 新しいファイルとして開いたタブ（`:e` のない名前）は、保存するまで新しいファイルの印を出す（名前の打ち間違いに
/// 気づくため）。保存したら、親のフォルダを作ってファイルを書き、出さなくなる
#[gpui_kit::test]
fn a_new_file_shows_its_mark_until_it_is_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    keys(cx, ":e /w/sub/new.txt<enter>");
    cx.run_until_parked();
    let tab = selected_tab(&workspace, cx);
    render(cx);
    assert!(drawn(cx, NEW_FILE_ID), "{}", summary(&tab, cx));
    assert!(!tab.read_with(cx, |tab, _| tab.has_unsaved_changes()));
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/sub/new.txt"), Some(Vec::new()));
    assert_eq!(host.created_folders(), [std::path::PathBuf::from("/w/sub")]);
    render(cx);
    assert!(!drawn(cx, NEW_FILE_ID));
}
