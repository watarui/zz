//! 次の同じ語を選ぶ（Cmd-D。Linux は Ctrl-D）: 同じ文字列の選択を足していき、
//! 打つとまとめて書き換える。

use std::ops::Range;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::CursorBlinking;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::cursor::Look;

use super::{act, keys, message, mode, open, press, primary, selected, text, without_vim};
use crate::actions::SelectNextOccurrence;

/// 次の同じ語を選ぶ（ショートカット）
fn select_next(cx: &mut VisualTestContext) {
    press(cx, &primary("d"));
}

/// Vim の Insert モードで次の同じ語を選ぶ。Linux の Ctrl-D は Vim の字下げを戻すキー（Linux 版の Vim と同じ）なので、
/// コマンドを直接送る（パレットから選ぶのと同じ）
fn select_next_in_insert(cx: &mut VisualTestContext) {
    if cfg!(target_os = "macos") {
        select_next(cx);
    } else {
        act(cx, SelectNextOccurrence);
    }
}

#[gpui_kit::test]
fn first_press_selects_the_word_at_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "let total = total + 1\n", without_vim);
    keys(cx, "<right><right><right><right><right>");
    select_next(cx);
    assert_eq!(selected(&view, cx), 4..9);
}

#[gpui_kit::test]
fn later_presses_add_the_next_occurrences_and_typing_rewrites_them_all(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo baz foo\n", without_vim);
    select_next(cx);
    select_next(cx);
    select_next(cx);
    keys(cx, "qux");
    assert_eq!(text(&view, cx), "qux bar qux baz qux\n");
}

#[gpui_kit::test]
fn the_search_wraps_around_to_the_start_of_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo x foo x foo\n", without_vim);
    // 2 つ目の foo から始めて、3 つ目、先頭の foo の順に足す
    keys(cx, "<right><right><right><right><right><right>");
    select_next(cx);
    assert_eq!(selected(&view, cx), 6..9);
    select_next(cx);
    select_next(cx);
    keys(cx, "y");
    assert_eq!(text(&view, cx), "y x y x y\n");
}

#[gpui_kit::test]
fn tells_when_no_other_occurrence_is_left(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar\n", without_vim);
    select_next(cx);
    select_next(cx);
    assert_eq!(
        message(&view, cx),
        ("No other occurrences".to_string(), false)
    );
    assert_eq!(selected(&view, cx), 0..3);
}

#[gpui_kit::test]
fn a_selection_that_is_not_a_word_looks_for_the_same_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a-b a-b\n", without_vim);
    keys(cx, "<s-right><s-right><s-right>");
    assert_eq!(selected(&view, cx), 0..3);
    select_next(cx);
    keys(cx, "z");
    assert_eq!(text(&view, cx), "z z\n");
}

#[gpui_kit::test]
fn moving_the_cursor_starts_over_from_the_word_there(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo bar\n", without_vim);
    select_next(cx);
    assert_eq!(selected(&view, cx), 0..3);
    // 選択を外して bar へ動く
    keys(cx, "<right><right>");
    select_next(cx);
    assert_eq!(selected(&view, cx), 4..7);
    select_next(cx);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "foo x foo x\n");
}

#[gpui_kit::test]
fn a_cursor_away_from_any_word_selects_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo  bar\n", without_vim);
    keys(cx, "<right><right><right><right>");
    select_next(cx);
    assert_eq!(selected(&view, cx), 4..4);
}

#[gpui_kit::test]
fn works_in_vim_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |_| {});
    keys(cx, "i");
    select_next_in_insert(cx);
    select_next_in_insert(cx);
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "x bar x\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 複数のカーソルで打っているときの Tab と Backspace は、どのカーソルにも当たる（エディタの Tab と Backspace。
/// カーソルが 1 つのときの Vim の `smarttab` に直さない）
#[gpui_kit::test]
fn tab_and_backspace_reach_every_cursor_in_vim_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |_| {});
    keys(cx, "i");
    select_next_in_insert(cx);
    select_next_in_insert(cx);
    keys(cx, "x<tab>");
    assert_eq!(text(&view, cx), "x     bar x    \n");
    keys(cx, "<bs><esc>");
    assert_eq!(text(&view, cx), "x    bar x   \n");
}

/// Vim の Normal モードでは使えない（Vim は選択を 1 つとして扱うので、足した選択が消える）。メニューから選んでも同じ
#[gpui_kit::test]
fn is_refused_in_vim_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |_| {});
    act(cx, SelectNextOccurrence);
    assert_eq!(
        message(&view, cx),
        (
            "Select Next Occurrence works only in Insert mode or with Vim off".to_string(),
            true
        )
    );
    assert_eq!(selected(&view, cx), 0..0);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 字下げだけの行で Enter を押すと、どのカーソルにも改行が入り、それぞれの改行した行の字下げを消す
/// （1 つのカーソルのときと同じ。Neovim の 'autoindent'）。選択は 1 つにならない
#[gpui_kit::test]
fn enter_on_blank_lines_breaks_and_strips_the_indent_at_every_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "  foo\n  foo\n", |_| {});
    keys(cx, "wi");
    select_next_in_insert(cx);
    select_next_in_insert(cx);
    // 1 回目の Enter で選んだ語を改行と字下げに置き換え、2 回目は字下げだけの行で押す
    keys(cx, "<enter><enter>x<esc>");
    assert_eq!(text(&view, cx), "  \n\n  x\n  \n\n  x\n");
    // Insert 1 回分を 1 回で戻す
    keys(cx, "u");
    assert_eq!(text(&view, cx), "  foo\n  foo\n");
}

/// 比べる元: Vim の Insert の 1 つのカーソルでは、字下げだけの行の Enter は改行した行の字下げを消す
#[gpui_kit::test]
fn enter_on_a_blank_line_strips_the_indent_with_one_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "  foo\n  foo\n", |_| {});
    keys(cx, "wcw<enter><enter>x<esc>");
    assert_eq!(text(&view, cx), "  \n\n  x\n  foo\n");
}

/// 主のカーソルの行が字下げだけでも、行の途中で改行したカーソルの行の字下げは消さない（1 つのカーソルで行の途中で
/// 改行したときと同じ）
#[gpui_kit::test]
fn enter_at_many_cursors_keeps_the_indent_where_the_line_goes_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "  foo\n  foo.bar\n", |_| {});
    keys(cx, "wi");
    select_next_in_insert(cx);
    select_next_in_insert(cx);
    keys(cx, "<enter><enter>x<esc>");
    assert_eq!(text(&view, cx), "  \n\n  x\n  \n  \n  x.bar\n");
}

/// `jk` で Insert モードを抜けると、どの選択の場所でも打った `j` が消え、カーソルは 1 つになる
#[gpui_kit::test]
fn leaving_insert_mode_with_jk_removes_the_j_at_every_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |_| {});
    keys(cx, "i");
    select_next_in_insert(cx);
    select_next_in_insert(cx);
    keys(cx, "xjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "x bar x\n");
    // Esc で抜けたときと同じく、主のカーソル（最初の選択）で打った `x` の上に 1 つにまとまる
    assert_eq!(selected(&view, cx), 0..0);
}

// MARK: 足したカーソルの見え方

/// エディタコンポーネントの選択の数と、zz が自分で描くカーソルの形（`None` ならエディタコンポーネントが描く）
fn selections_and_look(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> (usize, Option<Look>) {
    cx.update(|window, cx| {
        let view = view.read(cx);
        (
            view.editor.read(cx).selections().len(),
            view.cursor_look(window, cx).map(|(look, _)| look),
        )
    })
}

/// 点滅が独自のもの（`smooth` など）でも、選択を足して打ったあとは、足したカーソルもエディタコンポーネントが描く
/// （zz は主のカーソルしか描けないので、エディタコンポーネントのカーソルを透明にすると足したほうが消える）
#[gpui_kit::test]
fn added_cursors_stay_visible_after_typing_with_a_custom_blink(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |config| {
        without_vim(config);
        config.cursor.blinking = CursorBlinking::Smooth;
    });
    assert_eq!(selections_and_look(&view, cx), (1, Some(Look::Line)));
    select_next(cx);
    select_next(cx);
    assert_eq!(selections_and_look(&view, cx), (2, None));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "x bar x\n");
    assert_eq!(selections_and_look(&view, cx), (2, None));
}

/// Vim の Insert モードでも同じ
#[gpui_kit::test]
fn added_cursors_stay_visible_after_typing_in_vim_insert_mode_with_a_custom_blink(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\n", |config| {
        config.cursor.blinking = CursorBlinking::Phase;
    });
    keys(cx, "i");
    select_next_in_insert(cx);
    select_next_in_insert(cx);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "x bar x\n");
    assert_eq!(selections_and_look(&view, cx), (2, None));
    // Esc でカーソルが 1 つに戻ったら、また zz が描く（Normal モードのブロック）
    keys(cx, "<esc>");
    assert_eq!(selections_and_look(&view, cx), (1, Some(Look::Block)));
}

/// Vim を使わないとき、字下げだけの行の Enter は、カーソルが 1 つでも複数でも字下げを残す（エディタの Enter のまま）。
/// 複数のカーソルのときも、それぞれのカーソルで 1 つのときと同じ結果になる
#[gpui_kit::test]
fn enter_on_blank_lines_keeps_the_indent_at_every_cursor_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "  foo\n  foo\n", without_vim);
    keys(cx, "<right><right>");
    select_next(cx);
    select_next(cx);
    // 1 回目の Enter で選んだ語を改行と字下げに置き換え、2 回目は字下げだけの行で押す
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(text(&view, cx), "  \n  \n  \n  \n  \n  \n");
}

/// 比べる元: Vim を使わないときの 1 つのカーソルでは、字下げだけの行の Enter は字下げを残す
#[gpui_kit::test]
fn enter_on_a_blank_line_keeps_the_indent_with_one_cursor_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "  foo\n  foo\n", without_vim);
    keys(cx, "<right><right>");
    press(cx, "shift-right");
    press(cx, "shift-right");
    press(cx, "shift-right");
    press(cx, "enter");
    press(cx, "enter");
    assert_eq!(text(&view, cx), "  \n  \n  \n  foo\n");
}

// ---- エディタコンポーネントの選択の一覧（`selections`・`set_selections`） ----

/// 選択の一覧（範囲と、動く側の端が頭にあるか）
type Selections = Vec<(Range<usize>, bool)>;

fn selections(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Selections {
    view.read_with(cx, |view, cx| view.editor.read(cx).selections())
}

fn set_selections(view: &Entity<DocumentView>, cx: &mut VisualTestContext, list: Selections) {
    view.update(cx, |view, cx| {
        view.editor
            .update(cx, |state, cx| state.set_selections(list, cx));
    });
    cx.run_until_parked();
}

/// 一覧は、主の選択が先頭で、ほかは前から順。向き（動く側の端が頭）も読み書きできる
#[gpui_kit::test]
fn the_selection_list_has_the_main_selection_first_and_the_others_in_order(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.txt", "aa bb cc dd\n", without_vim);
    set_selections(&view, cx, vec![(6..8, false), (9..11, true), (0..2, false)]);
    assert_eq!(
        selections(&view, cx),
        [(6..8, false), (0..2, false), (9..11, true)]
    );
    assert_eq!(selected(&view, cx), 6..8);
}

/// 重なる範囲と接する範囲は 1 つにまとめる（主の選択を含むものが主の選択のまま）
#[gpui_kit::test]
fn overlapping_and_touching_selections_are_merged(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "aa bb cc dd\n", without_vim);
    set_selections(
        &view,
        cx,
        vec![(3..5, false), (0..4, false), (6..8, false), (8..11, false)],
    );
    assert_eq!(selections(&view, cx), [(0..5, false), (6..11, false)]);
}

/// 空の一覧では何も変えない
#[gpui_kit::test]
fn an_empty_selection_list_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "aa bb cc dd\n", without_vim);
    set_selections(&view, cx, vec![(0..2, false), (6..8, false)]);
    set_selections(&view, cx, Vec::new());
    assert_eq!(selections(&view, cx), [(0..2, false), (6..8, false)]);
}

/// 次の同じ語を選んで足した選択は、エディタコンポーネントの選択の一覧に入る（zz の側では覚えない）
#[gpui_kit::test]
fn the_added_occurrences_are_in_the_selection_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo baz foo", without_vim);
    select_next(cx);
    select_next(cx);
    select_next(cx);
    assert_eq!(
        selections(&view, cx),
        [(0..3, false), (8..11, false), (16..19, false)]
    );
}

/// 選択の一覧に別の所の選択（alt-click で足したもの）が混ざっていても、次の同じ語は主の選択の文字列で探し、
/// どの選択とも重ならない次の出現を足す
#[gpui_kit::test]
fn the_next_occurrence_skips_every_selection_in_the_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo baz foo", without_vim);
    set_selections(
        &view,
        cx,
        vec![(0..3, false), (8..11, false), (4..5, false)],
    );
    select_next(cx);
    assert_eq!(
        selections(&view, cx),
        [
            (0..3, false),
            (4..5, false),
            (8..11, false),
            (16..19, false)
        ]
    );
}
