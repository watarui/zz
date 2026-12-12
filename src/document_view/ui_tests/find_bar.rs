//! 検索・置換バー: 開く（Cmd-F・置換は Cmd-Option-F / Linux は Ctrl-H。どちらも同じ 2 行のバーで、フォーカスする
//! 欄だけが違う）・打つたびに探す・次へ / 前へ・大文字小文字と正規表現の切り替え・置換・すべて置換・
//! 選択から検索（Cmd-E）・閉じる・狭いウインドウ。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::app::find::{BarState, COUNT_LIMIT};
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::find_bar::{COUNT_DELAY, PATTERN_ID, REPLACEMENT_ID};
use super::{
    TABLE, act, keys, message, mode, open, press, primary, selected, summary, table, text,
    text_cursor, without_vim,
};
use crate::actions::OpenFind;
use crate::test_support::{LogLine, capture_log, click, render, room_at, set_clipboard};

/// 置換バーを開くキー（`keymap` と同じ）
pub(super) fn replace_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    }
}

/// バーを開いているか
pub(super) fn state(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> BarState {
    view.read_with(cx, |view, _| view.find.machine().state())
}

/// フォーカスのある欄（`"pattern"` か `"replacement"`）と、2 つの欄の中身（検索語・置換文字列）
pub(super) fn fields(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> (Option<&'static str>, String, String) {
    cx.update(|window, cx| view.read(cx).find.fields(window, cx))
}

/// 描いてから、バーが 2 行か（置換欄が、検索欄の下の行にある）
fn has_two_rows(cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|window, _| {
        let pattern = window.find(PATTERN_ID).bounds();
        window
            .try_find(REPLACEMENT_ID)
            .is_some_and(|replacement| replacement.bounds().top() >= pattern.bottom())
    })
}

/// 一致の数と、選んでいる一致の番号（バーの「1/3」）
fn count(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, Option<usize>) {
    view.read_with(cx, |view, _| {
        let machine = view.find.machine();
        (machine.matches().len(), machine.current())
    })
}

/// 検索語の入力欄の右端に出している一致の数（`1/3`・`3 matches`）
fn shown_count(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, _| view.find.shown_count())
}

/// 検索語の入力欄の中身と、そこにフォーカスがあるか
fn pattern_field(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, bool) {
    cx.update(|window, cx| view.read(cx).find.pattern_field(window, cx))
}

/// 検索バーを開く（メニュー・パレットと同じアクション）。
///
/// ショートカット（Cmd-F）は使わない。Linux の Vim の Normal / Visual モードでは、Ctrl-F を Vim（1 画面下へ）が
/// 先に受けるため。ショートカットは `cmd_f_opens_the_bar_even_in_vim_normal_mode`（macOS）と、Vim を切った
/// `use_selection_for_find_then_find_next_without_the_bar` で確かめる
fn open_find(cx: &mut VisualTestContext) {
    act(cx, OpenFind);
}

/// 検索バーを開いて、検索語を打つ
fn find(cx: &mut VisualTestContext, pattern: &str) {
    open_find(cx);
    keys(cx, pattern);
}

/// 置換で開いて（フォーカスは置換欄に行く）、検索語と置換文字列を打つ（欄は押してフォーカスを移す）
pub(super) fn find_and_replace(cx: &mut VisualTestContext, pattern: &str, replacement: &str) {
    press(cx, replace_key());
    click(cx, PATTERN_ID);
    keys(cx, pattern);
    click(cx, REPLACEMENT_ID);
    keys(cx, replacement);
}

// MARK: 探す

#[gpui_kit::test]
fn opening_the_bar_and_typing_selects_the_first_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\nthree two\n", |_| {});
    open_find(cx);
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(pattern_field(&view, cx), (String::new(), true));
    keys(cx, "two");
    assert_eq!(selected(&view, cx), 4..7);
    assert_eq!(count(&view, cx), (2, Some(0)));
    // 打った文字は本文に入らない（Vim にも届かない）
    assert_eq!(text(&view, cx), "one two\nthree two\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 検索で開いても、バーはいつも 2 行（置換欄は検索欄の下の行）。フォーカスは検索欄
#[gpui_kit::test]
fn opening_for_find_also_shows_the_replacement_field(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    open_find(cx);
    assert!(has_two_rows(cx));
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), String::new(), String::new())
    );
}

/// 表表示の `/` も同じ 2 行のバー。Tab で置換欄へ移り、すべて置換できる（表はテキストの変化から作り直る）
#[gpui_kit::test]
fn the_table_slash_opens_the_same_two_row_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/e");
    assert!(has_two_rows(cx));
    press(cx, "tab");
    keys(cx, "E");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "e".into(), "E".into())
    );
    click(cx, "replace-all");
    assert_eq!(text(&view, cx), "a,b,c\nd,E,f\ng,h,i\nj,k,l\n");
}

/// ウインドウが狭いときは入力欄が縮み、ボタン（閉じる・置換の行の右端のすべて置換）は右端で切れない。
/// 広ければ入力欄は 320 px
#[gpui_kit::test]
fn the_fields_shrink_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "one\n", |_| {});
    open_find(cx);
    let measure = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(size(px(width), px(400.)));
        render(cx);
        cx.update(|window, _| {
            let bounds = |id: &'static str| window.find(id).bounds();
            (
                bounds(PATTERN_ID).size.width,
                bounds(REPLACEMENT_ID).size.width,
                bounds("hide").right().max(bounds("replace-all").right()),
            )
        })
    };
    let (pattern, replacement, _) = measure(cx, 1200.);
    assert_eq!((pattern, replacement), (px(320.), px(320.)));
    let (pattern, replacement, right) = measure(cx, 360.);
    assert!(
        px(0.) < pattern && pattern < px(320.),
        "検索欄が縮む: {pattern:?}"
    );
    assert!(
        px(0.) < replacement && replacement < px(320.),
        "置換欄が縮む: {replacement:?}"
    );
    assert!(right <= px(360.), "ボタンが右端で切れない: {right:?}");
}

/// 幅 400 px（と、もっと狭い 360 px）でも、ボタンは広いときと同じ幅のまま（文字が切れない）。どちらの行も、
/// 欄とボタンは左から順に重ならずに並び、どれもウインドウの中にある
#[gpui_kit::test]
fn the_buttons_keep_their_width_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "one\n", |_| {});
    open_find(cx);
    let rows: [&[&'static str]; 2] = [
        &[PATTERN_ID, "case", "regex", "previous", "next", "hide"],
        &[REPLACEMENT_ID, "replace", "replace-all"],
    ];
    let measure = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(size(px(width), px(400.)));
        render(cx);
        cx.update(|window, _| {
            let bounds = |id: &'static str| (id, window.find(id).bounds());
            rows.map(|row| row.iter().map(|id| bounds(id)).collect::<Vec<_>>())
        })
    };
    let wide = measure(cx, 1200.);
    for width in [400., 360.] {
        let narrow = measure(cx, width);
        for (wide, narrow) in wide.iter().zip(&narrow) {
            for pair in narrow.windows(2) {
                let ((left_id, left), (right_id, right)) = (pair[0], pair[1]);
                assert!(
                    left.right() <= right.left(),
                    "幅 {width}: {left_id} {left:?} と {right_id} {right:?} が重なる"
                );
            }
            for ((id, wide), (_, narrow)) in wide.iter().zip(narrow).skip(1) {
                assert_eq!(
                    narrow.size.width, wide.size.width,
                    "幅 {width}: {id} が縮んだ"
                );
                assert!(
                    px(0.) <= narrow.left() && narrow.right() <= px(width),
                    "幅 {width}: {id} {narrow:?} がウインドウからはみ出す"
                );
            }
        }
    }
}

/// macOS では、Vim の Normal モードでも Cmd-F で開く（Linux の Ctrl-F は Vim が先に受ける）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_f_opens_the_bar_even_in_vim_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    press(cx, "cmd-f");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(pattern_field(&view, cx), (String::new(), true));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

#[gpui_kit::test]
fn typing_selects_the_first_match_after_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\nab\nab\n", |_| {});
    keys(cx, "j");
    find(cx, "ab");
    assert_eq!(selected(&view, cx), 3..5);
    assert_eq!(count(&view, cx), (3, Some(1)));
}

#[gpui_kit::test]
fn enter_and_shift_enter_move_to_the_next_and_previous_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab ab\n", |_| {});
    find(cx, "ab");
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 3..5);
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 6..8);
    assert_eq!(count(&view, cx), (3, Some(2)));
    // 最後から次へは先頭に戻る
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 0..2);
    keys(cx, "<s-enter>");
    assert_eq!(selected(&view, cx), 6..8);
}

#[gpui_kit::test]
fn next_and_previous_buttons_move_between_matches(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab ab\n", |_| {});
    find(cx, "ab");
    click(cx, "next");
    assert_eq!(selected(&view, cx), 3..5);
    click(cx, "previous");
    assert_eq!(selected(&view, cx), 0..2);
}

/// 一致の数は「何番目/いくつ」。選択が一致から離れたら「いくつ」だけ
#[gpui_kit::test]
fn the_count_shows_the_selected_match_among_all(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab ab\n", without_vim);
    find(cx, "ab");
    click(cx, "next");
    assert_eq!(shown_count(&view, cx), "2/3");
    keys(cx, "x");
    assert_eq!(shown_count(&view, cx), "0 matches");
}

/// カーソルが一致の途中にあっても、一致のしっぽは選ばない（一致の全体を選ぶので、何番目かも出る）。
/// 1 つ置換は一致の全体を置き換える
#[gpui_kit::test]
fn the_cursor_inside_a_match_selects_the_whole_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "id 12345 x\n", |_| {});
    keys(cx, "5l");
    open_find(cx);
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"\d+");
    assert_eq!(selected(&view, cx), 3..8);
    assert_eq!(shown_count(&view, cx), "1/1");
    click(cx, REPLACEMENT_ID);
    keys(cx, "N");
    click(cx, "replace");
    assert_eq!(text(&view, cx), "id N x\n");
}

/// 大きいテキストでは、打っている間は一致を数えない（打ち終わって少し待ってから、裏で数える）。数え終わるまでは
/// 前に数えた一覧のままで、次・前のボタンは押せる。上限より多ければ、上限まで数えて `+` を付ける。
/// 一致を選ぶのは数えるのを待たない（上限より後ろの一致も選べる）
#[gpui_kit::test]
fn a_large_text_is_counted_after_a_pause_up_to_the_limit(cx: &mut TestAppContext) {
    let line = "ab\n";
    let large = line.repeat(LARGE_TEXT_BYTES / line.len() + 1);
    let (view, cx) = open(cx, "a.txt", &large, without_vim);
    find(cx, "ab");
    assert_eq!(selected(&view, cx), 0..2);
    assert_eq!(count(&view, cx), (0, None), "まだ数えていない");
    click(cx, "next");
    assert_eq!(selected(&view, cx), 3..5);
    cx.executor().advance_clock(COUNT_DELAY);
    cx.run_until_parked();
    assert_eq!(count(&view, cx), (COUNT_LIMIT, Some(1)));
    assert_eq!(shown_count(&view, cx), "2/20000+");
    // 先頭から前へは、数えた所より後ろの最後の一致へ
    click(cx, "previous");
    click(cx, "previous");
    assert_eq!(selected(&view, cx), large.len() - 3..large.len() - 1);
    assert_eq!(shown_count(&view, cx), "20000+ matches");
    // 続けて打っている間は、頼み直すたびに前の数えを捨てる（打ち終わってから 1 回だけ数える）
    keys(cx, "x");
    cx.executor().advance_clock(COUNT_DELAY / 2);
    keys(cx, "y");
    cx.executor().advance_clock(COUNT_DELAY / 2);
    cx.run_until_parked();
    assert_eq!(count(&view, cx).0, COUNT_LIMIT, "まだ前の一覧");
    cx.executor().advance_clock(COUNT_DELAY);
    cx.run_until_parked();
    assert_eq!(shown_count(&view, cx), "0 matches");
}

/// 閉じたあとも、本文から Cmd-G / Cmd-Shift-G（Linux は Ctrl）で次・前を探せる
#[gpui_kit::test]
fn find_next_and_previous_shortcuts_work_after_closing_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab ab\n", |_| {});
    find(cx, "ab");
    keys(cx, "<esc>");
    assert_eq!(state(&view, cx), BarState::Hidden);
    press(cx, &primary("g"));
    assert_eq!(selected(&view, cx), 3..5);
    press(cx, &primary("g"));
    assert_eq!(selected(&view, cx), 6..8);
    press(cx, &primary("shift-g"));
    assert_eq!(selected(&view, cx), 3..5);
}

#[gpui_kit::test]
fn escape_closes_the_bar_and_keys_go_back_to_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    find(cx, "two");
    keys(cx, "<esc>");
    assert_eq!(state(&view, cx), BarState::Hidden);
    assert!(!pattern_field(&view, cx).1);
    // 見つけた所から Vim で続けられる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "one wo\n");
}

#[gpui_kit::test]
fn the_close_button_closes_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    find(cx, "two");
    click(cx, "hide");
    assert_eq!(state(&view, cx), BarState::Hidden);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "one wo\n");
}

#[gpui_kit::test]
fn a_pattern_that_is_not_found_is_reported(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    find(cx, "zzz");
    assert_eq!(count(&view, cx), (0, None));
    keys(cx, "<enter>");
    assert_eq!(message(&view, cx), ("Not found".to_string(), true));
    assert_eq!(selected(&view, cx), 0..0);
}

/// Vim の Normal モードで検索バーが一致を選ぶと、描くカーソルとステータスバーの行・列は一致の頭（エディタ
/// コンポーネントのカーソルは一致の後ろ）。バーを閉じて打つ `x` も一致の頭に効く（Neovim の `/two<CR>x` と同じ）
#[gpui_kit::test]
fn the_cursor_is_drawn_at_the_head_of_the_selected_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nthree two\n", |_| {});
    find(cx, "two");
    assert_eq!(selected(&view, cx), 10..13);
    assert_eq!(
        text_cursor(&view, cx),
        13,
        "エディタコンポーネントのカーソルは一致の後ろ"
    );
    let shown = view.read_with(cx, DocumentView::shown_cursor);
    assert_eq!(shown, 10, "描くカーソルは一致の頭");
    assert_eq!(view.read_with(cx, DocumentView::position), "2:7");
    keys(cx, "<esc>");
    assert_eq!(view.read_with(cx, DocumentView::shown_cursor), 10);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "one\nthree wo\n");
    assert_eq!(view.read_with(cx, DocumentView::position), "2:7");
}

/// Vim を使わないときは、エディタコンポーネントのカーソル（一致の後ろ）のまま
#[gpui_kit::test]
fn without_vim_the_cursor_stays_after_the_selected_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nthree two\n", without_vim);
    find(cx, "two");
    assert_eq!(selected(&view, cx), 10..13);
    assert_eq!(view.read_with(cx, DocumentView::shown_cursor), 13);
    assert_eq!(view.read_with(cx, DocumentView::position), "2:10");
}

/// 次へのボタンを押している間（離す前）も、描くカーソルは今の一致の頭のまま（押している間だけ一致の後ろに
/// 描かない）。離すと次の一致の頭へ動く
#[gpui_kit::test]
fn holding_the_next_button_keeps_the_cursor_at_the_head_of_the_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\nthree two\n", |_| {});
    find(cx, "two");
    assert_eq!(selected(&view, cx), 4..7);
    render(cx);
    let next = cx.update(|window, _| window.find("next").bounds().center());
    cx.simulate_mouse_down(next, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let shown = view.read_with(cx, DocumentView::shown_cursor);
    assert_eq!(shown, 4, "押している間も一致の頭");
    cx.simulate_mouse_up(next, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected(&view, cx), 14..17);
    assert_eq!(view.read_with(cx, DocumentView::shown_cursor), 14);
}

/// 300 行のうち、21〜121 行目と 151〜251 行目が `begin` で始まり `end` で終わる、画面より長いかたまり
fn long_blocks() -> String {
    let lines: Vec<String> = (0..300)
        .map(|line| match line {
            20 | 150 => "begin".to_string(),
            120 | 250 => "end".to_string(),
            _ => format!("l{}", line + 1),
        })
        .collect();
    lines.join("\n") + "\n"
}

/// 正規表現で、画面より長い一致（`begin` から `end` までの行をまたぐかたまり）を探し、打って最初の一致へ、
/// 次へのボタンで 2 つ目の一致へ動く。どちらでも一致の頭（`begin` の行）が見える（一致の終わりを見せて、頭が
/// 画面の外に出ない）
fn shows_the_head_of_a_long_match(configure: impl FnOnce(&mut AppConfig), cx: &mut TestAppContext) {
    let text = long_blocks();
    let (view, cx) = open(cx, "a.txt", &text, configure);
    open_find(cx);
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"(?s)begin.*?end");
    let start =
        |view: &DocumentView, cx: &gpui_kit::App| view.editor.read(cx).selected_range().start;
    let first = text.find("begin").expect("the first block");
    assert_eq!(selected(&view, cx).start, first, "{}", summary(&view, cx));
    // 見えていなければ落ちる
    let shown = room_at(&view, cx, start);
    assert_eq!(shown.row, 20, "打って探す: {shown:?}");
    click(cx, "next");
    let second = text.rfind("begin").expect("the second block");
    assert_eq!(selected(&view, cx).start, second, "{}", summary(&view, cx));
    let shown = room_at(&view, cx, start);
    assert_eq!(shown.row, 150, "次へのボタン: {shown:?}");
}

#[gpui_kit::test]
fn a_match_longer_than_the_screen_shows_its_head(cx: &mut TestAppContext) {
    shows_the_head_of_a_long_match(|_| {}, cx);
}

/// Vim を使わないとき（描くカーソルは一致の後ろ）も、見せるのは一致の頭
#[gpui_kit::test]
fn without_vim_a_match_longer_than_the_screen_shows_its_head(cx: &mut TestAppContext) {
    shows_the_head_of_a_long_match(without_vim, cx);
}

/// Vim の Visual モードから検索バーで一致を選ぶと、Visual モードを抜けて Normal モードになる（Normal モードから
/// 使ったときと同じ: 本文の選択は一致、描くカーソルは一致の頭）。バーを閉じて打つキーは一致の頭から（抜けないと、
/// `x` が見えていない Visual モードの選択を消す）。`gv` は抜ける前の選択を選び直す
#[gpui_kit::test]
fn selecting_a_match_from_visual_mode_returns_to_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nx\nthree two\n", |_| {});
    keys(cx, "Vj");
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    find(cx, "two");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(selected(&view, cx), 12..15);
    let shown = view.read_with(cx, DocumentView::shown_cursor);
    assert_eq!(shown, 12, "描くカーソルは一致の頭");
    keys(cx, "<esc>x");
    assert_eq!(text(&view, cx), "one\nx\nthree wo\n");
    keys(cx, "gv");
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    assert_eq!(selected(&view, cx), 0..6);
}

/// Insert モードの `Ctrl-O` から入った Visual モードで検索バーを使い、一致を選んだら（置き換えても）、Esc で Visual
/// モードを抜けたときと同じく Insert モードへ戻る。モードの表示に `(insert)`（`Ctrl-O` のコマンドの待ち）を残さない
/// （Neovim も、`Ctrl-O v` の Visual モードを抜ければ Insert モード）。フォーカスは検索バーの欄のまま。バーを閉じて
/// 打つ文字は、Insert モードから検索バーを使ったときと同じく本文に入り、元に戻す 1 段になる
#[gpui_kit::test]
fn finding_from_visual_mode_entered_with_ctrl_o_returns_to_insert_mode(cx: &mut TestAppContext) {
    let status = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, DocumentView::status)
    };
    let (view, cx) = open(cx, "a.txt", "one\nx\nthree two\n", |_| {});
    keys(cx, "i<c-o>vj");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(status(&view, cx), "(insert)");
    find(cx, "two");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(status(&view, cx), "");
    assert_eq!(selected(&view, cx), 12..15);
    assert_eq!(pattern_field(&view, cx), ("two".to_string(), true));
    keys(cx, "<esc>");
    assert_eq!(state(&view, cx), BarState::Hidden);
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    let typed_into = summary(&view, cx);
    keys(cx, "ZZ<esc>");
    assert_eq!(text(&view, cx), "one\nx\nthree ZZ\n", "{typed_into}");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\nx\nthree two\n");

    // 置き換えたとき
    let (view, cx) = open(cx, "a.txt", "x cat\n", |_| {});
    keys(cx, "wi<c-o>viw");
    press(cx, replace_key());
    press(cx, "tab");
    keys(cx, "dog<enter>");
    assert_eq!(text(&view, cx), "x dog\n");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(status(&view, cx), "");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "cat".into(), "dog".into())
    );
}

/// 一致がなければ選択を動かさないので、Visual モードのまま（バーを閉じれば続けて使える）
#[gpui_kit::test]
fn visual_mode_stays_when_nothing_is_found(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nx\nthree two\n", |_| {});
    keys(cx, "Vj");
    find(cx, "zzz");
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    keys(cx, "<esc>d");
    assert_eq!(text(&view, cx), "three two\n");
}

/// 1 行の選択があれば、開いたときの検索語にする
#[gpui_kit::test]
fn opening_with_a_selection_searches_for_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two one\n", |_| {});
    keys(cx, "viw");
    open_find(cx);
    assert_eq!(pattern_field(&view, cx), ("one".to_string(), true));
    assert_eq!(count(&view, cx), (2, Some(0)));
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 8..11);
}

/// Cmd-E（Linux は Ctrl-E）で選択を検索語にして、バーを開かずに Cmd-G で次を探す
#[gpui_kit::test]
fn use_selection_for_find_then_find_next_without_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab cd ab\n", without_vim);
    keys(cx, "<s-right><s-right>");
    press(cx, &primary("e"));
    assert_eq!(state(&view, cx), BarState::Hidden);
    assert_eq!(selected(&view, cx), 0..2, "選択は動かさない");
    press(cx, &primary("g"));
    assert_eq!(selected(&view, cx), 6..8);
    // 開くと、その検索語が入っている
    press(cx, &primary("f"));
    assert_eq!(pattern_field(&view, cx).0, "ab");
}

#[gpui_kit::test]
fn the_case_button_matches_upper_and_lower_case_exactly(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "Ab ab AB\n", |_| {});
    find(cx, "ab");
    assert_eq!(count(&view, cx).0, 3);
    click(cx, "case");
    assert_eq!(count(&view, cx).0, 1);
    assert_eq!(selected(&view, cx), 3..5);
    click(cx, "case");
    assert_eq!(count(&view, cx).0, 3);
}

#[gpui_kit::test]
fn the_regex_button_searches_with_a_regular_expression(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a1 a.b a22\n", |_| {});
    find(cx, r"a\d+");
    assert_eq!(count(&view, cx).0, 0);
    click(cx, "regex");
    assert_eq!(count(&view, cx).0, 2);
    assert_eq!(selected(&view, cx), 0..2);
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 7..10);
}

#[gpui_kit::test]
fn an_invalid_regular_expression_finds_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a(b\n", |_| {});
    open_find(cx);
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, "(");
    assert!(view.read_with(cx, |view, _| view.find.machine().error().is_some()));
    keys(cx, "<enter>");
    assert_eq!(selected(&view, cx), 0..0);
    // 文字どおりに戻せば探せる
    click(cx, "regex");
    assert_eq!(selected(&view, cx), 1..2);
}

/// 開いている間に本文を書き換えれば、一致を数え直す
#[gpui_kit::test]
fn matches_are_recounted_when_the_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab\n", without_vim);
    find(cx, "ab");
    assert_eq!(count(&view, cx).0, 2);
    // バーを開いたまま、本文の行末を押して打つ
    let line_end = cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(5..5))
            .expect("the line is laid out")
            .center()
    });
    cx.simulate_click(line_end, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    keys(cx, " ab");
    assert_eq!(text(&view, cx), "ab ab ab\n");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(count(&view, cx).0, 3);
}

/// クリップボードに文字があっても、欄を押せばその欄にフォーカスが移る（検索語の欄から置換文字列の欄へ・
/// 本文を押したあとで検索語の欄へ）。マウスを離すたびにクリップボードを読み直すが、読んだだけでは
/// フォーカスを置き直さない（置き直すと、押した欄からフォーカスを奪う）
#[gpui_kit::test]
fn pressing_the_fields_focuses_them_with_text_on_the_clipboard(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    set_clipboard(cx, "copied");
    find_and_replace(cx, "two", "2");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "two".into(), "2".into())
    );
    // 本文を押す（Vim の Normal モードに戻り、フォーカスはバーから外れる）
    let start = cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(0..0))
            .expect("the line is laid out")
            .center()
    });
    cx.simulate_click(start, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(fields(&view, cx).0, None);
    click(cx, PATTERN_ID);
    keys(cx, "!");
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "two!".into(), "2".into())
    );
    assert_eq!(text(&view, cx), "one two\n");
}

// MARK: 置換

/// 置換で開いても（Cmd-Option-F / Linux は Ctrl-H）、検索で開いたときと同じく検索欄にフォーカスが行き、選んでいた
/// 語が入る（置換は検索の別名。置換欄はいつも見えていて、Tab で移る）
#[gpui_kit::test]
fn opening_for_replace_focuses_the_search_field(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two one\n", |_| {});
    keys(cx, "viw");
    press(cx, replace_key());
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "one".into(), String::new())
    );
    press(cx, "tab");
    keys(cx, "1");
    keys(cx, "<esc>");
    press(cx, replace_key());
    keys(cx, "two");
    assert_eq!(
        fields(&view, cx),
        (Some("pattern"), "two".into(), "1".into()),
        "開き直しても検索欄で、前の検索語を全部選んでいる"
    );
    assert_eq!(text(&view, cx), "one two one\n");
}

#[gpui_kit::test]
fn the_replace_button_replaces_the_current_match_and_selects_the_next(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(selected(&view, cx), 0..3);
    click(cx, "replace");
    assert_eq!(text(&view, cx), "dog cat\n");
    assert_eq!(selected(&view, cx), 4..7);
    assert_eq!(count(&view, cx), (1, Some(0)));
}

#[gpui_kit::test]
fn enter_in_the_replacement_field_replaces_the_current_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    keys(cx, "<enter>");
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "dog dog\n");
}

/// 置換欄の Cmd-Enter（Linux は Ctrl-Enter）は、入力欄から `secondary` の Enter として届き、何もしない（置き換えず、
/// 選んでいる一致も動かさず、バーも開いたまま）。Enter は 1 つ置換のまま
#[gpui_kit::test]
fn secondary_enter_in_the_replacement_field_does_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    // 入力欄が知らせた Enter（secondary, shift）
    let enters = Rc::new(RefCell::new(Vec::new()));
    cx.update(|_, cx| {
        let input = view.read(cx).find.replacement_input().clone();
        let enters = enters.clone();
        cx.subscribe(&input, move |_, event: &InputEvent, _| {
            if let InputEvent::PressEnter { secondary, shift } = event {
                enters.borrow_mut().push((*secondary, *shift));
            }
        })
        .detach();
    });
    press(cx, &primary("enter"));
    assert_eq!(*enters.borrow(), [(true, false)]);
    assert_eq!(text(&view, cx), "cat cat\n");
    assert_eq!(selected(&view, cx), 0..3);
    assert_eq!(state(&view, cx), BarState::Open);
    keys(cx, "<enter>");
    assert_eq!(*enters.borrow(), [(true, false), (false, false)]);
    assert_eq!(text(&view, cx), "dog cat\n");
}

/// 最後の一致を置き換えても（次の一致を選ばず、選択は置き換えた文字の後ろに残る）、フォーカスは置換欄のまま
/// （続けて打てる）。置換欄の Enter でも `Replace` のボタンでも、Vim を使うときも使わないときも同じ。
/// カーソルは置き換えた文字の後ろ（Vim の Normal モードでは、置けない行末なので行の最後の文字）
#[gpui_kit::test]
fn replacing_the_last_match_keeps_the_focus_in_the_replacement_field(cx: &mut TestAppContext) {
    for (style, configure, position) in [
        (
            "vim",
            (|_: &mut _| {}) as fn(&mut zz_core::config::AppConfig),
            "1:7",
        ),
        ("plain", without_vim, "1:8"),
    ] {
        for button in [false, true] {
            let case = format!("{style}, button {button}");
            let (view, cx) = open(cx, "a.txt", "cat cat\n", configure);
            find_and_replace(cx, "cat", "dog");
            for _ in 0..2 {
                if button {
                    click(cx, "replace");
                } else {
                    keys(cx, "<enter>");
                }
            }
            assert_eq!(text(&view, cx), "dog dog\n", "{case}");
            assert_eq!(
                fields(&view, cx),
                (Some("replacement"), "cat".into(), "dog".into()),
                "{case}"
            );
            assert_eq!(mode(&view, cx), ModeKind::Normal, "{case}");
            assert_eq!(
                view.read_with(cx, DocumentView::position),
                position,
                "{case}"
            );
            keys(cx, "s");
            assert_eq!(
                fields(&view, cx).2,
                "dogs",
                "{case}: 打った字は置換欄に入る"
            );
            assert_eq!(text(&view, cx), "dog dog\n", "{case}");
        }
    }
}

/// Visual モードのまま置換で開いて（選んだ語が検索語）、置換欄でただ 1 つの一致を置き換えても、フォーカスは置換欄
/// のまま。Visual モードは抜けて Normal モードに（一致を選んだときと同じ）、カーソルは置ける所（行の最後の文字）へ。
/// バーを閉じて打つキーはそこから
#[gpui_kit::test]
fn replacing_the_last_match_from_visual_mode_returns_to_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "x cat\n", |_| {});
    keys(cx, "wviw");
    press(cx, replace_key());
    press(cx, "tab");
    keys(cx, "dog<enter>");
    assert_eq!(text(&view, cx), "x dog\n");
    assert_eq!(
        fields(&view, cx),
        (Some("replacement"), "cat".into(), "dog".into())
    );
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(view.read_with(cx, DocumentView::position), "1:5");
    keys(cx, "<esc>x");
    assert_eq!(text(&view, cx), "x do\n");
}

/// 置き換えた文字の後ろが、改行で終わるテキストの後ろの空の行なら、Vim ではそこに入らず最後の行の行頭へ
/// （本文を押してそこへ動いたときと同じ）。フォーカスは置換欄のまま
#[gpui_kit::test]
fn replacing_the_last_match_keeps_the_cursor_off_the_trailing_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat\n", |_| {});
    press(cx, replace_key());
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"t(\n)");
    click(cx, REPLACEMENT_ID);
    keys(cx, "$1<enter>");
    assert_eq!(text(&view, cx), "ca\n");
    assert_eq!(fields(&view, cx).0, Some("replacement"));
    assert_eq!(view.read_with(cx, DocumentView::position), "1:1");
}

#[gpui_kit::test]
fn replace_all_replaces_every_match_and_one_undo_brings_them_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat x cat x cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    click(cx, "replace-all");
    assert_eq!(text(&view, cx), "dog x dog x dog\n");
    assert_eq!(message(&view, cx), ("3 replaced".to_string(), false));
    keys(cx, "<esc>u");
    assert_eq!(text(&view, cx), "cat x cat x cat\n");
}

/// Insert モードで打っている途中に検索バーで置き換えても、置き換えは打った分と別の段で、`.` は置き換えたあとに
/// 打った分だけを繰り返す（前は、置き換えで打った所がずれて、`.` が何も入れなかった）
#[gpui_kit::test]
fn replacing_while_typing_repeats_only_what_was_typed_after_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar\nbaz\n", |_| {});
    keys(cx, "Axy");
    find_and_replace(cx, "foo", "fooooo");
    click(cx, "replace-all");
    keys(cx, "<esc>");
    assert_eq!(mode(&view, cx), ModeKind::Insert, "{}", summary(&view, cx));
    // すべて置換したあとのカーソル（最後に置き換えた行の頭）で打った `z` だけを繰り返す
    keys(cx, "z<esc>j.");
    assert_eq!(
        text(&view, cx),
        "zfooooo barxy\nzbaz\n",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "uu");
    assert_eq!(text(&view, cx), "fooooo barxy\nbaz\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "foo barxy\nbaz\n");
}

/// すべて置換したあとのカーソルは、最後に置き換えた所の行の最初の空白でない文字（Neovim の `:%s` と同じ）。
/// Vim を使うときも使わないときも同じ所で、そこから続けられる。元に戻すのは 1 回
#[gpui_kit::test]
fn replace_all_puts_the_cursor_on_the_first_non_blank_of_the_last_replaced_line(
    cx: &mut TestAppContext,
) {
    const BEFORE: &str = "mark\n  a mark b\nc\n";
    const AFTER: &str = "X\n  a X b\nc\n";
    // Vim を使うなら `x` で `a` を消し、使わないなら `x` を打つ
    for (configure, typed) in [
        (
            (|_: &mut _| {}) as fn(&mut zz_core::config::AppConfig),
            "X\n   X b\nc\n",
        ),
        (without_vim, "X\n  xa X b\nc\n"),
    ] {
        let (view, cx) = open(cx, "a.txt", BEFORE, configure);
        find_and_replace(cx, "mark", "X");
        click(cx, "replace-all");
        assert_eq!(text(&view, cx), AFTER);
        assert_eq!(selected(&view, cx), 4..4, "{}", summary(&view, cx));
        keys(cx, "<esc>x");
        assert_eq!(text(&view, cx), typed);
        press(cx, &primary("z"));
        assert_eq!(text(&view, cx), AFTER);
        press(cx, &primary("z"));
        assert_eq!(text(&view, cx), BEFORE, "すべて置換は 1 回で戻る");
    }
}

#[gpui_kit::test]
fn replacing_with_a_regex_uses_the_captured_groups(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "2026-12-05\n", |_| {});
    press(cx, replace_key());
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"(\d+)-(\d+)-(\d+)");
    click(cx, REPLACEMENT_ID);
    keys(cx, "$3/$2/$1");
    click(cx, "replace-all");
    assert_eq!(text(&view, cx), "05/12/2026\n");
}

/// 読み取り専用なら置き換えず、選択も今の一致のまま動かさない
#[gpui_kit::test]
fn replace_in_a_read_only_tab_changes_nothing_and_keeps_the_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    find_and_replace(cx, "cat", "longer");
    click(cx, "replace");
    assert_eq!(text(&view, cx), "cat cat\n");
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
    assert_eq!(selected(&view, cx), 0..3);
}

/// 読み取り専用なら、すべて置換しても「置き換えた」とは知らせない
#[gpui_kit::test]
fn replace_all_in_a_read_only_tab_does_not_claim_to_have_replaced(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    find_and_replace(cx, "cat", "dog");
    click(cx, "replace-all");
    assert_eq!(text(&view, cx), "cat cat\n");
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true)
    );
}

// MARK: ログ

/// Event → Effect の行（`find_bar.handled`）のうち、`level` の細かさのもの（書いた順）
fn handled_at(lines: &[LogLine], level: log::Level) -> Vec<&str> {
    lines
        .iter()
        .filter(|line| line.level == level && line.text.starts_with("find_bar.handled "))
        .map(|line| line.text.as_str())
        .collect()
}

/// Event → Effect の行（`find_bar.handled`）の細かさ: 開く（`Show`）は debug に書き、打つたびに来る検索語の変化
/// （`PatternChanged`）は trace にだけ書く
#[gpui_kit::test]
fn showing_the_bar_is_logged_at_debug_and_typing_only_at_trace(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "one two\nthree two\n", |_| {});
    let shown = capture_log(|| open_find(cx));
    let debug = handled_at(&shown, log::Level::Debug);
    assert_eq!(debug.len(), 1, "{shown:#?}");
    assert!(
        debug[0].starts_with("find_bar.handled Show -> ["),
        "{shown:#?}"
    );
    let typed = capture_log(|| keys(cx, "two"));
    assert_eq!(handled_at(&typed, log::Level::Debug), Vec::<&str>::new());
    let trace = handled_at(&typed, log::Level::Trace);
    assert!(
        trace
            .iter()
            .any(|text| text.starts_with("find_bar.handled PatternChanged(\"two\") -> [")),
        "{typed:#?}"
    );
}

// MARK: macOS の入力欄の Emacs 風のキー
//
// Linux の Ctrl はショートカットに使うので割り当てない。Ctrl-N・Ctrl-P は 1 行の欄では動かないので、
// Vim を切った本文で見る（`control_aliases.rs`）

/// 検索欄に `abcd` を打ってから、左へ `left` 回動かす
#[cfg(target_os = "macos")]
fn typed_in_the_pattern_field(
    cx: &mut TestAppContext,
    left: usize,
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", without_vim);
    find(cx, "abcd");
    for _ in 0..left {
        press(cx, "left");
    }
    (view, cx)
}

/// macOS の入力欄の Ctrl-K は、カーソルから行の終わりまでを消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_k_in_the_pattern_field_deletes_to_the_end_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = typed_in_the_pattern_field(cx, 2);
    press(cx, "ctrl-k");
    assert_eq!(pattern_field(&view, cx), ("ab".to_string(), true));
}

/// macOS の入力欄の Ctrl-D は、カーソルの次の 1 文字を消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_d_in_the_pattern_field_deletes_the_next_character_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = typed_in_the_pattern_field(cx, 2);
    press(cx, "ctrl-d");
    assert_eq!(pattern_field(&view, cx), ("abd".to_string(), true));
}

/// macOS の入力欄の Ctrl-H は、カーソルの前の 1 文字を消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_h_in_the_pattern_field_deletes_the_previous_character_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = typed_in_the_pattern_field(cx, 0);
    press(cx, "ctrl-h");
    assert_eq!(pattern_field(&view, cx), ("abc".to_string(), true));
}

/// macOS の入力欄の Ctrl-F は、カーソルを右へ 1 文字動かす
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_f_in_the_pattern_field_moves_right_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = typed_in_the_pattern_field(cx, 3);
    press(cx, "ctrl-f");
    keys(cx, "X");
    assert_eq!(pattern_field(&view, cx), ("abXcd".to_string(), true));
}

/// macOS の入力欄の Ctrl-B は、カーソルを左へ 1 文字動かす
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_b_in_the_pattern_field_moves_left_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = typed_in_the_pattern_field(cx, 0);
    press(cx, "ctrl-b");
    press(cx, "ctrl-b");
    keys(cx, "X");
    assert_eq!(pattern_field(&view, cx), ("abXcd".to_string(), true));
}
