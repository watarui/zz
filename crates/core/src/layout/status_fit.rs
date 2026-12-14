//! 狭いウインドウのステータスバーに、何をどこまで出すか（収め方）。
//!
//! ボタン（読み取り専用・折り返し・言語・改行コード・文字コード）と、モード表示・位置は縮めない。押せる所が
//! ウインドウの外へ出ないようにするため。幅が足りなければ、要るものの少ない順に、キーガイドの案内を隠す →
//! 通知メッセージを `…` で切り詰める。
//!
//! 選択の要約は、ここでは数えない。Shell の配置で、ほかを置いて残った幅に収まるだけ出す（いちばん先に縮む）。
//!
//! 幅はどれも論理ピクセル。測るのは Shell で、ここは測った幅から決めるだけ。

/// ステータスバーの幅と、項目の幅（どれも論理ピクセル）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusWidths {
    /// ステータスバー全体の幅
    pub bar: f32,
    /// 縮めない物の幅の和。項目の間とバーの右端の余白を含み、キーガイドの案内を出さない形で数える
    pub fixed: f32,
    /// 通知メッセージ（打ちかけのキーを含む、モード表示の右の文）を切り詰めずに描いた幅
    pub notice: f32,
    /// キーガイドの案内を出すと増える幅（案内を出さないタブでは `None`）
    pub key_guide_hint: Option<f32>,
}

/// キーガイドの案内を出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintFit {
    Shown,
    /// 出さない（幅が足りない。案内を出さないタブも）
    Hidden,
}

/// 通知メッセージの描き方
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextFit {
    /// 切り詰めずに描く
    Whole,
    /// この幅（論理ピクセル）に切り詰めて、終わりを `…` にする（0 なら何も見えない）
    Truncated(f32),
}

/// ステータスバーの収め方
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusFit {
    pub key_guide_hint: HintFit,
    pub notice: TextFit,
}

impl StatusFit {
    /// 全部を出す（幅をまだ測っていないとき）
    pub const WHOLE: Self = Self {
        key_guide_hint: HintFit::Shown,
        notice: TextFit::Whole,
    };
}

/// 幅に収まるように、キーガイドの案内を隠す → 通知メッセージを切り詰める、の順で減らした収め方。縮めない物だけで
/// 幅を超えるときは、案内を隠して 0 に切り詰める（縮めない物ははみ出す）
#[must_use]
pub fn status_fit(widths: StatusWidths) -> StatusFit {
    let room = (widths.bar - widths.fixed).max(0.0);
    if let Some(hint) = widths.key_guide_hint
        && widths.notice + hint <= room
    {
        return StatusFit::WHOLE;
    }
    StatusFit {
        key_guide_hint: HintFit::Hidden,
        notice: text_fit(widths.notice, room),
    }
}

/// 幅 `natural` の文を、幅 `room` に描く描き方
fn text_fit(natural: f32, room: f32) -> TextFit {
    if natural <= room {
        TextFit::Whole
    } else {
        TextFit::Truncated(room)
    }
}

impl TextFit {
    /// 描く幅（切り詰めないなら `natural`）
    #[must_use]
    pub fn width(self, natural: f32) -> f32 {
        self.limit().unwrap_or(natural)
    }

    /// 切り詰める幅（切り詰めないなら `None`）
    #[must_use]
    pub fn limit(self) -> Option<f32> {
        match self {
            Self::Whole => None,
            Self::Truncated(width) => Some(width),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// 縮めない物 100・通知メッセージ 50・キーガイドの案内 30 のバー
    fn widths(bar: f32) -> StatusWidths {
        StatusWidths {
            bar,
            fixed: 100.0,
            notice: 50.0,
            key_guide_hint: Some(30.0),
        }
    }

    #[test]
    fn a_wide_bar_shows_everything_whole() {
        assert_eq!(status_fit(widths(180.0)), StatusFit::WHOLE);
        assert_eq!(status_fit(widths(1000.0)), StatusFit::WHOLE);
    }

    #[test]
    fn the_key_guide_hint_is_hidden_first() {
        for bar in [179.0, 150.0] {
            assert_eq!(
                status_fit(widths(bar)),
                StatusFit {
                    key_guide_hint: HintFit::Hidden,
                    notice: TextFit::Whole,
                },
                "{bar}"
            );
        }
    }

    #[test]
    fn the_notice_is_truncated_after_the_hint_is_hidden() {
        assert_eq!(
            status_fit(widths(140.0)),
            StatusFit {
                key_guide_hint: HintFit::Hidden,
                notice: TextFit::Truncated(40.0),
            }
        );
        // 縮めない物だけで幅を超えても、残りの幅は負にしない
        assert_eq!(
            status_fit(widths(80.0)),
            StatusFit {
                key_guide_hint: HintFit::Hidden,
                notice: TextFit::Truncated(0.0),
            }
        );
    }

    /// 通知メッセージがなければ、切り詰めない（幅 0 のまま）
    #[test]
    fn an_empty_notice_is_never_truncated() {
        let fit = status_fit(StatusWidths {
            bar: 50.0,
            fixed: 100.0,
            notice: 0.0,
            key_guide_hint: Some(30.0),
        });
        assert_eq!(
            fit,
            StatusFit {
                key_guide_hint: HintFit::Hidden,
                notice: TextFit::Whole,
            }
        );
    }

    /// 案内を出さないタブでは、案内の分を数えない
    #[test]
    fn a_tab_without_the_hint_uses_the_whole_room_for_the_notice() {
        let fit = status_fit(StatusWidths {
            key_guide_hint: None,
            ..widths(150.0)
        });
        assert_eq!(fit.notice, TextFit::Whole);
        assert_eq!(fit.key_guide_hint, HintFit::Hidden);
    }

    /// 出したものの幅の和
    fn used(widths: StatusWidths, fit: StatusFit) -> f32 {
        let hint = match fit.key_guide_hint {
            HintFit::Shown => widths.key_guide_hint.unwrap_or(0.0),
            HintFit::Hidden => 0.0,
        };
        widths.fixed + fit.notice.width(widths.notice) + hint
    }

    fn any_widths() -> impl Strategy<Value = StatusWidths> {
        (
            0u16..800,
            0u16..400,
            0u16..300,
            proptest::option::of(1u16..100),
        )
            .prop_map(|(bar, fixed, notice, hint)| StatusWidths {
                bar: f32::from(bar),
                fixed: f32::from(fixed),
                notice: f32::from(notice),
                key_guide_hint: hint.map(f32::from),
            })
    }

    proptest! {
        /// 縮めない物が収まるなら、出したもの全部がバーに収まる
        #[test]
        fn what_is_shown_fits_in_the_bar(widths in any_widths()) {
            prop_assume!(widths.fixed <= widths.bar);
            let fit = status_fit(widths);
            prop_assert!(used(widths, fit) <= widths.bar, "{widths:?} {fit:?}");
        }

        /// 決めた順に減らす: 案内を出すなら通知メッセージは切り詰めない
        #[test]
        fn items_are_given_up_in_order(widths in any_widths()) {
            let fit = status_fit(widths);
            if fit.key_guide_hint == HintFit::Shown {
                prop_assert_eq!(fit, StatusFit::WHOLE);
            }
            if let TextFit::Truncated(_) = fit.notice {
                prop_assert_eq!(fit.key_guide_hint, HintFit::Hidden);
            }
        }

        /// 減らしすぎない: 案内を隠したのは、出すと収まらないとき。切り詰めた文は、残りの幅を使い切る
        #[test]
        fn nothing_is_given_up_without_need(widths in any_widths()) {
            prop_assume!(widths.fixed <= widths.bar);
            let fit = status_fit(widths);
            let room = widths.bar - widths.fixed;
            if let (Some(hint), HintFit::Hidden) = (widths.key_guide_hint, fit.key_guide_hint) {
                prop_assert!(widths.notice + hint > room);
            }
            if matches!(fit.notice, TextFit::Truncated(_)) {
                prop_assert!((used(widths, fit) - widths.bar).abs() < 1e-3, "{widths:?} {fit:?}");
            }
        }

        /// バーを広げても、出すものは減らない
        #[test]
        fn a_wider_bar_shows_no_less(widths in any_widths(), more in 0u16..200) {
            let narrow = status_fit(widths);
            let wide = status_fit(StatusWidths { bar: widths.bar + f32::from(more), ..widths });
            prop_assert!(used(widths, wide) >= used(widths, narrow), "{narrow:?} {wide:?}");
        }
    }
}
