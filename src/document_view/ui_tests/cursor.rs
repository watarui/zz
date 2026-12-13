//! カーソルの見た目（モードごとの形・選択の行）と、置かれる位置（マウスで本文を押す・元に戻す / やり直す）。
//! 失敗したときに読む要約（モード・カーソル・選択・知らせ・テキスト）もここで確かめる。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, size};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use gpui_kit::base::input::Undo;

use super::{mode, open, open_untitled, selected, text, text_cursor, without_vim};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, press, primary, render, summary};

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

// MARK: カーソルの位置の覚え

/// 点滅させずに開く（点滅すると描き続ける）
fn open_solid<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    open(cx, "a.txt", text, |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Solid;
    })
}

/// 次のフレームの仕事を動かしながら 3 フレーム描く。スクロールしたあとはスクロールバーが実時間で薄くなる間
/// 描き続けるので、仕事がなくなるまでは待たない
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// 何もせずに描き直す（配置は変わらない）
fn redraw(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    frames(cx);
}

/// 描いてから、カーソルの枠を求めた回数を読む
fn cursor_measured(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    frames(cx);
    view.read_with(cx, |view, _| view.layout_computed().cursor)
}

/// 本文を縦に `rows` 行分スクロールする（カーソルは動かさない）
fn scroll_down(view: &Entity<DocumentView>, cx: &mut VisualTestContext, rows: f32) {
    view.update(cx, |view, cx| {
        view.editor.update(cx, |state, cx| {
            let line_height = state.line_height().expect("the editor has been laid out");
            let offset = state.scroll_offset();
            state.set_scroll_offset(point(offset.x, offset.y - line_height * rows), cx);
        });
    });
}

/// カーソルの位置は、配置が変わったときだけ尋ね直す: 同じ配置を描き直しても尋ねず、スクロール・編集・幅の
/// 変更・カーソルの移動で 1 回だけ尋ねる
#[gpui_kit::test]
fn the_cursor_is_measured_once_per_layout(cx: &mut TestAppContext) {
    let (view, cx) = open_solid(cx, &"abc def\n".repeat(200));
    keys(cx, "100G");
    let start = cursor_measured(&view, cx);
    for _ in 0..3 {
        redraw(&view, cx);
    }
    assert_eq!(cursor_measured(&view, cx), start, "同じ配置");
    scroll_down(&view, cx, 1.);
    assert_eq!(cursor_measured(&view, cx), start + 1, "スクロール");
    keys(cx, "x");
    assert_eq!(cursor_measured(&view, cx), start + 2, "編集");
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(size(viewport.width * 0.8, viewport.height));
    assert_eq!(cursor_measured(&view, cx), start + 3, "幅の変更");
    keys(cx, "l");
    assert_eq!(cursor_measured(&view, cx), start + 4, "カーソルの移動");
    redraw(&view, cx);
    assert_eq!(cursor_measured(&view, cx), start + 4, "同じ配置");
}

/// 覚えた枠で描いても、カーソルは今の文字の上にあり、幅は今の文字の幅。編集・取り消し・移動・スクロールのあとも
#[gpui_kit::test]
fn the_cursor_box_follows_the_layout(cx: &mut TestAppContext) {
    let (view, cx) = open_solid(cx, &"aあb\n".repeat(200));
    keys(cx, "100Gl");
    // 覚えたカーソルの文字・左上・幅と、今尋ねたもの
    let read = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        frames(cx);
        view.read_with(cx, |view, cx| {
            let state = view.editor.read(cx);
            let offset = view.shown_cursor(cx);
            let next = zz_core::text::next_char(&crate::rope_text::RopeText(state.text()), offset);
            let caret = state.range_to_bounds(&(offset..offset)).expect("laid out");
            let width = state
                .range_to_bounds(&(offset..next))
                .expect("laid out")
                .size
                .width;
            let (range, found) = view
                .match_marks
                .layout()
                .remembered_cursor()
                .expect("measured when drawn");
            let found = found.expect("laid out");
            (
                (range, found.0.origin, found.1),
                (offset..next, caret.origin, width),
            )
        })
    };
    for typed in ["", "x", "u", "j", "<c-e>", "$"] {
        keys(cx, typed);
        let (remembered, asked) = read(&view, cx);
        assert_eq!(remembered, asked, "{typed}");
    }
}

// MARK: 長い行での点滅

/// 動いてから点滅が始まるまで（0.5 s）を過ぎたあと、描いたら次のフレームを頼むか（毎フレーム描き直す点滅）
fn requests_frames_while_blinking(name: &str, text: &str, cx: &mut TestAppContext) -> bool {
    let (_view, cx) = open(cx, name, text, |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Expand;
        config.editor.soft_wrap = false;
    });
    keys(cx, "l");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    render(cx);
    cx.update(gpui_kit::Window::simulate_next_frame) > 0
}

/// 長い行が見えている間は、カーソルを点滅させずに見せたままにする（毎フレーム描き直さない）。ふつうの長さの
/// 行では点滅する
#[gpui_kit::test]
fn the_cursor_does_not_blink_while_a_long_line_is_visible(cx: &mut TestAppContext) {
    let limit = zz_core::layout::LONG_LINE_BYTES;
    assert!(requests_frames_while_blinking(
        "a.txt",
        &format!("{}\n", "a".repeat(limit)),
        cx
    ));
    assert!(!requests_frames_while_blinking(
        "b.txt",
        &format!("ab\n{}\n", "a".repeat(limit + 1)),
        cx
    ));
}

// MARK: 今の行の印

/// 今の行の印の色（背景と行番号の色）と、エディタコンポーネントの見た目をテーマから変えて当てるか
fn current_line(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> (super::super::editor::CurrentLineMark, bool) {
    cx.update(|window, cx| {
        let view = view.read(cx);
        (
            view.current_line_mark(cx),
            view.restyle_editor(window, cx).is_some(),
        )
    })
}

/// Visual の 3 つのモードの間は、今の行の印（背景と行番号の色）を出さない（エディタコンポーネントは選択の終わりの
/// 行を今の行として塗り、行で選ぶと次の行に付く）。選択の角を削る地の色も今の行の色にしない。Esc で Normal に
/// 戻ると、また出す
#[gpui_kit::test]
fn visual_modes_leave_the_current_line_unmarked(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\n", |_| {});
    let (marked, restyled) = current_line(&view, cx);
    assert!(marked.background.is_some(), "{marked:?}");
    assert!(!restyled);
    for typed in ["vj", "Vj", "kVk", "<c-v>jl"] {
        keys(cx, typed);
        let (unmarked, restyled) = current_line(&view, cx);
        assert_eq!(unmarked.background, None, "{typed}");
        assert_ne!(unmarked.number, marked.number, "{typed}");
        assert!(restyled, "{typed}");
        let ground = view.read_with(cx, DocumentView::corner_ground);
        assert_eq!(ground.current, ground.plain, "{typed}");
        keys(cx, "<esc>");
        assert_eq!(current_line(&view, cx), (marked, false), "{typed}");
    }
}

/// Visual から開いたコマンドライン（`Vj:` で範囲を打つ間・`vj/` で探す間）も、選択が画面に残っているので今の行の
/// 印を出さない。`/` `?` を Esc で閉じて Visual に戻っても出さず、Normal に戻ると（もう一度の Esc・`:` の Enter・
/// `:` の Esc）出す
#[gpui_kit::test]
fn the_command_line_from_visual_mode_leaves_the_current_line_unmarked(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\ngh\n", |_| {});
    let (marked, _) = current_line(&view, cx);
    for opened in ["vj/", "<c-v>j?"] {
        keys(cx, opened);
        assert_eq!(mode(&view, cx), ModeKind::CommandLine, "{opened}");
        let (unmarked, restyled) = current_line(&view, cx);
        assert_eq!(unmarked.background, None, "{opened}");
        assert_ne!(unmarked.number, marked.number, "{opened}");
        assert!(restyled, "{opened}");
        keys(cx, "<esc>");
        assert_ne!(mode(&view, cx), ModeKind::Normal, "{opened}");
        assert_eq!(current_line(&view, cx).0.background, None, "{opened}");
        keys(cx, "<esc>");
        assert_eq!(current_line(&view, cx), (marked, false), "{opened}");
    }
    keys(cx, "Vj:");
    assert_eq!(mode(&view, cx), ModeKind::CommandLine);
    let (unmarked, restyled) = current_line(&view, cx);
    assert_eq!(unmarked.background, None);
    assert!(restyled);
    keys(cx, "<esc>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(current_line(&view, cx), (marked, false));
    keys(cx, "Vj:");
    assert_eq!(current_line(&view, cx).0.background, None);
    keys(cx, "<enter>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(current_line(&view, cx), (marked, false));
    // Normal から開いたコマンドラインでは、今までどおり出す
    keys(cx, ":");
    assert_eq!(current_line(&view, cx), (marked, false));
    keys(cx, "<esc>");
}

/// Vim を使わないときは、選んでいても今の行の印を出す
#[gpui_kit::test]
fn selecting_without_vim_keeps_the_current_line_marked(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\n", without_vim);
    let (marked, _) = current_line(&view, cx);
    assert!(marked.background.is_some(), "{marked:?}");
    press(cx, "shift-down");
    press(cx, "shift-down");
    assert!(!view.read_with(cx, |view, cx| {
        view.editor.read(cx).selected_range().is_empty()
    }));
    assert_eq!(current_line(&view, cx).0, marked);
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

/// Visual モードを本文のクリックで抜けても、`gv` は抜ける前の選択を選び直す（Neovim と同じ。検索バーで抜けた
/// ときと同じ）。カーソルは押した所
#[gpui_kit::test]
fn a_click_out_of_visual_mode_keeps_the_selection_for_gv(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    keys(cx, "Vj");
    click_at(&view, cx, 9);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text_cursor(&view, cx), 9);
    keys(cx, "gv");
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    assert_eq!(selected(&view, cx), 0..8);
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

/// Visual モードで開いただけのファイルの終わりの空の行を押しても、Normal モードと同じく最後の行の頭へ置き直す
#[gpui_kit::test]
fn a_click_after_the_final_newline_in_visual_mode_lands_on_the_last_line(cx: &mut TestAppContext) {
    const TEXT: &str = "a\nb\n";
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "v");
    click_at(&view, cx, TEXT.len());
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text_cursor(&view, cx), 2);
    keys(cx, "j");
    assert_eq!(text_cursor(&view, cx), 2);
}

/// 開いただけのファイルの終わりの空の行でも、Insert モードでは押した所に置く（打って足した行と見分けないので、
/// 置き直さない）。打った文字は最後の改行の後ろに入る（Neovim はこの行がないので、最後の行へ置く）
#[gpui_kit::test]
fn a_click_after_the_final_newline_in_insert_mode_stays_on_the_empty_row(cx: &mut TestAppContext) {
    const TEXT: &str = "a\nb\n";
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "i");
    click_at(&view, cx, TEXT.len());
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(text_cursor(&view, cx), TEXT.len());
    keys(cx, "c<esc>");
    assert_eq!(text(&view, cx), "a\nb\nc");
}

/// 置換モードでも、開いただけのファイルの終わりの空の行を押すと、そこに置く。打った文字は最後の改行の後ろに
/// 入る（上書きする文字がないので足す）
#[gpui_kit::test]
fn a_click_after_the_final_newline_in_replace_mode_stays_on_the_empty_row(cx: &mut TestAppContext) {
    const TEXT: &str = "a\nb\n";
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "R");
    click_at(&view, cx, TEXT.len());
    assert_eq!(mode(&view, cx), ModeKind::Replace);
    assert_eq!(text_cursor(&view, cx), TEXT.len());
    keys(cx, "c<esc>");
    assert_eq!(text(&view, cx), "a\nb\nc");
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

/// Vim の `u` で元に戻すと、カーソルは段が覚えた所（消す前のカーソル）へ動く（エディタコンポーネントは動かさない）
#[gpui_kit::test]
fn undo_moves_the_cursor_to_the_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nxyz\nthree\n", |_| {});
    keys(cx, "jdd");
    assert_eq!(text(&view, cx), "one\nthree\n");
    keys(cx, "gg");
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\nxyz\nthree\n");
    assert_eq!(
        text_cursor(&view, cx),
        4,
        "消す前のカーソル（消した行の頭）"
    );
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

/// 元に戻すと、段が覚えた、変更のコマンドを打ち始めたときのカーソル（Visual モード・Insert モード・`:`・`.`・マクロ
/// も、それを始めたキーの前）。やり直すと、そのカーソルか変わった行の保ちたい列（Neovim と同じきまり）。前と後で同じ
/// 頭の文字があっても飛ばさない。期待値は `nvim --clean --headless` で確かめたもの（テキストと打つキーと、最後の
/// カーソルの行:列）
#[gpui_kit::test]
fn undo_and_redo_land_like_neovim(cx: &mut TestAppContext) {
    let cases = [
        // 語を変える（`cat` を `cab` に。頭の `ca` は同じ）。元に戻すと `c` を打った所、やり直すと語の頭
        ("cat cat cat\n", "wciwcab<esc>u", "1:5"),
        ("cat cat cat\n", "wlciwcab<esc>u", "1:6"),
        ("cat cat cat\n", "wciwcab<esc>u0<c-r>", "1:5"),
        ("cat cat cat\n", "wcwcab<esc>0u", "1:5"),
        // Insert モードで打った（元に戻すと `i` `A` `a` を打った所）
        ("abc def\n", "wiabc<esc>0u", "1:5"),
        ("abc def\n", "wAabc<esc>u", "1:5"),
        ("abc def\n", "wAabc<esc>u0<c-r>", "1:5"),
        ("abc def\n", "wadef<esc>u", "1:5"),
        // 1 文字を消した（同じ文字が続いても、消した所）
        ("abc def\n", "wxu0<c-r>", "1:5"),
        ("aab\n", "xu", "1:1"),
        ("aab\n", "xu$<c-r>", "1:1"),
        ("aab\n", "lx0u", "1:2"),
        // カーソルより前から変えた（元に戻すとオペレータ・`v` を打った所）
        ("abc def\n", "wldb$u", "1:6"),
        ("abc def\n", "wld0$u", "1:6"),
        ("abc def\n", "wlviwd$u", "1:6"),
        ("abc def\n", "wlviwd$u0<c-r>", "1:4"),
        ("abc def\n", "wlgUiw$u", "1:6"),
        // 1 文字を置き換えた・大文字と小文字を入れ替えた・置換モードで打った
        ("cat cat cat\n", "wlrou", "1:6"),
        ("cat cat cat\n", "wl3~$u", "1:6"),
        ("cat cat cat\n", "wRdog<esc>u", "1:5"),
        ("cat cat cat\n", "wRdog<esc>u$<c-r>", "1:5"),
        // 行ごとの置き換え（元に戻すと `:` `cc` `gUU` を打った所）
        ("b b\nb a\nc a\n", ":%s/a/xy/g<enter>u", "1:1"),
        ("b b\nb a\nc a\n", ":%s/a/xy/g<enter>uG<c-r>", "1:1"),
        ("cat cat cat\n", ":s/cat/cow/g<enter>$u", "1:1"),
        ("a\ncat x cat x cat\n", ":%s/cat/dog/g<enter>u", "1:1"),
        ("b b\nb a\nc a\n", ":g/a/s//xy/<enter>u", "1:1"),
        ("abc\n  def\nghi\n", "jlllccxy<esc>u", "2:4"),
        ("abc\n  def\nghi\n", "jlllgUU0u", "2:4"),
        // 繰り返し（`.`・マクロ）
        ("cat cat cat\n", "cwcow<esc>w.u", "1:5"),
        ("cat cat cat\n", "cwcow<esc>w.u0<c-r>", "1:5"),
        ("cat cat cat\n", "qacwcow<esc>qw@au", "1:5"),
        ("cat cat cat\n", "qacwcow<esc>qw@au0<c-r>", "1:5"),
        // 行・数・貼り付け・Insert の Backspace・Visual（変える前のカーソル。Vim が伝えた所と、エディタが打った所）
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwddu", "2:9"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwddu<c-r>", "2:3"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jww3ddu<c-r>", "1:9"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwJu", "2:9"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwyiwpu", "2:9"),
        (
            "abc def ghi\n    qux 12 quux\nend\n",
            "jwwyiwpu<c-r>",
            "2:9",
        ),
        (
            "abc def ghi\n    qux 12 quux\nend\n",
            "jwwoabc<esc>u",
            "2:9",
        ),
        (
            "abc def ghi\n    qux 12 quux\nend\n",
            "jwwOabc<esc>u<c-r>",
            "2:7",
        ),
        (
            "abc def ghi\n    qux 12 quux\nend\n",
            "jww:d<enter>u",
            "2:9",
        ),
        ("abc def ghi\n    qux 12 quux\nend\n", "jww<c-a>u", "2:9"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jww>>u<c-r>", "2:9"),
        // 範囲の全部を保存するコマンドは、頭の行が変わらなくても範囲の中の変える前のカーソルへ
        ("\n\n\nab\ncd\n", "4>>u", "1:1"),
        ("\n\n\nab\ncd\n", "4>>u<c-r>", "1:1"),
        ("\n\n\nab\ncd\n", "V3jrxu", "1:1"),
        ("a\nb\nc\n1\ne\n", "V3j<c-a>u", "1:1"),
        ("a\nb\nc\nz\ny\n", ":1,5sort<enter>u", "1:1"),
        ("a\nb\n    c\nd\n", "ggVGgqu", "1:1"),
        (
            "abc def ghi\n    qux 12 quux\nend\n",
            "jwwa<bs><bs><esc>u",
            "2:9",
        ),
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwVjdu", "2:9"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jjdku", "3:1"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwvjdu", "2:9"),
        ("abc def ghi\n    qux 12 quux\nend\n", "jwwx$uj", "3:3"),
    ];
    let mut wrong = Vec::new();
    for (before, typed, expected) in cases {
        let (view, cx) = open(cx, "a.txt", before, |_| {});
        keys(cx, typed);
        let found = view.read_with(cx, DocumentView::position);
        if found != expected {
            wrong.push(format!(
                "{before:?} {typed}: {found}（Neovim は {expected}）"
            ));
        }
        // この件のウインドウを閉じる。閉じずにためると、次の件で配色を当てるたびに、たまったウインドウのどれにも
        // 知らせが届き、件数の 2 乗で遅くなる（`against_core` と同じ）
        drop(view);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 検索バーで 1 つずつ置き換えた（`cat` を `cow` に。頭の `c` は同じ）のを元に戻すと、置き換えた語の頭へ
/// （Neovim の `cgn` で置き換えたときと同じ）。やり直しも同じ
#[gpui_kit::test]
fn undoing_replacements_from_the_find_bar_lands_on_the_replaced_word(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat cat\n", |_| {});
    super::find_bar::find_and_replace(cx, "cat", "cow");
    keys(cx, "<enter><enter><enter>");
    assert_eq!(text(&view, cx), "cow cow cow\n");
    keys(cx, "<esc>");
    let position = |cx: &mut VisualTestContext| view.read_with(cx, DocumentView::position);
    for expected in ["1:9", "1:5", "1:1"] {
        keys(cx, "u");
        assert_eq!(position(cx), expected, "元に戻す");
    }
    assert_eq!(text(&view, cx), "cat cat cat\n");
    for expected in ["1:1", "1:5", "1:9"] {
        keys(cx, "<c-r>");
        assert_eq!(position(cx), expected, "やり直す");
    }
    assert_eq!(text(&view, cx), "cow cow cow\n");
}

/// Vim のキーを通さずに（Cmd-Z・メニューで）元に戻しても、`u` と同じ所（`:2t3` で写した行を、写した行の行末から
/// 消し戻すと、`:` を打つ前のカーソル。Neovim の `u` と同じ `1:3`）
#[gpui_kit::test]
fn undo_from_the_shortcut_or_the_menu_lands_like_vim_undo(cx: &mut TestAppContext) {
    let undos: [fn(&mut VisualTestContext); 3] = [
        |cx| keys(cx, "u"),
        |cx| press(cx, &primary("z")),
        |cx| act(cx, Undo),
    ];
    for undo in undos {
        let (view, cx) = open(cx, "a.txt", "abc\nfoo bar\nxyz\n", |_| {});
        keys(cx, "ll:2t3<enter>G$");
        undo(cx);
        assert_eq!(text(&view, cx), "abc\nfoo bar\nxyz\n");
        assert_eq!(view.read_with(cx, DocumentView::position), "1:3");
        assert_eq!(mode(&view, cx), ModeKind::Normal);
    }
}

/// Vim を使わないときも同じきまり（変わった行に置くなら変更の始まり）。Backspace で消したのを戻すと、消し始めた所
/// （戻した文字列の後ろ）。打った文字を戻すと、打ち始めた所
#[gpui_kit::test]
fn undo_without_vim_lands_on_the_cursor_before_the_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc def\n", without_vim);
    keys(cx, "<right><right><right><right><bs><bs>");
    assert_eq!(text(&view, cx), "abdef\n");
    press(cx, &primary("z"));
    assert_eq!(text(&view, cx), "abc def\n");
    assert_eq!(text_cursor(&view, cx), 4, "消し始めた所");
    keys(cx, "xy");
    assert_eq!(text(&view, cx), "abc xydef\n");
    press(cx, &primary("z"));
    assert_eq!(text(&view, cx), "abc def\n");
    assert_eq!(text_cursor(&view, cx), 4, "打ち始めた所");
}

/// 本文の色を書いていない暗いテーマ
const DARK_WITHOUT_EDITOR_BACKGROUND: &str = r#"{
  "name": "Bare",
  "themes": [{
    "name": "Bare Dark",
    "mode": "dark",
    "highlight": { "syntax": {} },
  }],
}"#;

/// zz が描くカーソルのときに上書きする本文の見た目の地の色は、上流の入力欄と同じ決め方にする（テーマの本文の色、
/// なければ入力欄の地の色）。決め方が違うと、テーマが本文の色を書いていなければ、Visual モードに入るたびに地の色が
/// 変わる
#[gpui_kit::test]
fn the_overridden_editor_style_has_the_upstream_background(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (_view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    cx.update(|_, cx| crate::theme::register(DARK_WITHOUT_EDITOR_BACKGROUND, cx).unwrap());
    let mut config = zz_core::config::AppConfig::default();
    config.theme.preset = zz_core::config::NonBlank::parse("Bare Dark").unwrap();
    cx.update(|window, cx| crate::theme::apply(&config, window, cx));
    cx.run_until_parked();
    let (background, upstream, screen) = cx.update(|_, cx| {
        let theme = cx.theme();
        let caret = theme.caret;
        (
            super::super::cursor::editor_style(cx, caret, None).background,
            theme.input_background(),
            theme.background,
        )
    });
    assert_eq!(background, upstream);
    assert_ne!(upstream, screen, "暗いテーマでは入力欄の地は画面の地と違う");
}
