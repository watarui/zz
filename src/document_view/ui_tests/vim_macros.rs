//! Vim のマクロ（`q` で記録、`@` で再生）と `:g`・`:norm` を、本物のエディタコンポーネントで動かす。
//! Insert モードで打った文字はエディタが入れるので、記録がそれを拾えるか、再生の依頼が当たるかを確かめる。

use std::sync::Arc;

use gpui_kit::TestAppContext;

use super::{keys, open_untitled, text};
use crate::host::memory::MemoryHost;

#[gpui_kit::test]
fn a_macro_replays_typed_text_on_each_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "foo\nbar\nbaz\n");
    keys(cx, "qaI- <esc>jq");
    // 記録している間は、ステータスバーに出す
    keys(cx, "qb");
    let status = view.read_with(cx, super::super::DocumentView::status);
    assert!(status.starts_with("Recording @b"), "{status}");
    keys(cx, "q");
    let status = view.read_with(cx, super::super::DocumentView::status);
    assert!(!status.contains("Recording"), "{status}");
    // 2 回目で最後の行の下へ動けずに止まる
    keys(cx, "5@a");
    assert_eq!(text(&view, cx), "- foo\n- bar\n- baz\n");
}

#[gpui_kit::test]
fn a_macro_with_a_command_line_replays_without_opening_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "a,b\nc,d\ne,f\n");
    keys(cx, "qa:s/,/;/<enter>jq@a@@");
    assert_eq!(text(&view, cx), "a;b\nc;d\ne;f\n");
    let line = view.read_with(cx, |view, _| view.vim.machine.command_line().is_none());
    assert!(line, "the command line stays closed");
}

/// Visual モードから実行した `:norm` を `@:` で繰り返すと、カーソルの行でなく、直前の Visual モードの選択の行に
/// もう一度キーを押す（`":` は `'<,'>norm Ax`。Neovim 0.13 と同じ）
#[gpui_kit::test]
fn repeating_normal_from_visual_mode_presses_keys_on_the_selected_lines(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "aaa\naaa\naaa\naaa\n");
    keys(cx, "Vj:norm Ax<enter>G@:");
    assert_eq!(text(&view, cx), "aaaxx\naaaxx\naaa\naaa\n");
}

/// `:g/x/norm` は一致した行ごとにキーを押す。行を足したり消したりしても、あとの行を見失わない
/// （期待値は Vim 9.1 で確かめた）
#[gpui_kit::test]
fn global_normal_runs_keys_on_each_matching_line(cx: &mut TestAppContext) {
    for (typed, expected) in [
        (":g/x/norm A;<enter>", "a\nxb;\nc\nxd;\n"),
        (":g/x/normal Iy<enter>", "a\nyxb\nc\nyxd\n"),
        (":g/x/norm dd<enter>", "a\nc\n"),
        (":g/x/norm yyp<enter>", "a\nxb\nxb\nc\nxd\nxd\n"),
        (":v/x/norm A!<enter>", "a!\nxb\nc!\nxd\n"),
    ] {
        let host = Arc::new(MemoryHost::default());
        let (view, cx) = open_untitled(cx, &host, "a\nxb\nc\nxd\n");
        keys(cx, typed);
        assert_eq!(text(&view, cx), expected, "{typed}");
    }
}
