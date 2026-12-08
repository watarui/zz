//! Shift 2 回で、すべてを検索を開く・閉じる（ウインドウの見張り `workspace::double_shift`）。
//!
//! Shift は修飾キーの変化（押した・離した）として送り、`shift` の打鍵は本物と同じく GPUI の共通の層に作らせる
//! （見張りの関数を直に呼ばない）。時刻は GPUI の時計を `advance_clock` で進める。
//! 2 回と数えるかの決まりそのものは `zz-core` の `app::double_shift` のテストにある。ここでは、ウインドウが入力を
//! もれなく 1 回ずつ渡し、渡さないとき（設定・変換中・前面でない）は渡さず、数えたら開くことを確かめる。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    Entity, EntityInputHandler as _, Modifiers, MouseButton, Pixels, Point, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point,
};
use zz_core::app::double_shift::MAX_INTERVAL;

use super::{
    PaletteScope, act, open, open_path, open_vim, open_with, palette_open, press, reload_settings,
    session, shown, untitled, with_vim, without_vim,
};
use crate::actions::NewTab;
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// Shift だけを押して離す（GPUI がそれを `shift` の打鍵にする）
fn tap_shift(cx: &mut VisualTestContext) {
    cx.simulate_modifiers_change(Modifiers::shift());
    cx.simulate_modifiers_change(Modifiers::none());
}

/// 時刻を進める
fn wait(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

/// ウインドウのまん中（文書のタブなら本文の場所、表表示なら表）
fn center(cx: &mut VisualTestContext) -> Point<gpui_kit::Pixels> {
    let size = cx.update(|window, _| window.viewport_size());
    point(size.width / 2., size.height / 2.)
}

/// `modifiers` を押したまま、ウインドウのまん中を押して離す（修飾キーは押して、離す前に戻す。本物の手の順）
fn click_center_with(cx: &mut VisualTestContext, modifiers: Modifiers) {
    let at = center(cx);
    cx.simulate_modifiers_change(modifiers);
    cx.simulate_mouse_down(at, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(at, MouseButton::Left, modifiers);
    cx.simulate_modifiers_change(Modifiers::none());
}

/// ウインドウのまん中で、下へ 3 回続けてスクロールする（トラックパッドのように知らせが続く）。修飾キーは知らせに載せるだけで、
/// 押した・離したは送らない
fn scroll_center(cx: &mut VisualTestContext, modifiers: Modifiers) {
    let position = center(cx);
    for _ in 0..3 {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., -5.)),
            modifiers,
            ..ScrollEvent::default()
        });
    }
}

/// `modifiers` を押したまま、ウインドウのまん中でスクロールする（修飾キーは押して、スクロールのあとに離す。本物の手の順）
fn scroll_center_with(cx: &mut VisualTestContext, modifiers: Modifiers) {
    cx.simulate_modifiers_change(modifiers);
    scroll_center(cx, modifiers);
    cx.simulate_modifiers_change(Modifiers::none());
}

/// 選んでいる文書のタブの、本文の縦のスクロールの位置（下へ送ると負になる）
fn body_scroll_y(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Pixels {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map(|view| view.read(cx).editor().read(cx).scroll_offset().y)
            .expect("a document tab")
    })
}

fn everywhere_shown(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    shown(workspace, cx, |scope| {
        matches!(scope, PaletteScope::Everywhere)
    })
}

// ---- 開く・閉じる ----

/// Shift 2 回で開き、もう一度 Shift 2 回で閉じる。1 回では開かない
#[gpui_kit::test]
fn two_shifts_open_and_two_more_close(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
    // 開いたあと（フォーカスはパレットの入力欄）も同じ見張りが数える
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
}

/// ほかのパレットを開いていれば、すべてを検索に入れ替える（`ToggleSearchEverywhere` と同じ）
#[gpui_kit::test]
fn two_shifts_replace_another_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, crate::actions::ToggleCommandPalette);
    tap_shift(cx);
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// タブがいくつあっても、見張りはウインドウに 1 つ（タブの数だけ数えると、2 つのタブで 2 度開いて閉じてしまう）
#[gpui_kit::test]
fn several_tabs_open_it_once(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, NewTab);
    act(cx, NewTab);
    tap_shift(cx);
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

// ---- 時刻 ----

/// 350 ms ちょうどなら開き、それを超えると開かない（遅れた Shift は新しい 1 回目になる）
#[gpui_kit::test]
fn shifts_further_apart_than_350_ms_do_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    tap_shift(cx);
    wait(cx, MAX_INTERVAL + Duration::from_millis(1));
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    // 遅れた Shift が 1 回目。そこからちょうど 350 ms なら開く
    wait(cx, MAX_INTERVAL);
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

// ---- 挟んだもの ----

/// 間にほかのキーを打つと開かない（その次の Shift からまた数える）
#[gpui_kit::test]
fn a_key_between_does_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    tap_shift(cx);
    press(cx, "l");
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// Shift + 文字（大文字を打つ）のあとの Shift 1 回では開かない（Shift を押したままのキーで数え直す。
/// GPUI は、そのとき離した Shift を打鍵にしない）
#[gpui_kit::test]
fn one_shift_after_typing_a_capital_does_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    tap_shift(cx);
    cx.simulate_modifiers_change(Modifiers::shift());
    press(cx, "shift-a");
    cx.simulate_modifiers_change(Modifiers::none());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
}

/// 間にマウスのボタンを押すと開かない
#[gpui_kit::test]
fn a_mouse_press_between_does_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    tap_shift(cx);
    click_center_with(cx, Modifiers::none());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
}

/// Shift + クリックのあとの Shift 1 回では開かない（クリックのあとに離した Shift も GPUI は打鍵にするが、
/// それは数えない）。続けてもう 1 回押せば開く
#[gpui_kit::test]
fn one_shift_after_a_shift_click_does_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    click_center_with(cx, Modifiers::shift());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// 表表示の本文の場所（下に隠したエディタへのマウスを遮っている所）を押しても数え直す
#[gpui_kit::test]
fn a_shift_click_on_the_table_counts_too(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/t.csv", "a,b,c\nd,e,f\ng,h,i\n"));
    let (workspace, cx) = open_vim(cx, &host);
    open_path(&workspace, cx, "/w/t.csv");
    click_center_with(cx, Modifiers::shift());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    click_center_with(cx, Modifiers::none());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
}

/// 間にスクロールすると開かない（その次の Shift からまた数える）。見張りはスクロールを止めない（本文が動く）
#[gpui_kit::test]
fn a_scroll_between_does_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let text = "line\n".repeat(300);
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, &text)], 1)),
        with_vim(),
    );
    assert_eq!(body_scroll_y(&workspace, cx), Pixels::ZERO);
    tap_shift(cx);
    scroll_center_with(cx, Modifiers::none());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    assert!(
        body_scroll_y(&workspace, cx) < Pixels::ZERO,
        "本文がスクロールする"
    );
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// Shift を押したままスクロールして離した Shift は 1 回目にならない（GPUI は、クリックと同じくスクロールを挟んでも
/// それを `shift` の打鍵にする）。続けてもう 1 回押せば開く
#[gpui_kit::test]
fn one_shift_after_a_shift_scroll_does_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    scroll_center_with(cx, Modifiers::shift());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// 表表示の本文の場所（下に隠したエディタへのマウスを遮っている所）でスクロールしても数え直す
#[gpui_kit::test]
fn a_scroll_on_the_table_counts_too(cx: &mut TestAppContext) {
    let csv = "a,b,c\n".repeat(300);
    let host = Arc::new(MemoryHost::default().with_file("/w/t.csv", &csv));
    let (workspace, cx) = open_vim(cx, &host);
    open_path(&workspace, cx, "/w/t.csv");
    tap_shift(cx);
    scroll_center_with(cx, Modifiers::none());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    scroll_center_with(cx, Modifiers::shift());
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
}

/// パレット（画面いっぱいの層がマウスを遮る）の上でスクロールしても数え直す（コマンドパレットのまま）
#[gpui_kit::test]
fn a_scroll_on_the_palette_counts_too(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, crate::actions::ToggleCommandPalette);
    tap_shift(cx);
    scroll_center_with(cx, Modifiers::none());
    tap_shift(cx);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Commands
    )));
    scroll_center_with(cx, Modifiers::shift());
    tap_shift(cx);
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Commands
    )));
}

// ---- 渡さないとき ----

/// 設定 `[palette] double_shift = false` なら開かない。設定を読み直すとすぐ効く（戻せばまた開く）
#[gpui_kit::test]
fn turning_it_off_in_the_settings_takes_effect_on_reload(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_config(""));
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    host.write_config("[palette]\ndouble_shift = false\n");
    reload_settings(cx);
    tap_shift(cx);
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    host.write_config("[palette]\ndouble_shift = true\n");
    reload_settings(cx);
    tap_shift(cx);
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// 本文で変換している間（確定前の文字がある）は開かない。その Shift は数え直しになる（確定してから 2 回押せば開く）
#[gpui_kit::test]
fn shifts_while_composing_do_not_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "abc")], 1)),
        without_vim(),
    );
    let editor = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map(|view| view.read(cx).editor().clone())
            .expect("a document tab")
    });
    let set = |cx: &mut VisualTestContext, marked: Option<&str>| {
        cx.update(|window, cx| {
            editor.update(cx, |state, cx| match marked {
                Some(text) => state.replace_and_mark_text_in_range(None, text, None, window, cx),
                None => state.replace_text_in_range(None, "亜", window, cx),
            });
        });
        cx.run_until_parked();
    };
    tap_shift(cx);
    set(cx, Some("あ"));
    tap_shift(cx);
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    // 確定した。変換中の Shift は 1 回目にならない（ここで 1 回押しても開かない）
    set(cx, None);
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// ウインドウが前面でないときの Shift は数えない。後ろへ回ったら数え直す
#[gpui_kit::test]
fn shifts_do_not_count_while_the_window_is_inactive(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    cx.deactivate_window();
    tap_shift(cx);
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    // 1 回押してから後ろへ回り、戻ってからの 1 回では開かない
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    tap_shift(cx);
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    tap_shift(cx);
    assert!(!palette_open(&workspace, cx));
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}

/// 前面でないときのスクロールは渡さない。ほかのアプリで Shift を押したまま、後ろのこのウインドウの上でスクロールしても
/// （離した Shift はこのウインドウに来ない）、前面に戻ってからの Shift 2 回で開く
#[gpui_kit::test]
fn a_shift_scroll_while_the_window_is_inactive_is_not_counted(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    cx.deactivate_window();
    scroll_center(cx, Modifiers::shift());
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    tap_shift(cx);
    tap_shift(cx);
    assert!(everywhere_shown(&workspace, cx));
}
