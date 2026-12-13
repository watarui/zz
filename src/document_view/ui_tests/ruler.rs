//! ルーラー（スクロールバーの溝）。zz はエディタコンポーネントに描く関数を渡し、上流のスクロールバーを自分の要素の
//! 中に置く。
//!
//! スクロールバーの見え方と動きは、描く関数を渡さないとき（上流の既定）と比べる。同じテキストを、zz の描く関数で
//! 描くタブと、上流の既定で描くタブの 2 つで開き、同じ操作をして、スクロールの位置と溝に描いた四角形を比べる:
//! - 隠れている・横のスクロールバー・つまみを端までドラッグしたときの位置は、上流の既定と同じ
//! - 縦のつまみの長さだけは、上流の既定より最大で上下の余白の分だけ長い（上流が、描く関数に渡す文脈の中身の高さに
//!   余白を含める決まりのため）。zz のつまみは、Core の `thumb_span` が求める範囲に描かれる
//!
//! スクロールバーの出入りの動きは減らす（`set_reduce_motion`。出入りは実際の経過時間で進むので、減らさないと
//! 描いた濃さが比べられない）。薄れて消えるまでの時間も実際の経過時間で数えるので、ここでは確かめない。
//!
//! 溝のマーク（変更箇所と検索バーの一致）は、ID を付けた要素の場所で確かめる。位置は、同じ範囲を上流の overview
//! ruler にも渡して、上流が描いた四角形と比べる。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::input::{OverviewRulerDecoration, OverviewRulerLane};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, ElementId, Entity, Hsla, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, ScaledPixels, TestAppContext, VisualTestContext, hsla, point, px,
    size,
};
use zz_core::app::diff::DiffInput;
use zz_core::app::document::LARGE_TEXT_BYTES;
use zz_core::app::find::FindEvent;
use zz_core::app::ruler::{RulerKind, thumb_span};
use zz_core::config::AppConfig;
use zz_core::user_text::UserText;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::super::find_bar::COUNT_DELAY;
use super::super::match_marks::FOUND_ALPHA;
use super::change_marks::host_with;
use super::{TABLE, act, keys, mode, open, open_in, selected, table, text, without_vim};
use crate::actions::{NextDiffChange, OpenFind, TogglePreview, ToggleReadOnly};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::test_support::{capture_log, click, render};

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
        let geometry = view.ruler.geometry()?;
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

// MARK: 溝のマーク

/// HEAD の中身（400 行。つまみが溝の上のほうだけを覆う長さ）
fn head_text() -> String {
    (0..400)
        .flat_map(|line| ["line ".to_string(), format!("{line}\n")])
        .collect()
}

/// 今の中身: HEAD の 10 行目を変え、200 行目のあとに 2 行足し、330 行目と 331 行目を消したもの。マークの行き先は
/// 今の中身の 10・201・332 行目（0 から。消した所は、境目のすぐ下の行）
fn changed_text() -> String {
    (0..400)
        .filter(|line| !(330..332).contains(line))
        .flat_map(|line| {
            let text = if line == 10 {
                "changed 10\n".to_string()
            } else {
                format!("line {line}\n")
            };
            let added = (line == 200).then(|| ["new a\n".to_string(), "new b\n".to_string()]);
            std::iter::once(text).chain(added.into_iter().flatten())
        })
        .collect()
}

/// HEAD から変えたファイルを開く（変更箇所のマークが 3 つ出る: 変えた・足した・消した）
fn open_changed(cx: &mut TestAppContext) -> (Entity<DocumentView>, &mut VisualTestContext) {
    open_changed_with(cx, without_vim)
}

/// [`open_changed`] の、設定を変えられるもの
fn open_changed_with(
    cx: &mut TestAppContext,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let host = host_with("/w/a.txt", &changed_text(), Some(&head_text()));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", configure);
    cx.run_until_parked();
    (view, cx)
}

/// 検索バーを開いて、検索語を打つ
fn find(cx: &mut VisualTestContext, pattern: &str) {
    act(cx, OpenFind);
    keys(cx, pattern);
    cx.run_until_parked();
}

/// 描いたマークの要素（`ruler-<kind>-<番号>`）の場所（論理ピクセル。番号の順）
fn marks(cx: &mut VisualTestContext, kind: &str) -> Vec<Bounds<Pixels>> {
    render(cx);
    cx.update(|window, _| {
        (0..)
            .map_while(|number| {
                let id = ElementId::Name(format!("ruler-{kind}-{number}").into());
                window.try_find(id).map(|mark| mark.bounds())
            })
            .collect()
    })
}

/// マークの層の要素の場所（なければ `None`）
fn layer(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    render(cx);
    cx.update(|window, _| window.try_find("ruler").map(|layer| layer.bounds()))
}

/// 2 つの長さがほぼ同じか（要素の配置は、画面のピクセル（論理ピクセルの半分）に丸まる）
fn close(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() <= 0.5
}

/// 変更箇所のマークは溝の左の 3 分の 1、検索バーの一致は真ん中の 3 分の 1 に描く。マークの層は溝そのもの
/// （エディタの枠の右端の幅 16 px）
#[gpui_kit::test]
fn changes_and_matches_are_drawn_in_their_thirds(cx: &mut TestAppContext) {
    let (view, cx) = open_changed(cx);
    find(cx, "line 3");
    let viewport = viewport(&view, cx);
    let track = layer(cx).expect("the ruler has marks");
    assert!(close(track.left(), viewport.right() - TRACK), "{track:?}");
    assert!(close(track.size.width, TRACK));
    assert!(close(track.top(), viewport.top()));
    assert!(close(track.size.height, viewport.size.height));
    let (changes, matches) = (marks(cx, "change"), marks(cx, "match"));
    assert_eq!(changes.len(), 3, "{changes:?}");
    assert_ne!(matches.len(), 0);
    let third = TRACK / 3.;
    for change in &changes {
        assert!(close(change.left(), track.left()), "{change:?}");
        assert!(close(change.size.width, third), "{change:?}");
    }
    for found in &matches {
        assert!(close(found.left(), track.left() + third), "{found:?}");
        assert!(close(found.size.width, third), "{found:?}");
    }
}

/// 上流の overview ruler に同じ範囲を渡したときと同じ高さに描く（行から高さへの式と、上の余白の求め方が同じ）
#[gpui_kit::test]
fn marks_are_drawn_where_the_editor_component_drew_them(cx: &mut TestAppContext) {
    let (view, cx) = open_changed(cx);
    find(cx, "line 3");
    // 上流に描かせる色（種類ごとに別の色にして、上流が種類をまたいでまとめないようにする）
    let upstream = |kind: RulerKind| match kind {
        RulerKind::Added => hsla(0.1, 1., 0.5, 1.),
        RulerKind::Modified => hsla(0.3, 1., 0.5, 1.),
        RulerKind::Removed => hsla(0.5, 1., 0.5, 1.),
        RulerKind::Match => hsla(0.7, 1., 0.5, 1.),
    };
    view.update(cx, |view, cx| {
        let changes = view.ruler.change_ranges(cx);
        let kinds = view.ruler.change_kinds();
        let groups = view.ruler.match_groups().unwrap_or_default();
        let decorations: Vec<OverviewRulerDecoration> = changes
            .into_iter()
            .zip(kinds)
            .map(|(range, kind)| {
                OverviewRulerDecoration::new(range)
                    .with_lane(OverviewRulerLane::Left)
                    .with_color(upstream(kind))
            })
            .chain(groups.into_iter().map(|range| {
                OverviewRulerDecoration::new(range)
                    .with_lane(OverviewRulerLane::Center)
                    .with_color(upstream(RulerKind::Match))
            }))
            .collect();
        view.editor.update(cx, |state, cx| {
            state.create_overview_ruler_decorations_collection(decorations, cx);
        });
    });
    render(cx);
    let colors = [
        RulerKind::Added,
        RulerKind::Modified,
        RulerKind::Removed,
        RulerKind::Match,
    ]
    .map(upstream);
    let scale = cx.update(|window, _| window.scale_factor());
    let mut drawn_by_upstream: Vec<(f32, f32, f32)> = cx.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .filter(|quad| {
                quad.background
                    .as_solid()
                    .is_some_and(|color| colors.contains(&color))
            })
            .map(|quad| {
                (
                    quad.bounds.left().0 / scale,
                    quad.bounds.top().0 / scale,
                    quad.bounds.bottom().0 / scale,
                )
            })
            .collect()
    });
    let mut drawn_by_zz: Vec<(f32, f32, f32)> = marks(cx, "change")
        .into_iter()
        .chain(marks(cx, "match"))
        .map(|mark| {
            (
                f32::from(mark.left()),
                f32::from(mark.top()),
                f32::from(mark.bottom()),
            )
        })
        .collect();
    let order =
        |a: &(f32, f32, f32), b: &(f32, f32, f32)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1));
    drawn_by_upstream.sort_by(order);
    drawn_by_zz.sort_by(order);
    assert_eq!(
        drawn_by_zz.len(),
        drawn_by_upstream.len(),
        "{drawn_by_zz:?}\n{drawn_by_upstream:?}"
    );
    for (zz, upstream) in drawn_by_zz.iter().zip(&drawn_by_upstream) {
        let apart = [zz.0 - upstream.0, zz.1 - upstream.1, zz.2 - upstream.2];
        assert!(
            apart.iter().all(|apart| apart.abs() <= 1.0 / scale),
            "{drawn_by_zz:?}\n{drawn_by_upstream:?}"
        );
    }
}

/// エディタコンポーネントには overview ruler のマークを渡さない（溝に描くのは zz のマークだけ。同じ色の四角形の
/// 数が、zz のマークの要素の数と同じ）
#[gpui_kit::test]
fn the_editor_component_draws_no_marks_of_its_own(cx: &mut TestAppContext) {
    let (view, cx) = open_changed(cx);
    find(cx, "line 3");
    let found = marks(cx, "match").len();
    let removed = view.read_with(cx, |view, _| {
        let (laid_out, _) = view.ruler.marks();
        laid_out
            .iter()
            .filter(|mark| mark.kind == RulerKind::Removed)
            .count()
    });
    let (match_color, removed_color) =
        cx.update(|_, cx| (cx.theme().warning.opacity(FOUND_ALPHA), cx.theme().danger));
    let painted = |color: Hsla, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .iter()
                .filter(|quad| quad.background.as_solid() == Some(color))
                .count()
        })
    };
    assert_ne!(found, 0);
    assert_eq!(painted(match_color, cx), found);
    assert_eq!(removed, 1);
    assert_eq!(painted(removed_color, cx), removed);
}

/// 2 万個の一致でも、描く要素はまとめたあとのマークの数だけ（Core がまとめた範囲は 2,000 個）
#[gpui_kit::test]
fn twenty_thousand_matches_draw_as_few_elements(cx: &mut TestAppContext) {
    // 10 行続けて一致があるまとまりを、20 行ずつ空けて 2,000 個並べる
    let cluster = format!("{}{}", "a\n".repeat(10), "x\n".repeat(20));
    let (view, cx) = open(cx, "a.txt", &cluster.repeat(2_000), without_vim);
    find(cx, "a");
    let (matches, groups) = view.read_with(cx, |view, _| {
        (
            view.find.machine().matches().len(),
            view.ruler.match_groups().unwrap_or_default().len(),
        )
    });
    assert_eq!((matches, groups), (20_000, 2_000));
    let drawn = marks(cx, "match");
    let laid_out = view.read_with(cx, |view, _| view.ruler.marks().0.len());
    assert_eq!(drawn.len(), laid_out);
    assert!(drawn.len() <= 10, "{}", drawn.len());
}

/// 本文が大きいテキストの上限（1 MiB）を超えると、変更箇所のマークは出ないが、検索バーの一致は出る
#[gpui_kit::test]
fn over_the_large_text_limit_only_matches_are_drawn(cx: &mut TestAppContext) {
    let now = format!("{}needle\n", "x\n".repeat(LARGE_TEXT_BYTES / 2 + 1));
    let host = host_with("/w/a.txt", &now, Some("needle\n"));
    let (_view, cx) = open_in(cx, &host, "/w/a.txt", without_vim);
    cx.run_until_parked();
    find(cx, "needle");
    // 大きいテキストは、打ち終えて少し待ってから数える
    cx.executor().advance_clock(COUNT_DELAY);
    cx.run_until_parked();
    assert_eq!(marks(cx, "change"), Vec::<Bounds<Pixels>>::new());
    assert_eq!(marks(cx, "match").len(), 1);
}

/// 表表示では、溝のマークの層を描かない（エディタは表の下に隠れている）
#[gpui_kit::test]
fn the_table_has_no_ruler(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    find(cx, "a");
    assert!(view.read_with(cx, |view, _| view.ruler.match_groups().is_some()));
    assert_eq!(layer(cx), None);
}

/// プレビューでは、溝のマークの層を描かない（エディタはプレビューの下に隠れている）
#[gpui_kit::test]
fn the_preview_has_no_ruler(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "# Title\n\nSome text.\n", without_vim);
    find(cx, "text");
    assert!(layer(cx).is_some());
    act(cx, TogglePreview);
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.ruler.match_groups().is_some()));
    assert_eq!(layer(cx), None);
}

/// 差分の一覧でも、検索バーの一致を溝に描く（変更箇所のマークはない）
#[gpui_kit::test]
fn the_diff_listing_draws_the_matches(cx: &mut TestAppContext) {
    let side = |title: &str, text: &str| DiffInput {
        title: title.into(),
        text: text.into(),
    };
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    let diff = cx.update(|window, cx| {
        let (old, new) = (side("old.txt", "a\nb\n"), side("new.txt", "a\nc\n"));
        let config = AppConfig::default();
        let view = cx.new(|cx| DiffView::new(old, new, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    let listing = diff
        .read_with(cx, |diff, _| diff.listing_views())
        .into_iter()
        .next()
        .expect("the diff has a listing");
    listing.update_in(cx, |listing, window, cx| {
        listing.send_find(FindEvent::Show, window, cx);
        listing.send_find(FindEvent::PatternChanged(UserText::new("a")), window, cx);
    });
    cx.run_until_parked();
    render(cx);
    let (groups, laid_out) = listing.read_with(cx, |listing, _| {
        (listing.ruler.match_groups(), listing.ruler.marks().0)
    });
    assert_ne!(groups.unwrap_or_default().len(), 0);
    assert_ne!(laid_out.len(), 0);
    assert!(laid_out.iter().all(|mark| mark.kind == RulerKind::Match));
    let changes = listing.read_with(cx, |listing, cx| listing.ruler.change_ranges(cx));
    assert_eq!(changes, Vec::<Range<usize>>::new());
}

// MARK: マークを押す

/// カーソルの行（0 から）
fn cursor_row(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, DocumentView::cursor_row)
}

/// 検索バーの今いる一致の番号
fn current_match(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, |view, _| view.find.machine().current())
}

/// 本文の 1 文字目の真ん中
fn text_start(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Point<Pixels> {
    render(cx);
    cx.update(|_, cx| {
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(0..1))
            .expect("the line is laid out")
            .center()
    })
}

/// 要素の真ん中
fn middle(bounds: Bounds<Pixels>) -> Point<Pixels> {
    bounds.center()
}

/// 溝の中の、表示上の行 `row` の真ん中の高さ（行から高さへの式。Core の `layout` と同じ）
fn row_middle(view: &Entity<DocumentView>, row: usize, cx: &mut VisualTestContext) -> Pixels {
    let geometry = view
        .read_with(cx, |view, _| view.ruler.geometry())
        .expect("the ruler is painted");
    #[expect(clippy::cast_precision_loss, reason = "テストの行の数は小さい")]
    let row = row as f64 + 0.5;
    let ratio = (geometry.padding_top + geometry.line_height * row) / geometry.content_height;
    #[expect(clippy::cast_possible_truncation, reason = "ウインドウの中の高さ")]
    px((geometry.top + geometry.height * ratio) as f32)
}

/// 足した行のマークを押すと、`]c`・パレットの Next Change と同じ行（足した最初の行）へカーソルが移る。離したときの
/// 後始末（選択を Vim に伝え、フォーカスを置き直す）はしない
#[gpui_kit::test]
fn pressing_a_change_mark_moves_to_its_first_row(cx: &mut TestAppContext) {
    let (view, cx) = open_changed(cx);
    let added = marks(cx, "change")[1];
    let lines = capture_log(|| press(cx, middle(added)));
    assert_eq!(cursor_row(&view, cx), 201);
    assert!(
        lines
            .iter()
            .any(|line| line.text == "ruler.pressed kind=change row=201"),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.text == "focus.mouse_released"),
        "{lines:?}"
    );
}

/// マークを押したのは、上流のスクロールバーに届かない（押した所へつまみが飛ばず、押したまま動かしてもドラッグに
/// ならない。押したのはマークが受けて止める）。スクロールの位置は、パレットの Next Change で移ったときと同じ
#[gpui_kit::test]
fn a_press_on_a_mark_does_not_reach_the_scrollbar(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let raw_scroll = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset().y)
    };
    let (by_palette, cx) = open_changed_with(cx, |_| {});
    reveal_thumb(cx);
    act(cx, NextDiffChange);
    act(cx, NextDiffChange);
    let expected = raw_scroll(&by_palette, cx);
    let (view, cx) = open_changed_with(cx, |_| {});
    reveal_thumb(cx);
    let added = middle(marks(cx, "change")[1]);
    cx.simulate_mouse_move(added, None, Modifiers::none());
    cx.simulate_mouse_down(added, MouseButton::Left, Modifiers::none());
    assert_eq!(raw_scroll(&view, cx), expected);
    let pressed = scroll_y(&view, cx);
    cx.simulate_mouse_move(
        added + point(px(0.), px(100.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        added + point(px(0.), px(100.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(scroll_y(&view, cx), pressed);
    assert_eq!(cursor_row(&view, cx), 201);
}

/// マークの上の 2 回目のクリック（ダブルクリックの 2 回目）も、1 回目と同じく受ける（上流のスクロールバーへ渡ると、
/// 押した所へつまみが飛び、移った行が見えなくなる）
#[gpui_kit::test]
fn a_second_click_on_a_mark_moves_like_the_first(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (view, cx) = open_changed_with(cx, |_| {});
    reveal_thumb(cx);
    let added = middle(marks(cx, "change")[1]);
    press(cx, added);
    let (row, scroll) = (cursor_row(&view, cx), scroll_y(&view, cx));
    assert_eq!(row, 201);
    // 移ったあとはつまみがマークの上に来るので、もう一度見せるため先頭へ戻ってから押す
    keys(cx, "gg");
    reveal_thumb(cx);
    cx.simulate_mouse_move(added, None, Modifiers::none());
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: added,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: added,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    assert_eq!((cursor_row(&view, cx), scroll_y(&view, cx)), (row, scroll));
}

/// 名前でマークを押しても（シナリオの `click` と同じ）、同じ行へ移る。消した所のマークは、境目のすぐ下の行
#[gpui_kit::test]
fn clicking_a_mark_by_name_moves_there(cx: &mut TestAppContext) {
    let (view, cx) = open_changed(cx);
    marks(cx, "change");
    click(cx, "ruler-change-2");
    assert_eq!(cursor_row(&view, cx), 332);
}

/// スクロールの位置
fn scroll_y(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Pixels {
    render(cx);
    view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset().y)
}

/// 変更箇所のマークを押すのは、パレットの Next Change と同じ扱い（Vim の Visual モードでも、同じモードと選択になる。
/// スクロールの位置も同じで、上流のスクロールバーは押したのを受けない）
#[gpui_kit::test]
fn pressing_a_change_mark_in_visual_mode_acts_like_next_change(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (by_palette, cx) = open_changed_with(cx, |_| {});
    keys(cx, "150Gvj");
    act(cx, NextDiffChange);
    let expected = (
        mode(&by_palette, cx),
        selected(&by_palette, cx),
        cursor_row(&by_palette, cx),
        scroll_y(&by_palette, cx),
    );
    assert_eq!(expected.2, 201);
    let (by_press, cx) = open_changed_with(cx, |_| {});
    keys(cx, "150Gvj");
    let added = marks(cx, "change")[1];
    press(cx, middle(added));
    let pressed = (
        mode(&by_press, cx),
        selected(&by_press, cx),
        cursor_row(&by_press, cx),
        scroll_y(&by_press, cx),
    );
    assert_eq!(pressed, expected);
}

/// 読み取り専用のタブでも、マークを押して移れる（テキストを変えない）
#[gpui_kit::test]
fn pressing_a_change_mark_works_in_a_read_only_tab(cx: &mut TestAppContext) {
    let (view, cx) = open_changed(cx);
    act(cx, ToggleReadOnly);
    let before = text(&view, cx);
    let added = marks(cx, "change")[1];
    press(cx, middle(added));
    assert_eq!(cursor_row(&view, cx), 201);
    assert_eq!(text(&view, cx), before);
}

/// 1 つにまとめて描いた一致のマークを押すと、押した高さの行にいちばん近い一致を選び、今いる一致になる。フォーカスは
/// 検索欄のまま
#[gpui_kit::test]
fn pressing_a_merged_match_mark_picks_the_nearest_match(cx: &mut TestAppContext) {
    // 400 行のうち、5 行目と 300〜304 行目に一致がある（300〜304 行目は、溝の上では 1 つのマークにまとまる。
    // 今いる一致は 5 行目なので、つまみは溝の上にある）
    let text: String = (0..400)
        .map(|line| {
            if line == 5 || (300..305).contains(&line) {
                "a\n"
            } else {
                "x\n"
            }
        })
        .collect();
    let (view, cx) = open(cx, "a.txt", &text, without_vim);
    find(cx, "a");
    let found = marks(cx, "match");
    assert_eq!(found.len(), 2, "{found:?}");
    let x = middle(found[1]).x;
    let y = row_middle(&view, 303, cx);
    let lines = capture_log(|| press(cx, point(x, y)));
    assert_eq!(current_match(&view, cx), Some(4));
    assert_eq!(cursor_row(&view, cx), 303);
    assert!(
        lines
            .iter()
            .any(|line| line.text == "ruler.pressed kind=match row=303"),
        "{lines:?}"
    );
    let focused = cx.update(|window, cx| view.read(cx).find.fields(window, cx).0);
    assert_eq!(focused, Some("pattern"));
    // 一致へ移ってスクロールし、つまみがマークの上に来たので、5 行目の一致へ戻ってから上のほうを押す（前の一致）
    let first = marks(cx, "match")[0];
    press(cx, middle(first));
    assert_eq!(current_match(&view, cx), Some(0));
    let y = row_middle(&view, 300, cx);
    press(cx, point(x, y));
    assert_eq!(current_match(&view, cx), Some(1));
}

/// Core が 1 つの範囲にまとめた多くの一致（続く 1 万行の一致）でも、押した高さの行の一致を選ぶ
#[gpui_kit::test]
fn pressing_inside_one_long_match_mark_picks_the_match_on_that_row(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &"a\n".repeat(10_000), without_vim);
    find(cx, "a");
    let groups = view.read_with(cx, |view, _| view.ruler.match_groups().unwrap_or_default());
    assert_eq!(groups.len(), 1, "{groups:?}");
    let found = marks(cx, "match");
    let x = middle(found[0]).x;
    let y = row_middle(&view, 7_500, cx);
    press(cx, point(x, y));
    let picked = current_match(&view, cx).expect("a match is picked");
    assert!(picked.abs_diff(7_500) <= 1, "{picked}");
    assert_eq!(cursor_row(&view, cx), picked);
}

/// Vim の Visual モードで一致のマークを押すと、検索バーで一致を選んだのと同じく、選択を捨てて Normal モードに戻る
#[gpui_kit::test]
fn pressing_a_match_mark_leaves_visual_mode(cx: &mut TestAppContext) {
    let text: String = (0..400)
        .map(|line| {
            if line == 5 || line == 300 {
                "a\n"
            } else {
                "x\n"
            }
        })
        .collect();
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    find(cx, "a");
    // バーを開いたまま本文を押して本文に戻り、Visual モードにする
    let line_start = text_start(&view, cx);
    cx.simulate_click(line_start, Modifiers::none());
    cx.run_until_parked();
    keys(cx, "vj");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    let found = marks(cx, "match");
    press(cx, middle(found[1]));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor_row(&view, cx), 300);
}

/// つまみの上を押したときは、マークがあってもつまみのドラッグになる（カーソルは動かず、スクロールする）
#[gpui_kit::test]
fn pressing_the_thumb_over_a_mark_drags_the_thumb(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (view, cx) = open_changed_with(cx, |_| {});
    reveal_thumb(cx);
    let (row, scroll) = (
        cursor_row(&view, cx),
        view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset().y),
    );
    // 10 行目の変えた行のマークは、つまみの下にある
    let modified = marks(cx, "change")[0];
    let thumb = thumb(&view, cx).expect("the thumb is shown");
    let at = middle(modified);
    assert!(
        thumb.contains(&f64::from(f32::from(at.y))),
        "{thumb:?} {at:?}"
    );
    drag(cx, at, at + point(px(0.), px(100.)));
    render(cx);
    assert_eq!(cursor_row(&view, cx), row);
    let scrolled = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset().y);
    assert!(scrolled < scroll, "{scrolled:?} {scroll:?}");
}

/// マークのない溝を押したときは、上流のスクロールバーのまま（スクロールするだけで、カーソルは動かない）
#[gpui_kit::test]
fn pressing_the_track_without_a_mark_only_scrolls(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (view, cx) = open_changed_with(cx, |_| {});
    reveal_thumb(cx);
    let row = cursor_row(&view, cx);
    let viewport = viewport(&view, cx);
    let changes = marks(cx, "change");
    // 足した行と消した所のマークの間
    let y = (changes[1].bottom() + changes[2].top()) / 2.;
    press(cx, on_track(viewport, y - viewport.top()));
    render(cx);
    assert_eq!(cursor_row(&view, cx), row);
    let scrolled = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset().y);
    assert!(scrolled < px(-100.), "{scrolled:?}");
}
