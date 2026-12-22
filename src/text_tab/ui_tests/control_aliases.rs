//! ほかのキーの別名の Ctrl と文字（`Ctrl-H` は Backspace、`Ctrl-J` `Ctrl-N` は `j`、`Ctrl-P` は `k`、`Ctrl-M` は Enter、
//! Insert の `Ctrl-I` は Tab。コマンドラインの `Ctrl-J` `Ctrl-M` は Enter）が、アプリの割り当てとぶつからずに Vim か
//! 入力欄に届くこと。読み替えの表と、読み替えた先のキーと同じ結果になることは Core のテスト
//! （`next/insert.rs`・`next/command_line.rs`）。
//!
//! 今の文脈でアプリが割り当てているキーは、Vim に渡さずアプリが受ける: Linux の Ctrl-H（置換。Insert モードでも）・
//! Ctrl-P（ファイルの検索）。macOS では、どのモードでも Vim が受ける。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::next::ModeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, vim_config};
use super::{mode, open_path, open_text, text};
use crate::host::memory::MemoryHost;
use crate::table_pane::TableOwner as _;
use crate::test_support::{keys, press};

const LINES: &str = "abcd\n  efgh\nij\nklmn\n";

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    tab.read_with(cx, |tab, _| tab.selected())
}

fn state(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> BarState {
    tab.read_with(cx, |tab, _| tab.find().machine().state())
}

/// Normal の `Ctrl-J` `Ctrl-N` は `j`、`Ctrl-M` は `+`。回数とオペレータのあとでも同じ
#[gpui_kit::test]
fn ctrl_j_n_m_move_down_in_normal_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, LINES);
    keys(cx, "ll");
    press(cx, "ctrl-j");
    assert_eq!(selected(&tab, cx), 7..7, "Ctrl-J は 1 行下の同じ列");
    press(cx, "ctrl-n");
    assert_eq!(
        selected(&tab, cx),
        13..13,
        "Ctrl-N は 1 行下（短い行では行末）"
    );
    keys(cx, "gg");
    press(cx, "ctrl-m");
    assert_eq!(
        selected(&tab, cx),
        7..7,
        "Ctrl-M は次の行の最初の空白でない文字"
    );
    keys(cx, "gg2");
    press(cx, "ctrl-n");
    assert_eq!(selected(&tab, cx), 13..13, "回数つき");
    keys(cx, "ggd");
    press(cx, "ctrl-j");
    assert_eq!(text(&tab, cx), "ij\nklmn\n", "オペレータのあとは行単位");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// Normal の `Ctrl-P` と `Ctrl-H`: Linux ではアプリのショートカット（ファイルの検索・置換）のままで、Vim は動かない。
/// macOS では Vim の `k` と Backspace（`h`）
#[gpui_kit::test]
fn ctrl_p_and_ctrl_h_stay_app_shortcuts_on_linux(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, LINES);
    keys(cx, "jll");
    assert_eq!(selected(&tab, cx), 7..7);
    press(cx, "ctrl-p");
    let up = if cfg!(target_os = "macos") { 2 } else { 7 };
    assert_eq!(selected(&tab, cx), up..up, "{}", summary(&tab, cx));
    press(cx, "escape");
    keys(cx, "gglll");
    assert_eq!(state(&tab, cx), BarState::Hidden);
    press(cx, "ctrl-h");
    if cfg!(target_os = "macos") {
        assert_eq!(selected(&tab, cx), 2..2);
        assert_eq!(state(&tab, cx), BarState::Hidden);
    } else {
        assert_ne!(state(&tab, cx), BarState::Hidden, "置換のバーが開く");
    }
    assert_eq!(text(&tab, cx), LINES);
}

/// Insert の `Ctrl-J` `Ctrl-M` は Enter（字下げを引き継ぐ）、`Ctrl-I` は Tab（字下げの幅まで）。`.` は、Enter を
/// 打ったときと同じに繰り返す（繰り返す行の字下げを引き継ぐ）
#[gpui_kit::test]
fn ctrl_j_m_i_type_enter_and_tab_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, LINES);
    keys(cx, "jA");
    press(cx, "ctrl-j");
    keys(cx, "X");
    press(cx, "ctrl-m");
    keys(cx, "Y");
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    let shown = summary(&tab, cx);
    assert_eq!(
        text(&tab, cx),
        "abcd\n  efgh\n  X\n  Y\nij\nklmn\n",
        "{shown}"
    );
    keys(cx, "<esc>ggI");
    press(cx, "ctrl-i");
    let shown = summary(&tab, cx);
    assert_eq!(
        text(&tab, cx),
        "    abcd\n  efgh\n  X\n  Y\nij\nklmn\n",
        "{shown}"
    );
    keys(cx, "<esc>GA");
    press(cx, "ctrl-j");
    keys(cx, "Z<esc>gg.");
    assert_eq!(
        text(&tab, cx),
        "    abcd\n    Z\n  efgh\n  X\n  Y\nij\nklmn\nZ\n",
        "{}",
        summary(&tab, cx)
    );
}

/// Insert の `Ctrl-H`: macOS では Vim の Backspace（前の 1 文字を消す）。Linux では置換のショートカットのまま
#[gpui_kit::test]
fn ctrl_h_in_insert_mode_is_backspace_on_macos(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, LINES);
    keys(cx, "A");
    press(cx, "ctrl-h");
    if cfg!(target_os = "macos") {
        assert_eq!(
            text(&tab, cx),
            "abc\n  efgh\nij\nklmn\n",
            "{}",
            summary(&tab, cx)
        );
        assert_eq!(mode(&tab, cx), ModeKind::Insert);
    } else {
        assert_eq!(text(&tab, cx), LINES, "{}", summary(&tab, cx));
        assert_ne!(state(&tab, cx), BarState::Hidden, "置換のバーが開く");
    }
}

/// `:` のパレットと、`/` `?` の検索バーの `Ctrl-J` `Ctrl-M` は Enter（確定）
#[gpui_kit::test]
fn ctrl_j_and_ctrl_m_run_the_command_line(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, LINES);
    keys(cx, ":s/a/X/");
    press(cx, "ctrl-m");
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(text(&tab, cx), "Xbcd\n  efgh\nij\nklmn\n");
    keys(cx, ":s/b/Y/");
    press(cx, "ctrl-j");
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(text(&tab, cx), "XYcd\n  efgh\nij\nklmn\n");
    keys(cx, "/k");
    press(cx, "ctrl-m");
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(selected(&tab, cx), 15..15, "見つけた所へ動く");
    keys(cx, "gg/m");
    press(cx, "ctrl-j");
    assert_eq!(mode(&tab, cx), ModeKind::Normal, "{}", summary(&tab, cx));
    assert_eq!(selected(&tab, cx), 17..17);
}

/// 表のコマンドライン（テキストの Vim の `:`）でも、`Ctrl-M` `Ctrl-J` は Enter
#[gpui_kit::test]
fn ctrl_m_runs_the_command_line_in_the_table(cx: &mut TestAppContext) {
    const PATH: &str = "/w/a.csv";
    let host = Arc::new(MemoryHost::default().with_file(PATH, "a,b,c\nd,e,f\ng,h,i\nj,k,l\n"));
    let (workspace, cx) = open_window(cx, &host, None, vim_config());
    open_path(&workspace, cx, PATH);
    let tab = selected_tab(&workspace, cx);
    let cell = |tab: &Entity<TextTab>, cx: &mut VisualTestContext| {
        tab.read_with(cx, |tab, cx| {
            tab.table().map(|pane| pane.read(cx).cursor_cell())
        })
    };
    keys(cx, ":C3");
    press(cx, "ctrl-m");
    assert_eq!(cell(&tab, cx), Some((2, 2)), "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, ":A2");
    press(cx, "ctrl-j");
    assert_eq!(cell(&tab, cx), Some((1, 0)), "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}
