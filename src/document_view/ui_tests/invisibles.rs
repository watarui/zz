//! 不可視文字: エディタコンポーネントが描かない全角スペース・制御文字の枠と、行末の改行の記号。
//!
//! 枠は、打ち続けている間は調べ直さず、少し待ってから付け直す。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "枠が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;
use std::time::Duration;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{keys, open};

/// 全角スペース（1..4）と制御文字の BEL（5..6）を含むテキスト
const MIXED: &str = "a\u{3000}b\u{7}c\n";

/// 枠を付け直すのを待つ（打ち続けている間は調べ直さない）
fn wait_for_marks(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

/// 枠で囲んでいる範囲
fn framed(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    view.read_with(cx, |view, cx| view.invisibles.framed(cx))
}

/// 改行の記号を重ねて描くか
fn draws_newline_marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let view = view.read(cx);
        view.invisibles
            .render_newline_marks(&view.editor, &view.config.invisibles, window, cx)
            .is_some()
    })
}

fn set_config(view: &Entity<DocumentView>, cx: &mut VisualTestContext, config: AppConfig) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn showing_invisibles_frames_full_width_spaces_and_control_characters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |_| {});
    keys(cx, ":set list<enter>");
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [1..4, 5..6]);
}

#[gpui_kit::test]
fn invisibles_on_in_the_settings_are_framed_when_the_file_opens(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |config| config.invisibles.show = true);
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [1..4, 5..6]);
}

#[gpui_kit::test]
fn frames_follow_the_text_after_a_short_pause(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n", |config| config.invisibles.show = true);
    keys(cx, "i\u{3000}<esc>");
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [0..3]);
    keys(cx, "x");
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [0usize..0; 0]);
}

#[gpui_kit::test]
fn hiding_invisibles_removes_the_frames_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |config| config.invisibles.show = true);
    wait_for_marks(cx);
    keys(cx, ":set nolist<enter>");
    assert_eq!(framed(&view, cx), [0usize..0; 0]);
    // あとから付け直しが届いても、隠したまま
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [0usize..0; 0]);
}

/// 種類ごとの ON / OFF は設定ファイルで決め、読み直すと付け直す
#[gpui_kit::test]
fn the_settings_choose_which_kinds_are_framed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |config| {
        config.invisibles.show = true;
        config.invisibles.full_width_space = false;
    });
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [5..6]);
    let mut config = AppConfig::default();
    config.invisibles.show = true;
    config.invisibles.control = false;
    set_config(&view, cx, config);
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [1..4]);
}

#[gpui_kit::test]
fn newline_marks_are_drawn_only_while_invisibles_are_shown(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |_| {});
    assert!(!draws_newline_marks(&view, cx));
    keys(cx, ":set list<enter>");
    assert!(draws_newline_marks(&view, cx));
    keys(cx, ":set nolist<enter>");
    assert!(!draws_newline_marks(&view, cx));
}

#[gpui_kit::test]
fn newline_marks_can_be_turned_off_in_the_settings(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |config| {
        config.invisibles.show = true;
        config.invisibles.newline = false;
    });
    assert!(!draws_newline_marks(&view, cx));
}
