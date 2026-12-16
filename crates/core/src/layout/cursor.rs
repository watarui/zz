//! カーソルの点滅（[`CursorBlinking`]）の、経過時間ごとの見え方。
//!
//! 時刻は引数で受け取る total function にし、描くのと次に描き直す時を決めるのは画面に任せる。
//!
//! - 打鍵やカーソルの移動のあと `HOLD_MS` は点滅させずに見せる（動かしている間は見失わないように）。
//! - `blink` は `HALF_CYCLE_MS` ごとに見える・消えるを切り替える。`solid` は点滅しない。
//! - `smooth` / `phase` / `expand` は `HALF_CYCLE_MS` かけて消え、同じだけかけて戻る。行きの最初の 20% は
//!   見えたまま、そこから ease-in-out で変わり、`smooth` は 60%、`phase` は 90%、`expand` は 80% で消えきる。
//!   `smooth` と `phase` は濃さ、`expand` は高さ（中央を軸に縮む）が変わる。変わっている間だけ毎フレーム
//!   描き直し、見えたまま・消えたままの間は、次に変わり始める時に描き直す。
//! - 動かないまま `BLINK_CYCLES` 回点滅したら、見せたままにして描き直しをやめる（次に動くか、ウインドウやタブに
//!   戻ってくると、また点滅を始める）。止めないと、何もしていない間も画面を描き続ける。

use crate::config::CursorBlinking;

/// 打鍵やカーソルの移動のあと、点滅させずに見せる時間（ミリ秒）
const HOLD_MS: u64 = 500;

/// 消える（または戻る）のにかける時間（ミリ秒）
const HALF_CYCLE_MS: u64 = 500;

/// 動かないまま点滅を続ける回数（消えて戻るまでが 1 回）。これだけ点滅したら、見せたままにして描き直しをやめる
const BLINK_CYCLES: u64 = 5;

/// 点滅を続ける時間（ミリ秒。`HOLD_MS` のあとから数える）
const BLINKING_MS: u64 = BLINK_CYCLES * HALF_CYCLE_MS * 2;

/// ある時刻のカーソルの見え方。どちらも 0 以上 1 以下
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CursorFrame {
    /// 濃さ（1 で普通の色、0 で見えない）
    pub opacity: f32,
    /// 高さの割合（1 で行の高さ、0 で見えない）。中央を軸に縮める
    pub scale: f32,
}

impl CursorFrame {
    pub const VISIBLE: Self = Self {
        opacity: 1.0,
        scale: 1.0,
    };

    pub const HIDDEN: Self = Self {
        opacity: 0.0,
        scale: 1.0,
    };

    /// 何も描かなくてよいか
    #[must_use]
    pub fn is_hidden(self) -> bool {
        self.opacity <= 0.0 || self.scale <= 0.0
    }
}

/// 次に描き直す時
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    /// 毎フレーム（見え方が少しずつ変わっている）
    EveryFrame,
    /// 何ミリ秒後か（それまでは見え方が変わらない）
    After(u64),
    /// 変わらない
    Never,
}

impl Redraw {
    /// `self` と `other` の早いほう（描き直しを頼むものが 2 つ以上あるとき、1 つにまとめる。毎フレームがいちばん早い）
    #[must_use]
    pub fn sooner(self, other: Self) -> Self {
        match (self, other) {
            (Self::EveryFrame, _) | (_, Self::EveryFrame) => Self::EveryFrame,
            (Self::After(a), Self::After(b)) => Self::After(a.min(b)),
            (Self::After(ms), Self::Never) | (Self::Never, Self::After(ms)) => Self::After(ms),
            (Self::Never, Self::Never) => Self::Never,
        }
    }
}

/// 打鍵やカーソルの移動から `since_ms` ミリ秒たったときの見え方と、次に描き直す時
#[must_use]
pub fn frame(blinking: CursorBlinking, since_ms: u64) -> (CursorFrame, Redraw) {
    if blinking == CursorBlinking::Solid {
        return (CursorFrame::VISIBLE, Redraw::Never);
    }
    let Some(t) = since_ms.checked_sub(HOLD_MS) else {
        return (CursorFrame::VISIBLE, Redraw::After(HOLD_MS - since_ms));
    };
    // 点滅し終えた。ちょうど見えている側に戻った所なので、そのまま見せておく
    if t >= BLINKING_MS {
        return (CursorFrame::VISIBLE, Redraw::Never);
    }
    let fade_end = match blinking {
        CursorBlinking::Blink => {
            // 見えている時間のあとなので、消えるところから始める
            let hidden = (t / HALF_CYCLE_MS).is_multiple_of(2);
            let frame = if hidden {
                CursorFrame::HIDDEN
            } else {
                CursorFrame::VISIBLE
            };
            return (frame, Redraw::After(HALF_CYCLE_MS - t % HALF_CYCLE_MS));
        }
        CursorBlinking::Smooth => 60,
        CursorBlinking::Phase => 90,
        CursorBlinking::Expand => 80,
        CursorBlinking::Solid => return (CursorFrame::VISIBLE, Redraw::Never),
    };
    let value = fade(progress(t), ratio(fade_end, 100));
    let frame = if blinking == CursorBlinking::Expand {
        CursorFrame {
            opacity: 1.0,
            scale: value,
        }
    } else {
        CursorFrame {
            opacity: value,
            scale: 1.0,
        }
    };
    (frame, fading_redraw(t, fade_end))
}

/// 少しずつ変わる点滅（行きの `fade_end` % で消えきる）で、点滅を始めてから `t` ミリ秒たったときに次に描き直す時:
/// 見えたまま（行きの最初の 20% と、帰りの最後の 20%）と消えたままの間は、次に変わり始める時。変わっている間は
/// 毎フレーム
fn fading_redraw(t: u64, fade_end: u64) -> Redraw {
    let cycle = HALF_CYCLE_MS * 2;
    let at = t % cycle;
    let start = HALF_CYCLE_MS / 5;
    let hidden = HALF_CYCLE_MS * fade_end / 100;
    if at < start {
        Redraw::After(start - at)
    } else if (hidden..cycle - hidden).contains(&at) {
        Redraw::After(cycle - hidden - at)
    } else if at >= cycle - start {
        // 次の行きの最初の 20% まで見えたまま（点滅し終えるなら、そこまで）
        Redraw::After((cycle + start - at).min(BLINKING_MS - t))
    } else {
        Redraw::EveryFrame
    }
}

/// 行き帰りの中の位置（0 で見えている側、1 で消えている側）
fn progress(t: u64) -> f32 {
    let at = t % (HALF_CYCLE_MS * 2);
    let forward = if at < HALF_CYCLE_MS {
        at
    } else {
        HALF_CYCLE_MS * 2 - at
    };
    ratio(forward, HALF_CYCLE_MS)
}

/// 位置 `p` での値。最初の 20% は 1、`end` から先は 0、その間は ease-in-out で下がる
fn fade(p: f32, end: f32) -> f32 {
    const START: f32 = 0.2;
    if p <= START {
        1.0
    } else if p >= end {
        0.0
    } else {
        1.0 - ease_in_out((p - START) / (end - START))
    }
}

/// CSS の `ease-in-out`（`cubic-bezier(0.42, 0, 0.58, 1)`）。`x` は 0 以上 1 以下
fn ease_in_out(x: f32) -> f32 {
    // 曲線のパラメータ s で x(s) = x になるものを二分法で探し、y(s) を返す
    let bezier = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = f32::midpoint(low, high);
        if bezier(0.42, 0.58, mid) < x {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier(0.0, 1.0, f32::midpoint(low, high)).clamp(0.0, 1.0)
}

/// `part / whole`（ミリ秒どうし。1 秒前後の値なので f32 で足りる）
fn ratio(part: u64, whole: u64) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "1 秒前後のミリ秒は f32 で正確に表せる"
    )]
    let (part, whole) = (part as f32, whole as f32);
    part / whole
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ANIMATED: [CursorBlinking; 3] = [
        CursorBlinking::Smooth,
        CursorBlinking::Phase,
        CursorBlinking::Expand,
    ];

    /// 点滅するもの
    const BLINKING: [CursorBlinking; 4] = [
        CursorBlinking::Blink,
        CursorBlinking::Smooth,
        CursorBlinking::Phase,
        CursorBlinking::Expand,
    ];

    const ALL: [CursorBlinking; 5] = [
        CursorBlinking::Blink,
        CursorBlinking::Smooth,
        CursorBlinking::Phase,
        CursorBlinking::Expand,
        CursorBlinking::Solid,
    ];

    #[test]
    fn stays_visible_right_after_activity() {
        for blinking in ANIMATED.into_iter().chain([CursorBlinking::Blink]) {
            assert_eq!(
                frame(blinking, 0),
                (CursorFrame::VISIBLE, Redraw::After(HOLD_MS))
            );
            assert_eq!(
                frame(blinking, 300),
                (CursorFrame::VISIBLE, Redraw::After(200))
            );
        }
    }

    #[test]
    fn hidden_when_transparent_or_shrunk() {
        assert!(CursorFrame::HIDDEN.is_hidden());
        assert!(!CursorFrame::VISIBLE.is_hidden());
        let shrunk = CursorFrame {
            scale: 0.0,
            ..CursorFrame::VISIBLE
        };
        assert!(shrunk.is_hidden());
    }

    #[test]
    fn solid_never_changes() {
        assert_eq!(
            frame(CursorBlinking::Solid, 12_345),
            (CursorFrame::VISIBLE, Redraw::Never)
        );
    }

    #[test]
    fn blink_hides_then_shows_every_half_cycle() {
        let at = |ms| frame(CursorBlinking::Blink, HOLD_MS + ms);
        assert_eq!(at(0), (CursorFrame::HIDDEN, Redraw::After(500)));
        assert_eq!(at(499), (CursorFrame::HIDDEN, Redraw::After(1)));
        assert_eq!(at(500), (CursorFrame::VISIBLE, Redraw::After(500)));
        assert_eq!(at(1000), (CursorFrame::HIDDEN, Redraw::After(500)));
    }

    #[test]
    fn expand_shrinks_to_nothing_and_grows_back() {
        let scale = |ms| frame(CursorBlinking::Expand, HOLD_MS + ms).0.scale;
        assert!((scale(0) - 1.0).abs() < f32::EPSILON);
        assert!(
            (scale(100) - 1.0).abs() < f32::EPSILON,
            "最初の 20% は縮まない"
        );
        // 縮み始め（20%）と消えきる所（80%）の真ん中で半分
        assert!((scale(250) - 0.5).abs() < 1e-3, "{}", scale(250));
        assert!(scale(175) > 0.5 && scale(175) < 1.0);
        assert!(scale(400).abs() < f32::EPSILON, "80% で消えきる");
        assert!(scale(500).abs() < f32::EPSILON);
        assert!((scale(1000) - 1.0).abs() < f32::EPSILON, "帰りで戻る");
        assert_eq!(
            frame(CursorBlinking::Expand, HOLD_MS + 250).1,
            Redraw::EveryFrame
        );
        assert!(
            (frame(CursorBlinking::Expand, HOLD_MS + 250).0.opacity - 1.0).abs() < f32::EPSILON
        );
    }

    #[test]
    fn smooth_fades_earlier_than_phase() {
        let opacity = |blinking, ms| frame(blinking, HOLD_MS + ms).0.opacity;
        assert!(opacity(CursorBlinking::Smooth, 300).abs() < f32::EPSILON);
        assert!(opacity(CursorBlinking::Phase, 300) > 0.0);
        assert!(opacity(CursorBlinking::Phase, 450).abs() < f32::EPSILON);
    }

    /// 動かないまま決めた回数だけ点滅したら、見せたままにして描き直さない（何もしていない間、画面を描き続けない）
    #[test]
    fn stops_visible_after_blinking_for_a_while() {
        for blinking in BLINKING {
            for since in [HOLD_MS + BLINKING_MS, HOLD_MS + BLINKING_MS + 250, u64::MAX] {
                assert_eq!(
                    frame(blinking, since),
                    (CursorFrame::VISIBLE, Redraw::Never),
                    "{blinking:?} {since}"
                );
            }
        }
    }

    /// 止まる直前は見えている側にいる（止まるときに、消えていたカーソルが急に出ない）。止まる時まで待って描き直す
    #[test]
    fn the_last_blink_ends_visible() {
        let last = HOLD_MS + BLINKING_MS - 1;
        for blinking in BLINKING {
            assert_eq!(
                frame(blinking, last),
                (CursorFrame::VISIBLE, Redraw::After(1)),
                "{blinking:?}"
            );
        }
    }

    /// 少しずつ変わる点滅は、変わっている間だけ毎フレーム描き直し、見えたまま・消えたままの間は次に変わり始める
    /// 時まで待つ
    #[test]
    fn fading_redraws_only_while_changing() {
        let at = |ms| frame(CursorBlinking::Smooth, HOLD_MS + ms);
        assert_eq!(at(0), (CursorFrame::VISIBLE, Redraw::After(100)));
        assert_eq!(at(150).1, Redraw::EveryFrame);
        // 行きの 60%（300 ms）で消えきり、帰りの 60%（700 ms）まで消えたまま
        assert_eq!(at(300), (CursorFrame::HIDDEN, Redraw::After(400)));
        assert_eq!(at(650), (CursorFrame::HIDDEN, Redraw::After(50)));
        assert_eq!(at(800).1, Redraw::EveryFrame);
        // 帰りの最後の 20%（900 ms から）と、次の行きの最初の 20% は見えたまま
        assert_eq!(at(900), (CursorFrame::VISIBLE, Redraw::After(200)));
    }

    proptest! {
        /// 待つと決めた間は、見え方が変わらない（待っている間に変わる所を描き落とさない）
        #[test]
        fn nothing_changes_while_waiting(since in 0u64..HOLD_MS + BLINKING_MS, index in 0usize..4) {
            let blinking = BLINKING[index];
            let (now, redraw) = frame(blinking, since);
            if let Redraw::After(ms) = redraw {
                for later in since..since + ms {
                    prop_assert_eq!(frame(blinking, later).0, now, "{:?} {} {}", blinking, since, later);
                }
            }
        }
    }

    /// 2 つの描き直す時をまとめると、早いほうになる（毎フレームがいちばん早く、描き直さないがいちばん遅い）
    #[test]
    fn the_sooner_redraw_wins() {
        assert_eq!(
            Redraw::After(300).sooner(Redraw::After(100)),
            Redraw::After(100)
        );
        assert_eq!(
            Redraw::After(300).sooner(Redraw::EveryFrame),
            Redraw::EveryFrame
        );
        assert_eq!(Redraw::Never.sooner(Redraw::After(300)), Redraw::After(300));
        assert_eq!(Redraw::EveryFrame.sooner(Redraw::Never), Redraw::EveryFrame);
        assert_eq!(Redraw::Never.sooner(Redraw::Never), Redraw::Never);
    }

    #[test]
    fn ease_in_out_is_symmetric_and_fixed_at_ends() {
        assert!(ease_in_out(0.0).abs() < 1e-3);
        assert!((ease_in_out(1.0) - 1.0).abs() < 1e-3);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-3);
        assert!((ease_in_out(0.25) + ease_in_out(0.75) - 1.0).abs() < 1e-3);
    }

    proptest! {
        /// 見え方はいつも 0 以上 1 以下で、帰りは行きをなぞる
        #[test]
        fn frames_stay_in_range_and_return_mirrors_fade(since in 0u64..100_000, index in 0usize..3) {
            let blinking = ANIMATED[index];
            let (now, _) = frame(blinking, since);
            prop_assert!((0.0..=1.0).contains(&now.opacity));
            prop_assert!((0.0..=1.0).contains(&now.scale));
            let t = since % (HALF_CYCLE_MS * 2);
            let going = frame(blinking, HOLD_MS + t).0;
            let coming = frame(blinking, HOLD_MS + (HALF_CYCLE_MS * 2 - t) % (HALF_CYCLE_MS * 2)).0;
            prop_assert!((going.opacity - coming.opacity).abs() < 1e-4);
            prop_assert!((going.scale - coming.scale).abs() < 1e-4);
        }

        /// 描き直さなくなるのは、見えているときだけ（消えたまま止まらない）。待つなら 1 ミリ秒以上で、切り替わりの間隔まで。
        /// 点滅している間の時刻を多めに、どんな大きさの時刻も見る
        #[test]
        fn never_stops_while_hidden(
            since in prop_oneof![0u64..HOLD_MS + BLINKING_MS + 1_000, any::<u64>()],
            index in 0usize..5,
        ) {
            match frame(ALL[index], since) {
                (now, Redraw::Never) => prop_assert_eq!(now, CursorFrame::VISIBLE),
                (_, Redraw::After(ms)) => {
                    prop_assert!((1..=HOLD_MS.max(HALF_CYCLE_MS)).contains(&ms), "{}", ms);
                }
                (_, Redraw::EveryFrame) => {}
            }
        }

        /// 点滅は終わる: 止めの時間と点滅の時間を過ぎたら、いつ見ても見せたままで描き直さない
        #[test]
        fn blinking_ends(past in 0u64..10_000_000, index in 0usize..4) {
            prop_assert_eq!(
                frame(BLINKING[index], HOLD_MS + BLINKING_MS + past),
                (CursorFrame::VISIBLE, Redraw::Never)
            );
        }

        /// 点滅している間は、いつか描き直す（見え方が変わるのに、描き直しを仕掛けずに止まらない）
        #[test]
        fn keeps_redrawing_while_blinking(since in 0u64..HOLD_MS + BLINKING_MS, index in 0usize..4) {
            prop_assert_ne!(frame(BLINKING[index], since).1, Redraw::Never);
        }
    }
}
