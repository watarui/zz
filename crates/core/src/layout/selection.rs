//! 選択の角を丸める形。
//!
//! エディタコンポーネントは選択を行ごとの四角をつないだ角ばった形で、文字の下に塗る。エディタコンポーネントの中には手を入れられないので、
//! 画面は塗られた形の上に小さな扇形を重ねて角を丸く見せる:
//!
//! - 外に出っ張った角（凸）は、角の外側を背景の色で塗って削る（[`Paint::Background`]）。
//! - 内に入り込んだ角（凹。上下の行で端がずれたところ）は、角の外側を選択の色で塗って埋める（[`Paint::Selection`]）。
//!
//! 位置は行の番号と横の座標（px）で表す。縦の px にするのは画面に任せ、ここは形だけを決める total function。

/// 選択の 1 つの表示行の左右の端（px）。上の行から順に並べる
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub left: f32,
    pub right: f32,
}

/// 角がある行の辺
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
}

/// 角から、横の辺が伸びる向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    Left,
    Right,
}

/// 角に重ねる扇形を塗る色
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// 背景の色で削る（凸の角）
    Background,
    /// 選択の色で埋める（凹の角）
    Selection,
}

/// 角に重ねる扇形。
///
/// 角の点（`row` 行目の `edge` の辺の、横 `x`）から、横に `toward` へ `radius`、縦に行の内側へ `radius` 進んだ
/// 2 点を結ぶ円弧と、角の点で囲まれた形。縦は、上の辺なら下へ、下の辺なら上へ進む
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub row: usize,
    pub edge: Edge,
    pub x: f32,
    pub toward: Toward,
    pub radius: f32,
    pub paint: Paint,
}

/// 行ごとの選択の形から、丸めるために重ねる扇形を求める。
///
/// 半径は `radius` を上限に、角から伸びる横の辺の長さの半分までにする（隣の角の扇形と重ならないように）。
/// 縦の辺は 1 行の高さがあるので、`radius` は行の高さの半分より小さく渡す。幅のない行は角を持たない
#[must_use]
pub fn corners(spans: &[Span], radius: f32) -> Vec<Corner> {
    let mut out = Vec::new();
    for (row, &span) in spans.iter().enumerate() {
        if span.right <= span.left {
            continue;
        }
        let above = row.checked_sub(1).and_then(|row| spans.get(row)).copied();
        let below = spans.get(row + 1).copied();
        for (edge, neighbor) in [(Edge::Top, above), (Edge::Bottom, below)] {
            let neighbor = neighbor.filter(|n| n.right > n.left);
            for (x, toward, paint, length) in
                [left_corner(span, neighbor), right_corner(span, neighbor)]
                    .into_iter()
                    .flatten()
            {
                let radius = radius.min(length / 2.);
                if radius > 0. {
                    out.push(Corner {
                        row,
                        edge,
                        x,
                        toward,
                        radius,
                        paint,
                    });
                }
            }
        }
    }
    out
}

/// 行の左端の角（隣の行の側）。隣の行と端がそろっていれば角はない
fn left_corner(span: Span, neighbor: Option<Span>) -> Option<(f32, Toward, Paint, f32)> {
    match neighbor {
        // 隣の行がこの角を覆う: 隣の行が左へはみ出していれば凹
        Some(n) if n.left <= span.left && span.left < n.right => (n.left < span.left).then_some((
            span.left,
            Toward::Left,
            Paint::Selection,
            span.left - n.left,
        )),
        // 凸。辺は右端か、隣の行が始まるところまで
        _ => {
            let end = neighbor
                .map(|n| n.left)
                .filter(|&left| span.left < left && left < span.right)
                .unwrap_or(span.right);
            Some((span.left, Toward::Right, Paint::Background, end - span.left))
        }
    }
}

/// 行の右端の角（隣の行の側）。隣の行と端がそろっていれば角はない
fn right_corner(span: Span, neighbor: Option<Span>) -> Option<(f32, Toward, Paint, f32)> {
    match neighbor {
        Some(n) if n.left < span.right && span.right <= n.right => (span.right < n.right)
            .then_some((
                span.right,
                Toward::Right,
                Paint::Selection,
                n.right - span.right,
            )),
        _ => {
            let start = neighbor
                .map(|n| n.right)
                .filter(|&right| span.left < right && right < span.right)
                .unwrap_or(span.left);
            Some((
                span.right,
                Toward::Left,
                Paint::Background,
                span.right - start,
            ))
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::float_cmp,
    reason = "角の x は行の端の値をそのまま写すので、ぴったり等しい"
)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn span(left: f32, right: f32) -> Span {
        Span { left, right }
    }

    fn corner(row: usize, edge: Edge, x: f32, toward: Toward, paint: Paint) -> Corner {
        Corner {
            row,
            edge,
            x,
            toward,
            radius: 3.,
            paint,
        }
    }

    #[test]
    fn single_row_rounds_all_four_corners() {
        use {Edge::*, Paint::Background, Toward::*};
        assert_eq!(
            corners(&[span(10., 50.)], 3.),
            vec![
                corner(0, Top, 10., Right, Background),
                corner(0, Top, 50., Left, Background),
                corner(0, Bottom, 10., Right, Background),
                corner(0, Bottom, 50., Left, Background),
            ]
        );
    }

    #[test]
    fn aligned_edges_have_no_corner() {
        let found = corners(&[span(0., 50.), span(0., 50.)], 3.);
        assert!(
            found
                .iter()
                .all(|c| !(c.row == 0 && c.edge == Edge::Bottom))
        );
        assert!(found.iter().all(|c| !(c.row == 1 && c.edge == Edge::Top)));
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn step_between_rows_has_a_convex_and_a_concave_corner() {
        use {Edge::*, Paint::*, Toward::*};
        // 1 行目は 20 から、2 行目は 0 から（行の途中から選んだ形）
        let found = corners(&[span(20., 50.), span(0., 50.)], 3.);
        assert!(found.contains(&corner(0, Top, 20., Right, Background)));
        // 1 行目の左下は 2 行目に覆われて凹になり、1 行目の側（左の選んでいないところ）を埋める
        assert!(found.contains(&corner(0, Bottom, 20., Left, Selection)));
        // 2 行目の左上は、1 行目の始まりまでの辺が見えている凸
        assert!(found.contains(&corner(1, Top, 0., Right, Background)));
        assert!(found.contains(&corner(1, Bottom, 0., Right, Background)));
        assert_eq!(found.len(), 6);
    }

    #[test]
    fn rows_that_do_not_overlap_are_rounded_separately() {
        let found = corners(&[span(40., 50.), span(0., 10.)], 3.);
        assert_eq!(found.len(), 8);
        assert!(found.iter().all(|c| c.paint == Paint::Background));
    }

    #[test]
    fn radius_is_limited_by_half_of_the_edge() {
        let found = corners(&[span(0., 4.)], 3.);
        assert!(found.iter().all(|c| (c.radius - 2.).abs() < f32::EPSILON));
        // 2 行目が 1 だけ左へはみ出す: 凹の角と 2 行目の凸の角が半分ずつ
        let found = corners(&[span(1., 50.), span(0., 50.)], 3.);
        let radius = |row, edge| {
            found
                .iter()
                .find(|c| c.row == row && c.edge == edge && c.x <= 1.)
                .map(|c| c.radius)
        };
        assert_eq!(radius(0, Edge::Bottom), Some(0.5));
        assert_eq!(radius(1, Edge::Top), Some(0.5));
        assert_eq!(radius(0, Edge::Top), Some(3.));
    }

    #[test]
    fn empty_rows_have_no_corners() {
        assert_eq!(corners(&[span(5., 5.)], 3.), []);
        assert_eq!(corners(&[], 3.), []);
        assert_eq!(corners(&[span(0., 10.)], 0.), [], "半径が 0 なら丸めない");
    }

    /// 1 行ずつ丸めたものを、行の番号をずらしてつなげる
    fn separately(spans: &[Span], radius: f32) -> Vec<Corner> {
        let mut out: Vec<Corner> = spans
            .iter()
            .enumerate()
            .flat_map(|(row, span)| {
                corners(&[*span], radius)
                    .into_iter()
                    .map(move |c| Corner { row, ..c })
            })
            .collect();
        out.sort_by(|a, b| a.row.cmp(&b.row).then(a.x.total_cmp(&b.x)));
        out
    }

    fn sorted(mut found: Vec<Corner>) -> Vec<Corner> {
        found.sort_by(|a, b| a.row.cmp(&b.row).then(a.x.total_cmp(&b.x)));
        found
    }

    /// 端が 1 点で触れているだけの行や、幅のない隣の行は、ないのと同じ
    #[test]
    fn touching_or_empty_neighbors_do_not_change_corners() {
        for spans in [
            [span(0., 10.), span(10., 20.)],
            [span(10., 20.), span(0., 10.)],
            [span(5., 5.), span(0., 10.)],
            [span(0., 10.), span(10., 10.)],
        ] {
            assert_eq!(
                sorted(corners(&spans, 3.)),
                separately(&spans, 3.),
                "{spans:?}"
            );
        }
    }

    /// 半径は、角から伸びる辺の長さ（行の端どうしの差）の半分まで
    #[test]
    fn radius_follows_the_edge_length_anywhere_on_the_line() {
        let found = corners(&[span(5., 7.)], 3.);
        assert_eq!(found.len(), 4);
        assert!(found.iter().all(|c| c.radius == 1.));
        // 2 行目が右へ 1 だけはみ出す: 1 行目の右下は凹で、半径は半分
        let found = corners(&[span(0., 49.), span(0., 50.)], 3.);
        let concave = found
            .iter()
            .find(|c| c.paint == Paint::Selection)
            .map(|c| (c.row, c.x, c.radius));
        assert_eq!(concave, Some((0, 49., 0.5)));
        // 2 行目の右上は凸で、辺は 1 行目の右端まで（半径も半分）
        let convex = found
            .iter()
            .find(|c| c.row == 1 && c.edge == Edge::Top)
            .copied();
        assert_eq!(
            convex,
            Some(Corner {
                radius: 0.5,
                ..corner(1, Edge::Top, 50., Toward::Left, Paint::Background)
            })
        );
        // 左も同じ（行の端が 0 でないところで）
        let found = corners(&[span(3., 50.), span(2., 50.)], 3.);
        let concave = found
            .iter()
            .find(|c| c.paint == Paint::Selection)
            .map(|c| (c.row, c.x, c.radius));
        assert_eq!(concave, Some((0, 3., 0.5)));
    }

    fn spans() -> impl Strategy<Value = Vec<Span>> {
        prop::collection::vec((0u16..200, 1u16..200), 0..6).prop_map(|rows| {
            rows.into_iter()
                .map(|(left, width)| span(f32::from(left), f32::from(left + width)))
                .collect()
        })
    }

    proptest! {
        /// 扇形は角のある行の辺の上にあり、半径は上限を超えない
        #[test]
        fn corners_sit_on_row_ends_within_radius(spans in spans(), radius in 0.5f32..8.) {
            for c in corners(&spans, radius) {
                let span = spans[c.row];
                prop_assert!(c.x == span.left || c.x == span.right);
                prop_assert!(c.radius > 0. && c.radius <= radius);
            }
        }

        /// 凸の角は行の内側へ、凹の角は行の外側へ伸びる
        #[test]
        fn convex_corners_point_inside_and_concave_outside(spans in spans()) {
            for c in corners(&spans, 3.) {
                let span = spans[c.row];
                let inward = match c.toward {
                    Toward::Right => c.x == span.left,
                    Toward::Left => c.x == span.right,
                };
                prop_assert_eq!(inward, c.paint == Paint::Background);
            }
        }

        /// 同じ辺の上の扇形は重ならない
        #[test]
        fn corners_on_the_same_line_do_not_overlap(spans in spans(), radius in 0.5f32..8.) {
            let found = corners(&spans, radius);
            // 行の境目の高さ（上の行の下の辺と下の行の上の辺は同じ線）ごとに、横の区間を比べる
            let line = |c: &Corner| match c.edge {
                Edge::Top => c.row,
                Edge::Bottom => c.row + 1,
            };
            let interval = |c: &Corner| match c.toward {
                Toward::Right => (c.x, c.x + c.radius),
                Toward::Left => (c.x - c.radius, c.x),
            };
            for (i, a) in found.iter().enumerate() {
                for b in &found[i + 1..] {
                    // 縦の向きが同じ（同じ行の側）ものだけが重なりうる
                    if line(a) != line(b) || a.edge != b.edge {
                        continue;
                    }
                    let (a0, a1) = interval(a);
                    let (b0, b1) = interval(b);
                    prop_assert!(a1 <= b0 + 1e-3 || b1 <= a0 + 1e-3, "{a:?} {b:?}");
                }
            }
        }
    }
}
