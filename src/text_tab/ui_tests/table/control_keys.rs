//! Linux で Vim のキーを使うときの、テキストのタブの表の Ctrl と文字のキー（`Ctrl-C` `Ctrl-X` `Ctrl-A` `Ctrl-V`）。
//!
//! 表の Vim のキーが引く割り当てに `Ctrl-C` `Ctrl-X` `Ctrl-A` はなく、アプリの割り当てのコピー・カット・すべてを
//! 選ぶに届く。`Ctrl-V` は Vim の矩形選択として表が受け、セルの範囲を選ぶ（貼り付けにはならない。貼り付けは
//! `Shift-Insert`）。macOS では、これらのキーは Cmd で押すので、Linux でだけ確かめる。

use gpui_kit::TestAppContext;
use zz_core::next::ModeKind;

use super::super::text;
use super::{TABLE, cursor, open_table, selection, table_mode};
use crate::test_support::{clipboard, keys, press, set_clipboard};

/// `Ctrl-C` はカーソルのセルをコピーする（テキストは変えない）
#[gpui_kit::test]
fn ctrl_c_copies_the_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    set_clipboard(cx, "old");
    keys(cx, "l");
    press(cx, "ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some("b"));
    assert_eq!(text(&tab, cx), TABLE);
}

/// `Ctrl-X` はカーソルのセルをコピーして空にする
#[gpui_kit::test]
fn ctrl_x_cuts_the_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    set_clipboard(cx, "old");
    keys(cx, "jl");
    press(cx, "ctrl-x");
    assert_eq!(clipboard(cx).as_deref(), Some("e"));
    assert_eq!(text(&tab, cx), "a,b,c\nd,,f\ng,h,i\nj,k,l\n");
}

/// `Ctrl-A` は表のすべてのセルを選ぶ
#[gpui_kit::test]
fn ctrl_a_selects_all_cells(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "jl");
    press(cx, "ctrl-a");
    assert_eq!(selection(&tab, cx), Some((0, 0, 3, 2)));
}

/// `Ctrl-V` はセルの範囲を選び始める（Vim の矩形選択。動かすと広がる）。クリップボードは貼らない
#[gpui_kit::test]
fn ctrl_v_starts_selecting_cells_instead_of_pasting(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    set_clipboard(cx, "PASTED");
    press(cx, "ctrl-v");
    assert_eq!(selection(&tab, cx), Some((0, 0, 0, 0)));
    assert_eq!(table_mode(&tab, cx), ModeKind::Visual);
    keys(cx, "jl");
    assert_eq!(selection(&tab, cx), Some((0, 0, 1, 1)));
    assert_eq!(cursor(&tab, cx), (1, 1));
    assert_eq!(text(&tab, cx), TABLE);
}
