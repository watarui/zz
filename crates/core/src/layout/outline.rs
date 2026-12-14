//! 選択と検索の一致の、角を丸めた輪郭（[`outline`]）。
//!
//! 入力は、上から順の「画面の行ごとの左右の端（px）」と、1 つ目の画面の行の上端・行の高さ・半径。出力は、閉じた
//! 輪郭（線と円弧の列）。描く側は、輪郭をそのまま道筋にして 1 回塗る。
//!
//! - 上下の画面の行が横に重なる間は、1 本の輪郭にする（重ならない行や、幅のない行で分ける）
//! - 行の四角をつないだ多角形の角を、外に出っ張った角も、内に入り込んだ角も、同じ式で丸める
//!   （入り込んだ角は、角の外側を少し埋める形になる）
//! - 半径は、角から伸びる 2 本の辺の短いほうの半分まで縮める。上下の行の端の段差が半径の 2 倍より小さいときと、
//!   行の幅や高さが半径の 2 倍より小さいとき

use super::{as_f32, as_f64};

/// 画面の行 1 つの左右の端（px）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub left: f32,
    pub right: f32,
}

impl Span {
    fn is_empty(self) -> bool {
        self.right <= self.left
    }

    /// 上下に並べたとき、幅を持って横に重なるか（端が触れているだけなら重ならない）
    fn overlaps(self, below: Self) -> bool {
        !below.is_empty() && below.left < self.right && self.left < below.right
    }
}

/// 点（px。y は下へ増える）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// 円弧の回る向き（画面の上で見た向き。y は下へ増える）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sweep {
    Clockwise,
    CounterClockwise,
}

/// 輪郭の 1 区間。前の区間の終わり（1 つ目は輪郭の始まり）から `to` まで
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    /// 線
    Line { to: Point },
    /// 半径 `radius` の、4 分の 1 以下の円弧
    Arc {
        to: Point,
        radius: f32,
        sweep: Sweep,
    },
}

impl Segment {
    #[must_use]
    pub fn to(&self) -> Point {
        match *self {
            Self::Line { to } | Self::Arc { to, .. } => to,
        }
    }
}

/// 閉じた輪郭 1 本: `start` から区間を順にたどり、最後の区間は `start` に戻る
#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    pub start: Point,
    pub segments: Vec<Segment>,
}

/// 画面の行ごとの左右の端 `rows` から、角を丸めた輪郭を作る。`top` は `rows[0]` の上端、`height` は行の高さ
#[must_use]
pub fn outline(rows: &[Span], top: f32, height: f32, radius: f32) -> Vec<Contour> {
    let mut contours = Vec::new();
    let mut start = 0;
    while start < rows.len() {
        if rows[start].is_empty() {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < rows.len() && rows[end - 1].overlaps(rows[end]) {
            end += 1;
        }
        let top = top + as_f32(as_f64(start)) * height;
        if let Some(contour) = round(&polygon(&rows[start..end], top, height), radius) {
            contours.push(contour);
        }
        start = end;
    }
    contours
}

/// 行の四角をつないだ多角形の頂点（画面の上で時計回り）。同じ点と、1 直線に並ぶ間の点は除く
fn polygon(rows: &[Span], top: f32, height: f32) -> Vec<Point> {
    let y = |index: usize| top + as_f32(as_f64(index)) * height;
    let mut points = Vec::with_capacity(rows.len() * 4);
    // 右の辺を上から下へ
    for (index, row) in rows.iter().enumerate() {
        points.push(Point {
            x: row.right,
            y: y(index),
        });
        points.push(Point {
            x: row.right,
            y: y(index + 1),
        });
    }
    // 左の辺を下から上へ
    for (index, row) in rows.iter().enumerate().rev() {
        points.push(Point {
            x: row.left,
            y: y(index + 1),
        });
        points.push(Point {
            x: row.left,
            y: y(index),
        });
    }
    simplify(points)
}

/// 続けて同じ点と、1 直線に並ぶ 3 点の真ん中を除く（頭と終わりもつながっているものとして見る）
fn simplify(mut points: Vec<Point>) -> Vec<Point> {
    #[expect(
        clippy::float_cmp,
        reason = "頂点は行の端と行の境目の値をそのまま写したもので、同じ値かどうかを見る"
    )]
    let redundant = |prev: Point, point: Point, next: Point| {
        point == prev
            || (prev.x == point.x && point.x == next.x)
            || (prev.y == point.y && point.y == next.y)
    };
    loop {
        let count = points.len();
        let kept: Vec<Point> = (0..count)
            .filter(|&index| {
                let prev = points[(index + count - 1) % count];
                let next = points[(index + 1) % count];
                !redundant(prev, points[index], next)
            })
            .map(|index| points[index])
            .collect();
        if kept.len() == count || kept.len() < 4 {
            return kept;
        }
        points = kept;
    }
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// `from` から `to` へ `length` 進んだ点
fn toward(from: Point, to: Point, length: f32) -> Point {
    let total = distance(from, to);
    if total <= 0.0 {
        return from;
    }
    let ratio = length / total;
    Point {
        x: from.x + (to.x - from.x) * ratio,
        y: from.y + (to.y - from.y) * ratio,
    }
}

/// 多角形の角を丸める。角ごとの半径は、`radius` と、角から伸びる 2 本の辺の半分の小さいほう。
/// 角が 3 つ以下（幅か高さのない形）なら `None`
fn round(points: &[Point], radius: f32) -> Option<Contour> {
    let count = points.len();
    if count < 4 {
        return None;
    }
    let mut start = None;
    let mut segments = Vec::with_capacity(count * 2);
    for index in 0..count {
        let corner = points[index];
        let prev = points[(index + count - 1) % count];
        let next = points[(index + 1) % count];
        let radius = radius
            .min(distance(prev, corner) / 2.0)
            .min(distance(corner, next) / 2.0)
            .max(0.0);
        let enter = toward(corner, prev, radius);
        let leave = toward(corner, next, radius);
        match start {
            None => start = Some(enter),
            Some(_) => segments.push(Segment::Line { to: enter }),
        }
        if radius > 0.0 {
            // 画面の上（y は下へ増える）で、右へ曲がる角は時計回り
            let turn = (corner.x - prev.x) * (next.y - corner.y)
                - (corner.y - prev.y) * (next.x - corner.x);
            let sweep = if turn > 0.0 {
                Sweep::Clockwise
            } else {
                Sweep::CounterClockwise
            };
            segments.push(Segment::Arc {
                to: leave,
                radius,
                sweep,
            });
        }
    }
    let start = start?;
    segments.push(Segment::Line { to: start });
    Some(Contour { start, segments })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn span(left: f32, right: f32) -> Span {
        Span { left, right }
    }

    fn radii(contour: &Contour) -> Vec<f32> {
        contour
            .segments
            .iter()
            .filter_map(|segment| match *segment {
                Segment::Arc { radius, .. } => Some(radius),
                Segment::Line { .. } => None,
            })
            .collect()
    }

    fn sweeps(contour: &Contour) -> Vec<Sweep> {
        contour
            .segments
            .iter()
            .filter_map(|segment| match *segment {
                Segment::Arc { sweep, .. } => Some(sweep),
                Segment::Line { .. } => None,
            })
            .collect()
    }

    /// 輪郭を折れ線にする（円弧は `steps` に分ける）。角は直角なので、円弧の中心は「入る点 + 出る点 − 角」
    fn flatten(contour: &Contour, steps: u16) -> Vec<Point> {
        let mut points = vec![contour.start];
        let mut current = contour.start;
        let center_of = |from: Point, to: Point, sweep: Sweep| {
            // 時計回りの角の中心は、進む向きの右手側
            let (dx, dy) = (to.x - from.x, to.y - from.y);
            match sweep {
                Sweep::Clockwise => Point {
                    x: from.x + (dx - dy) / 2.0,
                    y: from.y + f32::midpoint(dy, dx),
                },
                Sweep::CounterClockwise => Point {
                    x: from.x + f32::midpoint(dx, dy),
                    y: from.y + (dy - dx) / 2.0,
                },
            }
        };
        for segment in &contour.segments {
            match *segment {
                Segment::Line { to } => points.push(to),
                Segment::Arc { to, radius, sweep } => {
                    let center = center_of(current, to, sweep);
                    let from_angle = (current.y - center.y).atan2(current.x - center.x);
                    let to_angle = (to.y - center.y).atan2(to.x - center.x);
                    let mut delta = to_angle - from_angle;
                    while delta > std::f32::consts::PI {
                        delta -= 2.0 * std::f32::consts::PI;
                    }
                    while delta < -std::f32::consts::PI {
                        delta += 2.0 * std::f32::consts::PI;
                    }
                    for step in 1..=steps {
                        let angle = from_angle + delta * f32::from(step) / f32::from(steps);
                        points.push(Point {
                            x: center.x + radius * angle.cos(),
                            y: center.y + radius * angle.sin(),
                        });
                    }
                }
            }
            current = segment.to();
        }
        points
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_single_row_is_a_rounded_rectangle() {
        let contours = outline(&[span(10.0, 50.0)], 0.0, 20.0, 4.0);
        assert_eq!(contours.len(), 1);
        let contour = &contours[0];
        assert_eq!(radii(contour), [4.0; 4]);
        assert_eq!(sweeps(contour), [Sweep::Clockwise; 4]);
        // 始まりは右上の角の手前（上の辺の上）
        assert_eq!(contour.start, Point { x: 46.0, y: 0.0 });
    }

    #[test]
    fn rows_with_the_same_edges_have_four_corners() {
        let rows = [span(0.0, 50.0), span(0.0, 50.0), span(0.0, 50.0)];
        let contours = outline(&rows, 0.0, 20.0, 4.0);
        assert_eq!(contours.len(), 1);
        assert_eq!(radii(&contours[0]).len(), 4);
    }

    /// 行の途中から選んだ形: 外に出た角 5 つと、入り込んだ角 1 つ
    #[test]
    fn a_step_between_rows_has_convex_and_concave_corners() {
        let contours = outline(&[span(20.0, 50.0), span(0.0, 50.0)], 0.0, 20.0, 4.0);
        assert_eq!(contours.len(), 1);
        assert_eq!(radii(&contours[0]), [4.0; 6]);
        let concave = sweeps(&contours[0])
            .into_iter()
            .filter(|sweep| *sweep == Sweep::CounterClockwise)
            .count();
        assert_eq!(concave, 1);
    }

    #[test]
    fn small_steps_shrink_the_radius_to_half_of_the_step() {
        // 2 行目が 3 だけ左にはみ出す: 段差の角の半径は 1.5
        let contours = outline(&[span(3.0, 50.0), span(0.0, 50.0)], 0.0, 20.0, 4.0);
        let mut found = radii(&contours[0]);
        found.sort_by(f32::total_cmp);
        assert_eq!(found, [1.5, 1.5, 4.0, 4.0, 4.0, 4.0]);
        // 幅が半径の 2 倍より狭い行も縮める
        let contours = outline(&[span(0.0, 5.0)], 0.0, 20.0, 4.0);
        assert_eq!(radii(&contours[0]), [2.5; 4]);
    }

    #[test]
    fn rows_that_do_not_overlap_are_separate_contours() {
        // 行の途中から次の行の途中まで（重ならない）
        assert_eq!(
            outline(&[span(40.0, 60.0), span(0.0, 10.0)], 0.0, 20.0, 4.0).len(),
            2
        );
        // 端が触れているだけでも分ける
        assert_eq!(
            outline(&[span(10.0, 20.0), span(0.0, 10.0)], 0.0, 20.0, 4.0).len(),
            2
        );
        // 幅のない行で分ける
        let rows = [span(0.0, 10.0), span(5.0, 5.0), span(0.0, 10.0)];
        assert_eq!(outline(&rows, 0.0, 20.0, 4.0).len(), 2);
        assert_eq!(outline(&[], 0.0, 20.0, 4.0), []);
    }

    #[test]
    fn zero_radius_keeps_square_corners() {
        let contours = outline(&[span(0.0, 10.0)], 0.0, 20.0, 0.0);
        assert_eq!(radii(&contours[0]), []);
        assert_eq!(contours[0].segments.len(), 4);
    }

    fn rows() -> impl Strategy<Value = Vec<Span>> {
        prop::collection::vec((0u16..200, 0u16..200), 1..8).prop_map(|rows| {
            rows.into_iter()
                .map(|(left, width)| span(f32::from(left), f32::from(left + width)))
                .collect()
        })
    }

    proptest! {
        /// 輪郭はどれも閉じている（最後の区間は始まりに戻る）。幅のある行ごとに、どれかの輪郭に入る
        #[test]
        fn contours_are_closed(rows in rows(), radius in 0f32..8.0) {
            let contours = outline(&rows, 10.0, 20.0, radius);
            for contour in &contours {
                let end = contour.segments.last().map(Segment::to);
                prop_assert_eq!(end, Some(contour.start));
                // 円弧の両端は、角を挟んで縦と横に半径だけ離れる
                let mut current = contour.start;
                for segment in &contour.segments {
                    if let Segment::Arc { to, radius, .. } = *segment {
                        prop_assert!(close((to.x - current.x).abs(), radius));
                        prop_assert!(close((to.y - current.y).abs(), radius));
                    }
                    current = segment.to();
                }
            }
            let non_empty = rows.iter().filter(|row| !row.is_empty()).count();
            prop_assert!(contours.len() <= non_empty);
            prop_assert_eq!(contours.is_empty(), non_empty == 0);
        }

        /// 輪郭は選択の外に出ない: 行の中ほどでは、その行の左右の端の間にある。上下の行との境目から半径の中だけ、
        /// 隣の行の端まで広がってよい（入り込んだ角を埋める分）。縦は 1 行目の上端と最後の行の下端の間
        #[test]
        fn contours_stay_inside_the_selection(rows in rows(), radius in 0f32..8.0) {
            let (top, height) = (10.0, 20.0);
            let eps = 1e-2;
            let bottom = top + as_f32(as_f64(rows.len())) * height;
            for contour in outline(&rows, top, height, radius) {
                for point in flatten(&contour, 8) {
                    prop_assert!(point.y >= top - eps && point.y <= bottom + eps);
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "行の番号は小さい正の数"
                    )]
                    let index = (((point.y - top) / height).floor().max(0.0) as usize).min(rows.len() - 1);
                    let within = |index: usize| {
                        let row = rows[index];
                        point.x >= row.left - eps && point.x <= row.right + eps
                    };
                    let local = point.y - (top + as_f32(as_f64(index)) * height);
                    let near_above = index > 0 && local <= radius + eps;
                    let near_below = index + 1 < rows.len() && height - local <= radius + eps;
                    prop_assert!(
                        within(index)
                            || (near_above && within(index - 1))
                            || (near_below && within(index + 1)),
                        "{point:?} rows={rows:?} radius={radius}"
                    );
                }
            }
        }

        /// 半径は上限を超えない
        #[test]
        fn the_radius_never_exceeds_the_limit(rows in rows(), radius in 0.5f32..8.0) {
            for contour in outline(&rows, 0.0, 20.0, radius) {
                for found in radii(&contour) {
                    prop_assert!(found > 0.0 && found <= radius + 1e-3);
                }
            }
        }
    }
}
