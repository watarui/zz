//! 変更箇所の印: 開いた時点のテキストと比べた、足した・変えた・消した行の印を、行番号の左の帯とルーラーに描く

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::config::AppConfig;
use zz_core::layout::view::ChangeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::{open_path, open_text};
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, render};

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
