//! ほかのキーの別名の Ctrl と文字（`Ctrl-H` は Backspace、`Ctrl-J` `Ctrl-N` は `j`、`Ctrl-P` は `k`、`Ctrl-M` は Enter、
//! Insert の `Ctrl-I` は Tab。コマンドラインの `Ctrl-J` `Ctrl-M` は Enter）を、本物のエディタコンポーネントとアプリの
//! 割り当てで動かす。
//!
//! 今の文脈でアプリかエディタコンポーネントが割り当てているキーは、Vim に渡さず今までどおりそちらが受ける:
//! Linux の Ctrl-H（置換。Insert・置換モードでも）・Ctrl-P（ファイルの検索）・Insert の Ctrl-V（貼り付け）。
//! macOS では、どのモードでも Vim が受ける（Insert・置換モードの Ctrl-H は、入力欄の Emacs 風のキーだが
//! Backspace キーと同じ Action なので、Vim の Backspace に回す）。

use gpui_kit::TestAppContext;
use zz_core::app::find::BarState;
use zz_core::vim::ModeKind;

use super::find_bar::state;
use super::{TABLE, cursor, mode, open, press, selected, table, text};
#[cfg(target_os = "macos")]
use super::{text_cursor, without_vim};
use crate::test_support::keys;

const LINES: &str = "abcd\n  efgh\nij\nklmn\n";

/// Normal の `Ctrl-J` `Ctrl-N` は `j`、`Ctrl-M` は `+`。回数とオペレータのあとでも同じ
#[gpui_kit::test]
fn ctrl_j_n_m_move_down_in_normal_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    keys(cx, "ll");
    press(cx, "ctrl-j");
    assert_eq!(selected(&view, cx), 7..7, "Ctrl-J は 1 行下の同じ列");
    press(cx, "ctrl-n");
    assert_eq!(
        selected(&view, cx),
        13..13,
        "Ctrl-N は 1 行下（短い行では行末）"
    );
    keys(cx, "gg");
    press(cx, "ctrl-m");
    assert_eq!(
        selected(&view, cx),
        7..7,
        "Ctrl-M は次の行の最初の空白でない文字"
    );
    keys(cx, "gg2");
    press(cx, "ctrl-n");
    assert_eq!(selected(&view, cx), 13..13, "回数つき");
    keys(cx, "ggd");
    press(cx, "ctrl-j");
    assert_eq!(text(&view, cx), "ij\nklmn\n", "オペレータのあとは行単位");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// Visual でも同じ
#[gpui_kit::test]
fn ctrl_n_extends_the_visual_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    keys(cx, "V");
    press(cx, "ctrl-n");
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    keys(cx, "d");
    assert_eq!(text(&view, cx), "ij\nklmn\n");
}

/// Normal の `Ctrl-P` と `Ctrl-H`: Linux ではアプリのショートカット（ファイルの検索・置換）のままで、Vim は動かない。
/// macOS では Vim の `k` と Backspace（`h`）
#[gpui_kit::test]
fn ctrl_p_and_ctrl_h_stay_app_shortcuts_on_linux(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    keys(cx, "jll");
    assert_eq!(selected(&view, cx), 7..7);
    press(cx, "ctrl-p");
    let up = if cfg!(target_os = "macos") { 2 } else { 7 };
    assert_eq!(selected(&view, cx), up..up);
    keys(cx, "gglll");
    assert_eq!(state(&view, cx), BarState::Hidden);
    press(cx, "ctrl-h");
    if cfg!(target_os = "macos") {
        assert_eq!(selected(&view, cx), 2..2);
        assert_eq!(state(&view, cx), BarState::Hidden);
    } else {
        assert_ne!(state(&view, cx), BarState::Hidden, "置換のバーが開く");
    }
    assert_eq!(text(&view, cx), LINES);
}

/// Insert の `Ctrl-J` `Ctrl-M` は Enter（エディタの改行。字下げを引き継ぐ）、`Ctrl-I` は Tab（字下げの幅まで）
#[gpui_kit::test]
fn ctrl_j_m_i_type_enter_and_tab_in_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    keys(cx, "jA");
    press(cx, "ctrl-j");
    keys(cx, "X");
    press(cx, "ctrl-m");
    keys(cx, "Y");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(text(&view, cx), "abcd\n  efgh\n  X\n  Y\nij\nklmn\n");
    keys(cx, "<esc>ggI");
    press(cx, "ctrl-i");
    assert_eq!(text(&view, cx), "    abcd\n  efgh\n  X\n  Y\nij\nklmn\n");
    // `.` は、Enter を打ったときと同じに繰り返す
    keys(cx, "<esc>GA");
    press(cx, "ctrl-j");
    keys(cx, "Z<esc>gg.");
    assert_eq!(
        text(&view, cx),
        "    abcd\nZ\n  efgh\n  X\n  Y\nij\nklmn\nZ\n"
    );
}

/// Insert の `Ctrl-H`: macOS では Vim の Backspace（前の 1 文字を消す）。Linux では置換のショートカットのまま
#[gpui_kit::test]
fn ctrl_h_in_insert_mode_is_backspace_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    keys(cx, "A");
    press(cx, "ctrl-h");
    if cfg!(target_os = "macos") {
        assert_eq!(text(&view, cx), "abc\n  efgh\nij\nklmn\n");
        assert_eq!(mode(&view, cx), ModeKind::Insert);
    } else {
        assert_eq!(text(&view, cx), LINES);
        assert_ne!(state(&view, cx), BarState::Hidden, "置換のバーが開く");
    }
}

/// macOS の Insert・置換モードの `Ctrl-H` は、Backspace キーとまったく同じ結果になる（置換モードは元の字に戻り、
/// 字下げの中の Insert は Backspace キーと同じに消す）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_h_types_like_backspace_on_macos(cx: &mut TestAppContext) {
    const INDENTED: &str = "        abcd\nefgh\n";
    for (keys_before, before) in [
        ("jRXY", LINES),
        ("jRXY<esc>RZ", LINES),
        ("Ix<left>", INDENTED),
        ("I", INDENTED),
    ] {
        let mut results = Vec::new();
        for key in ["backspace", "ctrl-h"] {
            let (view, cx) = open(cx, "a.txt", before, |_| {});
            keys(cx, keys_before);
            press(cx, key);
            press(cx, key);
            results.push((text(&view, cx), selected(&view, cx), mode(&view, cx)));
        }
        assert_eq!(results[0], results[1], "{keys_before:?}");
    }
}

/// コマンドライン（`:` の浮かせたバーと、`/` `?` の入力欄）の `Ctrl-J` `Ctrl-M` は Enter（確定）
#[gpui_kit::test]
fn ctrl_j_and_ctrl_m_run_the_command_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    keys(cx, ":s/a/X/");
    press(cx, "ctrl-m");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "Xbcd\n  efgh\nij\nklmn\n");
    keys(cx, ":s/b/Y/");
    press(cx, "ctrl-j");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "XYcd\n  efgh\nij\nklmn\n");
    keys(cx, "/k");
    press(cx, "ctrl-m");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(selected(&view, cx), 15..15, "見つけた所へ動く");
    keys(cx, "gg/m");
    press(cx, "ctrl-j");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(selected(&view, cx), 17..17);
}

/// 表表示のコマンドライン（テキストの Vim の `:`）でも、`Ctrl-M` `Ctrl-J` は Enter
#[gpui_kit::test]
fn ctrl_m_runs_the_command_line_in_the_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":C3");
    press(cx, "ctrl-m");
    assert_eq!(cursor(&view, cx), (2, 2));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, ":goto a2");
    press(cx, "ctrl-j");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// Linux の Insert の Ctrl-V は、エディタコンポーネントの貼り付けのまま（Vim は受けない）
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn ctrl_v_in_insert_mode_still_pastes_on_linux(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    crate::test_support::set_clipboard(cx, "XY");
    keys(cx, "i");
    press(cx, "ctrl-v");
    assert_eq!(text(&view, cx), "XYabcd\n  efgh\nij\nklmn\n");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
}

/// macOS の入力欄の Ctrl-N は、カーソルを下の行へ動かす（1 行の欄では動かないので、Vim を切った本文で見る）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_n_in_the_text_moves_down_without_vim_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", without_vim);
    press(cx, "right");
    press(cx, "right");
    press(cx, "ctrl-n");
    assert_eq!(text_cursor(&view, cx), 7);
}

/// macOS の入力欄の Ctrl-P は、カーソルを上の行へ動かす（1 行の欄では動かないので、Vim を切った本文で見る）
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn ctrl_p_in_the_text_moves_up_without_vim_on_macos(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", without_vim);
    press(cx, "down");
    press(cx, "right");
    press(cx, "right");
    press(cx, "ctrl-p");
    assert_eq!(text_cursor(&view, cx), 2);
}
