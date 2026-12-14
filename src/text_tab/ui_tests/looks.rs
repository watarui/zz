//! 見た目: 最後の改行の後ろの空の行・不可視文字

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Background, Entity, Hsla, TestAppContext, VisualTestContext};
use zz_core::layout::invisibles::Invisible;

use super::super::TextTab;
use super::open_text;
use crate::test_support::{keys, render};

/// 最後に描いた画面の行の行番号（折り返した続きの画面の行は `None`）
fn numbers(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Option<usize>> {
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .shown_rows()
            .into_iter()
            .map(|row| row.number)
            .collect()
    })
}

/// 改行で終わるテキストの後ろの空の行は、描かない（行番号も出さない）
#[gpui_kit::test]
fn the_empty_line_after_the_final_newline_is_not_drawn(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\n");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2)]);
}

/// Vim の編集で最後に空の行を足したら、その行は描く
#[gpui_kit::test]
fn an_empty_line_added_at_the_end_is_drawn(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\n");
    keys(cx, "Go");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2), Some(3)]);
    keys(cx, "<esc>");
    assert_eq!(numbers(&tab, cx), [Some(1), Some(2), Some(3)]);
}

fn invisibles(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Invisible> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_invisibles())
}

/// 最後に描いたフレームの、`color` の枠の数（枠は辺ごとの四角に分けて描かれるので、場所の違うものを数える）
fn frames_of(color: Hsla, cx: &mut VisualTestContext) -> usize {
    cx.update(|window, _| {
        let color = Background::from(color);
        let mut places: Vec<_> = window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background == color)
            .map(|quad| (quad.bounds.origin.x.0, quad.bounds.origin.y.0))
            .collect();
        places.dedup();
        places.len()
    })
}

/// 開いたタブは、スペース・タブ・改行を記号で描く（大きいテキストでなければ）。改行で終わる最後の行の後ろの空の行
/// には、改行の記号を描かない
#[gpui_kit::test]
fn blanks_and_newlines_are_drawn_as_marks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a b\tc\n");
    assert_eq!(
        invisibles(&tab, cx),
        [Invisible::Newline, Invisible::Space, Invisible::Tab]
    );
}

/// 全角スペースと制御文字は、枠で囲む
#[gpui_kit::test]
fn full_width_spaces_and_controls_are_framed(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\u{3000}b\u{7}c");
    assert_eq!(
        invisibles(&tab, cx),
        [Invisible::FullWidthSpace, Invisible::Control('\u{7}')]
    );
    render(cx);
    let muted = cx.update(|_, cx| cx.theme().muted_foreground);
    assert_eq!(frames_of(muted, cx), 2);
}

/// 現在行の背景の上端と、主のカーソルの上端（本文の左上から）
fn current_line_and_cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (f32, f32) {
    cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        let line = pane.current_line().expect("the current line is drawn");
        let cursor = pane.cursor().1.expect("the cursor is drawn");
        (line.y, cursor.y)
    })
}

/// カーソルの行に、現在行の背景を塗る
#[gpui_kit::test]
fn the_cursor_line_is_marked(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree\n");
    keys(cx, "j");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!(line > 0.0);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
}

/// 行単位の Visual の間も、カーソルの行に現在行の背景を塗る（選択の終わりの行ではない）
#[gpui_kit::test]
fn the_cursor_line_stays_marked_in_visual_line_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree\n");
    keys(cx, "Vj");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
}

/// 上へ伸ばした Visual の間も、カーソルの行に現在行の背景を塗る（起点の行ではない）
#[gpui_kit::test]
fn the_cursor_line_stays_marked_in_visual_mode_going_up(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree\n");
    keys(cx, "jjvk");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
    keys(cx, "<esc>Vk");
    let (line, cursor) = current_line_and_cursor(&tab, cx);
    assert!((line - cursor).abs() < f32::EPSILON, "{line} {cursor}");
}
