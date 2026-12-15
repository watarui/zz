//! `<Leader>`（既定は Space）のあとのキーでアプリのコマンドを呼ぶ。キーの読み方（Visual・回数・オペレータのあと・
//! 別のキー）は Core のテスト（`vim/tests/leader.rs` と表の `leader_runs_app_commands_in_the_table`）が確かめる。
//! 本文の Normal の `<Leader>/` は `find_bar.rs`。ここでは、表から呼んだコマンドがタブに届くことと、設定
//! `vim.leader` がテキストのタブの Vim に届くことを確かめる。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, untitled_session};
use crate::host::memory::MemoryHost;
use crate::table_pane::TableOwner as _;
use crate::test_support::keys;

fn state(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> BarState {
    tab.read_with(cx, |tab, _| tab.find().machine().state())
}

/// 表でも `<Space>/` で検索バーが開き、表のカーソルは動かない
#[gpui_kit::test]
fn space_slash_opens_the_find_bar_in_the_table(cx: &mut TestAppContext) {
    const PATH: &str = "/w/a.csv";
    let host = Arc::new(MemoryHost::default().with_file(PATH, "a,b,c\nd,e,f\ng,h,i\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    keys(cx, "j<space>/");
    assert_eq!(state(&tab, cx), BarState::Open, "{}", summary(&tab, cx));
    let cell = tab.read_with(cx, |tab, cx| {
        tab.table().map(|pane| pane.read(cx).cursor_cell())
    });
    assert_eq!(cell, Some((1, 0)));
}

/// `vim.leader = "none"` なら、Space は Vim のとおり右へ動く
#[gpui_kit::test]
fn without_the_leader_space_moves_right(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = text_pane_config();
    config.vim.leader = None;
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session("one\n")), config);
    let tab = selected_tab(&workspace, cx);
    keys(cx, "<space>");
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.text_cursor()),
        1,
        "{}",
        summary(&tab, cx)
    );
}
