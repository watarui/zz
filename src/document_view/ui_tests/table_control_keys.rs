//! Linux で Vim のキーを使うときの、表表示の Ctrl と文字のキー（`Ctrl-C` `Ctrl-X` `Ctrl-A` `Ctrl-V`）。
//!
//! 表の Vim のキーが引く割り当て（`zz_core::vim::keymap`）に `Ctrl-C` `Ctrl-X` `Ctrl-A` はなく、アプリの割り当ての
//! コピー・カット・すべてを選ぶに届く。`Ctrl-V` は Vim の矩形選択として表が受け、セルの範囲を選ぶ（貼り付けには
//! ならない。貼り付けは `Shift-Insert`）。macOS では、これらのキーは Cmd で押すので、Linux でだけ確かめる。

use gpui_kit::TestAppContext;
use zz_core::vim::ModeKind;

use super::{TABLE, cursor, mode, open, selection, table, text};
use crate::test_support::{clipboard, keys, press, set_clipboard};

/// `Ctrl-C` はカーソルのセルをコピーする（テキストは変えない）
#[gpui_kit::test]
fn ctrl_c_copies_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    set_clipboard(cx, "old");
    keys(cx, "l");
    press(cx, "ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some("b"));
    assert_eq!(text(&view, cx), TABLE);
}

/// `Ctrl-X` はカーソルのセルをコピーして空にする
#[gpui_kit::test]
fn ctrl_x_cuts_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    set_clipboard(cx, "old");
    keys(cx, "jl");
    press(cx, "ctrl-x");
    assert_eq!(clipboard(cx).as_deref(), Some("e"));
    assert_eq!(text(&view, cx), "a,b,c\nd,,f\ng,h,i\nj,k,l\n");
}

/// `Ctrl-A` は表のすべてのセルを選ぶ
#[gpui_kit::test]
fn ctrl_a_selects_all_cells(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jl");
    press(cx, "ctrl-a");
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)));
}

/// `Ctrl-V` はセルの範囲を選び始める（Vim の矩形選択。動かすと広がる）。クリップボードは貼らない
#[gpui_kit::test]
fn ctrl_v_starts_selecting_cells_instead_of_pasting(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    set_clipboard(cx, "PASTED");
    press(cx, "ctrl-v");
    assert_eq!(selection(&view, cx), Some((0, 0, 0, 0)));
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    keys(cx, "jl");
    assert_eq!(selection(&view, cx), Some((0, 0, 1, 1)));
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(text(&view, cx), TABLE);
}
