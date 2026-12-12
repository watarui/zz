//! パレットの一覧の高さ: 見えている行が、ちょうど [`VISIBLE_ROWS`] 個になるように決める。
//!
//! 一覧は上流のコンポーネント（gpui-component の `command::CommandState`。`command/state.rs`）が描き、1 行の高さも一覧の
//! 余白も上流が決める。こちらから渡せるのは一覧の高さの上限（`Command::max_h`）だけなので、上流の行の形から
//! 1 行の高さを求め、その [`VISIBLE_ROWS`] 倍に一覧の上下の余白を足した高さを渡す。上流の決め方:
//!
//! - 1 行: `item_row` が行の上下に `py_1p5`（0.375rem ずつ）を空け、文字の大きさを `text_sm`（0.875rem）にする。
//!   行の中身はどの種類もこちらが描く子（[`super::commands::row`] など）で、いちばん高いのは名前の 1 行
//!   （添え書き・印は `text_xs`、キーの割り当て・アイコン・テーマの印もそれより低い）。なので 1 行の高さは
//!   「`text_sm` の行の高さ + 0.75rem」で、5 種類（コマンド・ファイル・すべてを検索・テーマ・Vim の `:`）とも同じ
//! - 行の高さ（文字の 1 行）: 行の高さの決まり（既定は文字の大きさの黄金比倍）を、GPUI が画面の画素にそろえる
//!   （`Window::pixel_snap`。Retina の Mac は 0.5px 刻み、倍率 1 の画面は 1px 刻み、倍率 1.25 は 0.8px 刻み）。
//!   rem が 16px なら、Mac は 22.5px（1 行 34.5px）、倍率 1 の Linux は 23px（1 行 35px）
//! - 余白: GPUI のレイアウトは、余白の長さを 1 つずつ画面の画素にそろえる（`pixel_snap` と同じく、半端は 0 の側へ
//!   切る）。倍率 1.25 の画面では、0.375rem（6px）の余白は 7.5 画素でなく 7 画素（5.6px）になる。倍率 1・2 と
//!   1.5 では割り切れるので変わらない
//! - 一覧: 行を並べる仮想リストが上下に `p_1`（0.25rem ずつ）を空ける。これはスクロールの両端の余白で、
//!   スクロールの途中では行が余白に重なり、一覧の端で切れる
//! - 一覧の高さの上限は余白を含み、既定は 18.75rem（300px）。行の高さの倍数でないので、いちばん下の行が途中で
//!   切れていた（Mac なら 8 行と、9 行目の上の 6 割）
//!
//! キーで選ぶ行を動かすと、上流は選んだ行が見えるところまでだけ動かす（`ScrollStrategy::Nearest`: 下へなら選んだ行の
//! 下端を、上へなら上端を、余白の内側の端にそろえる）。高さを「1 行の高さ × 行の数 + 上下の余白」にすると、
//! 開いた直後もキーで動かしたあとも、余白の内側にちょうど行の数だけ入る。余白には隣の行の端が少し重なるが、
//! そこは行の上下の空き（文字のない所）。マウスのホイールで途中の位置に止めたときは切れる（それは構わない）。
//!
//! 上流の数（`py_1p5`・`p_1`・`text_sm`）は上流が公開していないので、ここに写している。上流が変わって行が切れたら、
//! パレットの UI テスト（`no_row_is_cut_*`）が落ちる。

use gpui_kit::{Pixels, Window};

/// 一覧に一度に見せる行の数（rem が 16px なら一覧は 284px（Mac）・288px（倍率 1）。前の 300px に入る数）
pub(super) const VISIBLE_ROWS: u8 = 8;

/// 上流の行の文字の大きさ（`text_sm`。rem の何倍か）
const ROW_TEXT_SIZE: f32 = 0.875;

/// 上流が 1 行の上と下にそれぞれ空ける余白（`py_1p5`。rem の何倍か）
const ROW_PADDING: f32 = 0.375;

/// 上流が一覧の上と下にそれぞれ空ける余白（`p_1`。rem の何倍か）
const LIST_PADDING: f32 = 0.25;

/// 1 行の高さ: 行の文字の 1 行の高さに、行の上下の余白を足す。どれも画面の画素にそろえる（`snap`。GPUI の
/// `Window::pixel_snap`）
pub(super) fn row_height(
    line_height: Pixels,
    rem: Pixels,
    snap: impl Fn(Pixels) -> Pixels,
) -> Pixels {
    snap(line_height) + snap(rem * ROW_PADDING) * 2.
}

/// 一覧の高さ: 1 行の高さの [`VISIBLE_ROWS`] 倍に、一覧の上下の余白（画面の画素にそろえたもの）を足す
pub(super) fn list_height(
    row_height: Pixels,
    rem: Pixels,
    snap: impl Fn(Pixels) -> Pixels,
) -> Pixels {
    row_height * f32::from(VISIBLE_ROWS) + snap(rem * LIST_PADDING) * 2.
}

/// このウインドウでの一覧の高さ（rem・行の高さの決まり・画面の倍率から。上流が行を測るのと同じ求め方）
pub(super) fn in_window(window: &Window) -> Pixels {
    let rem = window.rem_size();
    let font_size = rem * ROW_TEXT_SIZE;
    let line_height = window
        .text_style()
        .line_height
        .to_pixels(font_size.into(), rem);
    let snap = |value| window.pixel_snap(value);
    list_height(row_height(line_height, rem, snap), rem, snap)
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::*;

    /// 倍率 `scale` の画面の画素にそろえる（GPUI の `Window::pixel_snap` と同じ式。ちょうど半分は 0 の側へ切る）
    fn snap_at(scale: f32) -> impl Fn(Pixels) -> Pixels {
        move |value: Pixels| {
            let device = f32::from(value) * scale;
            px((device.abs() - 0.5).ceil().copysign(device) / scale)
        }
    }

    /// 一覧の中（上下の余白の内側）に、ちょうど 8 行が入る
    fn assert_eight_rows_inside(list: Pixels, row: Pixels, rem: Pixels, scale: f32) {
        let inside = list - snap_at(scale)(rem * LIST_PADDING) * 2.;
        assert!((inside - row * 8_usize).abs() < px(0.001), "{inside:?}");
    }

    /// rem が 16px の Retina の Mac: 文字の 1 行は 22.5px（14px の黄金比倍を 0.5px 刻みにそろえる）
    #[test]
    fn eight_whole_rows_on_a_retina_mac() {
        let rem = px(16.);
        let row = row_height(px(22.652), rem, snap_at(2.));
        assert_eq!(row, px(34.5));
        let list = list_height(row, rem, snap_at(2.));
        assert_eq!(list, px(284.));
        assert_eight_rows_inside(list, row, rem, 2.);
    }

    /// 倍率 1 の画面（Linux）: 文字の 1 行は 23px（1px 刻みにそろえる）
    #[test]
    fn eight_whole_rows_on_a_scale_one_screen() {
        let rem = px(16.);
        let row = row_height(px(22.652), rem, snap_at(1.));
        assert_eq!(row, px(35.));
        let list = list_height(row, rem, snap_at(1.));
        assert_eq!(list, px(288.));
        assert_eight_rows_inside(list, row, rem, 1.);
    }

    /// 倍率 1.25 の画面（0.8px 刻み）: 文字の 1 行は 22.4px（28 画素）、行の上下の余白は 5.6px（6px の 7.5 画素を
    /// 0 の側へ切った 7 画素）ずつ
    #[test]
    fn eight_whole_rows_at_a_scale_of_1_25() {
        let rem = px(16.);
        let row = row_height(px(22.652), rem, snap_at(1.25));
        assert!((row - px(33.6)).abs() < px(0.001), "{row:?}");
        let list = list_height(row, rem, snap_at(1.25));
        assert!((list - px(276.8)).abs() < px(0.001), "{list:?}");
        assert_eight_rows_inside(list, row, rem, 1.25);
    }

    /// 倍率 1.5 の画面（2/3px 刻み）: 文字の 1 行は 34 画素（22.67px）、余白は割り切れる
    #[test]
    fn eight_whole_rows_at_a_scale_of_1_5() {
        let rem = px(16.);
        let row = row_height(px(22.652), rem, snap_at(1.5));
        assert!((row - px(34. / 1.5 + 12.)).abs() < px(0.001), "{row:?}");
        let list = list_height(row, rem, snap_at(1.5));
        assert!(
            (list - (row * 8_usize + px(8.))).abs() < px(0.001),
            "{list:?}"
        );
        assert_eight_rows_inside(list, row, rem, 1.5);
    }

    /// テーマで UI の文字の大きさ（rem）を変えても、余白も rem に合わせて変わるので整数個のまま
    #[test]
    fn whole_rows_with_another_rem() {
        let rem = px(15.);
        // 13.125px の黄金比倍（21.24px）を 0.5px 刻みにそろえると 21px、0.375rem（5.625px）の余白は 5.5px
        let row = row_height(px(21.24), rem, snap_at(2.));
        assert_eq!(row, px(32.));
        let list = list_height(row, rem, snap_at(2.));
        // 0.25rem（3.75px）の余白は 3.5px
        assert_eq!(list, px(263.));
        assert_eight_rows_inside(list, row, rem, 2.);
    }
}
