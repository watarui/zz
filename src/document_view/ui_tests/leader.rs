//! `<Leader>`（既定は Space）のあとのキーでアプリのコマンドを呼ぶ。本文の Vim でも表でも同じ。
//! キーの読み方は `zz-core` のテストで確かめている。ここでは画面とのつなぎ込み（アプリのコマンドが届くこと・
//! 使わない設定）を確かめる。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{TABLE, cursor, keys, mode, open, table, text_cursor};

fn state(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> BarState {
    view.read_with(cx, |view, _| view.find.machine().state())
}

/// 本文の Normal で `<Space>/` を打つと検索バーが開く（カーソルは動かない）
#[gpui_kit::test]
fn space_slash_opens_the_find_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    keys(cx, "w<space>/");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(text_cursor(&view, cx), 4);
}

/// Visual でも呼べて、Visual のまま
#[gpui_kit::test]
fn the_leader_works_in_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    keys(cx, "vl<space>/");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(mode(&view, cx), ModeKind::Visual);
}

/// 表でも同じ（表の Space は何もしないキーだった）
#[gpui_kit::test]
fn space_slash_opens_the_find_bar_in_the_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "j<space>/");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(cursor(&view, cx), (1, 0));
}

/// `vim.leader = "none"` なら、Space は Vim のとおり右へ動く
#[gpui_kit::test]
fn without_the_leader_space_moves_right(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\n", |config| config.vim.leader = None);
    keys(cx, "<space>");
    assert_eq!(text_cursor(&view, cx), 1);
}
