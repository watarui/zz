//! 見えている所の段の計算（[`super::Screen`]）と、カーソルの上下に残す余白（[`super::scroll_margin`]）

use proptest::prelude::*;

use super::*;

#[test]
fn the_margin_is_three_rows_unless_the_screen_is_low() {
    assert_eq!(scroll_margin(46), 3);
    assert_eq!(scroll_margin(7), 3);
    assert_eq!(scroll_margin(6), 2);
    assert_eq!(scroll_margin(2), 0);
    assert_eq!(scroll_margin(0), 0);
}

#[test]
fn rows_cut_at_the_edges_are_not_counted() {
    let screen = Screen::new(0.0, 46.8);
    assert_eq!((screen.rows(), screen.full_rows()), (46, 0..46));
    // 上の端で欠けた段は数えない
    let screen = Screen::new(0.5, 46.0);
    assert_eq!((screen.rows(), screen.full_rows()), (46, 1..46));
}

#[test]
fn revealing_moves_only_as_far_as_the_margin_needs() {
    let screen = Screen::new(10.0, 46.0);
    // 上下に 3 段空いていれば動かさない
    assert_eq!(screen.revealed_top(13), None);
    assert_eq!(screen.revealed_top(52), None);
    // 下の余白がちょうど 3 段になる所まで
    assert_eq!(screen.revealed_top(53), Some(11));
    // 上の余白がちょうど 3 段になる所まで。文書の頭の近くでは頭まで
    assert_eq!(screen.revealed_top(12), Some(9));
    assert_eq!(screen.revealed_top(1), Some(0));
    // 低い画面では余白を抑えて、カーソルを真ん中に
    let low = Screen::new(0.0, 5.0);
    assert_eq!(low.revealed_top(10), Some(8));
}

#[test]
fn fitting_takes_up_only_the_extra_space_below_the_last_row() {
    // 40 段の画面で一番上が 2 段目、文書は 31 段（最後の改行の後ろの空の行を含む）、カーソルは 30 段目（0 始まり 29）
    let screen = Screen::new(2.0, 40.0);
    // 最後の段の下に空きが 11 段。カーソルの下の 3 段を残しても余るので、ファイルの頭まで戻す
    assert_eq!(screen.fitted_top(29, 31, f64::INFINITY), Some(0));
    // 長い文書の終わり: 一番下がカーソルの下の余白の終わり（最後の段の下 2 段）になる所まで
    let screen = Screen::new(180.0, 30.0);
    assert_eq!(screen.fitted_top(199, 201, f64::INFINITY), Some(173));
    // 一番下が最後の段になる所まで（カーソルは上の方）
    assert_eq!(screen.fitted_top(150, 201, f64::INFINITY), Some(171));
    // 余分な空きがなければ動かさない（下へは動かさない）
    let screen = Screen::new(173.0, 30.0);
    assert_eq!(screen.fitted_top(199, 201, f64::INFINITY), None);
    assert_eq!(screen.fitted_top(150, 300, f64::INFINITY), None);
    // 端数のある位置からは、段の頭にそろえて戻す
    let screen = Screen::new(0.5, 40.0);
    assert_eq!(screen.fitted_top(15, 17, f64::INFINITY), Some(0));
}

/// 戻すのは高くなって増えた段までで、その前からあった空き（ホイールで空けたもの）は残す
#[test]
fn fitting_takes_back_only_the_rows_the_screen_grew() {
    // 201 段の文書の最後の段にカーソル。一番下が 210 段目まで（カーソルの下の 3 段より 6 段余分）
    let screen = Screen::new(180.0, 30.0);
    // 4 段だけ高くなったなら、4 段だけ戻す（もとの 2 段の余分は残す）
    assert_eq!(screen.fitted_top(200, 201, 4.0), Some(176));
    // 余分な空きより多く高くなったなら、余分な空きの分だけ（カーソルの下の 3 段は残す）
    assert_eq!(screen.fitted_top(200, 201, 10.0), Some(174));
    assert_eq!(screen.settled_top(200, 201, Reveal::Fit, 4.0), Some(176));
    // 高くなっていなければ動かさない
    assert_eq!(screen.fitted_top(200, 201, 0.0), None);
}

/// 余白を空けるだけなら、余分な空きは詰めない。詰めるだけなら、カーソルの上下を空け直さない
#[test]
fn settling_either_reveals_or_fits() {
    let screen = Screen::new(180.0, 30.0);
    // 余白だけなら、空いているので動かさない
    assert_eq!(
        screen.settled_top(199, 201, Reveal::Margin, f64::INFINITY),
        None
    );
    // 詰めると、カーソルの下にちょうど 3 段
    assert_eq!(
        screen.settled_top(199, 201, Reveal::Fit, f64::INFINITY),
        Some(173)
    );
    // 詰めるだけなら、カーソルへは戻らない（一番下が最後の段になる所まで）
    assert_eq!(
        screen.settled_top(100, 201, Reveal::Fit, f64::INFINITY),
        Some(171)
    );
}

proptest! {
    /// 詰めたあと、一番下は最後の段とカーソルの下の余白の終わりの遠い方か、ファイルの頭まで戻っている。
    /// 上へしか動かさない
    #[test]
    fn fitted_screen_has_no_extra_space_below(
        top in 0.0f64..300.0,
        height in 1.0f64..80.0,
        text_rows in 1usize..400,
        row in 0usize..400,
    ) {
        let row = row % text_rows;
        let screen = Screen::new(top, height);
        let rows = screen.rows();
        let bottom = text_rows.max(row + scroll_margin(rows) + 1);
        if let Some(fitted) = screen.fitted_top(row, text_rows, f64::INFINITY) {
            #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
            let moved = fitted as f64;
            prop_assert!(moved < top, "{screen:?} {fitted}");
            prop_assert!(fitted + rows >= bottom, "{screen:?} {fitted}");
            prop_assert!(fitted == 0 || fitted + rows == bottom, "{screen:?} {fitted}");
        }
    }

    /// 高くなって増えた段 `grown` より上へは戻さない。上へしか動かさない
    #[test]
    fn fitting_never_takes_back_more_than_the_screen_grew(
        top in 0.0f64..300.0,
        height in 1.0f64..80.0,
        grown in 0.0f64..40.0,
        text_rows in 1usize..400,
        row in 0usize..400,
    ) {
        let row = row % text_rows;
        let screen = Screen::new(top, height);
        if let Some(fitted) = screen.fitted_top(row, text_rows, grown) {
            #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
            let moved = fitted as f64;
            prop_assert!(moved < top, "{screen:?} {fitted}");
            prop_assert!(moved >= top - grown - 0.5, "{screen:?} {grown} {fitted}");
        }
    }
}

proptest! {
    /// 動かしたあと（動かさないならそのまま）、カーソルの段の上下に余白の段が全部見えている
    #[test]
    fn revealed_screen_shows_the_margin(
        top in 0.0f64..300.0,
        height in 1.0f64..80.0,
        row in 0usize..400,
    ) {
        let screen = Screen::new(top, height);
        let margin = scroll_margin(screen.rows());
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        let moved = screen
            .revealed_top(row)
            .map_or(screen, |top| Screen::new(top as f64, height));
        let full = moved.full_rows();
        prop_assert!(full.start <= row.saturating_sub(margin), "{moved:?} {row}");
        prop_assert!(row + margin < full.end, "{moved:?} {row}");
    }
}
