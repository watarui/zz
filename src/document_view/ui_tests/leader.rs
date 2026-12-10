//! `<Leader>`（既定は Space）のあとのキーでアプリのコマンドを呼ぶ。本文の Vim でも表でも同じ。
//! キーの読み方は `zz-core` のテストで確かめている。ここでは画面とのつなぎ込み（アプリのコマンドが届くこと・
//! キーガイドを早めに出すこと・使わない設定）を確かめる。

use std::time::Duration;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::vim::{KEY_GUIDE_DELAY, LEADER_GUIDE_DELAY, ModeKind};

use super::super::DocumentView;
use super::{TABLE, cursor, keys, mode, open, table, text_cursor};

fn state(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> BarState {
    view.read_with(cx, |view, _| view.find.machine().state())
}

/// 出しているキーガイドのキー
fn hinted(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    view.read_with(cx, |view, cx| {
        let hints = view.shown_key_guide(cx)?;
        Some(
            hints
                .entries
                .iter()
                .map(|hint| hint.keys.to_string())
                .collect(),
        )
    })
}

fn wait(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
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

/// `<Leader>` のあとのキーガイドは、ほかの待ちより早く出る
#[gpui_kit::test]
fn the_leader_hints_come_sooner(cx: &mut TestAppContext) {
    assert!(LEADER_GUIDE_DELAY < KEY_GUIDE_DELAY);
    let (view, cx) = open(cx, "a.txt", "one\n", |_| {});
    keys(cx, "<space>");
    wait(cx, LEADER_GUIDE_DELAY * 9 / 10);
    assert_eq!(hinted(&view, cx), None);
    wait(cx, LEADER_GUIDE_DELAY / 5);
    // キーの文字の順（設定で足したキーも同じ並べ方。Space は字の順で先頭）。固定長のレコードのためのキー（e・h）は、
    // ふつうのタブでは出さない
    assert_eq!(
        hinted(&view, cx),
        Some(
            ["Space", "/", "?", "d", "f", "k", "m", "p"]
                .map(String::from)
                .to_vec()
        )
    );
    keys(cx, "<esc>");
    assert_eq!(hinted(&view, cx), None);
}

/// `vim.leader = "none"` なら、Space は Vim のとおり右へ動く
#[gpui_kit::test]
fn without_the_leader_space_moves_right(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\n", |config| config.vim.leader = None);
    keys(cx, "<space>");
    assert_eq!(text_cursor(&view, cx), 1);
    wait(cx, KEY_GUIDE_DELAY * 2);
    assert_eq!(hinted(&view, cx), None);
}
