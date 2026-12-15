//! 元に戻す・やり直す: 画面を通る入口（アプリのショートカット・メニューのアクション・マウス・日本語入力・保存・
//! 貼り付けとカット・複数のカーソル）で編集してから、元に戻すを 1 回ずつ走らせたテキストの列が期待どおりで、戻す
//! ものがなくなったら変わらず、やり直すで逆の順にたどれることを確かめる（[`undoes_in_steps`]）。
//!
//! 段の区切りそのものは Core のテスト（Vim のキーは `vim/tests/` の Neovim との比べ合わせ、Vim を使わない打鍵は
//! `text/history/tests.rs`）。表の入力欄の元に戻すは `table.rs`、検索バーの入力欄は `find_bar.rs`。

use gpui_kit::base::input::{Cut, Paste, Redo, Undo};
use gpui_kit::{Entity, EntityInputHandler as _, Modifiers, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, KeyStyle};

use super::super::TextTab;
use super::super::testing::{summary, text_pane_config};
use super::{ime, open_file, open_plain, open_text, text, unsaved};
use crate::actions::{Save, SelectNextOccurrence};
use crate::test_support::{act, clipboard_key, keys, press, primary, render, set_clipboard};

/// 今のテキストが `trail[0]` で、`undo` を 1 回ずつ走らせると `trail` の順にたどり、戻すものがなくなったら変わらない。
/// そこから `redo` を 1 回ずつ走らせると逆の順にたどり、やり直すものがなくなったら変わらない
fn undoes_in_steps(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    trail: &[&str],
    undo: impl Fn(&mut VisualTestContext),
    redo: impl Fn(&mut VisualTestContext),
) {
    assert_eq!(
        text(tab, cx),
        trail[0],
        "編集したテキスト\n{}",
        summary(tab, cx)
    );
    for (step, expected) in trail.iter().enumerate().skip(1) {
        undo(cx);
        assert_eq!(text(tab, cx), *expected, "{step} 回目の元に戻す");
    }
    undo(cx);
    assert_eq!(text(tab, cx), trail[trail.len() - 1], "戻すものはもうない");
    for (step, expected) in trail.iter().rev().enumerate().skip(1) {
        redo(cx);
        assert_eq!(text(tab, cx), *expected, "{step} 回目のやり直し");
    }
    redo(cx);
    assert_eq!(text(tab, cx), trail[0], "やり直すものはもうない");
}

/// Vim の `u`
fn vim_undo(cx: &mut VisualTestContext) {
    keys(cx, "u");
}

/// Vim の `Ctrl-R`
fn vim_redo(cx: &mut VisualTestContext) {
    keys(cx, "<c-r>");
}

/// アプリのショートカットの元に戻す（macOS は Cmd-Z、Linux は Ctrl-Z）
fn shortcut_undo(cx: &mut VisualTestContext) {
    press(cx, &primary("z"));
}

/// アプリのショートカットのやり直す（macOS は Cmd-Shift-Z、Linux は Ctrl-Shift-Z）
fn shortcut_redo(cx: &mut VisualTestContext) {
    press(cx, &primary("shift-z"));
}

/// 日本語入力で `marked` を変換中にする
fn mark(tab: &Entity<TextTab>, cx: &mut VisualTestContext, marked: &str) {
    ime(tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, marked, None, window, cx);
    });
}

/// 変換中の文字を `committed` に確定する
fn commit(tab: &Entity<TextTab>, cx: &mut VisualTestContext, committed: &str) {
    ime(tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, committed, window, cx);
    });
}

/// Vim を使わない設定
fn plain() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Plain,
        ..text_pane_config()
    }
}

// MARK: マウス・時計

/// Insert モードの中でマウスでカーソルを動かしても、矢印と同じく段と `.` の記録を切る
#[gpui_kit::test]
fn clicking_in_insert_mode_starts_a_new_step(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "Axy");
    render(cx);
    let start = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).point_of(0))
        .expect("the offset is on screen");
    cx.simulate_click(start, Modifiers::none());
    cx.run_until_parked();
    keys(cx, "z<esc>");
    let trail = ["zabcxy\n", "abcxy\n", "abc\n"];
    undoes_in_steps(&tab, cx, &trail, vim_undo, vim_redo);
    keys(cx, "$.");
    assert_eq!(text(&tab, cx), "zabcxzy\n");
}

/// `jk` で抜けると、打った `j` を消す。消す編集も同じ段
#[gpui_kit::test]
fn leaving_insert_mode_with_jk(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "    abc\nd\n");
    keys(cx, "Ixyjkojk");
    let trail = ["    xyabc\n\nd\n", "    xyabc\nd\n", "    abc\nd\n"];
    undoes_in_steps(&tab, cx, &trail, vim_undo, vim_redo);
}

// MARK: 保存

/// 保存したら、続けて打った文字を前の打鍵とまとめない
#[gpui_kit::test]
fn saving_cuts_plain_typing(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "abc\n", plain());
    keys(cx, "xy");
    act(cx, Save);
    keys(cx, "z");
    let trail = ["xyzabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&tab, cx, &trail, shortcut_undo, shortcut_redo);
}

/// 元に戻して、保存したときのテキスト（の版）に戻れば、保存していない変更はない
#[gpui_kit::test]
fn undoing_back_to_the_saved_text_has_no_changes(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "abc\n", text_pane_config());
    keys(cx, "x");
    assert!(unsaved(&tab, cx));
    keys(cx, "u");
    assert!(!unsaved(&tab, cx), "読み込んだときのテキストに戻った");
    keys(cx, "<c-r>");
    assert!(unsaved(&tab, cx));
    keys(cx, ":w<enter>");
    assert!(!unsaved(&tab, cx));
    keys(cx, "u");
    assert!(unsaved(&tab, cx), "保存したテキストから離れた");
    keys(cx, "<c-r>");
    assert!(!unsaved(&tab, cx), "保存したテキストに戻った");
}

// MARK: 貼り付け・カット

#[gpui_kit::test]
fn paste_and_cut_without_vim(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc\n");
    set_clipboard(cx, "貼る");
    keys(cx, "<right>");
    press(cx, &clipboard_key("v"));
    keys(cx, "<s-right><s-right>");
    press(cx, &clipboard_key("x"));
    let trail = ["a貼る\n", "a貼るbc\n", "abc\n"];
    undoes_in_steps(&tab, cx, &trail, shortcut_undo, shortcut_redo);
}

/// Insert モードで貼り付けた文字も、入ってから抜けるまでの段に入る
#[gpui_kit::test]
fn paste_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    set_clipboard(cx, "XY\nZ");
    keys(cx, "a");
    press(cx, &clipboard_key("v"));
    keys(cx, "<esc>");
    undoes_in_steps(&tab, cx, &["aXY\nZbc\n", "abc\n"], vim_undo, vim_redo);
}

/// メニューの貼り付け・カット・元に戻す・やり直す（Normal モード）
#[gpui_kit::test]
fn menu_paste_and_cut_in_normal_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    set_clipboard(cx, "xy");
    keys(cx, "l");
    act(cx, Paste);
    keys(cx, "0vl");
    act(cx, Cut);
    undoes_in_steps(
        &tab,
        cx,
        &["xyc\n", "abxyc\n", "abc\n"],
        |cx| act(cx, Undo),
        |cx| act(cx, Redo),
    );
}

// MARK: 日本語入力

#[gpui_kit::test]
fn ime_commit(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "a");
    mark(&tab, cx, "あ");
    commit(&tab, cx, "亜");
    keys(cx, "x");
    mark(&tab, cx, "ねこ");
    commit(&tab, cx, "猫");
    keys(cx, "<esc>");
    undoes_in_steps(&tab, cx, &["a亜x猫bc\n", "abc\n"], vim_undo, vim_redo);
}

/// 変換中のキーは IME に任せるので、アプリのショートカットの元に戻すは届かない。メニューのアクションの元に戻すは、
/// 変換中の文字で先に確定してから戻す（確定した文字ごと、打った分が戻る。やり直せば確定した文字が戻る）
#[gpui_kit::test]
fn undo_while_composing_commits_first_from_the_menu(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    let composing =
        |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).editor.composition().is_some());
    keys(cx, "xi");
    mark(&tab, cx, "ね");
    assert_eq!(text(&tab, cx), "ねbc\n");
    shortcut_undo(cx);
    assert_eq!(text(&tab, cx), "ねbc\n");
    assert!(composing(cx));
    act(cx, Undo);
    assert!(!composing(cx));
    assert_eq!(text(&tab, cx), "bc\n", "{}", summary(&tab, cx));
    keys(cx, "<esc>u");
    assert_eq!(text(&tab, cx), "abc\n");
    keys(cx, "<c-r>");
    assert_eq!(text(&tab, cx), "bc\n");
    keys(cx, "<c-r>");
    assert_eq!(text(&tab, cx), "ねbc\n");
}

// MARK: 複数のカーソル

#[gpui_kit::test]
fn typing_at_many_cursors(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "foo bar foo\n");
    press(cx, &primary("d"));
    press(cx, &primary("d"));
    keys(cx, "xy<bs>z");
    let trail = [
        "xz bar xz\n",
        "x bar x\n",
        "xy bar xy\n",
        "x bar x\n",
        "foo bar foo\n",
    ];
    undoes_in_steps(&tab, cx, &trail, shortcut_undo, shortcut_redo);
}

/// 複数のカーソルで打っても、Insert モードに入ってから抜けるまでで 1 段（Tab と Backspace のそれぞれのカーソルでの
/// 幅は Core の決まり）
#[gpui_kit::test]
fn typing_at_many_cursors_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "foo bar foo\n");
    keys(cx, "i");
    // Linux の Insert モードの Ctrl-D は Vim の字下げを戻すキーなので、コマンドを直接送る
    for _ in 0..2 {
        if cfg!(target_os = "macos") {
            press(cx, &primary("d"));
        } else {
            act(cx, SelectNextOccurrence);
        }
    }
    keys(cx, "x<tab><bs><esc>");
    undoes_in_steps(
        &tab,
        cx,
        &["x   bar x\n", "foo bar foo\n"],
        vim_undo,
        vim_redo,
    );
}

// MARK: 入口

/// アプリのショートカットの元に戻す・やり直すは、Vim のどのモードでも効く。Insert モードの中で戻しても入ってから
/// 抜けるまでの区切りは閉じず、そのあと打った文字は新しい段（Neovim の `Ctrl-O u`・`Ctrl-O Ctrl-R` と同じ）
#[gpui_kit::test]
fn shortcuts_undo_and_redo_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "ixy");
    shortcut_undo(cx);
    assert_eq!(text(&tab, cx), "abc\n");
    shortcut_redo(cx);
    assert_eq!(text(&tab, cx), "xyabc\n");
    keys(cx, "z<esc>");
    let trail = ["zxyabc\n", "xyabc\n", "abc\n"];
    undoes_in_steps(&tab, cx, &trail, shortcut_undo, shortcut_redo);
}

/// Normal モードでも、メニューのアクションでも
#[gpui_kit::test]
fn shortcuts_and_menu_in_normal_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "xx");
    let trail = ["c\n", "bc\n", "abc\n"];
    undoes_in_steps(&tab, cx, &trail, shortcut_undo, shortcut_redo);
    undoes_in_steps(&tab, cx, &trail, |cx| act(cx, Undo), |cx| act(cx, Redo));
}

/// Insert モードの `Ctrl-Y` は、どの OS でも Vim の意味（上の行の同じ列の文字を写す）。やり直すにはならない。写した
/// 文字も、入ってから抜けるまでの段に入る
#[gpui_kit::test]
fn ctrl_y_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd\nx\n");
    keys(cx, "jxuA<c-y><c-y>z<esc>");
    assert_eq!(text(&tab, cx), "abcd\nxbcz\n");
    undoes_in_steps(&tab, cx, &["abcd\nxbcz\n", "abcd\nx\n"], vim_undo, vim_redo);
}
