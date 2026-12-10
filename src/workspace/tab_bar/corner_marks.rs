//! タブの 4 隅の印。タブの様子を、隅に描く小さな直角三角形で示す（右上 = 保存していない変更、
//! 左上 = ピン留め（押すとピンを外す）、左下 = 読み取り専用、右下 = 機微なタブ（言語の定義に `sensitive = true`。
//! セッション・最近開いたファイル・ログに残さない））。名前の横に印を置かないので、タブの幅は変わらない。
//! 色が見分けにくくても、どの隅にあるかで区別できる（右の縁の 2 つは、色も warning と danger で違う）。
//!
//! gpui-component のタブは、渡した子を内側の箱（余白があり、はみ出しを切る箱）に入れるので、そこからは
//! タブの隅に届かない。そこで、タブの左右の端に置く要素（`Tab::prefix` / `Tab::suffix`）に、タブの高さ
//! いっぱいで幅 0 の箱を入れ、その箱の隅に描く。

use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Bounds, Div, Hsla, IntoElement, ParentElement as _, PathBuilder, Pixels, Point, Styled as _,
    canvas, div, point, px,
};
use zz_core::app::tabs::Pin;

/// 隅の三角の、直角をはさむ辺の長さ
const SIZE: Pixels = px(9.);

/// 押せる隅の印（ピン留め）の、押せる所の大きさ（隅から。三角より少し大きくして押しやすく）
pub(super) const HIT_SIZE: Pixels = px(12.);

/// タブの高さ（gpui-component の中くらいのタブ。上下の枠線はない）
const TAB_HEIGHT: Pixels = px(32.);

/// タブの 4 隅の印の色（印を出さない隅は `None`）
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct CornerMarks {
    pub(super) top_left: Option<Hsla>,
    pub(super) top_right: Option<Hsla>,
    pub(super) bottom_left: Option<Hsla>,
    pub(super) bottom_right: Option<Hsla>,
}

/// 印の色
#[derive(Debug, Clone, Copy)]
pub(super) struct MarkColors {
    /// 保存していない変更（目に入るように、テーマの warning）
    pub(super) unsaved: Hsla,
    /// ピン留め（テーマの赤）
    pub(super) pinned: Hsla,
    /// 読み取り専用（自分で選んだ状態なので控えめに）
    pub(super) read_only: Hsla,
    /// 機微なタブ（守りが効いていることを目で確かめられるように、テーマの danger。同じ右の縁にある右上の
    /// 「保存していない変更」の warning と、色でも見分けられる）
    pub(super) sensitive: Hsla,
}

impl MarkColors {
    pub(super) fn of(theme: &Theme) -> Self {
        Self {
            unsaved: theme.warning,
            pinned: theme.red,
            read_only: theme.muted_foreground,
            sensitive: theme.danger,
        }
    }
}

impl CornerMarks {
    /// タブの様子から、どの隅にどの色の印を出すかを決める
    pub(super) fn of(
        unsaved: bool,
        pin: Pin,
        read_only: bool,
        sensitive: bool,
        colors: MarkColors,
    ) -> Self {
        Self {
            top_left: (pin == Pin::Pinned).then_some(colors.pinned),
            top_right: unsaved.then_some(colors.unsaved),
            bottom_left: read_only.then_some(colors.read_only),
            bottom_right: sensitive.then_some(colors.sensitive),
        }
    }

    /// タブの左の端に置く箱（左の 2 隅の印）
    pub(super) fn start_edge(self) -> Div {
        edge(Side::Left, self.top_left, self.bottom_left)
    }

    /// タブの右の端に置く箱（右の 2 隅の印）
    pub(super) fn end_edge(self) -> Div {
        edge(Side::Right, self.top_right, self.bottom_right)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Height {
    Top,
    Bottom,
}

/// タブの高さいっぱいで幅 0 の箱。印は箱の外（タブの内側）へ広がるように描く
fn edge(side: Side, top: Option<Hsla>, bottom: Option<Hsla>) -> Div {
    div()
        .relative()
        .flex_none()
        .w_0()
        .h(TAB_HEIGHT)
        .when_some(top, |this, color| {
            this.child(mark(side, Height::Top, color))
        })
        .when_some(bottom, |this, color| {
            this.child(mark(side, Height::Bottom, color))
        })
}

/// 隅 1 つの三角
fn mark(side: Side, height: Height, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let [a, b, c] = triangle(bounds, side, height);
            let mut path = PathBuilder::fill();
            path.move_to(a);
            path.line_to(b);
            path.line_to(c);
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .size(SIZE)
    .map(|this| match side {
        Side::Left => this.left_0(),
        Side::Right => this.right_0(),
    })
    .map(|this| match height {
        Height::Top => this.top_0(),
        Height::Bottom => this.bottom_0(),
    })
}

/// 箱 `bounds` の隅に直角を置いた三角の 3 つの頂点（直角の頂点が先）
fn triangle(bounds: Bounds<Pixels>, side: Side, height: Height) -> [Point<Pixels>; 3] {
    let x = match side {
        Side::Left => bounds.left(),
        Side::Right => bounds.right(),
    };
    let y = match height {
        Height::Top => bounds.top(),
        Height::Bottom => bounds.bottom(),
    };
    // 隅から、箱の内側へ向かう
    let across = match side {
        Side::Left => bounds.right(),
        Side::Right => bounds.left(),
    };
    let along = match height {
        Height::Top => bounds.bottom(),
        Height::Bottom => bounds.top(),
    };
    [point(x, y), point(across, y), point(x, along)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Hsla, size};

    fn colors() -> MarkColors {
        MarkColors {
            unsaved: Hsla::red(),
            pinned: Hsla::green(),
            read_only: Hsla::blue(),
            sensitive: Hsla::white(),
        }
    }

    /// 保存していない変更は右上、ピン留めは左上、読み取り専用は左下、機微なタブは右下
    #[test]
    fn each_state_has_its_own_corner() {
        let colors = colors();
        assert_eq!(
            CornerMarks::of(false, Pin::Unpinned, false, false, colors),
            CornerMarks::default()
        );
        assert_eq!(
            CornerMarks::of(true, Pin::Pinned, true, true, colors),
            CornerMarks {
                top_left: Some(colors.pinned),
                top_right: Some(colors.unsaved),
                bottom_left: Some(colors.read_only),
                bottom_right: Some(colors.sensitive),
            }
        );
        let unsaved = CornerMarks::of(true, Pin::Unpinned, false, false, colors);
        assert_eq!(
            unsaved,
            CornerMarks {
                top_right: Some(colors.unsaved),
                ..CornerMarks::default()
            }
        );
        let pinned = CornerMarks::of(false, Pin::Pinned, false, false, colors);
        assert_eq!(
            pinned,
            CornerMarks {
                top_left: Some(colors.pinned),
                ..CornerMarks::default()
            }
        );
        let read_only = CornerMarks::of(false, Pin::Unpinned, true, false, colors);
        assert_eq!(
            read_only,
            CornerMarks {
                bottom_left: Some(colors.read_only),
                ..CornerMarks::default()
            }
        );
        let sensitive = CornerMarks::of(false, Pin::Unpinned, false, true, colors);
        assert_eq!(
            sensitive,
            CornerMarks {
                bottom_right: Some(colors.sensitive),
                ..CornerMarks::default()
            }
        );
    }

    /// 機微なタブの印はテーマの danger で、同じ右の縁にある保存していない変更の印（warning）と色が違う
    /// （gpui-component の明るい・暗い配色で）
    #[test]
    fn the_sensitive_mark_differs_in_color_from_the_unsaved_mark() {
        use gpui_kit::component::ThemeColor;

        for palette in [ThemeColor::light(), ThemeColor::dark()] {
            let theme = Theme::from(palette.as_ref());
            let colors = MarkColors::of(&theme);
            assert_eq!(colors.sensitive, theme.danger);
            assert_ne!(colors.sensitive, colors.unsaved);
        }
    }

    /// 機微かどうかは右下だけを変え、ほかの 3 隅は、ほかの様子のどの組み合わせでも変えない
    #[test]
    fn sensitivity_changes_only_the_bottom_right_corner() {
        let colors = colors();
        for unsaved in [false, true] {
            for pin in [Pin::Unpinned, Pin::Pinned] {
                for read_only in [false, true] {
                    let plain = CornerMarks::of(unsaved, pin, read_only, false, colors);
                    let sensitive = CornerMarks::of(unsaved, pin, read_only, true, colors);
                    assert_eq!(plain.bottom_right, None);
                    assert_eq!(
                        sensitive,
                        CornerMarks {
                            bottom_right: Some(colors.sensitive),
                            ..plain
                        },
                        "{unsaved} {pin:?} {read_only}"
                    );
                }
            }
        }
    }

    /// 三角の直角は箱の隅にあり、ほかの 2 つの頂点は、その隅で交わる 2 辺の向こうの端
    #[test]
    fn the_right_angle_sits_in_the_corner() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(SIZE, SIZE));
        let (left, right, top, bottom) = (px(10.), px(19.), px(20.), px(29.));
        let cases = [
            (
                Side::Left,
                Height::Top,
                [(left, top), (right, top), (left, bottom)],
            ),
            (
                Side::Right,
                Height::Top,
                [(right, top), (left, top), (right, bottom)],
            ),
            (
                Side::Left,
                Height::Bottom,
                [(left, bottom), (right, bottom), (left, top)],
            ),
            (
                Side::Right,
                Height::Bottom,
                [(right, bottom), (left, bottom), (right, top)],
            ),
        ];
        for (side, height, expected) in cases {
            let expected = expected.map(|(x, y)| point(x, y));
            assert_eq!(
                triangle(bounds, side, height),
                expected,
                "{side:?} {height:?}"
            );
        }
    }
}
