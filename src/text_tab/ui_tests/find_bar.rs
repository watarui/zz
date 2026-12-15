//! 検索・置換バー（文書の画面と同じバー）: 開く入口・打つたびに探す・次へ / 前へ・大文字小文字と正規表現の
//! 切り替え・置換・すべて置換・選択から検索・閉じる・Tab で欄をめぐる・狭いウインドウ・一致の塗り・ルーラー。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::input::{Redo, Undo};
use gpui_kit::component::input::InputEvent;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size};
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::app::find::{BarState, COUNT_LIMIT};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::layout::view::MatchKind;
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::untitled_session;
use crate::actions::{OpenFind, OpenReplace, ToggleSearchEverywhere};
use crate::find_bar::{COUNT_DELAY, PATTERN_ID, REPLACEMENT_ID};
use crate::host::memory::MemoryHost;
use crate::test_support::{
    LogLine, act, capture_log, click, input, keys, press, primary, render, set_clipboard,
};

/// 中身 `text` の無題のタブを、設定を `configure` で変えて開く（Vim のキー）
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = text_pane_config();
    configure(&mut config);
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), config);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// Vim を使わない
fn without_vim(config: &mut AppConfig) {
    config.keymap = KeyStyle::Plain;
}

/// 置換バーを開くキー（`keymap` と同じ）
fn replace_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    }
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    tab.read_with(cx, |tab, _| tab.mode())
}

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Range<usize> {
    tab.read_with(cx, |tab, _| tab.selected())
}

/// 描くカーソルの位置
fn shown_cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, |tab, _| tab.text_cursor())
}

/// ステータスバーの位置（`行:列`）
fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

/// ステータスバーのモード表示の右の文字（打ちかけのキーと知らせ）
fn status(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, cx| tab.status_line(cx).0)
}

/// ステータスバーの知らせと、それが誤りの知らせか
fn message(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (Option<String>, bool) {
    tab.read_with(cx, |tab, cx| {
        (
            tab.message(),
            tab.status_line(cx).1 == zz_core::app::status_notice::Severity::Error,
        )
    })
}

/// バーを開いているか
fn state(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> BarState {
    tab.read_with(cx, |tab, _| tab.find().machine().state())
}

/// フォーカスのある欄（`"pattern"` か `"replacement"`）と、2 つの欄の中身（検索語・置換文字列）
fn fields(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> (Option<&'static str>, String, String) {
    cx.update(|window, cx| tab.read(cx).find().fields(window, cx))
}

/// 一致の数と、選んでいる一致の番号（バーの「1/3」）
fn count(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (usize, Option<usize>) {
    tab.read_with(cx, |tab, _| {
        let machine = tab.find().machine();
        (machine.matches().len(), machine.current())
    })
}

/// 検索語の入力欄の右端に出している一致の数（`1/3`・`3 matches`）
fn shown_count(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.find().shown_count())
}

/// 検索語の入力欄の中身と、そこにフォーカスがあるか
fn pattern_field(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (String, bool) {
    cx.update(|window, cx| tab.read(cx).find().pattern_field(window, cx))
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

/// 検索バーを開く（メニュー・パレットと同じアクション。Linux の Vim の Normal モードでは、Ctrl-F を Vim が先に
/// 受ける）
fn open_find(cx: &mut VisualTestContext) {
    act(cx, OpenFind);
}

/// 検索バーを開いて、検索語を打つ
fn find(cx: &mut VisualTestContext, pattern: &str) {
    open_find(cx);
    keys(cx, pattern);
}

/// 置換で開いて、検索語と置換文字列を打つ（欄は押してフォーカスを移す）
pub(super) fn find_and_replace(cx: &mut VisualTestContext, pattern: &str, replacement: &str) {
    press(cx, replace_key());
    click(cx, PATTERN_ID);
    keys(cx, pattern);
    click(cx, REPLACEMENT_ID);
    keys(cx, replacement);
}

/// 描いてから、本文のテキストの位置 `offset` を押す
fn click_text(tab: &Entity<TextTab>, offset: usize, cx: &mut VisualTestContext) {
    render(cx);
    let point = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).point_of(offset))
        .expect("the offset is on screen");
    cx.simulate_click(point, Modifiers::none());
    cx.run_until_parked();
}

// MARK: 開く入口

/// パレットの `find: open` で開く
#[gpui_kit::test]
fn the_palette_opens_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n", |_| {});
    act(cx, ToggleSearchEverywhere);
    input(cx, ">find: open");
    press(cx, "enter");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
}

/// Vim の Normal モードの `<Leader>/`（既定の割り当て）で開く
#[gpui_kit::test]
fn leader_slash_opens_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n", |_| {});
    keys(cx, " /");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// Vim を使わないときは、検索のショートカット（Cmd-F / Linux は Ctrl-F）で開く
#[gpui_kit::test]
fn the_find_shortcut_opens_the_find_bar_without_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n", without_vim);
    press(cx, &primary("f"));
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
}

/// 置換のショートカット（Cmd-Option-F / Linux は Ctrl-H）で開く（Vim の Normal モードでも）
#[gpui_kit::test]
fn the_replace_shortcut_opens_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n", |_| {});
    press(cx, replace_key());
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
}

/// macOS では、Vim の Normal モードでも Cmd-F で開く（Linux の Ctrl-F は Vim が先に受ける）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_f_opens_the_find_bar_even_in_vim_normal_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    press(cx, "cmd-f");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

// MARK: 探す

#[gpui_kit::test]
fn opening_the_bar_and_typing_selects_the_first_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\nthree two\n", |_| {});
    open_find(cx);
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(pattern_field(&tab, cx), (String::new(), true));
    keys(cx, "two");
    assert_eq!(selected(&tab, cx), 4..7);
    assert_eq!(count(&tab, cx), (2, Some(0)));
    // 打った文字は本文に入らない（Vim にも届かない）
    assert_eq!(text(&tab, cx), "one two\nthree two\n");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// 検索で開いても、バーはいつも 2 行（置換欄は検索欄の下の行）。フォーカスは検索欄
#[gpui_kit::test]
fn opening_for_find_also_shows_the_replacement_field(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    open_find(cx);
    assert!(has_two_rows(cx));
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), String::new(), String::new())
    );
}

/// ウインドウが狭いときは入力欄が縮み、ボタン（閉じる・置換の行の右端のすべて置換）は右端で切れない。
/// 広ければ入力欄は 320 px
#[gpui_kit::test]
fn the_fields_shrink_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx, "one\n", |_| {});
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

/// 幅 400 px（と、もっと狭い 360 px）でも、ボタンは広いときと同じ幅のまま。どちらの行も、欄とボタンは左から順に
/// 重ならずに並び、どれもウインドウの中にある
#[gpui_kit::test]
fn the_buttons_keep_their_width_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx, "one\n", |_| {});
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

#[gpui_kit::test]
fn typing_selects_the_first_match_after_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab\nab\nab\n", |_| {});
    keys(cx, "j");
    find(cx, "ab");
    assert_eq!(selected(&tab, cx), 3..5);
    assert_eq!(count(&tab, cx), (3, Some(1)));
}

#[gpui_kit::test]
fn enter_and_shift_enter_move_to_the_next_and_previous_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab ab\n", |_| {});
    find(cx, "ab");
    keys(cx, "<enter>");
    assert_eq!(selected(&tab, cx), 3..5);
    keys(cx, "<enter>");
    assert_eq!(selected(&tab, cx), 6..8);
    assert_eq!(count(&tab, cx), (3, Some(2)));
    // 最後から次へは先頭に戻る
    keys(cx, "<enter>");
    assert_eq!(selected(&tab, cx), 0..2);
    keys(cx, "<s-enter>");
    assert_eq!(selected(&tab, cx), 6..8);
}

#[gpui_kit::test]
fn next_and_previous_buttons_move_between_matches(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab ab\n", |_| {});
    find(cx, "ab");
    click(cx, "next");
    assert_eq!(selected(&tab, cx), 3..5);
    click(cx, "previous");
    assert_eq!(selected(&tab, cx), 0..2);
}

/// 一致の数は「何番目/いくつ」。選択が一致から離れたら「いくつ」だけ
#[gpui_kit::test]
fn the_count_shows_the_selected_match_among_all(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab ab\n", without_vim);
    find(cx, "ab");
    click(cx, "next");
    assert_eq!(shown_count(&tab, cx), "2/3");
    keys(cx, "x");
    assert_eq!(shown_count(&tab, cx), "0 matches");
}

/// カーソルが一致の途中にあっても、一致のしっぽは選ばない（一致の全体を選ぶので、何番目かも出る）。
/// 1 つ置換は一致の全体を置き換える
#[gpui_kit::test]
fn the_cursor_inside_a_match_selects_the_whole_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "id 12345 x\n", |_| {});
    keys(cx, "5l");
    open_find(cx);
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"\d+");
    assert_eq!(selected(&tab, cx), 3..8);
    assert_eq!(shown_count(&tab, cx), "1/1");
    click(cx, REPLACEMENT_ID);
    keys(cx, "N");
    click(cx, "replace");
    assert_eq!(text(&tab, cx), "id N x\n");
}

/// 大きいテキストでは、打っている間は一致を数えない（打ち終わって少し待ってから、裏で数える）。数え終わるまでは
/// 前に数えた一覧のままで、次・前のボタンは押せる。上限より多ければ、上限まで数えて `+` を付ける。
/// 一致を選ぶのは数えるのを待たない（上限より後ろの一致も選べる）
#[gpui_kit::test]
fn a_large_text_is_counted_after_a_pause_up_to_the_limit(cx: &mut TestAppContext) {
    let line = "ab\n";
    let large = line.repeat(LARGE_TEXT_BYTES / line.len() + 1);
    let (tab, cx) = open(cx, &large, without_vim);
    find(cx, "ab");
    assert_eq!(selected(&tab, cx), 0..2);
    assert_eq!(count(&tab, cx), (0, None), "まだ数えていない");
    click(cx, "next");
    assert_eq!(selected(&tab, cx), 3..5);
    cx.executor().advance_clock(COUNT_DELAY);
    cx.run_until_parked();
    assert_eq!(count(&tab, cx), (COUNT_LIMIT, Some(1)));
    assert_eq!(shown_count(&tab, cx), "2/20000+");
    // 先頭から前へは、数えた所より後ろの最後の一致へ
    click(cx, "previous");
    click(cx, "previous");
    assert_eq!(selected(&tab, cx), large.len() - 3..large.len() - 1);
    assert_eq!(shown_count(&tab, cx), "20000+ matches");
    // 続けて打っている間は、頼み直すたびに前の数えを捨てる（打ち終わってから 1 回だけ数える）
    keys(cx, "x");
    cx.executor().advance_clock(COUNT_DELAY / 2);
    keys(cx, "y");
    cx.executor().advance_clock(COUNT_DELAY / 2);
    cx.run_until_parked();
    assert_eq!(count(&tab, cx).0, COUNT_LIMIT, "まだ前の一覧");
    cx.executor().advance_clock(COUNT_DELAY);
    cx.run_until_parked();
    assert_eq!(shown_count(&tab, cx), "0 matches");
}

/// 閉じたあとも、本文から Cmd-G / Cmd-Shift-G（Linux は Ctrl）で次・前を探せる
#[gpui_kit::test]
fn find_next_and_previous_shortcuts_work_after_closing_the_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab ab\n", |_| {});
    find(cx, "ab");
    keys(cx, "<esc>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    press(cx, &primary("g"));
    assert_eq!(selected(&tab, cx), 3..5);
    press(cx, &primary("g"));
    assert_eq!(selected(&tab, cx), 6..8);
    press(cx, &primary("shift-g"));
    assert_eq!(selected(&tab, cx), 3..5);
}

#[gpui_kit::test]
fn escape_closes_the_bar_and_keys_go_back_to_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    find(cx, "two");
    keys(cx, "<esc>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert!(!pattern_field(&tab, cx).1);
    // 見つけた所から Vim で続けられる
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "one wo\n");
}

#[gpui_kit::test]
fn the_close_button_closes_the_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    find(cx, "two");
    click(cx, "hide");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "one wo\n");
}

#[gpui_kit::test]
fn a_pattern_that_is_not_found_is_reported(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    find(cx, "zzz");
    assert_eq!(count(&tab, cx), (0, None));
    keys(cx, "<enter>");
    assert_eq!(message(&tab, cx), (Some("Not found".to_string()), true));
    assert_eq!(selected(&tab, cx), 0..0);
}

/// Vim の Normal モードで検索バーが一致を選ぶと、描くカーソルとステータスバーの行・列は一致の頭。バーを閉じて
/// 打つ `x` も一致の頭に効く（Neovim の `/two<CR>x` と同じ）
#[gpui_kit::test]
fn the_cursor_is_drawn_at_the_head_of_the_selected_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one\nthree two\n", |_| {});
    find(cx, "two");
    assert_eq!(selected(&tab, cx), 10..13);
    assert_eq!(shown_cursor(&tab, cx), 10, "描くカーソルは一致の頭");
    assert_eq!(position(&tab, cx), "2:7");
    keys(cx, "<esc>");
    assert_eq!(shown_cursor(&tab, cx), 10);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "one\nthree wo\n");
    assert_eq!(position(&tab, cx), "2:7");
}

/// Vim を使わないときは、カーソルは一致の後ろ（打てば一致を置き換える）
#[gpui_kit::test]
fn without_vim_the_cursor_stays_after_the_selected_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one\nthree two\n", without_vim);
    find(cx, "two");
    assert_eq!(selected(&tab, cx), 10..13);
    assert_eq!(shown_cursor(&tab, cx), 13);
    assert_eq!(position(&tab, cx), "2:10");
}

/// 次へのボタンを押している間（離す前）も、描くカーソルは今の一致の頭のまま。離すと次の一致の頭へ動く
#[gpui_kit::test]
fn holding_the_next_button_keeps_the_cursor_at_the_head_of_the_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\nthree two\n", |_| {});
    find(cx, "two");
    assert_eq!(selected(&tab, cx), 4..7);
    render(cx);
    let next = cx.update(|window, _| window.find("next").bounds().center());
    cx.simulate_mouse_down(next, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(shown_cursor(&tab, cx), 4, "押している間も一致の頭");
    cx.simulate_mouse_up(next, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected(&tab, cx), 14..17);
    assert_eq!(shown_cursor(&tab, cx), 14);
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

/// 描いてから、行 `line`（0 始まり）が画面に見えているか
fn line_is_shown(tab: &Entity<TextTab>, line: usize, cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .shown_rows()
            .iter()
            .any(|row| row.line == line)
    })
}

/// 正規表現で、画面より長い一致（`begin` から `end` までの行をまたぐかたまり）を探し、打って最初の一致へ、
/// 次へのボタンで 2 つ目の一致へ動く。どちらでも一致の頭（`begin` の行）が見える
fn shows_the_head_of_a_long_match(configure: impl FnOnce(&mut AppConfig), cx: &mut TestAppContext) {
    let text = long_blocks();
    let (tab, cx) = open(cx, &text, configure);
    open_find(cx);
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"(?s)begin.*?end");
    let first = text.find("begin").expect("the first block");
    assert_eq!(selected(&tab, cx).start, first, "{}", summary(&tab, cx));
    assert!(line_is_shown(&tab, 20, cx), "打って探す");
    click(cx, "next");
    let second = text.rfind("begin").expect("the second block");
    assert_eq!(selected(&tab, cx).start, second, "{}", summary(&tab, cx));
    assert!(line_is_shown(&tab, 150, cx), "次へのボタン");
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

/// Vim の Visual モードから検索バーで一致を選ぶと、Visual モードを抜けて Normal モードになる（本文の選択は一致、
/// 描くカーソルは一致の頭）。バーを閉じて打つキーは一致の頭から。`gv` は抜ける前の選択を選び直す
#[gpui_kit::test]
fn selecting_a_match_from_visual_mode_returns_to_normal_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one\nx\nthree two\n", |_| {});
    keys(cx, "Vj");
    assert_eq!(mode(&tab, cx), ModeKind::VisualLine);
    find(cx, "two");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(selected(&tab, cx), 12..15);
    assert_eq!(shown_cursor(&tab, cx), 12, "描くカーソルは一致の頭");
    keys(cx, "<esc>x");
    assert_eq!(text(&tab, cx), "one\nx\nthree wo\n");
    keys(cx, "gv");
    assert_eq!(mode(&tab, cx), ModeKind::VisualLine);
    assert_eq!(selected(&tab, cx), 0..6);
}

/// Insert モードの `Ctrl-O` から入った Visual モードで検索バーを使い、一致を選んだら、Esc で Visual モードを
/// 抜けたときと同じく Insert モードへ戻る。モードの表示に `(insert)` を残さない。フォーカスは検索バーの欄のまま。
/// バーを閉じて打つ文字は本文に入り、元に戻す 1 段になる
#[gpui_kit::test]
fn finding_from_visual_mode_entered_with_ctrl_o_returns_to_insert_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one\nx\nthree two\n", |_| {});
    keys(cx, "i<c-o>vj");
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
    assert_eq!(status(&tab, cx), "(insert)");
    find(cx, "two");
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    assert_eq!(status(&tab, cx), "");
    assert_eq!(selected(&tab, cx), 12..15);
    assert_eq!(pattern_field(&tab, cx), ("two".to_string(), true));
    keys(cx, "<esc>");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    let typed_into = summary(&tab, cx);
    keys(cx, "ZZ<esc>");
    assert_eq!(text(&tab, cx), "one\nx\nthree ZZ\n", "{typed_into}");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "one\nx\nthree two\n");
}

/// `Ctrl-O` から入った Visual モードで置き換えても、Insert モードへ戻り、フォーカスは置換欄のまま
#[gpui_kit::test]
fn replacing_from_visual_mode_entered_with_ctrl_o_returns_to_insert_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x cat\n", |_| {});
    keys(cx, "wi<c-o>viw");
    press(cx, replace_key());
    press(cx, "tab");
    keys(cx, "dog<enter>");
    assert_eq!(text(&tab, cx), "x dog\n");
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    assert_eq!(status(&tab, cx), "");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "cat".into(), "dog".into())
    );
}

/// 一致がなければ選択を動かさないので、Visual モードのまま（バーを閉じれば続けて使える）
#[gpui_kit::test]
fn visual_mode_stays_when_nothing_is_found(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one\nx\nthree two\n", |_| {});
    keys(cx, "Vj");
    find(cx, "zzz");
    assert_eq!(mode(&tab, cx), ModeKind::VisualLine);
    keys(cx, "<esc>d");
    assert_eq!(text(&tab, cx), "three two\n");
}

/// 1 行の選択があれば、開いたときの検索語にする
#[gpui_kit::test]
fn opening_with_a_selection_searches_for_it(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two one\n", |_| {});
    keys(cx, "viw");
    open_find(cx);
    assert_eq!(pattern_field(&tab, cx), ("one".to_string(), true));
    assert_eq!(count(&tab, cx), (2, Some(0)));
    keys(cx, "<enter>");
    assert_eq!(selected(&tab, cx), 8..11);
}

/// Cmd-E（Linux は Ctrl-E）で選択を検索語にして、バーを開かずに Cmd-G で次を探す
#[gpui_kit::test]
fn use_selection_for_find_then_find_next_without_the_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab cd ab\n", without_vim);
    keys(cx, "<s-right><s-right>");
    press(cx, &primary("e"));
    assert_eq!(state(&tab, cx), BarState::Hidden);
    assert_eq!(selected(&tab, cx), 0..2, "選択は動かさない");
    press(cx, &primary("g"));
    assert_eq!(selected(&tab, cx), 6..8);
    // 開くと、その検索語が入っている
    press(cx, &primary("f"));
    assert_eq!(pattern_field(&tab, cx).0, "ab");
}

#[gpui_kit::test]
fn the_case_button_matches_upper_and_lower_case_exactly(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "Ab ab AB\n", |_| {});
    find(cx, "ab");
    assert_eq!(count(&tab, cx).0, 3);
    click(cx, "case");
    assert_eq!(count(&tab, cx).0, 1);
    assert_eq!(selected(&tab, cx), 3..5);
    click(cx, "case");
    assert_eq!(count(&tab, cx).0, 3);
}

#[gpui_kit::test]
fn the_regex_button_searches_with_a_regular_expression(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a1 a.b a22\n", |_| {});
    find(cx, r"a\d+");
    assert_eq!(count(&tab, cx).0, 0);
    click(cx, "regex");
    assert_eq!(count(&tab, cx).0, 2);
    assert_eq!(selected(&tab, cx), 0..2);
    keys(cx, "<enter>");
    assert_eq!(selected(&tab, cx), 7..10);
}

#[gpui_kit::test]
fn an_invalid_regular_expression_finds_nothing(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a(b\n", |_| {});
    open_find(cx);
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, "(");
    assert!(tab.read_with(cx, |tab, _| tab.find().machine().error().is_some()));
    keys(cx, "<enter>");
    assert_eq!(selected(&tab, cx), 0..0);
    // 文字どおりに戻せば探せる
    click(cx, "regex");
    assert_eq!(selected(&tab, cx), 1..2);
}

/// 開いている間に本文を書き換えれば、一致を数え直す
#[gpui_kit::test]
fn matches_are_recounted_when_the_text_changes(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab\n", without_vim);
    find(cx, "ab");
    assert_eq!(count(&tab, cx).0, 2);
    // バーを開いたまま、本文の行末を押して打つ
    click_text(&tab, 5, cx);
    keys(cx, " ab");
    assert_eq!(text(&tab, cx), "ab ab ab\n");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(count(&tab, cx).0, 3);
}

/// 開いている間に Vim のキーで本文を書き換えても、数え直す（元に戻すでも）
#[gpui_kit::test]
fn matches_are_recounted_after_vim_edits_and_undo(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab\n", |_| {});
    find(cx, "ab");
    assert_eq!(count(&tab, cx).0, 2);
    click_text(&tab, 0, cx);
    keys(cx, "yyp");
    assert_eq!(text(&tab, cx), "ab ab\nab ab\n");
    assert_eq!(count(&tab, cx).0, 4);
    keys(cx, "u");
    assert_eq!(count(&tab, cx).0, 2);
}

/// クリップボードに文字があっても、欄を押せばその欄にフォーカスが移る（検索語の欄から置換文字列の欄へ・
/// 本文を押したあとで検索語の欄へ）
#[gpui_kit::test]
fn pressing_the_fields_focuses_them_with_text_on_the_clipboard(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    set_clipboard(cx, "copied");
    find_and_replace(cx, "two", "2");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "two".into(), "2".into())
    );
    // 本文を押す（フォーカスはバーから外れる）
    click_text(&tab, 0, cx);
    assert_eq!(fields(&tab, cx).0, None);
    click(cx, PATTERN_ID);
    keys(cx, "!");
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), "two!".into(), "2".into())
    );
    assert_eq!(text(&tab, cx), "one two\n");
}

/// 検索語の入力欄に打っている間の元に戻す・やり直すは、入力欄のもの（アプリのショートカットでも、メニューの
/// アクションでも）。本文は変えない
#[gpui_kit::test]
fn the_pattern_field_keeps_its_own_undo(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n", |_| {});
    keys(cx, "x");
    find(cx, "zz");
    let pattern = |cx: &mut VisualTestContext| pattern_field(&tab, cx).0;
    assert_eq!(pattern(cx), "zz");
    press(cx, &primary("z"));
    assert_ne!(pattern(cx), "zz", "検索の入力欄が戻る");
    press(cx, &primary("shift-z"));
    assert_eq!(pattern(cx), "zz", "検索の入力欄でやり直す");
    press(cx, &primary("z"));
    act(cx, Redo);
    assert_eq!(pattern(cx), "zz");
    act(cx, Undo);
    assert_ne!(pattern(cx), "zz");
    assert_eq!(text(&tab, cx), "bc\n", "本文は変えない");
}

// MARK: Tab で欄をめぐる

#[gpui_kit::test]
fn tab_cycles_through_the_find_and_replace_fields(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\n", |_| {});
    open_find(cx);
    keys(cx, "two");
    press(cx, "tab");
    keys(cx, "2");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "two".into(), "2".into()),
        "検索で開いても、Tab で置換の欄へ移る"
    );
    press(cx, "tab");
    keys(cx, "!");
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), "two!".into(), "2".into()),
        "置換の欄の Tab で検索の欄へめぐる"
    );
    press(cx, "shift-tab");
    keys(cx, "3");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "two!".into(), "23".into()),
        "検索の欄の Shift-Tab で置換の欄へめぐる"
    );
    press(cx, "shift-tab");
    keys(cx, "?");
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), "two!?".into(), "23".into())
    );
    assert_eq!(text(&tab, cx), "one two\n", "本文へは出ない");
}

/// 置換で開いても検索の欄から始まり、Tab でも Shift-Tab でも置換の欄へ移る（タブの文字は入れない）
fn replace_starts_in_the_search_field(
    configure: impl FnOnce(&mut AppConfig),
    cx: &mut TestAppContext,
) {
    let (tab, cx) = open(cx, "one two\n", configure);
    act(cx, OpenReplace);
    keys(cx, "two");
    press(cx, "tab");
    keys(cx, "2");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "two".into(), "2".into())
    );
    press(cx, "shift-tab");
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), "two".into(), "2".into())
    );
    assert_eq!(text(&tab, cx), "one two\n");
}

#[gpui_kit::test]
fn opening_for_replace_starts_in_the_search_field(cx: &mut TestAppContext) {
    replace_starts_in_the_search_field(|_| {}, cx);
}

#[gpui_kit::test]
fn without_vim_opening_for_replace_starts_in_the_search_field(cx: &mut TestAppContext) {
    replace_starts_in_the_search_field(without_vim, cx);
}

// MARK: 置換

/// 置換で開いても、検索で開いたときと同じく検索欄にフォーカスが行き、選んでいた語が入る（置換は検索の別名）
#[gpui_kit::test]
fn opening_for_replace_focuses_the_search_field(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two one\n", |_| {});
    keys(cx, "viw");
    press(cx, replace_key());
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), "one".into(), String::new())
    );
    press(cx, "tab");
    keys(cx, "1");
    keys(cx, "<esc>");
    press(cx, replace_key());
    keys(cx, "two");
    assert_eq!(
        fields(&tab, cx),
        (Some("pattern"), "two".into(), "1".into()),
        "開き直しても検索欄で、前の検索語を全部選んでいる"
    );
    assert_eq!(text(&tab, cx), "one two one\n");
}

#[gpui_kit::test]
fn the_replace_button_replaces_the_current_match_and_selects_the_next(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    assert_eq!(state(&tab, cx), BarState::Open);
    assert_eq!(selected(&tab, cx), 0..3);
    click(cx, "replace");
    assert_eq!(text(&tab, cx), "dog cat\n");
    assert_eq!(selected(&tab, cx), 4..7);
    assert_eq!(count(&tab, cx), (1, Some(0)));
}

#[gpui_kit::test]
fn enter_in_the_replacement_field_replaces_the_current_match(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    keys(cx, "<enter>");
    keys(cx, "<enter>");
    assert_eq!(text(&tab, cx), "dog dog\n");
}

/// 置換欄の Cmd-Enter（Linux は Ctrl-Enter）は何もしない（置き換えず、選んでいる一致も動かさず、バーも開いた
/// まま）。Enter は 1 つ置換のまま
#[gpui_kit::test]
fn secondary_enter_in_the_replacement_field_does_nothing(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    let enters = Rc::new(RefCell::new(Vec::new()));
    cx.update(|_, cx| {
        let input = tab.read(cx).find().replacement_input().clone();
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
    assert_eq!(text(&tab, cx), "cat cat\n");
    assert_eq!(selected(&tab, cx), 0..3);
    assert_eq!(state(&tab, cx), BarState::Open);
    keys(cx, "<enter>");
    assert_eq!(*enters.borrow(), [(true, false), (false, false)]);
    assert_eq!(text(&tab, cx), "dog cat\n");
}

/// 最後の一致を置き換えても（次の一致を選ばず、選択は置き換えた文字の後ろに残る）、フォーカスは置換欄のまま
/// （続けて打てる）。カーソルは置き換えた文字の後ろ（Vim の Normal モードでは、置けない行末なので行の最後の文字）
fn replacing_the_last_match_keeps_the_focus(
    configure: fn(&mut AppConfig),
    button: bool,
    position_after: &str,
    cx: &mut TestAppContext,
) {
    let (tab, cx) = open(cx, "cat cat\n", configure);
    find_and_replace(cx, "cat", "dog");
    for _ in 0..2 {
        if button {
            click(cx, "replace");
        } else {
            keys(cx, "<enter>");
        }
    }
    assert_eq!(text(&tab, cx), "dog dog\n");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "cat".into(), "dog".into())
    );
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(position(&tab, cx), position_after);
    keys(cx, "s");
    assert_eq!(fields(&tab, cx).2, "dogs", "打った字は置換欄に入る");
    assert_eq!(text(&tab, cx), "dog dog\n");
}

#[gpui_kit::test]
fn replacing_the_last_match_with_enter_keeps_the_focus_in_the_replacement_field(
    cx: &mut TestAppContext,
) {
    replacing_the_last_match_keeps_the_focus(|_| {}, false, "1:7", cx);
}

#[gpui_kit::test]
fn replacing_the_last_match_with_the_button_keeps_the_focus_in_the_replacement_field(
    cx: &mut TestAppContext,
) {
    replacing_the_last_match_keeps_the_focus(|_| {}, true, "1:7", cx);
}

#[gpui_kit::test]
fn without_vim_replacing_the_last_match_with_enter_keeps_the_focus(cx: &mut TestAppContext) {
    replacing_the_last_match_keeps_the_focus(without_vim, false, "1:8", cx);
}

#[gpui_kit::test]
fn without_vim_replacing_the_last_match_with_the_button_keeps_the_focus(cx: &mut TestAppContext) {
    replacing_the_last_match_keeps_the_focus(without_vim, true, "1:8", cx);
}

/// Visual モードのまま置換で開いて、置換欄でただ 1 つの一致を置き換えても、フォーカスは置換欄のまま。Visual
/// モードは抜けて Normal モードに、カーソルは置ける所（行の最後の文字）へ。バーを閉じて打つキーはそこから
#[gpui_kit::test]
fn replacing_the_last_match_from_visual_mode_returns_to_normal_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "x cat\n", |_| {});
    keys(cx, "wviw");
    press(cx, replace_key());
    press(cx, "tab");
    keys(cx, "dog<enter>");
    assert_eq!(text(&tab, cx), "x dog\n");
    assert_eq!(
        fields(&tab, cx),
        (Some("replacement"), "cat".into(), "dog".into())
    );
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(position(&tab, cx), "1:5");
    keys(cx, "<esc>x");
    assert_eq!(text(&tab, cx), "x do\n");
}

/// 置き換えた文字の後ろが、改行で終わるテキストの後ろの空の行なら、Vim ではそこに入らず最後の行の行頭へ。
/// フォーカスは置換欄のまま
#[gpui_kit::test]
fn replacing_the_last_match_keeps_the_cursor_off_the_trailing_line(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat\n", |_| {});
    press(cx, replace_key());
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"t(\n)");
    click(cx, REPLACEMENT_ID);
    keys(cx, "$1<enter>");
    assert_eq!(text(&tab, cx), "ca\n");
    assert_eq!(fields(&tab, cx).0, Some("replacement"));
    assert_eq!(position(&tab, cx), "1:1");
}

#[gpui_kit::test]
fn replace_all_replaces_every_match_and_one_undo_brings_them_back(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat x cat x cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    click(cx, "replace-all");
    assert_eq!(text(&tab, cx), "dog x dog x dog\n");
    assert_eq!(message(&tab, cx), (Some("3 replaced".to_string()), false));
    keys(cx, "<esc>u");
    assert_eq!(text(&tab, cx), "cat x cat x cat\n");
}

/// Insert モードで打っている途中に検索バーで置き換えても、置き換えは打った分と別の段で、`.` は置き換えたあとに
/// 打った分だけを繰り返す
#[gpui_kit::test]
fn replacing_while_typing_repeats_only_what_was_typed_after_it(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "foo bar\nbaz\n", |_| {});
    keys(cx, "Axy");
    find_and_replace(cx, "foo", "fooooo");
    click(cx, "replace-all");
    keys(cx, "<esc>");
    assert_eq!(mode(&tab, cx), ModeKind::Insert, "{}", summary(&tab, cx));
    // すべて置換したあとのカーソル（最後に置き換えた行の頭）で打った `z` だけを繰り返す
    keys(cx, "z<esc>j.");
    assert_eq!(
        text(&tab, cx),
        "zfooooo barxy\nzbaz\n",
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "uu");
    assert_eq!(text(&tab, cx), "fooooo barxy\nbaz\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "foo barxy\nbaz\n");
}

/// すべて置換したあとのカーソルは、最後に置き換えた所の行の最初の空白でない文字（Neovim の `:%s` と同じ）。
/// そこから続けられる。元に戻すのは 1 回
fn replace_all_puts_the_cursor_on_the_first_non_blank(
    configure: fn(&mut AppConfig),
    typed: &str,
    cx: &mut TestAppContext,
) {
    const BEFORE: &str = "mark\n  a mark b\nc\n";
    const AFTER: &str = "X\n  a X b\nc\n";
    let (tab, cx) = open(cx, BEFORE, configure);
    find_and_replace(cx, "mark", "X");
    click(cx, "replace-all");
    assert_eq!(text(&tab, cx), AFTER);
    assert_eq!(selected(&tab, cx), 4..4, "{}", summary(&tab, cx));
    keys(cx, "<esc>x");
    assert_eq!(text(&tab, cx), typed);
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), AFTER);
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), BEFORE, "すべて置換は 1 回で戻る");
}

/// Vim を使うなら `x` で `a` を消す
#[gpui_kit::test]
fn replace_all_puts_the_cursor_on_the_first_non_blank_of_the_last_replaced_line(
    cx: &mut TestAppContext,
) {
    replace_all_puts_the_cursor_on_the_first_non_blank(|_| {}, "X\n   X b\nc\n", cx);
}

/// Vim を使わないなら `x` を打つ
#[gpui_kit::test]
fn without_vim_replace_all_puts_the_cursor_on_the_first_non_blank(cx: &mut TestAppContext) {
    replace_all_puts_the_cursor_on_the_first_non_blank(without_vim, "X\n  xa X b\nc\n", cx);
}

#[gpui_kit::test]
fn replacing_with_a_regex_uses_the_captured_groups(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "2026-12-05\n", |_| {});
    press(cx, replace_key());
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, r"(\d+)-(\d+)-(\d+)");
    click(cx, REPLACEMENT_ID);
    keys(cx, "$3/$2/$1");
    click(cx, "replace-all");
    assert_eq!(text(&tab, cx), "05/12/2026\n");
}

/// 読み取り専用なら置き換えず、選択も今の一致のまま動かさない
#[gpui_kit::test]
fn replace_in_a_read_only_tab_changes_nothing_and_keeps_the_selection(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat cat\n", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    find_and_replace(cx, "cat", "longer");
    click(cx, "replace");
    assert_eq!(text(&tab, cx), "cat cat\n");
    assert_eq!(
        message(&tab, cx),
        (Some("Cannot edit: the tab is read-only".to_string()), true)
    );
    assert_eq!(selected(&tab, cx), 0..3);
}

/// 読み取り専用なら、すべて置換しても「置き換えた」とは知らせない
#[gpui_kit::test]
fn replace_all_in_a_read_only_tab_does_not_claim_to_have_replaced(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "cat cat\n", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    find_and_replace(cx, "cat", "dog");
    click(cx, "replace-all");
    assert_eq!(text(&tab, cx), "cat cat\n");
    assert_eq!(
        message(&tab, cx),
        (Some("Cannot edit: the tab is read-only".to_string()), true)
    );
}

// MARK: 一致の塗り

/// 描いてから、本文に塗った一致の種類（前から順に）
fn painted(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<MatchKind> {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_matches())
}

/// 開いている間は、バーの一致を塗り、選んでいる一致を濃くする
#[gpui_kit::test]
fn the_bar_matches_are_painted_with_the_selected_one_darker(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab ab\n", |_| {});
    find(cx, "ab");
    assert_eq!(
        painted(&tab, cx),
        [MatchKind::Current, MatchKind::Other, MatchKind::Other]
    );
    click(cx, "next");
    assert_eq!(
        painted(&tab, cx),
        [MatchKind::Other, MatchKind::Current, MatchKind::Other]
    );
}

/// バーを開いている間は、Vim で探した一致を塗らない。閉じたら、Vim で探した一致の塗りに戻る
#[gpui_kit::test]
fn the_bar_matches_replace_the_vim_search_while_open(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab cd ab cd\n", |_| {});
    keys(cx, "/cd<enter>");
    assert_eq!(painted(&tab, cx), [MatchKind::Current, MatchKind::Other]);
    // カーソル（1 つ目の cd）の後ろの、2 つ目の ab を選ぶ
    find(cx, "ab");
    assert_eq!(selected(&tab, cx), 6..8, "{}", summary(&tab, cx));
    assert_eq!(painted(&tab, cx), [MatchKind::Other, MatchKind::Current]);
    keys(cx, "<esc>");
    // Vim の検索の一致（cd の 2 つ）。カーソルは ab の頭なので、どれも濃くない
    assert_eq!(painted(&tab, cx), [MatchKind::Other, MatchKind::Other]);
}

/// 閉じたら、バーの一致は塗らない（Vim でまだ探していなければ、何も塗らない）
#[gpui_kit::test]
fn closing_the_bar_stops_painting_its_matches(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab\n", without_vim);
    find(cx, "ab");
    assert_eq!(painted(&tab, cx).len(), 2);
    keys(cx, "<esc>");
    assert_eq!(painted(&tab, cx), []);
}

/// 塗る一致は、大文字小文字・正規表現の切り替えに従う
#[gpui_kit::test]
fn the_bar_matches_follow_the_toggles(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "Foo foo f.o\n", without_vim);
    find(cx, "f.o");
    assert_eq!(painted(&tab, cx), [MatchKind::Current], "文字どおり");
    click(cx, "regex");
    assert_eq!(
        painted(&tab, cx),
        [MatchKind::Other, MatchKind::Other, MatchKind::Current],
        "正規表現・大文字小文字を区別しない"
    );
    click(cx, "case");
    assert_eq!(
        painted(&tab, cx),
        [MatchKind::Other, MatchKind::Current],
        "大文字小文字を区別する"
    );
}

/// 一致がとても多い大きなファイルでも、塗るのは見えている行の一致だけ
#[gpui_kit::test]
fn only_the_bar_matches_on_the_screen_are_painted(cx: &mut TestAppContext) {
    let line = "a".repeat(40);
    let (tab, cx) = open(cx, &format!("{line}\n").repeat(5_000), without_vim);
    find(cx, "a");
    let painted = painted(&tab, cx).len();
    let rows = cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_rows().len());
    assert!(
        (rows - 1) * line.len() <= painted && painted <= (rows + 1) * line.len(),
        "行 {rows} 個に {painted} 個"
    );
}

// MARK: ルーラー

/// ルーラーに渡した一致のマークの範囲（近い一致をまとめたもの）
fn ruler(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    cx.run_until_parked();
    cx.update(|_, cx| tab.read(cx).pane().read(cx).ruler_matches().to_vec())
}

/// 描いてから、溝に描いた一致のマークの数
fn ruler_marks(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).ruler_match_count())
}

/// 検索バーが数えた一致
fn matches(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    tab.read_with(cx, |tab, _| tab.find().machine().matches().to_vec())
}

#[gpui_kit::test]
fn the_ruler_shows_the_matches_the_bar_counted(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab\ncd\nab ab\n", without_vim);
    assert_eq!(ruler(&tab, cx), Vec::<Range<usize>>::new());
    find(cx, "ab");
    assert_eq!(matches(&tab, cx), vec![0..2, 6..8, 9..11]);
    assert_eq!(ruler(&tab, cx), matches(&tab, cx));
    // 1 行目と 3 行目
    assert_eq!(ruler_marks(&tab, cx), 2);
}

/// 検索語を打ち直せば、数え直した一致に合わせる（見つからなければ空にする）
#[gpui_kit::test]
fn the_ruler_follows_the_pattern_as_it_is_typed(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ac ab\n", without_vim);
    find(cx, "a");
    assert_eq!(ruler(&tab, cx), vec![0..1, 3..4, 6..7]);
    keys(cx, "b");
    assert_eq!(ruler(&tab, cx), vec![0..2, 6..8]);
    keys(cx, "z");
    assert_eq!(ruler(&tab, cx), Vec::<Range<usize>>::new());
}

/// 開いたまま本文を書き換えれば、数え直した一致に合わせる
#[gpui_kit::test]
fn the_ruler_follows_a_recount_after_the_text_changes(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab\n", without_vim);
    find(cx, "ab");
    assert_eq!(ruler(&tab, cx), vec![0..2, 3..5]);
    click_text(&tab, 0, cx);
    keys(cx, "ab ");
    assert_eq!(text(&tab, cx), "ab ab ab\n");
    assert_eq!(matches(&tab, cx), vec![0..2, 3..5, 6..8]);
    assert_eq!(ruler(&tab, cx), matches(&tab, cx));
}

/// バーを閉じたら、ルーラーの一致のマークも消す（溝にも描かない）
#[gpui_kit::test]
fn closing_the_bar_removes_the_matches_from_the_ruler(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab\n", |_| {});
    find(cx, "ab");
    assert_eq!(ruler_marks(&tab, cx), 1);
    keys(cx, "<esc>");
    assert_eq!(ruler(&tab, cx), Vec::<Range<usize>>::new());
    assert_eq!(ruler_marks(&tab, cx), 0);
}

/// Vim の検索（`/`・`*`）の一致は、ルーラーに出さない
#[gpui_kit::test]
fn a_vim_search_puts_nothing_on_the_ruler(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab ab\n", |_| {});
    keys(cx, "/ab<enter>");
    assert_eq!(ruler(&tab, cx), Vec::<Range<usize>>::new());
    keys(cx, "*");
    assert_eq!(ruler(&tab, cx), Vec::<Range<usize>>::new());
    assert_eq!(ruler_marks(&tab, cx), 0);
}

/// 一致がファイル全体に散らばっていても、見えていない行の一致もルーラーに出す
#[gpui_kit::test]
fn the_ruler_shows_matches_outside_the_screen(cx: &mut TestAppContext) {
    let mut lines: Vec<String> = (1..=200).map(|line| format!("line {line}")).collect();
    for line in [29, 119, 179] {
        lines[line] = format!("line {}: needle", line + 1);
    }
    let text = lines.join("\n") + "\n";
    let (tab, cx) = open(cx, &text, |_| {});
    find(cx, "needle");
    assert_eq!(ruler(&tab, cx).len(), 3);
    assert_eq!(ruler_marks(&tab, cx), 3);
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
    let (_tab, cx) = open(cx, "one two\nthree two\n", |_| {});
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
// Linux の Ctrl はショートカットに使うので割り当てない

/// 検索欄に `abcd` を打ってから、左へ `left` 回動かす
#[cfg(target_os = "macos")]
fn typed_in_the_pattern_field(
    cx: &mut TestAppContext,
    left: usize,
) -> (Entity<TextTab>, &mut VisualTestContext) {
    let (tab, cx) = open(cx, "one two\n", without_vim);
    find(cx, "abcd");
    for _ in 0..left {
        press(cx, "left");
    }
    (tab, cx)
}

/// macOS の入力欄の Ctrl-K は、カーソルから行の終わりまでを消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_k_in_the_pattern_field_deletes_to_the_end_on_macos(cx: &mut TestAppContext) {
    let (tab, cx) = typed_in_the_pattern_field(cx, 2);
    press(cx, "ctrl-k");
    assert_eq!(pattern_field(&tab, cx), ("ab".to_string(), true));
}

/// macOS の入力欄の Ctrl-D は、カーソルの次の 1 文字を消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_d_in_the_pattern_field_deletes_the_next_character_on_macos(cx: &mut TestAppContext) {
    let (tab, cx) = typed_in_the_pattern_field(cx, 2);
    press(cx, "ctrl-d");
    assert_eq!(pattern_field(&tab, cx), ("abd".to_string(), true));
}

/// macOS の入力欄の Ctrl-H は、カーソルの前の 1 文字を消す
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_h_in_the_pattern_field_deletes_the_previous_character_on_macos(cx: &mut TestAppContext) {
    let (tab, cx) = typed_in_the_pattern_field(cx, 0);
    press(cx, "ctrl-h");
    assert_eq!(pattern_field(&tab, cx), ("abc".to_string(), true));
}

/// macOS の入力欄の Ctrl-F は、カーソルを右へ 1 文字動かす
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_f_in_the_pattern_field_moves_right_on_macos(cx: &mut TestAppContext) {
    let (tab, cx) = typed_in_the_pattern_field(cx, 3);
    press(cx, "ctrl-f");
    keys(cx, "X");
    assert_eq!(pattern_field(&tab, cx), ("abXcd".to_string(), true));
}

/// macOS の入力欄の Ctrl-B は、カーソルを左へ 1 文字動かす
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_b_in_the_pattern_field_moves_left_on_macos(cx: &mut TestAppContext) {
    let (tab, cx) = typed_in_the_pattern_field(cx, 0);
    press(cx, "ctrl-b");
    press(cx, "ctrl-b");
    keys(cx, "X");
    assert_eq!(pattern_field(&tab, cx), ("abXcd".to_string(), true));
}
