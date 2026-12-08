//! カーソルの見た目（モードごとの形・選択の行）と、置かれる位置（マウスで本文を押す・元に戻す / やり直す）。
//! 失敗したときに読む要約（モード・カーソル・選択・知らせ・テキスト）もここで確かめる。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{mode, open, open_untitled, text, text_cursor};
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, summary};

// MARK: 失敗したときに読む要約

/// 失敗したときに読む要約に、モード・カーソルの行と列・選択・知らせ・テキストが出る
#[gpui_kit::test]
fn summary_describes_mode_cursor_and_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |_| {});
    keys(cx, "jl/zz<enter>");
    let summary = summary(&view, cx);
    assert!(
        summary.starts_with("mode=Normal cursor=4 (line 1, column 1) selection=4..4 "),
        "{summary}"
    );
    assert!(
        summary.contains("message=\"E486: Pattern not found: zz\" (error)"),
        "{summary}"
    );
    assert!(summary.ends_with("text=\"ab\\ncd\\n\""), "{summary}");
}

// MARK: カーソル

fn cursor_look(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(super::super::cursor::Look, bool)> {
    cx.update(|window, cx| view.read(cx).cursor_look(window, cx))
}

#[gpui_kit::test]
fn normal_mode_draws_own_block_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::super::cursor::Look::Block, true))
    );
}

#[gpui_kit::test]
fn visual_mode_draws_block_cursor_on_the_moving_end(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", |_| {});
    keys(cx, "lvl");
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::super::cursor::Look::Block, true))
    );
    let shown = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.editor.read(cx).selected_range(), view.shown_cursor(cx))
        })
    };
    // エディタコンポーネントの選択は `c` の後ろまで。カーソルは `c` に描く
    assert_eq!(shown(&view, cx), (1..3, 2));
    keys(cx, "o");
    assert_eq!(shown(&view, cx), (1..3, 1));
    keys(cx, "<esc>Vj");
    assert_eq!(shown(&view, cx).1, 6);
}

/// Vim が覚えている Visual の先頭がテキストの外に残っても（テキストだけが先に短くなった直後）、
/// 描く位置はテキストの中で、描いても落ちない
#[gpui_kit::test]
fn visual_head_left_outside_the_text_is_drawn_inside_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", |_| {});
    keys(cx, "wv$");
    assert_eq!(view.read_with(cx, DocumentView::shown_cursor), 7);
    // Vim に知らせが届く前（同じ更新の中）に、短くなったテキストで描く
    let shown = cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.editor.update(cx, |state, cx| {
                state.set_selected_range(1..8, cx);
                state.replace("い".to_string(), window, cx);
            });
            assert_eq!(view.vim.machine.visual_head(), Some(7));
            let shown = view.shown_cursor(cx);
            assert!(view.render_cursor(window, cx).is_some());
            shown
        })
    });
    // `aい` の終わり（4 バイト）
    assert_eq!(shown, 4);
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "aい");
}

#[gpui_kit::test]
fn selection_rows_follow_the_laid_out_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n\nij\n", |_| {});
    keys(cx, "lvjj");
    let spans = cx.update(|window, cx| {
        let view = view.read(cx);
        let state = view.editor.read(cx);
        super::super::selection_corners::selection_spans(state, window, cx).unwrap_or_default()
    });
    // `bcd` と改行、`efgh` と改行、空の行の改行
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert!(spans[0].left > spans[1].left);
    assert_eq!(spans[1].left, spans[2].left);
    assert!(spans[2].right > spans[2].left);
    assert!(spans[1].right > spans[2].right);
}

#[gpui_kit::test]
fn selection_rows_are_found_when_scrolled_past_the_first_line(cx: &mut TestAppContext) {
    let text = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    keys(cx, "Gkvk");
    let spans = cx.update(|window, cx| {
        let state = view.read(cx).editor.read(cx);
        super::super::selection_corners::selection_spans(state, window, cx)
    });
    assert_eq!(spans.map(|spans| spans.len()), Some(2));
}

#[gpui_kit::test]
fn insert_mode_leaves_blink_to_editor_but_draws_expand(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Blink;
    });
    keys(cx, "i");
    assert_eq!(cursor_look(&view, cx), None);
    let (view, cx) = open(cx, "b.txt", "abc\n", |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Expand;
    });
    keys(cx, "i");
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::super::cursor::Look::Line, true))
    );
}

// MARK: マウスで本文を押す

#[gpui_kit::test]
fn normal_mode_click_past_eol_draws_cursor_on_last_char(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    let bounds = view.read_with(cx, |view, cx| view.editor.read(cx).input_bounds());
    let past_end = gpui_kit::point(
        bounds.right() - gpui_kit::px(4.),
        bounds.top() + gpui_kit::px(4.),
    );
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(past_end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    // エディタコンポーネントは行末（改行の上）に置くが、描くのは Vim が戻す先の `c`
    let placed_and_shown = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.editor.read(cx).cursor(), view.shown_cursor(cx))
        })
    };
    assert_eq!(placed_and_shown(&view, cx), (3, 2));

    cx.simulate_mouse_up(past_end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(placed_and_shown(&view, cx), (2, 2));
}

/// 改行で終わるファイルの後ろの空の行（エディタコンポーネントは行番号付きの行として描く）を押しても、そこには
/// 入らず最後の行へ（Vim はその行を数えない）。開いた直後と、押したあとで `j` `G` の行き先が同じ
#[gpui_kit::test]
fn a_click_after_the_final_newline_lands_on_the_last_line(cx: &mut TestAppContext) {
    const TEXT: &str = "a\nb\n";
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let after_newline = cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(TEXT.len()..TEXT.len()))
            .expect("the empty line after the final newline is laid out")
            .center()
    });
    cx.simulate_click(after_newline, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(text_cursor(&view, cx), 2, "最後の行の頭");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    for (keys_to_send, expected) in [("j", 2), ("G", 2), ("ggG", 2), ("kj", 2)] {
        keys(cx, keys_to_send);
        assert_eq!(text_cursor(&view, cx), expected, "{keys_to_send}");
    }
    // 開いた直後と同じ
    let (fresh, cx) = open(cx, "b.txt", TEXT, |_| {});
    for (keys_to_send, expected) in [("j", 2), ("j", 2), ("G", 2), ("kj", 2)] {
        keys(cx, keys_to_send);
        assert_eq!(text_cursor(&fresh, cx), expected, "{keys_to_send}");
    }
}

// MARK: 終わりの空の行

/// 本文の `offset` の位置を押す（描いてから位置を読む）
fn click_at(view: &Entity<DocumentView>, cx: &mut VisualTestContext, offset: usize) {
    let position = cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .center()
    });
    cx.simulate_click(position, gpui_kit::Modifiers::none());
    cx.run_until_parked();
}

/// 新しいタブで打って Enter で足した終わりの空の行は、`k` で離れても `j` で戻れる。Insert モードで上の矢印で
/// 離れてから抜けても同じ（Neovim は空のファイルから同じキーで 2 行目）
#[gpui_kit::test]
fn an_empty_last_line_typed_in_a_new_tab_stays_a_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "");
    keys(cx, "iabcdefghij<enter><esc>kj");
    assert_eq!(text(&view, cx), "abcdefghij\n");
    assert_eq!(text_cursor(&view, cx), 11);
    let (view, cx) = open_untitled(cx, &host, "");
    keys(cx, "iabc<enter><up><esc>j");
    assert_eq!(text_cursor(&view, cx), 4);
}

/// 覚えた終わりの空の行は、Normal モードでマウスで押してもそこに置く（開いただけのファイルの行は最後の行へ
/// 置き直す: [`a_click_after_the_final_newline_lands_on_the_last_line`]）。Insert モードで Enter のあと、
/// マウスで上の行を押して離れても覚える
#[gpui_kit::test]
fn a_remembered_empty_last_line_takes_clicks(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "");
    keys(cx, "iabc<enter><esc>k");
    click_at(&view, cx, 4);
    assert_eq!(text_cursor(&view, cx), 4);
    keys(cx, "kj");
    assert_eq!(text_cursor(&view, cx), 4);
    let (view, cx) = open_untitled(cx, &host, "");
    keys(cx, "iabc<enter>");
    click_at(&view, cx, 1);
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    keys(cx, "<esc>j");
    assert_eq!(text_cursor(&view, cx), 4);
}

/// 改行で終わらなかったテキストが Vim の編集で改行で終わったら、カーソルが乗っていなくても、その後ろの空の行は
/// 行のまま: `]<Space>` で足した行へ `j` で行け、次のキーを打つ前に Normal モードでマウスで押してもそこに置く。
/// 新しいタブで `Ofoo<Esc>` のあとも `j` で 2 行目へ（Neovim は同じキーで 2 行目）
#[gpui_kit::test]
fn an_empty_last_line_made_by_a_vim_edit_stays_a_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "abc");
    keys(cx, "] j");
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(text_cursor(&view, cx), 4);
    let (view, cx) = open_untitled(cx, &host, "abc");
    keys(cx, "] ");
    assert_eq!(text_cursor(&view, cx), 0);
    click_at(&view, cx, 4);
    assert_eq!(text_cursor(&view, cx), 4);
    let (view, cx) = open_untitled(cx, &host, "");
    keys(cx, "Ofoo<esc>j");
    assert_eq!(text(&view, cx), "foo\n");
    assert_eq!(text_cursor(&view, cx), 4);
}

// MARK: 元に戻す / やり直す

/// Vim の `u` で元に戻すと、カーソルは変わり始めた所へ動く（エディタコンポーネントは動かさない）
#[gpui_kit::test]
fn undo_moves_the_cursor_to_the_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nxyz\nthree\n", |_| {});
    keys(cx, "jdd");
    assert_eq!(text(&view, cx), "one\nthree\n");
    keys(cx, "gg");
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\nxyz\nthree\n");
    assert_eq!(text_cursor(&view, cx), 4, "消した行の頭");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `x` を元に戻す・やり直すと、どちらもその文字の位置へ動く
#[gpui_kit::test]
fn undo_and_redo_follow_a_character_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jlx");
    assert_eq!(text(&view, cx), "abc\ndf\n");
    keys(cx, "gg");
    keys(cx, "u");
    assert_eq!(text_cursor(&view, cx), 5);
    keys(cx, "gg<c-r>");
    assert_eq!(text(&view, cx), "abc\ndf\n");
    assert_eq!(text_cursor(&view, cx), 5);
}
