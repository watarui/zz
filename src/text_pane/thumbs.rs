//! スクロールバーのつまみの出し方: 縦と横のつまみごとに、Core の `ThumbFade` に起きたことと時刻を渡す。
//!
//! いつ出していつ消すか（濃さと次に描き直す時）は Core の `layout::thumb_fade` が決める。ここは、どちらのつまみに
//! 起きたことかを振り分け、2 本の濃さと描き直す時をまとめる。

use std::time::Instant;

use zz_core::layout::cursor::Redraw;
use zz_core::layout::thumb_fade::{Grab, Hover, ThumbFade};

/// どちらのスクロールバーか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bar {
    /// 右の縦のスクロールバー
    Vertical,
    /// 下の横のスクロールバー（折り返さないときだけ）
    Sideways,
}

/// 縦と横のつまみの出し方
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Thumbs {
    vertical: ThumbFade,
    sideways: ThumbFade,
}

/// 縦と横のつまみの濃さ（0 以上 1 以下。0 は描かない）
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ThumbLooks {
    pub(super) vertical: f32,
    pub(super) sideways: f32,
}

impl ThumbLooks {
    /// どちらのつまみも描かない（スクロールバーを持たない画面）
    pub(super) const HIDDEN: Self = Self {
        vertical: 0.0,
        sideways: 0.0,
    };
}

impl Thumbs {
    fn fade(&mut self, bar: Bar) -> &mut ThumbFade {
        match bar {
            Bar::Vertical => &mut self.vertical,
            Bar::Sideways => &mut self.sideways,
        }
    }

    /// `now` に、`bar` のほうへスクロールした
    pub(super) fn scrolled(&mut self, bar: Bar, now: Instant) {
        self.fade(bar).scrolled(now);
    }

    /// `now` に、マウスが溝 `over` の上に来た（`None` はどちらの溝の上でもない）。変わったら `true`
    pub(super) fn hover(&mut self, over: Option<Bar>, now: Instant) -> bool {
        let before = *self;
        for bar in [Bar::Vertical, Bar::Sideways] {
            let hover = if over == Some(bar) {
                Hover::Over
            } else {
                Hover::Away
            };
            self.fade(bar).hover(hover, now);
        }
        *self != before
    }

    /// `now` に、`bar` のつまみを引き始めた・離した
    pub(super) fn grab(&mut self, bar: Bar, grab: Grab, now: Instant) {
        self.fade(bar).grab(grab, now);
    }

    /// `now` の 2 本の濃さと、次に描き直す時（早いほう）
    pub(super) fn look(&self, now: Instant) -> (ThumbLooks, Redraw) {
        let (vertical, vertical_redraw) = self.vertical.look(now);
        let (sideways, sideways_redraw) = self.sideways.look(now);
        (
            ThumbLooks { vertical, sideways },
            vertical_redraw.sooner(sideways_redraw),
        )
    }
}
