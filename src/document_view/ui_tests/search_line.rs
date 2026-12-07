//! `/` `?` の入力欄（ステータスバーの左）と、その間のモード表示。
//!
//! 検索の間も左下にモード表示（COMMAND の色の帯）を残し、その右に記号と入力欄を出す。入力欄は右側（位置とメニュー）
//! までの残りの幅を使う。`:` は本文の上に浮かせたバーに出す（ステータスバーは今のモード表示のまま）。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Pixels, TestAppContext, VisualTestContext, px};
use zz_core::vim::ModeKind;

use super::super::command_line::INPUT_ID;
use super::super::status_bar::{MODE_BADGE_ID, RIGHT_ID};
use super::{keys, mode, open};
use crate::test_support::render;

/// 入力欄・モード表示・ステータスバーの右側の位置（描いたあと）
struct Placed {
    input: Option<Bounds<Pixels>>,
    badge: Option<Bounds<Pixels>>,
    right: Bounds<Pixels>,
}

fn placed(cx: &mut VisualTestContext) -> Placed {
    render(cx);
    cx.update(|window, _| Placed {
        input: window.try_find(INPUT_ID).map(|input| input.bounds()),
        badge: window.try_find(MODE_BADGE_ID).map(|badge| badge.bounds()),
        right: window.find(RIGHT_ID).bounds(),
    })
}

/// `/` で打っている間、入力欄はステータスバーの右側の手前まで広がる（幅が 0 だと打った文字が見えない）
#[gpui_kit::test]
fn search_input_fills_the_status_bar_up_to_the_right_side(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    keys(cx, "/tw");
    assert_eq!(mode(&view, cx), ModeKind::CommandLine);
    let Placed { input, right, .. } = placed(cx);
    let input = input.expect("the search input is shown");
    assert!(input.size.width > px(200.), "{input:?}");
    // 右側とは間を空けるだけ（重ならない）
    assert!(input.right() <= right.left(), "{input:?} {right:?}");
    assert!(
        input.right() + px(32.) >= right.left(),
        "{input:?} {right:?}"
    );
    // ステータスバーの中（本文の下）
    assert!(input.top() >= right.top() - px(8.), "{input:?} {right:?}");
}

/// `/` `?` の間も左下にモード表示を残し、記号と入力欄はその右に出す
#[gpui_kit::test]
fn mode_badge_stays_left_of_the_search_input(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    for prompt in ["/", "?"] {
        keys(cx, prompt);
        let Placed { input, badge, .. } = placed(cx);
        let (input, badge) = (input.expect(prompt), badge.expect(prompt));
        assert_eq!(badge.left(), px(0.), "{prompt} {badge:?}");
        assert!(badge.size.width > px(0.), "{prompt} {badge:?}");
        assert!(
            badge.right() <= input.left(),
            "{prompt} {badge:?} {input:?}"
        );
        keys(cx, "<esc>");
        assert_eq!(placed(cx).input, None, "{prompt}");
    }
}

/// `:` は今のまま、本文の上に浮かせたバーに出し、左下はモード表示
#[gpui_kit::test]
fn ex_command_line_stays_in_the_floating_bar(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "one two\n", |_| {});
    keys(cx, ":");
    let Placed {
        input,
        badge,
        right,
    } = placed(cx);
    let input = input.expect("the ex input is shown");
    assert!(
        input.bottom() < right.top() - px(100.),
        "{input:?} {right:?}"
    );
    assert!(input.size.width > px(200.), "{input:?}");
    let badge = badge.expect("the mode badge is shown");
    assert_eq!(badge.left(), px(0.), "{badge:?}");
}
