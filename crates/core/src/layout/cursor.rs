//! カーソルの点滅（[`CursorBlinking`]）の、経過時間ごとの見え方。
//!
//! 時刻は引数で受け取る total function にし、描くのと次に描き直す時を決めるのは画面に任せる。
//!
//! - 打鍵やカーソルの移動のあと `HOLD_MS` は点滅させずに見せる（動かしている間は見失わないように）。
//! - `blink` は `HALF_CYCLE_MS` ごとに見える・消えるを切り替える。`solid` は点滅しない。
//! - 動かないまま `BLINK_CYCLES` 回点滅したら、見せたままにして描き直しをやめる（次に動くか、ウインドウやタブに
//!   戻ってくると、また点滅を始める）。何もしていない間に画面を描き続けないため。

use crate::config::CursorBlinking;

/// 打鍵やカーソルの移動のあと、点滅させずに見せる時間（ミリ秒）
const HOLD_MS: u64 = 500;

/// 見える（または消える）時間（ミリ秒）
const HALF_CYCLE_MS: u64 = 500;

/// 動かないまま点滅を続ける回数（消えて戻るまでが 1 回）。これだけ点滅したら、見せたままにして描き直しをやめる
const BLINK_CYCLES: u64 = 5;

/// 点滅を続ける時間（ミリ秒。`HOLD_MS` のあとから数える）
const BLINKING_MS: u64 = BLINK_CYCLES * HALF_CYCLE_MS * 2;

/// ある時刻のカーソルの見え方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorFrame {
    Visible,
    Hidden,
}

/// 次に描き直す時
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    /// 何ミリ秒後か（それまでは見え方が変わらない）
    After(u64),
    /// 変わらない
    Never,
}

/// 打鍵やカーソルの移動から `since_ms` ミリ秒たったときの見え方と、次に描き直す時
#[must_use]
pub fn frame(blinking: CursorBlinking, since_ms: u64) -> (CursorFrame, Redraw) {
    if blinking == CursorBlinking::Solid {
        return (CursorFrame::Visible, Redraw::Never);
    }
    let Some(t) = since_ms.checked_sub(HOLD_MS) else {
        return (CursorFrame::Visible, Redraw::After(HOLD_MS - since_ms));
    };
    // 点滅し終えた。ちょうど見えている側に戻った所なので、そのまま見せておく
    if t >= BLINKING_MS {
        return (CursorFrame::Visible, Redraw::Never);
    }
    // 見えている時間のあとなので、消えるところから始める
    let frame = if (t / HALF_CYCLE_MS).is_multiple_of(2) {
        CursorFrame::Hidden
    } else {
        CursorFrame::Visible
    };
    (frame, Redraw::After(HALF_CYCLE_MS - t % HALF_CYCLE_MS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ALL: [CursorBlinking; 2] = [CursorBlinking::Blink, CursorBlinking::Solid];

    #[test]
    fn stays_visible_right_after_activity() {
        assert_eq!(
            frame(CursorBlinking::Blink, 0),
            (CursorFrame::Visible, Redraw::After(HOLD_MS))
        );
        assert_eq!(
            frame(CursorBlinking::Blink, 300),
            (CursorFrame::Visible, Redraw::After(200))
        );
    }

    #[test]
    fn solid_never_changes() {
        assert_eq!(
            frame(CursorBlinking::Solid, 12_345),
            (CursorFrame::Visible, Redraw::Never)
        );
    }

    #[test]
    fn blink_hides_then_shows_every_half_cycle() {
        let at = |ms| frame(CursorBlinking::Blink, HOLD_MS + ms);
        assert_eq!(at(0), (CursorFrame::Hidden, Redraw::After(500)));
        assert_eq!(at(499), (CursorFrame::Hidden, Redraw::After(1)));
        assert_eq!(at(500), (CursorFrame::Visible, Redraw::After(500)));
        assert_eq!(at(1000), (CursorFrame::Hidden, Redraw::After(500)));
    }

    /// 動かないまま決めた回数だけ点滅したら、見せたままにして描き直さない（何もしていない間、画面を描き続けない）
    #[test]
    fn stops_visible_after_blinking_for_a_while() {
        for since in [HOLD_MS + BLINKING_MS, HOLD_MS + BLINKING_MS + 250, u64::MAX] {
            assert_eq!(
                frame(CursorBlinking::Blink, since),
                (CursorFrame::Visible, Redraw::Never),
                "{since}"
            );
        }
    }

    /// 止まる直前は見えている側にいる（止まるときに、消えていたカーソルが急に出ない）。そこまでは描き直しを続ける
    #[test]
    fn the_last_blink_ends_visible() {
        assert_eq!(
            frame(CursorBlinking::Blink, HOLD_MS + BLINKING_MS - 1),
            (CursorFrame::Visible, Redraw::After(1))
        );
    }

    proptest! {
        /// 描き直さなくなるのは、見えているときだけ（消えたまま止まらない）。待つなら 1 ミリ秒以上で、切り替わりの間隔まで。
        /// 点滅している間の時刻を多めに、どんな大きさの時刻も見る
        #[test]
        fn never_stops_while_hidden(
            since in prop_oneof![0u64..HOLD_MS + BLINKING_MS + 1_000, any::<u64>()],
            index in 0usize..2,
        ) {
            match frame(ALL[index], since) {
                (now, Redraw::Never) => prop_assert_eq!(now, CursorFrame::Visible),
                (_, Redraw::After(ms)) => {
                    prop_assert!((1..=HOLD_MS.max(HALF_CYCLE_MS)).contains(&ms), "{}", ms);
                }
            }
        }

        /// 点滅は終わる: 止めの時間と点滅の時間を過ぎたら、いつ見ても見せたままで描き直さない
        #[test]
        fn blinking_ends(past in 0u64..10_000_000) {
            prop_assert_eq!(
                frame(CursorBlinking::Blink, HOLD_MS + BLINKING_MS + past),
                (CursorFrame::Visible, Redraw::Never)
            );
        }

        /// 点滅している間は、いつか描き直す（見え方が変わるのに、描き直しを仕掛けずに止まらない）
        #[test]
        fn keeps_redrawing_while_blinking(since in 0u64..HOLD_MS + BLINKING_MS) {
            prop_assert_ne!(frame(CursorBlinking::Blink, since).1, Redraw::Never);
        }
    }
}
