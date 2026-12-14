//! 入力: ホイール・スクロールバー・キーを、Core のスクロール位置（行で持つ `Scroll`）の動きに直す。
//!
//! 受けるのはスクロールだけ（読むだけの画面）。どれだけ動かすか（行の数え方・止まる所・つまみの位置と溝の割合の
//! 対応）は Core が決める。キーとマウスを受けない画面（[`Reach::Nothing`]。パレットのプレビュー）では、何も
//! 登録しない。

use gpui_kit::{
    Bounds, Context, DispatchPhase, Entity, FocusHandle, Hitbox, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, Window,
    px,
};
use zz_core::layout::scroll::Wheel;
use zz_core::layout::view::top_at;

use super::TextPane;

/// スクロールバーの溝の幅（px）
pub(super) const TRACK_WIDTH: f32 = 12.0;

/// 本文の画面が、キーとマウスを受けるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// 何も受けない（パレットのプレビュー）
    Nothing,
    /// スクロールだけを受ける（ホイール・スクロールバー・キー）
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "差分の一覧を本文の画面に替えるまでは、テストだけが使う"
        )
    )]
    Scrolling,
}

/// 入力の状態
pub(super) enum Input {
    Ignored,
    Scrolls(Scrolling),
}

/// スクロールを受ける画面の状態
pub(super) struct Scrolling {
    focus: FocusHandle,
    wheel: Wheel,
    drag: Drag,
}

/// スクロールバーのつまみを引いているか
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Idle,
    /// つまみの上端から `grab` px の所をつかんでいる
    Thumb {
        grab: f32,
    },
}

impl Input {
    pub(super) fn new(reach: Reach, cx: &mut Context<TextPane>) -> Self {
        match reach {
            Reach::Nothing => Self::Ignored,
            Reach::Scrolling => Self::Scrolls(Scrolling {
                focus: cx.focus_handle(),
                wheel: Wheel::default(),
                drag: Drag::Idle,
            }),
        }
    }

    /// スクロールを受けるか
    pub(super) fn scrolls(&self) -> bool {
        matches!(self, Self::Scrolls(_))
    }
}

impl Scrolling {
    pub(super) fn focus(&self) -> &FocusHandle {
        &self.focus
    }
}

/// 画面 `hitbox` の上のマウスを受ける（スクロールを受ける画面だけ。描くときに毎フレーム登録する）
pub(super) fn listen(pane: &Entity<TextPane>, hitbox: &Hitbox, window: &mut Window) {
    let wheel = (pane.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        let (pane, hitbox) = &wheel;
        if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
            pane.update(cx, |pane, cx| pane.wheel(event.delta, cx));
            cx.stop_propagation();
        }
    });
    let press = (pane.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        let (pane, hitbox) = &press;
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && hitbox.is_hovered(window)
            && pane.update(cx, |pane, cx| pane.press_track(event.position, cx))
        {
            cx.stop_propagation();
        }
    });
    let drag = pane.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left) {
            drag.update(cx, |pane, cx| pane.drag_thumb(event.position, cx));
        }
    });
    let release = pane.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            release.update(cx, |pane, _| pane.release_thumb());
        }
    });
}

/// 画面 `bounds` の、スクロールバーの溝
pub(super) fn track(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::from_corners(
        Point::new(bounds.right() - px(TRACK_WIDTH), bounds.top()),
        bounds.bottom_right(),
    )
}

impl TextPane {
    fn scrolling(&mut self) -> Option<&mut Scrolling> {
        match &mut self.input {
            Input::Ignored => None,
            Input::Scrolls(scrolling) => Some(scrolling),
        }
    }

    /// ホイールを `delta` 回した（下へ回すと負。行で数えた量は、この画面の行の高さで px にする）
    fn wheel(&mut self, delta: ScrollDelta, cx: &mut Context<Self>) {
        let Some(drawn) = &self.drawn else {
            return;
        };
        let screen = drawn.screen;
        let delta = delta.pixel_delta(px(screen.line_height));
        let Some(scrolling) = self.scrolling() else {
            return;
        };
        let rows = scrolling
            .wheel
            .rows(-f32::from(delta.y), screen.line_height);
        let scroll = self.scroll.down(rows, &self.text, &self.layout).right(
            -f64::from(f32::from(delta.x)),
            &screen,
            &self.layout,
        );
        self.scroll_to(scroll, cx);
    }

    /// 左のボタンを `position` で押した。スクロールバーの溝の上なら、つまみをつかむ（つまみの外なら、つまみの
    /// 真ん中をそこへ動かしてからつかむ）。つかんだら `true`
    fn press_track(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(drawn) = &self.drawn else {
            return false;
        };
        let track = track(drawn.bounds);
        if !track.contains(&position) {
            return false;
        }
        let length = f32::from(track.size.height);
        let y = f32::from(position.y - track.top());
        let thumb = drawn.list.scrollbar.thumb(length);
        let grab = if thumb.contains(&y) {
            y - thumb.start
        } else {
            (thumb.end - thumb.start) / 2.0
        };
        if let Some(scrolling) = self.scrolling() {
            scrolling.drag = Drag::Thumb { grab };
        }
        self.drag_thumb(position, cx);
        true
    }

    /// つまみをつかんだまま、`position` に動かした
    fn drag_thumb(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Scrolling {
            drag: Drag::Thumb { grab },
            ..
        }) = self.scrolling()
        else {
            return;
        };
        let grab = *grab;
        let Some(drawn) = &self.drawn else {
            return;
        };
        let track = track(drawn.bounds);
        let top = f32::from(position.y - track.top()) - grab;
        let fraction = drawn
            .list
            .scrollbar
            .fraction_at(top, f32::from(track.size.height));
        let top = top_at(&self.text, fraction, &drawn.screen, &self.layout);
        let scroll = zz_core::layout::scroll::Scroll { top, ..self.scroll };
        self.scroll_to(scroll, cx);
    }

    fn release_thumb(&mut self) {
        if let Some(scrolling) = self.scrolling() {
            scrolling.drag = Drag::Idle;
        }
    }

    /// キー: 上下の矢印で画面の行 1 つ、Page Up / Page Down で画面 1 つ分（1 行を残す）送る
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drawn) = &self.drawn else {
            return;
        };
        let modifiers = &event.keystroke.modifiers;
        if modifiers.modified() {
            return;
        }
        let page = drawn.screen.rows().saturating_sub(1).max(1);
        let page = isize::try_from(page).unwrap_or(isize::MAX);
        let rows = match event.keystroke.key.as_str() {
            "down" => 1,
            "up" => -1,
            "pagedown" => page,
            "pageup" => -page,
            _ => return,
        };
        let scroll = self.scroll.down(rows, &self.text, &self.layout);
        self.scroll_to(scroll, cx);
        cx.stop_propagation();
    }

    fn scroll_to(&mut self, scroll: zz_core::layout::scroll::Scroll, cx: &mut Context<Self>) {
        if scroll != self.scroll {
            self.scroll = scroll;
            cx.notify();
        }
    }
}
