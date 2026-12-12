//! 置換モード（`R`）を本物のエディタコンポーネントで動かす: 打った文字は Vim が上書きし、フォーカスは
//! エディタに置く（日本語入力の変換のため）。変換して確定した文字列はエディタが入れ、続けて打てば
//! その後ろから上書きする。

use gpui_kit::{
    Entity, EntityInputHandler as _, Focusable as _, TestAppContext, VisualTestContext,
};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::cursor::Look;
use super::{keys, message, open, text, text_cursor};
use crate::test_support::{act, render};

fn vim_mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, |view, _| view.vim.mode())
}

/// フォーカスがエディタにあるか
fn on_editor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        view.read(cx)
            .editor
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

#[gpui_kit::test]
fn typed_characters_overwrite_and_backspace_restores(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "R");
    assert_eq!(vim_mode(&view, cx), ModeKind::Replace);
    assert!(on_editor(&view, cx), "日本語入力のためにエディタへ");
    keys(cx, "xyz");
    assert_eq!(text(&view, cx), "xyz def\n");
    keys(cx, "<bs><bs>");
    assert_eq!(text(&view, cx), "xbc def\n");
    keys(cx, "<tab>");
    assert_eq!(text(&view, cx), "x   c def\n", "Tab は 1 文字を空白に");
    keys(cx, "<esc>");
    assert_eq!(vim_mode(&view, cx), ModeKind::Normal);
    assert!(!on_editor(&view, cx));
    assert_eq!(text_cursor(&view, cx), 3);
}

/// 矢印で動いて元の所へ戻っても、そこから入力を始め直す（前に打った文字は Backspace で戻さない。Neovim と同じ）
#[gpui_kit::test]
fn arrows_back_to_the_same_place_start_a_new_input(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcdef\n", |_| {});
    keys(cx, "Rx<left><right>y<bs><bs><esc>");
    assert_eq!(text(&view, cx), "xbcdef\n");
    assert_eq!(text_cursor(&view, cx), 0);
}

/// 行末では足し、Enter は上書きせずに改行する。回数と `.` も効く
#[gpui_kit::test]
fn line_ends_counts_and_dot(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\nab\nab\n", |_| {});
    keys(cx, "lRxyz<esc>");
    assert_eq!(text(&view, cx), "axyz\nab\nab\n");
    keys(cx, "j0.");
    assert_eq!(text(&view, cx), "axyz\nxyz\nab\n");
    keys(cx, "j02Rq<enter>w<esc>");
    assert_eq!(text(&view, cx), "axyz\nxyz\nq\nwq\nw\n");
}

/// 変換して確定した文字列はエディタが入れる（上書きしない）。続けて打てば、その後ろから上書きし、
/// Backspace は確定した文字列を消さない
#[gpui_kit::test]
fn composed_text_is_inserted_and_typing_continues_after_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\n", |_| {});
    keys(cx, "Rx");
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "あ", None, window, cx);
        });
    });
    assert!(state.read_with(cx, |state, _| state.is_composing()));
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, "亜", window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "x亜bcd\n");
    assert_eq!(vim_mode(&view, cx), ModeKind::Replace);
    keys(cx, "y");
    assert_eq!(text(&view, cx), "x亜ycd\n");
    keys(cx, "<bs><bs>");
    assert_eq!(text(&view, cx), "x亜bcd\n", "確定した文字列は戻さない");
    keys(cx, "<esc>");
    assert_eq!(vim_mode(&view, cx), ModeKind::Normal);
}

#[gpui_kit::test]
fn read_only_does_not_enter_replace_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    keys(cx, "Rx");
    assert_eq!(vim_mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "abc\n");
    assert!(message(&view, cx).1, "止めたことを知らせる");
}

/// 置換モードのカーソルは下線。ステータスバーには REPLACE と置換モードの色を出す
#[gpui_kit::test]
fn replace_mode_draws_an_underline_cursor_and_its_own_status(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "R");
    render(cx);
    let look = cx.update(|window, cx| view.read(cx).cursor_look(window, cx));
    assert_eq!(look, Some((Look::Underline, true)));
    let (shown, badge) = view.read_with(cx, |view, cx| (view.shown_mode(cx), view.mode_badge(cx)));
    assert_eq!(shown.to_string(), "REPLACE");
    let replace = cx.update(|_, cx| crate::theme::mode_badge(ModeKind::Replace, cx));
    assert!(badge.is_some());
    assert_eq!(badge, replace);
}
