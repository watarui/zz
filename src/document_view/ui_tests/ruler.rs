//! ルーラー（スクロールバーの溝）。zz はエディタコンポーネントに描く関数を渡し、上流のスクロールバーを自分の要素の
//! 中に置く。
//!
//! 残す理由: テキストのタブには、折り返さないときの横のスクロールバーがまだない（縦のつまみ・溝を押す・マークは
//! テキストのタブと Core のテストに移した）。
//!
//! 横のスクロールバーの見え方と動きは、描く関数を渡さないとき（上流の既定）と比べる。同じテキストを、zz の描く関数で
//! 描くタブと、上流の既定で描くタブの 2 つで開き、同じ操作をして、スクロールの位置と溝に描いた四角形を比べる。
//! スクロールバーの出入りの動きは減らす（`set_reduce_motion`。出入りは実際の経過時間で進むので、減らさないと
//! 描いた濃さが比べられない）。

use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, ScaledPixels, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::super::DocumentView;
use super::{keys, open};
use crate::test_support::render;

/// 上流のスクロールバーの溝の幅（テーマが決めていないときの既定）
const TRACK: Pixels = px(16.);

/// どちらの描き方で開くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Painter {
    /// zz の描く関数
    Zz,
    /// 上流の既定（描く関数を渡さない）
    Upstream,
}

/// 200 行のテキスト。1 行目だけ長い（折り返しを切ったときに、横のスクロールバーが出る）
fn long_text() -> String {
    let wide = format!("{}\n", "wide ".repeat(80));
    let lines = (1..200).map(|line| format!("line {line}\n"));
    std::iter::once(wide).chain(lines).collect()
}

/// 操作のあとに見えたもの: スクロールの位置と、横の溝に重なる四角形（[`Painted`]）
#[derive(Debug)]
struct Seen {
    scroll: Point<Pixels>,
    horizontal: Vec<Painted>,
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
    Seen {
        scroll: view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset()),
        horizontal: painted(cx, viewport),
    }
}

/// スクロールバーの置き場所（zz の描く関数が最後に受け取ったもの）
fn viewport(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    view.read_with(cx, |view, _| view.ruler.viewport())
        .expect("the editor is painted")
}

/// 横の溝に重なる四角形（並べ替えて返す）
fn painted(cx: &mut VisualTestContext, viewport: Bounds<Pixels>) -> Vec<Painted> {
    cx.update(|window, _| {
        let area = Bounds::new(
            point(viewport.left(), viewport.bottom() - TRACK),
            size(viewport.size.width, TRACK),
        )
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

/// 左ボタンで `from` を押し、`to` まで動かして離す
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    render(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    render(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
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
