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
