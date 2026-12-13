//! ルーラー（スクロールバーの溝）。zz はエディタコンポーネントに描く関数を渡し、上流のスクロールバーを自分の要素の
//! 中に置く。
//!
//! スクロールバーの見え方と動きは、描く関数を渡さないとき（上流の既定）と比べる。同じテキストを、zz の描く関数で
//! 描くタブと、上流の既定で描くタブの 2 つで開き、同じ操作をして、スクロールの位置と溝に描いた四角形を比べる:
//! - 隠れている・横のスクロールバー・つまみを端までドラッグしたときの位置は、上流の既定と同じ
//! - 縦のつまみの長さだけは、上流の既定より最大で上下の余白の分だけ長い（上流が、描く関数に渡す文脈の中身の高さに
//!   余白を含める決まりのため）。zz のつまみは、Core の `thumb_span` が求める範囲に描かれる
//!
//! スクロールバーの出入りの動きは減らす（`set_reduce_motion`。出入りの時間が本物の時計で進むので、減らさないと
//! 描いた濃さが比べられない）。薄れて消えるまでの時間も本物の時計で数えるので、ここでは確かめない。

use std::ops::Range;

use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, ScaledPixels, TestAppContext,
    VisualTestContext, point, px, size,
};
use zz_core::app::ruler::thumb_span;

use super::super::DocumentView;
use super::{keys, open};
use crate::test_support::render;

/// 上流のスクロールバーの溝の幅（テーマが決めていないときの既定）
const TRACK: Pixels = px(16.);

/// エディタコンポーネントの上下の余白（gpui-component の入力欄の既定の大きさのもの）
const PADDING: f64 = 8.0;

/// どちらの描き方で開くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Painter {
    /// zz の描く関数
    Zz,
    /// 上流の既定（描く関数を渡さない）
    Upstream,
}

/// どちらの溝を見るか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Track {
    /// 縦の溝（スクロールバーの置き場所の右の端）
    Vertical,
    /// 横の溝（下の端）
    Horizontal,
}

/// 200 行のテキスト。1 行目だけ長い（折り返しを切ったときに、横のスクロールバーが出る）
fn long_text() -> String {
    let wide = format!("{}\n", "wide ".repeat(80));
    let lines = (1..200).map(|line| format!("line {line}\n"));
    std::iter::once(wide).chain(lines).collect()
}

/// 操作のあとに見えたもの: スクロールの位置と、縦と横の溝に重なる四角形（[`Painted`]）
#[derive(Debug)]
struct Seen {
    scroll: Point<Pixels>,
    vertical: Vec<Painted>,
    horizontal: Vec<Painted>,
    /// zz の描く関数が描いたときの、Core の `thumb_span` が求めるつまみの範囲（上流の既定で描いたときは `None`）
    thumb: Option<Range<f64>>,
}

/// 描いた四角形 1 つ（描いた順は除く。比べるために文字にしておく）と、その場所
#[derive(Debug, Clone, PartialEq)]
struct Painted {
    bounds: Bounds<ScaledPixels>,
    text: String,
    /// 見える色か（地の色の濃さが 0 より大きい）
    visible: bool,
}

/// `long_text` を `painter` の描き方で開き、`act` で操作して、見えたものを返す。`act` には、溝を含むスクロールバーの
/// 置き場所（エディタの枠）を渡す
fn seen(
    cx: &mut TestAppContext,
    painter: Painter,
    wrap: bool,
    act: impl FnOnce(&mut VisualTestContext, Bounds<Pixels>),
) -> Seen {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (view, cx) = open(cx, "a.txt", &long_text(), |config| {
        config.editor.soft_wrap = wrap;
    });
    render(cx);
    // 置き場所は zz の描く関数が覚えたもの（上流の既定で描いても同じ所）
    let viewport = viewport(&view, cx);
    if painter == Painter::Upstream {
        view.update(cx, |view, cx| {
            view.editor
                .update(cx, |state, _| state.set_scrollbar_renderer(None));
        });
        render(cx);
    }
    act(cx, viewport);
    render(cx);
    let thumb = (painter == Painter::Zz).then(|| thumb(&view, cx)).flatten();
    Seen {
        scroll: view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset()),
        vertical: painted(cx, viewport, Track::Vertical),
        horizontal: painted(cx, viewport, Track::Horizontal),
        thumb,
    }
}

/// スクロールバーの置き場所（zz の描く関数が最後に受け取ったもの）
fn viewport(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    view.read_with(cx, |view, _| view.ruler.viewport())
        .expect("the editor is painted")
}

/// zz の描く関数が最後に描いたときの、Core の `thumb_span` が求めるつまみの範囲
fn thumb(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<Range<f64>> {
    view.read_with(cx, |view, _| {
        let geometry = view.ruler.geometry(1.0)?;
        thumb_span(&geometry, view.ruler.scroll_y()?)
    })
}

/// 溝に重なる四角形（並べ替えて返す）
fn painted(cx: &mut VisualTestContext, viewport: Bounds<Pixels>, track: Track) -> Vec<Painted> {
    cx.update(|window, _| {
        let area = match track {
            Track::Vertical => Bounds::new(
                point(viewport.right() - TRACK, viewport.top()),
                size(TRACK, viewport.size.height),
            ),
            Track::Horizontal => Bounds::new(
                point(viewport.left(), viewport.bottom() - TRACK),
                size(viewport.size.width, TRACK),
            ),
        }
        .scale(window.scale_factor());
        let mut quads: Vec<Painted> = window
            .painted_quads()
            .iter()
            .filter(|quad| quad.bounds.intersects(&area))
            .map(|quad| Painted {
                bounds: quad.bounds,
                text: format!(
                    "{:?} {:?} {:?} {:?} {:?}",
                    quad.bounds,
                    quad.content_mask,
                    quad.background,
                    quad.border_color,
                    quad.corner_radii
                ),
                visible: !quad.background.is_transparent(),
            })
            .collect();
        quads.sort_by(|a, b| a.text.cmp(&b.text));
        quads
    })
}

/// 縦の溝に見える色で描いたつまみ（溝より細い、見える四角形のうち、いちばん縦に長いもの）の上端と下端
/// （論理ピクセル）
fn painted_thumb(quads: &[Painted], scale: f32) -> Option<Range<f64>> {
    quads
        .iter()
        .filter(|quad| quad.visible && quad.bounds.size.width.0 <= f32::from(TRACK) * scale)
        .max_by(|a, b| a.bounds.size.height.0.total_cmp(&b.bounds.size.height.0))
        .map(|quad| {
            f64::from(quad.bounds.top().0 / scale)..f64::from(quad.bounds.bottom().0 / scale)
        })
}

/// 左ボタンで `from` を押し、`to` まで動かして離す
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    render(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    render(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
}

/// 左ボタンで `at` を押して離す
fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    render(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

/// 縦の溝の、上から `y` の所（溝の幅の真ん中）
fn on_track(viewport: Bounds<Pixels>, y: Pixels) -> Point<Pixels> {
    point(viewport.right() - TRACK / 2., viewport.top() + y)
}

/// 少しスクロールして、つまみを出す
fn reveal_thumb(cx: &mut VisualTestContext) {
    keys(cx, "<c-e>");
    render(cx);
}

fn scale(cx: &mut TestAppContext) -> f32 {
    let (_, cx) = open(cx, "a.txt", "", |_| {});
    cx.update(|window, _| window.scale_factor())
}

// MARK: 上流のスクロールバーと同じ見え方と動き

/// スクロールするまでは、スクロールバーは隠れている（上流の既定と同じ四角形）
#[gpui_kit::test]
fn the_scrollbar_stays_hidden_until_the_text_scrolls_as_before(cx: &mut TestAppContext) {
    let scale = scale(cx);
    let zz = seen(cx, Painter::Zz, true, |_, _| {});
    let upstream = seen(cx, Painter::Upstream, true, |_, _| {});
    assert_eq!(painted_thumb(&zz.vertical, scale), None, "{zz:?}");
    assert_eq!(zz.vertical, upstream.vertical);
    assert_eq!(zz.horizontal, upstream.horizontal);
}

/// スクロールすると、つまみが出る。zz のつまみは Core の `thumb_span` の範囲に描かれ、上流の既定のつまみより、
/// 長くても上下の余白の分まで
#[gpui_kit::test]
fn scrolling_shows_the_thumb_where_the_core_expects_it(cx: &mut TestAppContext) {
    let scale = scale(cx);
    let scroll_down = |cx: &mut VisualTestContext, _| keys(cx, "5<c-e>");
    let zz = seen(cx, Painter::Zz, true, scroll_down);
    let upstream = seen(cx, Painter::Upstream, true, scroll_down);
    assert!(zz.scroll.y < px(0.), "{zz:?}");
    assert_eq!(zz.scroll, upstream.scroll);
    let painted = painted_thumb(&zz.vertical, scale).expect("the thumb is painted");
    let expected = zz.thumb.clone().expect("the text scrolls");
    assert!(
        (painted.start - expected.start).abs() <= 1.0 && (painted.end - expected.end).abs() <= 1.0,
        "painted {painted:?}, core {expected:?}"
    );
    let before = painted_thumb(&upstream.vertical, scale).expect("the thumb is painted");
    let longer = (painted.end - painted.start) - (before.end - before.start);
    assert!((0.0..=PADDING * 2.0).contains(&longer), "{longer}");
}

/// つまみを下の端までドラッグすると、テキストの終わりまでスクロールする（上流の既定と同じ所）
#[gpui_kit::test]
fn dragging_the_thumb_to_the_end_scrolls_as_before(cx: &mut TestAppContext) {
    let drag_to_the_end = |cx: &mut VisualTestContext, viewport: Bounds<Pixels>| {
        reveal_thumb(cx);
        drag(
            cx,
            on_track(viewport, px(10.)),
            on_track(viewport, viewport.size.height - px(1.)),
        );
    };
    let zz = seen(cx, Painter::Zz, true, drag_to_the_end);
    let upstream = seen(cx, Painter::Upstream, true, drag_to_the_end);
    assert!(zz.scroll.y < px(-1000.), "{zz:?}");
    assert_eq!(zz.scroll, upstream.scroll);
}

/// つまみのない溝を押すと、つまみの真ん中が押した所に来るまでスクロールする（上流のスクロールバーの動き）
#[gpui_kit::test]
fn pressing_the_empty_track_brings_the_thumb_there(cx: &mut TestAppContext) {
    let mut pressed = None;
    let zz = seen(cx, Painter::Zz, true, |cx, viewport| {
        reveal_thumb(cx);
        let at = on_track(viewport, viewport.size.height * 0.6);
        pressed = Some(f64::from(f32::from(at.y)));
        press(cx, at);
    });
    let pressed = pressed.expect("pressed");
    let thumb = zz.thumb.expect("the text scrolls");
    let middle = f64::midpoint(thumb.start, thumb.end);
    assert!((middle - pressed).abs() <= 1.0, "{thumb:?} {pressed}");
}

/// 折り返しを切ると、横のスクロールバーも出て、つまみを右へドラッグすると横にスクロールする（上流の既定と同じ所と
/// 四角形）
#[gpui_kit::test]
fn without_wrapping_the_horizontal_thumb_drags_as_before(cx: &mut TestAppContext) {
    let drag_right = |cx: &mut VisualTestContext, viewport: Bounds<Pixels>| {
        // 1 行目の終わりへ動いて横にスクロールし、横のつまみを出してから、行の頭へ戻す
        keys(cx, "$");
        render(cx);
        keys(cx, "0");
        render(cx);
        let y = viewport.bottom() - TRACK / 2.;
        drag(
            cx,
            point(viewport.left() + px(20.), y),
            point(viewport.left() + px(120.), y),
        );
    };
    let zz = seen(cx, Painter::Zz, false, drag_right);
    let upstream = seen(cx, Painter::Upstream, false, drag_right);
    assert!(zz.scroll.x < px(0.), "{zz:?}");
    assert_eq!(zz.scroll, upstream.scroll);
    assert!(zz.horizontal.iter().any(|quad| quad.visible), "{zz:?}");
    assert_eq!(zz.horizontal, upstream.horizontal);
}
