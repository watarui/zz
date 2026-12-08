//! 不可視文字: エディタコンポーネントが描かない全角スペース・制御文字の枠と、行末の改行の記号と、スペースとタブの
//! 片方だけを描くときの記号。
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
use zz_core::layout::invisibles::Blank;

use super::super::DocumentView;
use super::super::invisibles::blank_cells;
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

/// スペースかタブの片方だけの記号を重ねて描くか
fn draws_blank_marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let view = view.read(cx);
        view.invisibles
            .render_blank_marks(&view.editor, &view.config.invisibles, window, cx)
            .is_some()
    })
}

/// 見えている所の `blank` の場所が、エディタコンポーネントが `ranges` を配置した場所と同じ
#[track_caller]
fn assert_cells(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    blank: Blank,
    ranges: &[Range<usize>],
) {
    let (cells, bounds) = view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let bounds: Option<Vec<_>> = ranges
            .iter()
            .map(|range| state.range_to_bounds(range))
            .collect();
        (blank_cells(state, blank), bounds)
    });
    assert!(cells.is_some());
    assert_eq!(cells, bounds);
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

/// スペースとタブの両方を描くときはエディタコンポーネントに任せ、片方だけのときに重ねて描く
#[gpui_kit::test]
fn one_of_spaces_and_tabs_is_drawn_over_the_editor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a b\tc\n", |config| {
        config.invisibles.show = true;
    });
    assert!(!draws_blank_marks(&view, cx));
    let only = |space, tab| {
        let mut config = AppConfig::default();
        config.invisibles.show = true;
        config.invisibles.space = space;
        config.invisibles.tab = tab;
        config
    };
    set_config(&view, cx, only(false, true));
    assert!(draws_blank_marks(&view, cx));
    assert_cells(&view, cx, Blank::Tab, &[3..4]);
    set_config(&view, cx, only(true, false));
    assert!(draws_blank_marks(&view, cx));
    assert_cells(&view, cx, Blank::Space, &[1..2]);
    // 隠すと描かない
    keys(cx, ":set nolist<enter>");
    assert!(!draws_blank_marks(&view, cx));
    set_config(&view, cx, only(false, false));
    keys(cx, ":set list<enter>");
    assert!(!draws_blank_marks(&view, cx));
}

/// 重ねて描くのは見えている所の分だけ（折り返さない長い行でも、描く手間は画面の大きさで決まる）
#[gpui_kit::test]
fn blank_marks_are_only_for_the_visible_part(cx: &mut TestAppContext) {
    let text = format!("{}\n", "a ".repeat(5000));
    let (view, cx) = open(cx, "a.txt", &text, |config| {
        config.editor.soft_wrap = false;
        config.invisibles.show = true;
        config.invisibles.tab = false;
    });
    let cells = view.read_with(cx, |view, cx| {
        blank_cells(view.editor.read(cx), Blank::Space).map(|cells| cells.len())
    });
    assert!(
        cells.is_some_and(|cells| 0 < cells && cells < 1000),
        "{cells:?}"
    );
}
