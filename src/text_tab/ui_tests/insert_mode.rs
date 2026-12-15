//! Insert モードの、時間と画面の外からの移動とのつなぎ: `jk` の待ちを GPUI の時計で数えること、Insert モードのまま
//! 行へ跳んだら入力を区切ること。`jk` で抜ける・自動の字下げ・Tab と Backspace の幅は Core のテスト
//! （`vim/tests/auto_indent.rs`・`vim/headless/outside_tests.rs` など）。

use std::time::Duration;

use gpui_kit::TestAppContext;
use zz_core::vim::ModeKind;

use super::super::testing::summary;
use super::{mode, open_text, text};
use crate::test_support::keys;

/// `jk` の待ち時間（既定 200 ms）は GPUI の時計で測る。テストの機械が遅くて `j` と `k` の間に本物の時間が過ぎても
/// 抜け、テストの時計を進めたときだけ抜けずに 2 文字とも打つ
#[gpui_kit::test]
fn the_jk_wait_is_measured_with_the_gpui_clock(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\n");
    keys(cx, "ij");
    std::thread::sleep(Duration::from_millis(300));
    keys(cx, "k");
    let shown = summary(&tab, cx);
    assert_eq!(
        mode(&tab, cx),
        ModeKind::Normal,
        "本物の時間では待ち切らない\n{shown}"
    );
    assert_eq!(text(&tab, cx), "abc\n");
    keys(cx, "ij");
    cx.executor().advance_clock(Duration::from_millis(300));
    keys(cx, "k");
    let shown = summary(&tab, cx);
    assert_eq!(
        mode(&tab, cx),
        ModeKind::Insert,
        "テストの時計を進めると待ち切る\n{shown}"
    );
    assert_eq!(text(&tab, cx), "jkabc\n");
}

/// Insert モードのまま行へ跳ぶ（差分の一覧の行・次の変更）と、矢印やマウスで動いたときと同じく入力を区切る。
/// `.` は跳んだあとに打った分だけを繰り返し、元に戻すも跳んだあとに打った分から戻す
#[gpui_kit::test]
fn going_to_a_row_in_insert_mode_starts_a_new_input(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "ab\ncd\nef\ngh\n");
    keys(cx, "iX");
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.go_to_row(2, window, cx)));
    cx.run_until_parked();
    keys(cx, "Y<esc>");
    assert_eq!(
        text(&tab, cx),
        "Xab\ncd\nYef\ngh\n",
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, "j.");
    assert_eq!(
        text(&tab, cx),
        "Xab\ncd\nYef\nYgh\n",
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "uu");
    assert_eq!(text(&tab, cx), "Xab\ncd\nef\ngh\n", "{}", summary(&tab, cx));
}
