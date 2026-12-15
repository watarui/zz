//! カーソルの点滅: GPUI の時計で数え、動かしたときやウインドウに戻ってきたときに数え直す。フォーカスがないときは
//! 点滅させない。点滅しない間（点滅しない種類・点滅し終えた・フォーカスがない）は、描き直すタイマーを仕掛けない。
//!
//! 経過時間ごとの見え方は `zz-core` の `layout::cursor` のテストにある。ここは、画面がその時刻を渡し、返された
//! 「次に描き直す時」のとおりに描き直すことを確かめる。

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Background, Entity, TestAppContext, VisualTestContext};
use zz_core::config::{AppConfig, CursorBlinking};
use zz_core::layout::cursor::CursorFrame;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, text_pane_config};
use super::untitled_session;
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, render, settle_frames};

/// 点滅のしかた `blinking` で、中身 `text` の無題のタブを開く
fn open_blinking(
    cx: &mut TestAppContext,
    blinking: CursorBlinking,
) -> (Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config: AppConfig = text_pane_config();
    config.cursor.blinking = blinking;
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session("one\ntwo\n")), config);
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (tab, cx)
}

/// テストの時計を `ms` ミリ秒進め、鳴ったタイマーの描き直しを描く
fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    render(cx);
}

/// 最後に描いたフレームに、本文のカーソル（カーソルの色の四角）があるか
fn cursor_painted(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let caret = Background::from(cx.theme().caret);
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.background == caret)
    })
}

fn blink_started(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Instant {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).blink_started())
}

fn waits_to_redraw(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).waits_to_redraw())
}

fn cursor_frames(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<CursorFrame> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).cursor_frames())
}

/// 点滅はテストの時計で数え、止めずに見せる間のあと、消えて、また見える。点滅し終えたら見せたままにして、タイマーを
/// 仕掛けない
#[gpui_kit::test]
fn the_cursor_blinks_with_the_gpui_clock(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Blink);
    assert!(cursor_painted(cx));
    assert!(waits_to_redraw(&tab, cx), "見せる間が終わる時に描き直す");
    advance(cx, 600);
    assert!(!cursor_painted(cx), "消える");
    advance(cx, 500);
    assert!(cursor_painted(cx), "また見える");
    cx.executor().advance_clock(Duration::from_secs(10));
    settle_frames(cx);
    assert!(cursor_painted(cx), "点滅し終えたら見せたまま");
    assert!(!waits_to_redraw(&tab, cx), "点滅し終えたら描き直さない");
}

/// 点滅しない種類は、時計を進めても見せたままで、描き直すタイマーを仕掛けない
#[gpui_kit::test]
fn a_solid_cursor_never_waits_to_redraw(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Solid);
    assert!(!waits_to_redraw(&tab, cx));
    advance(cx, 600);
    assert!(cursor_painted(cx));
    assert!(!waits_to_redraw(&tab, cx));
}

/// 少しずつ消える種類は、消えている途中を描く（濃さが 0 と 1 の間）
#[gpui_kit::test]
fn a_smooth_cursor_fades(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Smooth);
    advance(cx, 500 + 150);
    let frames = cursor_frames(&tab, cx);
    assert!(
        frames
            .iter()
            .all(|frame| frame.opacity > 0.0 && frame.opacity < 1.0),
        "{frames:?}"
    );
}

/// 縮む種類は、高さの割合を変える
#[gpui_kit::test]
fn an_expanding_cursor_shrinks(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Expand);
    advance(cx, 500 + 250);
    let frames = cursor_frames(&tab, cx);
    assert!(
        frames
            .iter()
            .all(|frame| frame.scale > 0.0 && frame.scale < 1.0 && frame.opacity >= 1.0),
        "{frames:?}"
    );
}

/// カーソルを動かしたら、点滅を始めから数え直す
#[gpui_kit::test]
fn moving_the_cursor_restarts_the_blink(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Blink);
    let started = blink_started(&tab, cx);
    advance(cx, 600);
    assert!(!cursor_painted(cx));
    keys(cx, "l");
    render(cx);
    assert!(blink_started(&tab, cx) > started);
    assert!(cursor_painted(cx), "動かしたら見える");
}

/// 文字を打ったら、点滅を始めから数え直す
#[gpui_kit::test]
fn typing_restarts_the_blink(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Blink);
    keys(cx, "A");
    render(cx);
    advance(cx, 600);
    let started = blink_started(&tab, cx);
    keys(cx, "x");
    render(cx);
    assert!(blink_started(&tab, cx) > started);
    assert!(cursor_painted(cx));
}

/// 点滅し終えたあとでも、ほかのタブから戻ってきたら、始めから数え直してまた点滅する（選んでいない間は描かない）
#[gpui_kit::test]
fn returning_to_the_tab_restarts_the_blink(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Blink);
    let started = blink_started(&tab, cx);
    cx.executor().advance_clock(Duration::from_secs(10));
    settle_frames(cx);
    assert!(!waits_to_redraw(&tab, cx), "点滅し終えた");
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.on_left(window, cx);
            tab.on_selected(window, cx);
        });
    });
    render(cx);
    assert!(blink_started(&tab, cx) > started, "戻ってきたら数え直す");
    assert!(waits_to_redraw(&tab, cx), "また点滅する");
}

/// ウインドウが前にない間は点滅させず（見せたまま、タイマーを仕掛けない）、戻ってきたら始めから数え直す
#[gpui_kit::test]
fn the_cursor_rests_while_the_window_is_inactive(cx: &mut TestAppContext) {
    let (tab, cx) = open_blinking(cx, CursorBlinking::Blink);
    let started = blink_started(&tab, cx);
    cx.deactivate_window();
    render(cx);
    advance(cx, 600);
    assert!(cursor_painted(cx), "前にない間は見せたまま");
    assert!(!waits_to_redraw(&tab, cx), "前にない間は描き直さない");
    cx.update(|window, _| window.activate_window());
    render(cx);
    assert!(blink_started(&tab, cx) > started, "戻ってきたら数え直す");
    assert!(waits_to_redraw(&tab, cx));
}
