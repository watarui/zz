//! スクロールバーのつまみの出し方（[`ThumbFade`]。縦と横のつまみで 1 つずつ持つ）。時刻は Shell が渡す（ここは時計を
//! 読まない）。
//!
//! - つまみは、スクロールしたとき・溝にマウスを乗せている間・つまみを引いている間に出す。
//! - 最後に動いてから（スクロールした・溝からマウスを離した・つまみを離した）[`SHOWN`] は見せたままにし、そこから
//!   [`FADING`] かけて薄くして消す。
//! - 開いてから 1 度も動いていなければ出さない。
//! - 毎フレーム描き直すのは、薄くなっている間だけ。見せたままの間は薄くなり始める時を返し、押さえている間と消えた
//!   あとは描き直さない（何もしていない間に、画面を描き続けない）。

use std::time::{Duration, Instant};

use super::cursor::Redraw;

/// 最後に動いてから、つまみを見せたままにする時間
pub const SHOWN: Duration = Duration::from_secs(2);

/// つまみを薄くして消すのにかける時間
pub const FADING: Duration = Duration::from_millis(500);

/// マウスを溝に乗せているか
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hover {
    Over,
    #[default]
    Away,
}

/// つまみを引いているか
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Grab {
    Dragging,
    #[default]
    Released,
}

/// つまみ 1 本の出し方。溝にマウスを乗せているかと、つまみを引いているかは別に持つ（引いたまま溝の外へ出ても、
/// 溝の上で離しても、見せたままにするため）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThumbFade {
    hover: Hover,
    grab: Grab,
    /// 最後に動いた時（スクロールした・溝からマウスを離した・つまみを離した）。まだ動いていなければ `None`
    moved: Option<Instant>,
}

impl ThumbFade {
    /// `now` にスクロールした
    pub fn scrolled(&mut self, now: Instant) {
        self.moved = Some(now);
    }

    /// `now` に、マウスを溝に乗せているかが `hover` になった（溝から離したら、そこから数え直す）
    pub fn hover(&mut self, hover: Hover, now: Instant) {
        if self.hover == Hover::Over && hover == Hover::Away {
            self.moved = Some(now);
        }
        self.hover = hover;
    }

    /// `now` に、つまみを引いているかが `grab` になった（離したら、そこから数え直す）
    pub fn grab(&mut self, grab: Grab, now: Instant) {
        if self.grab == Grab::Dragging && grab == Grab::Released {
            self.moved = Some(now);
        }
        self.grab = grab;
    }

    /// `now` のつまみの濃さ（0 以上 1 以下。0 は描かない）と、次に描き直す時
    #[must_use]
    pub fn look(&self, now: Instant) -> (f32, Redraw) {
        if self.hover == Hover::Over || self.grab == Grab::Dragging {
            return (1.0, Redraw::Never);
        }
        let Some(moved) = self.moved else {
            return (0.0, Redraw::Never);
        };
        let since = now.saturating_duration_since(moved);
        if since < SHOWN {
            return (1.0, Redraw::After(ceil_millis(SHOWN.saturating_sub(since))));
        }
        let fading = since.saturating_sub(SHOWN);
        if fading < FADING {
            let left = 1.0 - fading.as_secs_f32() / FADING.as_secs_f32();
            (left.clamp(0.0, 1.0), Redraw::EveryFrame)
        } else {
            (0.0, Redraw::Never)
        }
    }
}

/// `duration` をミリ秒に切り上げる（1 ミリ秒に満たない残りを 0 にすると、同じ時刻に描き直しを頼み続けるため）
fn ceil_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    /// 開いてから動いていないつまみは出さず、描き直さない
    #[test]
    fn a_new_thumb_is_hidden() {
        let start = Instant::now();
        assert_eq!(ThumbFade::default().look(start), (0.0, Redraw::Never));
        assert_eq!(
            ThumbFade::default().look(at(start, 60_000)),
            (0.0, Redraw::Never)
        );
    }

    /// スクロールしたら 2 秒は見せたままにし、薄くなり始める時に描き直す
    #[test]
    fn scrolling_shows_the_thumb_for_two_seconds() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.scrolled(start);
        assert_eq!(thumb.look(start), (1.0, Redraw::After(2_000)));
        assert_eq!(thumb.look(at(start, 1_500)), (1.0, Redraw::After(500)));
        // 1 ミリ秒に満たない残りは 1 ミリ秒にする
        let almost = start + Duration::from_micros(1_999_700);
        assert_eq!(thumb.look(almost), (1.0, Redraw::After(1)));
    }

    /// 2 秒たったら 0.5 秒かけて薄くし（その間は毎フレーム描き直す）、消えたら描き直さない
    #[test]
    fn the_thumb_fades_out_over_half_a_second() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.scrolled(start);
        assert_eq!(thumb.look(at(start, 2_000)), (1.0, Redraw::EveryFrame));
        let (opacity, redraw) = thumb.look(at(start, 2_250));
        assert!((opacity - 0.5).abs() < 1e-3, "{opacity}");
        assert_eq!(redraw, Redraw::EveryFrame);
        assert_eq!(thumb.look(at(start, 2_500)), (0.0, Redraw::Never));
        assert_eq!(thumb.look(at(start, 60_000)), (0.0, Redraw::Never));
    }

    /// 動いたら、そこから数え直す（薄くなっている途中や消えたあとでも、また出す）
    #[test]
    fn scrolling_again_shows_the_thumb_again() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.scrolled(start);
        thumb.scrolled(at(start, 2_250));
        assert_eq!(thumb.look(at(start, 2_250)), (1.0, Redraw::After(2_000)));
        thumb.scrolled(at(start, 9_000));
        assert_eq!(thumb.look(at(start, 10_000)), (1.0, Redraw::After(1_000)));
    }

    /// 溝にマウスを乗せている間は、スクロールしていなくても見せたままにし、描き直さない。離したら、そこから 2 秒
    /// 見せてから薄くする
    #[test]
    fn hovering_the_track_keeps_the_thumb_shown() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.hover(Hover::Over, start);
        assert_eq!(thumb.look(start), (1.0, Redraw::Never));
        assert_eq!(thumb.look(at(start, 10_000)), (1.0, Redraw::Never));
        thumb.hover(Hover::Away, at(start, 10_000));
        assert_eq!(thumb.look(at(start, 11_000)), (1.0, Redraw::After(1_000)));
        assert_eq!(thumb.look(at(start, 12_500)), (0.0, Redraw::Never));
    }

    /// 溝から離れたままなら、離れたことを何度伝えても数え直さない
    #[test]
    fn staying_away_does_not_restart_the_count() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.scrolled(start);
        thumb.hover(Hover::Away, at(start, 1_000));
        assert_eq!(thumb.look(at(start, 1_000)), (1.0, Redraw::After(1_000)));
        let mut fresh = ThumbFade::default();
        fresh.hover(Hover::Away, start);
        assert_eq!(fresh.look(start), (0.0, Redraw::Never));
    }

    /// つまみを引いている間は、溝の外へ出ても見せたままにする。離したら、そこから 2 秒見せてから薄くする
    #[test]
    fn dragging_keeps_the_thumb_shown() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.hover(Hover::Over, start);
        thumb.grab(Grab::Dragging, start);
        thumb.hover(Hover::Away, at(start, 500));
        assert_eq!(thumb.look(at(start, 5_000)), (1.0, Redraw::Never));
        thumb.grab(Grab::Released, at(start, 5_000));
        assert_eq!(thumb.look(at(start, 6_000)), (1.0, Redraw::After(1_000)));
        assert_eq!(thumb.look(at(start, 7_500)), (0.0, Redraw::Never));
    }

    /// 溝の上でつまみを離したら、マウスを乗せている間は見せたまま
    #[test]
    fn releasing_over_the_track_keeps_the_thumb_shown() {
        let start = Instant::now();
        let mut thumb = ThumbFade::default();
        thumb.hover(Hover::Over, start);
        thumb.grab(Grab::Dragging, start);
        thumb.grab(Grab::Released, at(start, 1_000));
        assert_eq!(thumb.look(at(start, 9_000)), (1.0, Redraw::Never));
    }

    /// 起きたこと 1 つ: スクロールした・溝に乗せた・溝から離した・つまみを引いた・離した
    #[derive(Debug, Clone, Copy)]
    enum Happened {
        Scrolled,
        Hover(Hover),
        Grab(Grab),
    }

    fn any_event() -> impl Strategy<Value = Happened> {
        prop_oneof![
            Just(Happened::Scrolled),
            Just(Happened::Hover(Hover::Over)),
            Just(Happened::Hover(Hover::Away)),
            Just(Happened::Grab(Grab::Dragging)),
            Just(Happened::Grab(Grab::Released)),
        ]
    }

    /// 起きたことの列（間を空けて）を当てたつまみ
    fn after(events: &[(Happened, u64)], start: Instant) -> (ThumbFade, Instant) {
        let mut thumb = ThumbFade::default();
        let mut now = start;
        for &(event, gap) in events {
            now += Duration::from_millis(gap);
            match event {
                Happened::Scrolled => thumb.scrolled(now),
                Happened::Hover(hover) => thumb.hover(hover, now),
                Happened::Grab(grab) => thumb.grab(grab, now),
            }
        }
        (thumb, now)
    }

    proptest! {
        /// 濃さはいつも 0 以上 1 以下。描き直さないのは、見せたまま押さえているときか、消えているときだけ（薄くなる
        /// 途中や、これから薄くなるのに止まらない）。待つと決めた間は濃さが変わらない
        #[test]
        fn the_look_waits_only_while_nothing_changes(
            events in proptest::collection::vec((any_event(), 0u64..3_000), 0..8),
            later in 0u64..4_000,
        ) {
            let start = Instant::now();
            let (thumb, now) = after(&events, start);
            let now = now + Duration::from_millis(later);
            let (opacity, redraw) = thumb.look(now);
            prop_assert!((0.0..=1.0).contains(&opacity));
            match redraw {
                Redraw::Never => {
                    prop_assert!(opacity <= 0.0 || opacity >= 1.0, "{}", opacity);
                    let much_later = now + Duration::from_secs(3_600);
                    prop_assert_eq!(thumb.look(much_later).0.to_bits(), opacity.to_bits());
                }
                Redraw::After(ms) => {
                    prop_assert!(ms >= 1);
                    for wait in 0..ms {
                        prop_assert_eq!(thumb.look(now + Duration::from_millis(wait)).0.to_bits(), opacity.to_bits());
                    }
                }
                Redraw::EveryFrame => prop_assert!(opacity > 0.0),
            }
        }

        /// 押さえていなければ、最後に動いてから 2.5 秒で消える
        #[test]
        fn an_unheld_thumb_is_gone_after_the_fade(
            events in proptest::collection::vec((any_event(), 0u64..3_000), 0..8),
            past in 0u64..100_000,
        ) {
            let start = Instant::now();
            let (mut thumb, now) = after(&events, start);
            thumb.hover(Hover::Away, now);
            thumb.grab(Grab::Released, now);
            let gone = now + SHOWN + FADING + Duration::from_millis(past);
            prop_assert_eq!(thumb.look(gone), (0.0, Redraw::Never));
        }
    }
}
