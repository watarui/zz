//! 検索・置換バー: 開く（Cmd-F・置換は Cmd-Option-F / Linux は Ctrl-H）・打つたびに探す・次へ / 前へ・
//! 大文字小文字と正規表現の切り替え・置換・すべて置換・選択から検索（Cmd-E）・閉じる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::Panel;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use super::{act, keys, message, mode, open, press, primary, selected, text, without_vim};
use crate::actions::OpenFind;
use crate::test_support::{click, set_clipboard};

/// 置換バーを開くキー（`keymap` と同じ）
fn replace_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    }
}

/// 開いているバーの出し方
fn panel(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<Panel> {
    view.read_with(cx, |view, _| view.find.machine().panel())
}

/// 一致の数と、選んでいる一致の番号（バーの「1/3」）
fn count(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, Option<usize>) {
    view.read_with(cx, |view, _| {
        let machine = view.find.machine();
        (machine.matches().len(), machine.current())
    })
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

/// 置換バーを開いて、検索語と置換文字列を打つ（置換欄は押してフォーカスを移す）
fn find_and_replace(cx: &mut VisualTestContext, pattern: &str, replacement: &str) {
    press(cx, replace_key());
    keys(cx, pattern);
    click(cx, REPLACEMENT_ID);
    keys(cx, replacement);
}

// MARK: 探す

#[gpui_kit::test]
fn opening_the_bar_and_typing_selects_the_first_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\nthree two\n", |_| {});
    open_find(cx);
    assert_eq!(panel(&view, cx), Some(Panel::Find));
    assert_eq!(pattern_field(&view, cx), (String::new(), true));
    keys(cx, "two");
    assert_eq!(selected(&view, cx), 4..7);
    assert_eq!(count(&view, cx), (2, Some(0)));
    // 打った文字は本文に入らない（Vim にも届かない）
    assert_eq!(text(&view, cx), "one two\nthree two\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// macOS では、Vim の Normal モードでも Cmd-F で開く（Linux の Ctrl-F は Vim が先に受ける）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_f_opens_the_bar_even_in_vim_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    press(cx, "cmd-f");
    assert_eq!(panel(&view, cx), Some(Panel::Find));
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

/// 閉じたあとも、本文から Cmd-G / Cmd-Shift-G（Linux は Ctrl）で次・前を探せる
#[gpui_kit::test]
fn find_next_and_previous_shortcuts_work_after_closing_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab ab ab\n", |_| {});
    find(cx, "ab");
    keys(cx, "<esc>");
    assert_eq!(panel(&view, cx), None);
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
    assert_eq!(panel(&view, cx), None);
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
    assert_eq!(panel(&view, cx), None);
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
    assert_eq!(panel(&view, cx), None);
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
    assert_eq!(panel(&view, cx), Some(Panel::Find));
    assert_eq!(count(&view, cx).0, 3);
}

/// クリップボードに文字があっても、欄を押せばその欄にフォーカスが移る（検索語の欄から置換文字列の欄へ・
/// 本文を押したあとで検索語の欄へ）。マウスを離すたびにクリップボードを読み直すが、読んだだけでは
/// フォーカスを置き直さない（置き直すと、押した欄からフォーカスを奪う）
#[gpui_kit::test]
fn pressing_the_fields_focuses_them_with_text_on_the_clipboard(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    set_clipboard(cx, "copied");
    let fields = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).find.fields(window, cx))
    };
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

#[gpui_kit::test]
fn the_replace_button_replaces_the_current_match_and_selects_the_next(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    assert_eq!(panel(&view, cx), Some(Panel::FindAndReplace));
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
