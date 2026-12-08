//! 最後の行より下に伸ばす列の縦線（行番号の列の右の線と、列の境目）。
//!
//! 行が表の場所を埋めないとき、セルの右の線（セルが自分で引く）は最後の行で切れる。その下から表の場所の下端まで、
//! 同じ位置に線だけを引く（行やセルは作らないので、押す・選ぶは変わらない）。表の上に重ねる 1 枚の `canvas` で、
//! `DataTable` がこの描画で配置したあと（prepaint）に、列の幅・横と縦のスクロール・左に固定した行番号の列と列から
//! 位置を決める。行が表の場所を埋めていれば何も引かない（列の幅を読む前にやめる）。
//!
//! セルの位置は、GPUI が置くのと同じく画面の画素にそろえて求める（列の幅は端数を持つ。`DataTable` は各列を
//! 端数のままの位置に置き、GPUI がそれを画素にそろえる。そろえずに足すと、線がセルの線から半画素ずれる）。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, Context, IntoElement, Pixels, Styled as _, Window, canvas, fill, point, px, size,
};

use super::TablePane;
use super::metrics::row_height;
use super::render::Colors;

/// 縦線を引くための、表の配置（ウインドウの座標。どれも画素にそろえる前の値）
#[derive(Debug, Clone, Copy)]
struct Placement {
    /// 表の場所
    area: Bounds<Pixels>,
    /// 見出しの高さ
    header: Pixels,
    /// 本体の行の数と、行の高さ
    rows: usize,
    row_height: Pixels,
    /// 縦のスクロール量（下へスクロールすると負）
    scroll_y: Pixels,
    /// 左に固定した行番号の列の幅
    number: Pixels,
    /// 行番号の列の右に固定した列の数（横にスクロールしない）
    frozen: usize,
    /// 横のスクロール量（右へスクロールすると負）
    scroll_x: Pixels,
}

impl Placement {
    /// 最後の行の下端（行がなければ見出しの下端）。GPUI は行ごとに、上端と高さを画素にそろえて置く。
    /// 上端は GPUI と同じく f64 で求める（行が多い表の終わりで弾んだときも、f32 の丸めでずれない）
    fn rows_bottom(self, snap: impl Fn(Pixels) -> Pixels) -> Pixels {
        let body = snap(self.area.top() + self.header);
        match self.rows.checked_sub(1) {
            Some(last) => {
                #[expect(clippy::cast_precision_loss, reason = "行の数は f64 で正確に表せる")]
                let last = last as f64;
                let top = self.row_height.to_f64() * last + self.scroll_y.to_f64();
                snap(body + Pixels::from(top)) + snap(self.row_height)
            }
            None => body,
        }
    }

    /// 引く線（線の幅は 1 ピクセル。セルの右の線と同じく、列の右端の 1 ピクセル）。`widths` は行番号の列の右から
    /// 並ぶ列の幅（左から）。はじめの `frozen` 個は固定した列で、横にスクロールしない。行番号の列と固定した列に
    /// 隠れた所と、表の場所の右より先には引かない。`snap` は画素にそろえる
    fn lines(
        self,
        widths: impl IntoIterator<Item = Pixels>,
        snap: impl Fn(Pixels) -> Pixels,
    ) -> Vec<Bounds<Pixels>> {
        let top = self.rows_bottom(&snap);
        let bottom = self.area.bottom();
        if top >= bottom {
            return Vec::new();
        }
        let line =
            |right: Pixels| Bounds::new(point(right - px(1.), top), size(px(1.), bottom - top));
        let left = snap(self.area.left() + self.number);
        let mut lines = vec![line(left)];
        // 列の左端（端数のまま足す）。列は左端を画素にそろえて置き、幅も画素にそろえる
        let mut origin = left;
        let mut widths = widths.into_iter();
        for width in widths.by_ref().take(self.frozen) {
            let right = snap(origin) + snap(width);
            origin += width;
            if right - px(1.) >= self.area.right() {
                return lines;
            }
            lines.push(line(right));
        }
        // スクロールする列は、固定した列の右端から
        let fixed = snap(origin);
        origin += self.scroll_x;
        for width in widths {
            let right = snap(origin) + snap(width);
            origin += width;
            if right - px(1.) >= self.area.right() {
                break;
            }
            if right > fixed {
                lines.push(line(right));
            }
        }
        lines
    }
}

impl TablePane {
    /// 最後の行より下に列の縦線を引く `canvas`（表の場所いっぱいに重ねる。マウスは受けない）
    pub(super) fn column_lines(cx: &Context<Self>) -> impl IntoElement {
        let pane = cx.entity().downgrade();
        let color = Colors::new(cx).line;
        canvas(
            move |area, window, cx| {
                pane.read_with(cx, |pane, cx| {
                    #[cfg(test)]
                    pane.lines_area.set(area);
                    pane.lines_below_rows(area, window, cx)
                })
                .unwrap_or_default()
            },
            move |_, lines, window, _| {
                for line in lines {
                    window.paint_quad(fill(line, color));
                }
            },
        )
        // 位置を決めない `absolute` の要素は、ふつうに並べたときの位置（表の下）に置かれる。表の場所に重ねる
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// `area`（表の場所）に、最後の行より下に引く列の縦線。`DataTable` が配置したあとに読む
    pub(super) fn lines_below_rows(
        &self,
        area: Bounds<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Vec<Bounds<Pixels>> {
        let data_table = self.data_table.read(cx);
        let delegate = data_table.delegate();
        let height = row_height(cx.theme().mono_font_size);
        let placement = Placement {
            area,
            // 見出しは、列の名前の段と、その下に固定した行
            header: if delegate.header_row.is_some() {
                height * 2.
            } else {
                height
            },
            rows: delegate.displayed.len_without(delegate.header_row),
            row_height: height,
            scroll_y: data_table
                .vertical_scroll_handle
                .0
                .borrow()
                .base_handle
                .offset()
                .y,
            number: data_table.col_width(0).unwrap_or_default(),
            frozen: delegate.frozen,
            scroll_x: data_table.horizontal_scroll_handle.offset().x,
        };
        // 表の列は、行番号の列の分だけ 1 つずれる（幅は、行が埋めていないときにだけ読む）
        let columns = delegate.data.sheet.column_count();
        placement.lines(
            (1..=columns).map_while(|column| data_table.col_width(column)),
            |value| window.pixel_snap(value),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表の場所は (0, 10) から 200 × 100。見出しは 20、行の高さは 10、行番号の列の幅は 30
    fn placement(rows: usize, scroll_x: f32) -> Placement {
        Placement {
            area: Bounds::new(point(px(0.), px(10.)), size(px(200.), px(100.))),
            header: px(20.),
            rows,
            row_height: px(10.),
            scroll_y: px(0.),
            number: px(30.),
            frozen: 0,
            scroll_x: px(scroll_x),
        }
    }

    /// 画素にそろえない
    fn exact(value: Pixels) -> Pixels {
        value
    }

    /// 1 画素 = 0.5 ピクセル（倍率 2 の画面）にそろえる
    fn half(value: Pixels) -> Pixels {
        px((f32::from(value) * 2.).round() / 2.)
    }

    /// 線の左端（線の幅は 1）
    fn xs(lines: &[Bounds<Pixels>]) -> Vec<f32> {
        lines.iter().map(|line| f32::from(line.origin.x)).collect()
    }

    /// 行番号の列の右の線と、列の右端の線を、最後の行の下から表の場所の下端まで引く
    #[test]
    fn lines_run_from_the_last_row_to_the_bottom() {
        let lines = placement(2, 0.).lines([px(50.), px(60.)], exact);
        assert_eq!(xs(&lines), [29., 79., 139.]);
        for line in &lines {
            assert_eq!(line.origin.y, px(50.));
            assert_eq!(line.bottom(), px(110.));
            assert_eq!(line.size.width, px(1.));
        }
        // 行がなければ見出しの下から
        let lines = placement(0, 0.).lines([px(50.)], exact);
        assert_eq!(lines[0].origin.y, px(30.));
    }

    /// 行が表の場所を埋めていれば引かない
    #[test]
    fn rows_filling_the_area_leave_no_lines() {
        assert_eq!(placement(8, 0.).lines([px(50.)], exact), []);
        assert_eq!(placement(500, 0.).lines([px(50.)], exact), []);
        assert_eq!(placement(7, 0.).lines([px(50.)], exact).len(), 2);
    }

    /// 下へスクロールしたら、最後の行の下端も上へ動く
    #[test]
    fn scrolling_down_moves_the_lines_up() {
        let scrolled = Placement {
            scroll_y: px(-15.),
            ..placement(8, 0.)
        };
        let lines = scrolled.lines([px(50.)], exact);
        assert_eq!(lines[0].origin.y, px(95.));
    }

    /// 横にスクロールしたら列の線も動き、行番号の列に隠れた線と、表の場所の右より先の線は引かない
    #[test]
    fn scrolled_columns_are_clipped_to_the_area() {
        let lines = placement(2, -70.).lines([px(50.), px(60.), px(100.), px(100.)], exact);
        // 列の右端は 10・70・170・270（行番号の列の右端 30 より左の 10 は隠れ、270 は右より先）
        assert_eq!(xs(&lines), [29., 69., 169.]);
    }

    /// 固定した列の線は横にスクロールしても動かず、スクロールする列の線は、固定した列の右端より左では引かない
    #[test]
    fn frozen_columns_keep_their_lines_while_scrolling() {
        let frozen = Placement {
            frozen: 1,
            ..placement(2, -70.)
        };
        let lines = frozen.lines([px(50.), px(60.), px(100.), px(100.)], exact);
        // 固定した列の右端は 80。スクロールする列の右端は 80 - 70 + 60 = 70（隠れる）・170・270（右より先）
        assert_eq!(xs(&lines), [29., 79., 169.]);
        // 固定した列が表の場所の右より先まであれば、そこまで
        let wide = Placement {
            frozen: 2,
            ..placement(2, 0.)
        };
        assert_eq!(
            xs(&wide.lines([px(100.), px(100.), px(50.)], exact)),
            [29., 129.]
        );
    }

    /// 端数のある幅: 列の左端と幅をそれぞれ画素にそろえてから足す（端数を足し合わせてからそろえるのとは違う）
    #[test]
    fn fractional_widths_snap_like_the_cells() {
        let fractional = Placement {
            number: px(30.3),
            ..placement(2, 0.)
        };
        let lines = fractional.lines([px(10.3), px(10.3), px(10.3)], half);
        // 行番号の列の右端 30.5。列の左端 30.5・40.8・51.1 → 30.5・41・51、幅 10.5 → 右端 41・51.5・61.5
        assert_eq!(xs(&lines), [29.5, 40., 50.5, 60.5]);
    }
}
