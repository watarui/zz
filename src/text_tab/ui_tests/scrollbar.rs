//! スクロールバー: 縦と横（折り返さないときだけ）のつまみは、スクロールしたとき・溝にマウスを乗せている間・つまみを
//! 引いている間に出し、最後に動いてから 2 秒たったら 0.5 秒かけて消す。消えていても、溝の印（ルーラー）は描き、溝を
//! 押せばつまみをつかむ。
//!
//! いつ出していつ消すか（濃さと次に描き直す時）と、横のつまみの寸法は `zz-core` の `layout::thumb_fade` と
//! `layout::view` のテストにある。ここは、テキストのタブの入口（ホイール・キー・マウス）がそれを動かし、描いた四角に
//! 出ることを、テストの時計を進めて確かめる。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, MouseExitEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use zz_core::config::{AppConfig, CursorBlinking};
use zz_core::layout::view::ChangeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, vim_config};
use super::{open_path, untitled_session};
use crate::host::memory::MemoryHost;
use crate::test_support::{keys, render, settle_frames};

/// 400 行のテキスト（縦に送れる）
fn tall() -> String {
    (1..=400)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// どの行もどの画面より広い、100 行のテキスト（折り返さなければ横にも送れる）
fn wide() -> String {
    (1..=100)
        .map(|line| format!("{line} {}", "wide ".repeat(200)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 折り返すか `soft_wrap` の設定で、中身 `text` の無題のタブを開く。カーソルは点滅させない（描き直すタイマーを
/// つまみだけが仕掛けるように）
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    soft_wrap: bool,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config: AppConfig = vim_config();
    config.editor.soft_wrap = soft_wrap;
    config.cursor.blinking = CursorBlinking::Solid;
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), config);
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (tab, cx)
}

/// 縦の溝（ウインドウの座標）
fn track(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).track_bounds())
        .expect("the pane is drawn")
}

/// 横の溝（ウインドウの座標。横のスクロールバーがなければ `None`）
fn sideways_track(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).sideways_track_bounds())
}

/// 最後に描いたフレームの、溝 `track` の中のつまみ（テーマのつまみの色の四角）の濃さ（テーマのつまみの色に対する
/// 割合）。描いていなければ `None`
fn painted_thumb(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<f32> {
    cx.update(|window, cx| {
        let thumb = cx.theme().scrollbar_thumb;
        let track = track.scale(window.scale_factor());
        window.painted_quads().iter().find_map(|quad| {
            let color = quad.background.as_solid()?;
            let same = (color.h - thumb.h).abs() < 1e-4
                && (color.s - thumb.s).abs() < 1e-4
                && (color.l - thumb.l).abs() < 1e-4;
            (same && track.contains(&quad.bounds.center())).then(|| color.a / thumb.a)
        })
    })
}

/// 縦のつまみを濃さ 1 で描いたか
fn vertical_shown(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    let track = track(tab, cx);
    painted_thumb(cx, track).is_some_and(|opacity| (opacity - 1.0).abs() < 1e-4)
}

/// 縦のつまみを描かなかったか
fn vertical_hidden(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    let track = track(tab, cx);
    painted_thumb(cx, track).is_none()
}

/// 横のつまみを濃さ 1 で描いたか（横のスクロールバーがなければ落ちる）
fn sideways_shown(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    let track = sideways_track(tab, cx).expect("a sideways bar");
    painted_thumb(cx, track).is_some_and(|opacity| (opacity - 1.0).abs() < 1e-4)
}

/// 横のつまみを描かなかったか（横のスクロールバーがなければ落ちる）
fn sideways_hidden(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    let track = sideways_track(tab, cx).expect("a sideways bar");
    painted_thumb(cx, track).is_none()
}

/// 描き直すタイマーを仕掛けているか
fn waits_to_redraw(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).waits_to_redraw())
}

/// テストの時計を `ms` ミリ秒進め、鳴ったタイマーの描き直しを描く
fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    render(cx);
}

/// 本文の真ん中で、ホイールを `delta` 回す
fn wheel(tab: &Entity<TextTab>, cx: &mut VisualTestContext, delta: ScrollDelta) {
    let middle = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).middle())
        .expect("the pane is drawn");
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: middle,
        delta,
        ..ScrollEvent::default()
    });
    render(cx);
}

/// 下へ 3 行
fn down() -> ScrollDelta {
    ScrollDelta::Lines(point(0., -3.))
}

/// 本文の真ん中から、マウスを `to` へ動かす（ボタンは押さない）
fn hover(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, None, Modifiers::none());
    render(cx);
}

/// いちばん上に見えている行
fn top_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).top().line)
}

/// 横に送った量（px）
fn left_edge(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f64 {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).left_edge())
}

/// 開いたばかりのタブは、縦のつまみも横のつまみも出さず、描き直すタイマーも仕掛けない
#[gpui_kit::test]
fn the_thumbs_are_hidden_when_a_tab_opens(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), false);
    assert!(vertical_hidden(&tab, cx));
    assert!(sideways_hidden(&tab, cx));
    assert!(!waits_to_redraw(&tab, cx));
}

/// ホイールで縦にスクロールすると、縦のつまみだけを出す
#[gpui_kit::test]
fn a_wheel_scroll_shows_the_thumb(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), false);
    wheel(&tab, cx, down());
    assert!(top_line(&tab, cx) > 0);
    assert!(vertical_shown(&tab, cx));
    assert!(sideways_hidden(&tab, cx));
    assert!(waits_to_redraw(&tab, cx), "消え始める時に描き直す");
}

/// ホイールで横にスクロールすると、横のつまみだけを出す
#[gpui_kit::test]
fn a_sideways_wheel_scroll_shows_the_sideways_thumb(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), false);
    wheel(&tab, cx, ScrollDelta::Pixels(point(px(-100.), px(0.))));
    assert!(left_edge(&tab, cx) > 0.0);
    assert!(sideways_shown(&tab, cx));
    assert!(vertical_hidden(&tab, cx));
}

/// スクロールが止まってから 2 秒は見せたままにし、そこから 0.5 秒かけて薄くして消す。消えたら、描き直すタイマーも
/// 次のフレームの仕事も残さない
#[gpui_kit::test]
fn the_thumb_fades_out_after_the_scroll_stops(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), true);
    wheel(&tab, cx, down());
    advance(cx, 1_900);
    assert!(vertical_shown(&tab, cx));
    advance(cx, 350);
    let track = track(&tab, cx);
    let fading = painted_thumb(cx, track).expect("still painted while fading");
    assert!(fading > 0.0 && fading < 1.0, "{fading}");
    advance(cx, 250);
    assert!(vertical_hidden(&tab, cx));
    assert!(!waits_to_redraw(&tab, cx));
    settle_frames(cx);
    assert!(vertical_hidden(&tab, cx));
}

/// キーでカーソルを動かして画面が送られたら、つまみを出す。画面が送られない動きでは出さない
#[gpui_kit::test]
fn a_key_that_scrolls_shows_the_thumb(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), true);
    keys(cx, "j");
    render(cx);
    assert_eq!(top_line(&tab, cx), 0);
    assert!(vertical_hidden(&tab, cx));
    keys(cx, "G");
    render(cx);
    assert!(top_line(&tab, cx) > 0);
    assert!(vertical_shown(&tab, cx));
}

/// 溝にマウスを乗せている間は、スクロールしていなくても出し、時間がたっても消さない。溝から離れたら、そこから 2 秒
/// たって薄くし始め、0.5 秒で消す
#[gpui_kit::test]
fn hovering_the_track_keeps_the_thumb_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), true);
    let track = track(&tab, cx);
    hover(cx, track.center());
    assert!(vertical_shown(&tab, cx));
    assert!(!waits_to_redraw(&tab, cx), "乗せている間は描き直さない");
    advance(cx, 10_000);
    assert!(vertical_shown(&tab, cx));
    let middle = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).middle())
        .expect("the pane is drawn");
    hover(cx, middle);
    advance(cx, 1_900);
    assert!(vertical_shown(&tab, cx));
    advance(cx, 600);
    assert!(vertical_hidden(&tab, cx));
}

/// 溝に乗せたままマウスがウインドウの外へ出たら、溝から離れたのと同じに数える
#[gpui_kit::test]
fn leaving_the_window_counts_as_leaving_the_track(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), true);
    let track = track(&tab, cx);
    hover(cx, track.center());
    cx.simulate_event(MouseExitEvent {
        position: track.center(),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    render(cx);
    assert!(vertical_shown(&tab, cx));
    advance(cx, 2_500);
    assert!(vertical_hidden(&tab, cx));
}

/// つまみを引いている間は、溝の外へ出ても、時間がたっても消さない。離したら、そこから 2 秒たって薄くし始める
#[gpui_kit::test]
fn dragging_the_thumb_keeps_it_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), true);
    let track = track(&tab, cx);
    let grab = point(track.center().x, track.top() + px(10.));
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::none());
    let outside = point(track.left() - px(200.), track.top() + px(40.));
    cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
    render(cx);
    assert!(top_line(&tab, cx) > 0, "つまみを引いて送る");
    advance(cx, 10_000);
    assert!(vertical_shown(&tab, cx));
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    render(cx);
    advance(cx, 1_900);
    assert!(vertical_shown(&tab, cx));
    advance(cx, 600);
    assert!(vertical_hidden(&tab, cx));
}

/// つまみが消えていても、溝を押せばつまみの真ん中をそこへ動かしてつかむ（縦の溝）
#[gpui_kit::test]
fn pressing_the_track_while_the_thumb_is_hidden_scrolls(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), true);
    let track = track(&tab, cx);
    assert!(vertical_hidden(&tab, cx));
    let at = point(track.center().x, track.bottom() - px(20.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    render(cx);
    assert!(top_line(&tab, cx) > 300, "{}", top_line(&tab, cx));
    assert!(vertical_shown(&tab, cx));
}

/// つまみが消えていても、横の溝を押せばつまみの真ん中をそこへ動かしてつかむ
#[gpui_kit::test]
fn pressing_the_sideways_track_while_the_thumb_is_hidden_scrolls(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), false);
    let track = sideways_track(&tab, cx).expect("a sideways bar");
    assert!(sideways_hidden(&tab, cx));
    let at = point(track.right() - px(20.), track.center().y);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    render(cx);
    assert!(left_edge(&tab, cx) > 0.0);
    assert!(sideways_shown(&tab, cx));
}

/// 折り返さないとき、つまみを右へ引くと横にスクロールし、横のつまみを描く
#[gpui_kit::test]
fn without_wrapping_the_sideways_thumb_drags_sideways(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), false);
    // 1 行目の終わりへ動いて横にスクロールし、行の頭へ戻す
    keys(cx, "$");
    render(cx);
    keys(cx, "0");
    render(cx);
    assert!(left_edge(&tab, cx).abs() < f64::EPSILON);
    let track = sideways_track(&tab, cx).expect("a sideways bar");
    let thumb = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).sideways_thumb())
        .expect("a sideways thumb");
    let y = track.center().y;
    let from = point(px(thumb.start + 20.), y);
    let to = point(px(thumb.start + 120.), y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    render(cx);
    assert!(left_edge(&tab, cx) > 0.0);
    let moved = cx
        .update(|_, cx| tab.read(cx).pane().read(cx).sideways_thumb())
        .expect("a sideways thumb");
    assert!((moved.start - thumb.start - 100.0).abs() < 1.0, "{moved:?}");
    assert!(sideways_shown(&tab, cx));
}

/// 折り返さず、見えている行が本文より広ければ、横のスクロールバーがある
#[gpui_kit::test]
fn a_wide_line_without_wrapping_has_a_sideways_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), false);
    assert!(sideways_track(&tab, cx).is_some());
}

/// 折り返すと、広い行があっても横のスクロールバーはない
#[gpui_kit::test]
fn wrapped_text_has_no_sideways_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &wide(), true);
    assert_eq!(sideways_track(&tab, cx), None);
}

/// 折り返さなくても、見えている行がどれも本文に収まれば、横のスクロールバーはない
#[gpui_kit::test]
fn narrow_lines_have_no_sideways_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, &tall(), false);
    assert_eq!(sideways_track(&tab, cx), None);
}

/// つまみが消えていても、溝の変更箇所のマーク（ルーラー）は描く
#[gpui_kit::test]
fn the_ruler_is_painted_while_the_thumb_is_hidden(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &tall()));
    let mut config = vim_config();
    config.cursor.blinking = CursorBlinking::Solid;
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    keys(cx, "x");
    cx.executor()
        .advance_clock(zz_core::app::change_marks::COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
    let ruler = cx.update(|_, cx| tab.read(cx).pane().read(cx).ruler_changes());
    assert_eq!(ruler, [ChangeKind::Modified]);
    assert!(vertical_hidden(&tab, cx));
    let track = track(&tab, cx);
    let marks = cx.update(|window, cx| {
        let modified = cx.theme().warning;
        let track = track.scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .filter(|quad| track.contains(&quad.bounds.center()))
            .filter(|quad| quad.background.as_solid() == Some(modified))
            .count()
    });
    assert_eq!(marks, 1, "溝の変更箇所のマーク");
}
