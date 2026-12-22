//! タブの隅の印。タブの様子を、隅に描く小さな直角三角形で示す（右上 = 保存していない変更、
//! 左上 = ピン留め（押すとピンを外す）、左下 = 読み取り専用）。名前の横に印を置かないので、タブの幅は変わらない。
//! 色が見分けにくくても、どの隅にあるかで区別できる。印にマウスを載せると、その印の意味をツールチップで出す
//! （[`Mark::hint`]）。
//!
//! gpui-component のタブは、渡した子を内側の箱（余白があり、はみ出しを切る箱）に入れるので、そこからは
//! タブの隅に届かない。そこで、タブの左右の端に置く要素（`Tab::prefix` / `Tab::suffix`）に、タブの高さ
//! いっぱいで幅 0 の箱を入れ、その箱の隅に描く。

use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Bounds, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder,
    Pixels, Point, Stateful, StatefulInteractiveElement as _, Styled, canvas, div, point, px,
};
use zz_core::app::tabs::Pin;

use super::{TAB_HEIGHT, tooltip_of};

/// 隅の三角の、直角をはさむ辺の長さ
const SIZE: Pixels = px(9.);

/// マウスを受ける所（説明を出す・ピンを外す）の大きさ（隅から。三角より少し大きくして狙いやすく）
const HIT_SIZE: Pixels = px(12.);

/// タブの隅の印の色（印を出さない隅は `None`。右下には印を出さない）
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct CornerMarks {
    pub(super) top_left: Option<Hsla>,
    pub(super) top_right: Option<Hsla>,
    pub(super) bottom_left: Option<Hsla>,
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
}

impl MarkColors {
    pub(super) fn of(theme: &Theme) -> Self {
        Self {
            unsaved: theme.warning,
            pinned: theme.red,
            read_only: theme.muted_foreground,
        }
    }
}

/// 隅の印の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Unsaved,
    Pinned,
    ReadOnly,
}

impl Mark {
    /// マウスを載せたときに出す説明
    const fn hint(self) -> &'static str {
        match self {
            Self::Unsaved => "Unsaved changes",
            Self::Pinned => "Pinned (click to unpin)",
            Self::ReadOnly => "Read-only",
        }
    }

    /// マウスを受ける所の要素の ID の名前（番号は文書の ID）
    const fn id(self) -> &'static str {
        match self {
            Self::Unsaved => "unsaved",
            Self::Pinned => "unpin",
            Self::ReadOnly => "read-only",
        }
    }

    const fn corner(self) -> (Side, Height) {
        match self {
            Self::Unsaved => (Side::Right, Height::Top),
            Self::Pinned => (Side::Left, Height::Top),
            Self::ReadOnly => (Side::Left, Height::Bottom),
        }
    }

    /// 印の隅で、マウスを受けて説明を出す所。タブのツールチップ（パス）の内側に置くので、後から描くこちらが出る
    pub(super) fn hit_area(self, number: u64) -> Stateful<Div> {
        let (side, height) = self.corner();
        at_corner(div(), side, height)
            .size(HIT_SIZE)
            .id((self.id(), number))
            .tooltip(tooltip_of(self.hint().into()))
    }
}

impl CornerMarks {
    /// タブの様子から、どの隅にどの色の印を出すかを決める
    pub(super) fn of(unsaved: bool, pin: Pin, read_only: bool, colors: MarkColors) -> Self {
        Self {
            top_left: (pin == Pin::Pinned).then_some(colors.pinned),
            top_right: unsaved.then_some(colors.unsaved),
            bottom_left: read_only.then_some(colors.read_only),
        }
    }

    /// タブの左の端に置く箱（左の 2 隅の印）。ピン留めの印のマウスを受ける所は、押せるようにする側が足す
    pub(super) fn start_edge(self, number: u64) -> Div {
        edge()
            .when_some(self.top_left, |this, color| {
                this.child(triangle_of(Mark::Pinned, color))
            })
            .when_some(self.bottom_left, |this, color| {
                this.child(triangle_of(Mark::ReadOnly, color))
                    .child(Mark::ReadOnly.hit_area(number))
            })
    }

    /// タブの右の端に置く箱（右上の印）
    pub(super) fn end_edge(self, number: u64) -> Div {
        edge().when_some(self.top_right, |this, color| {
            this.child(triangle_of(Mark::Unsaved, color))
                .child(Mark::Unsaved.hit_area(number))
        })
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
fn edge() -> Div {
    div().relative().flex_none().w_0().h(TAB_HEIGHT)
}

/// 箱の隅に置く
fn at_corner<E: Styled>(element: E, side: Side, height: Height) -> E {
    let element = match side {
        Side::Left => element.absolute().left_0(),
        Side::Right => element.absolute().right_0(),
    };
    match height {
        Height::Top => element.top_0(),
        Height::Bottom => element.bottom_0(),
    }
}

/// 印 1 つの三角
fn triangle_of(mark: Mark, color: Hsla) -> impl IntoElement {
    let (side, height) = mark.corner();
    let triangle = canvas(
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
    );
    at_corner(triangle, side, height).size(SIZE)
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
        }
    }

    /// 保存していない変更は右上、ピン留めは左上、読み取り専用は左下
    #[test]
    fn each_state_has_its_own_corner() {
        let colors = colors();
        assert_eq!(
            CornerMarks::of(false, Pin::Unpinned, false, colors),
            CornerMarks::default()
        );
        assert_eq!(
            CornerMarks::of(true, Pin::Pinned, true, colors),
            CornerMarks {
                top_left: Some(colors.pinned),
                top_right: Some(colors.unsaved),
                bottom_left: Some(colors.read_only),
            }
        );
        let unsaved = CornerMarks::of(true, Pin::Unpinned, false, colors);
        assert_eq!(
            unsaved,
            CornerMarks {
                top_right: Some(colors.unsaved),
                ..CornerMarks::default()
            }
        );
        let pinned = CornerMarks::of(false, Pin::Pinned, false, colors);
        assert_eq!(
            pinned,
            CornerMarks {
                top_left: Some(colors.pinned),
                ..CornerMarks::default()
            }
        );
        let read_only = CornerMarks::of(false, Pin::Unpinned, true, colors);
        assert_eq!(
            read_only,
            CornerMarks {
                bottom_left: Some(colors.read_only),
                ..CornerMarks::default()
            }
        );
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
