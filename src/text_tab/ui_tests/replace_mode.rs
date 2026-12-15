//! 置換モード（`R`）の、画面とのつなぎ: 日本語入力で確定した文字列も打った文字として上書きすること、下線の
//! カーソルとステータスバーの表示。上書き・Backspace で戻す・回数と `.` は Core のテスト（`vim/tests/replace_mode.rs`）。
//! 読み取り専用で入らないことは `read_only_entries.rs`。

use gpui_kit::{EntityInputHandler as _, TestAppContext};
use zz_core::layout::view::CursorShape;
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::summary;
use super::{ime, mode, open_text, text};
use crate::test_support::{keys, render};

/// 置換モードでは日本語入力の受け口を登録する。変換中の文字は挿入として見せ、確定した文字列は打った文字として
/// 上書きする。続けて打てば、その後ろから上書きする
#[gpui_kit::test]
fn composed_text_overwrites_and_typing_continues_after_it(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\n");
    keys(cx, "Rx");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "あ", None, window, cx);
    });
    assert_eq!(text(&tab, cx), "xあbcd\n", "{}", summary(&tab, cx));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "亜", window, cx);
    });
    assert_eq!(text(&tab, cx), "x亜cd\n", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Replace);
    keys(cx, "y");
    assert_eq!(text(&tab, cx), "x亜yd\n", "{}", summary(&tab, cx));
    keys(cx, "<esc>");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// 置換モードのカーソルは下線。ステータスバーのモードは REPLACE
#[gpui_kit::test]
fn replace_mode_draws_an_underline_cursor_and_its_own_status(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "R");
    render(cx);
    let shapes = cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors());
    assert_eq!(
        shapes,
        [(0, CursorShape::Underline)],
        "{}",
        summary(&tab, cx)
    );
    let badge = tab.read_with(cx, TextTab::badge_mode);
    assert_eq!(
        badge.map(|mode| mode.to_string()).as_deref(),
        Some("REPLACE")
    );
}
