//! 入力: ホイール・スクロールバー・キーを、Core のスクロール位置（行で持つ `Scroll`）の動きに直す。スクロールバーは、
//! 右の縦のものと、折り返さないときの下の横のもの（Core の `SidewaysBar`）。溝にマウスを乗せたこと・つまみを引いた
//! ことは、つまみの出し方（[`super::thumbs`]）に伝える。
//!
//! ここが受けるのはスクロールだけ（編集するタブのキーは、持ち主のタブが受ける）。どれだけ動かすか（行の数え方・止まる所・つまみの位置と溝の割合の
//! 対応）は Core が決める。編集するタブの画面（[`Reach::Editing`]）は、本文の上で押した・引いたテキストの位置と、
//! 行番号の左の帯の変更箇所の印を押したことを持ち主に伝え（[`PaneEvent`]）、選択と押した印の扱いは持ち主が決める。ホイールだけを受ける画面（[`Reach::Wheel`]。パレットのプレビュー）は、キー・クリック・
//! フォーカスを受けず、つまみも描かない。

use gpui_kit::{
    Bounds, Context, DispatchPhase, Entity, FocusHandle, Hitbox, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, Window, px,
};
use zz_core::app::change_marks::{MarkPress, RowHalf, pressed_row};
use zz_core::layout::scroll::{Scroll, Wheel};
use zz_core::layout::thumb_fade::Grab;
use zz_core::layout::view::{Thumb, top_at};

use super::thumbs::{Bar, Thumbs};
use super::{Drawn, TextPane};

/// スクロールバーの溝の幅（px）
pub(super) const TRACK_WIDTH: f32 = 12.0;

/// 本文の画面が、どの入力でスクロールするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// ホイールだけ（パレットのプレビュー）
    Wheel,
    /// ホイール・スクロールバー・キー
    Scrolling,
    /// 編集するタブ: ホイール・スクロールバーとフォーカス（キーは持ち主のタブが受ける）。カーソルを描く
    Editing,
}

/// 入力の状態
pub(super) enum Input {
    /// ホイールだけを受ける（ホイールの端数）
    Wheel(Wheel),
    Scrolls(Scrolling),
    /// 編集するタブの画面（キーは受けない）
    Edits(Scrolling),
}

/// ホイール・スクロールバー（とキー）を受ける画面の状態
pub(super) struct Scrolling {
    focus: FocusHandle,
    wheel: Wheel,
    drag: Drag,
    /// 縦と横のつまみの出し方
    thumbs: Thumbs,
}

/// スクロールバーのつまみか、本文を引いているか
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    Idle,
    /// スクロールバー `bar` のつまみの頭（縦は上端、横は左端）から `grab` px の所をつかんでいる
    Thumb {
        bar: Bar,
        grab: f32,
    },
    /// 本文の上で押したまま引いている（編集するタブ。選択を広げる）
    Text,
}

/// 編集するタブの画面が、持ち主に伝えること: マウスの操作（位置はテキストの頭からのバイト）・スクロール・変更箇所の
/// 印を押したこと・印の比べる相手を読む頼み
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PaneEvent {
    /// 左のボタンを押した（`clicks` は続けて押した回数、`extend` は Shift を押しながら）
    Pressed {
        at: usize,
        clicks: usize,
        extend: bool,
    },
    /// 押したまま引いた
    Dragged { at: usize },
    /// 本文の上で右のボタンを押した（`position` はウインドウの座標。持ち主が右クリックメニューを出す）
    ContextMenu { position: Point<Pixels> },
    /// 行番号の左の帯の、変更箇所の印を左のボタンで 1 回押した（`press` は当たった印。持ち主が、その印と同じ相手と
    /// 比べる差分のタブを開いてもらう）
    MarkPressed { press: MarkPress },
    /// 行番号の左の帯の、変更箇所の印を右のボタンで押した（`position` はウインドウの座標。持ち主が、押した印の
    /// メニューを出す）
    MarkMenu {
        press: MarkPress,
        position: Point<Pixels>,
    },
    /// いちばん上に見えている行が変わった（描いたときに知らせる。左右に並べた差分の一覧が、相手をそろえる）
    Scrolled,
    /// 変更箇所の印の比べる相手（HEAD の中身）を読んでほしい。持ち主が読み、番号 `ticket` と一緒に
    /// [`TextPane::base_read`](super::TextPane::base_read) で返す
    ReadHead { ticket: u64 },
    /// 変更箇所の印の比べる相手（ディスクの保存済みの中身。保存していない変更を残して戻したタブ）を読んでほしい。
    /// 持ち主が読み、番号 `ticket` と一緒に [`TextPane::base_read`](super::TextPane::base_read) で返す
    ReadSaved { ticket: u64 },
}

impl Input {
    pub(super) fn new(reach: Reach, cx: &mut Context<TextPane>) -> Self {
        match reach {
            Reach::Wheel => Self::Wheel(Wheel::default()),
            Reach::Scrolling => Self::Scrolls(Scrolling::new(cx)),
            Reach::Editing => Self::Edits(Scrolling::new(cx)),
        }
    }

    /// どの入力でスクロールするか
    pub(super) fn reach(&self) -> Reach {
        match self {
            Self::Wheel(_) => Reach::Wheel,
            Self::Scrolls(_) => Reach::Scrolling,
            Self::Edits(_) => Reach::Editing,
        }
    }

    /// つまみの出し方（スクロールバーを持たない、ホイールだけを受ける画面は `None`）
    pub(super) fn thumbs(&mut self) -> Option<&mut Thumbs> {
        match self {
            Self::Wheel(_) => None,
            Self::Scrolls(scrolling) | Self::Edits(scrolling) => Some(&mut scrolling.thumbs),
        }
    }
}

impl Scrolling {
    fn new(cx: &mut Context<TextPane>) -> Self {
        Self {
            focus: cx.focus_handle(),
            wheel: Wheel::default(),
            drag: Drag::Idle,
            thumbs: Thumbs::default(),
        }
    }

    pub(super) fn focus(&self) -> &FocusHandle {
        &self.focus
    }
}

/// 画面 `hitbox` の上のマウスを受ける（描くときに毎フレーム登録する）。ボタンと溝の上のマウスは、スクロールバーを
/// 持つ画面（`reach` が [`Reach::Wheel`] でない）だけが受ける
pub(super) fn listen(pane: &Entity<TextPane>, hitbox: &Hitbox, reach: Reach, window: &mut Window) {
    let wheel = (pane.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        let (pane, hitbox) = &wheel;
        if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
            pane.update(cx, |pane, cx| pane.wheel(event.delta, cx));
            cx.stop_propagation();
        }
    });
    if reach == Reach::Wheel {
        return;
    }
    let press = (pane.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        let (pane, hitbox) = &press;
        if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
            return;
        }
        let taken = match event.button {
            MouseButton::Left => pane.update(cx, |pane, cx| {
                pane.press_track(event.position, cx)
                    || (reach == Reach::Editing
                        && (pane.press_mark(event, window, cx)
                            || pane.press_text(event, window, cx)))
            }),
            MouseButton::Right if reach == Reach::Editing => pane.update(cx, |pane, cx| {
                pane.press_mark(event, window, cx) || pane.press_menu(event.position, window, cx)
            }),
            _ => false,
        };
        if taken {
            cx.stop_propagation();
        }
    });
    let moving = (pane.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        let (pane, hitbox) = &moving;
        if phase != DispatchPhase::Bubble {
            return;
        }
        let over = hitbox.is_hovered(window).then_some(event.position);
        pane.update(cx, |pane, cx| {
            pane.hover(over, cx);
            if event.pressed_button == Some(MouseButton::Left) {
                pane.drag(event.position, cx);
            }
        });
    });
    let leave = pane.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            leave.update(cx, |pane, cx| pane.hover(None, cx));
        }
    });
    let release = pane.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            release.update(cx, TextPane::release_thumb);
        }
    });
}

/// 画面 `bounds` の、縦のスクロールバーの溝（右の端。上から下まで）
pub(super) fn track(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::from_corners(
        Point::new(bounds.right() - px(TRACK_WIDTH), bounds.top()),
        bounds.bottom_right(),
    )
}

/// 画面 `bounds` の、横のスクロールバーの溝（下の端。本文の左端 `text_left` から縦の溝の左まで）
pub(super) fn sideways_track(bounds: Bounds<Pixels>, text_left: Pixels) -> Bounds<Pixels> {
    Bounds::from_corners(
        Point::new(text_left, bounds.bottom() - px(TRACK_WIDTH)),
        Point::new(bounds.right() - px(TRACK_WIDTH), bounds.bottom()),
    )
}

/// 最後に描いた画面 `drawn` の、スクロールバー `bar` の溝の場所とつまみ（横のスクロールバーがなければ `None`）
fn bar_of(drawn: &Drawn, bar: Bar) -> Option<(Bounds<Pixels>, Thumb)> {
    match bar {
        Bar::Vertical => Some((track(drawn.bounds), drawn.list.scrollbar.thumb)),
        Bar::Sideways => drawn.list.sideways.map(|sideways| {
            (
                sideways_track(drawn.bounds, drawn.text_origin.x),
                sideways.thumb,
            )
        }),
    }
}

/// 溝 `track`（スクロールバー `bar` のもの）の頭から `position` までの長さと、溝の長さ（px。縦は上から、横は左から）
fn along(bar: Bar, track: Bounds<Pixels>, position: Point<Pixels>) -> (f32, f32) {
    match bar {
        Bar::Vertical => (
            f32::from(position.y - track.top()),
            f32::from(track.size.height),
        ),
        Bar::Sideways => (
            f32::from(position.x - track.left()),
            f32::from(track.size.width),
        ),
    }
}

impl TextPane {
    fn scrolling(&mut self) -> Option<&mut Scrolling> {
        match &mut self.input {
            Input::Wheel(_) => None,
            Input::Scrolls(scrolling) | Input::Edits(scrolling) => Some(scrolling),
        }
    }

    /// ホイールを `delta` 回した（下へ回すと負。行で数えた量は、この画面の行の高さで px にする）
    fn wheel(&mut self, delta: ScrollDelta, cx: &mut Context<Self>) {
        let Some(drawn) = &self.drawn else {
            return;
        };
        let screen = drawn.screen;
        let delta = delta.pixel_delta(px(screen.line_height));
        let wheel = match &mut self.input {
            Input::Wheel(wheel)
            | Input::Scrolls(Scrolling { wheel, .. })
            | Input::Edits(Scrolling { wheel, .. }) => wheel,
        };
        let rows = wheel.rows(-f32::from(delta.y), screen.line_height);
        let scroll = self.scroll.down(rows, self.lines(), &self.layout).right(
            -f64::from(f32::from(delta.x)),
            &screen,
            &self.layout,
        );
        self.scroll_to(scroll, cx);
    }

    /// `position`（ウインドウの座標）の上にあるスクロールバーの溝（最後に描いた画面で決める。横の溝は、横の
    /// スクロールバーがあるときだけ）
    fn track_at(&self, position: Point<Pixels>) -> Option<Bar> {
        let drawn = self.drawn.as_ref()?;
        [Bar::Vertical, Bar::Sideways]
            .into_iter()
            .find(|&bar| bar_of(drawn, bar).is_some_and(|(track, _)| track.contains(&position)))
    }

    /// 左のボタンを `position` で押した。スクロールバーの溝の上なら、つまみをつかむ（つまみの外なら、つまみの
    /// 真ん中をそこへ動かしてからつかむ。つまみが消えていても同じ）。つかんだら `true`
    fn press_track(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(bar) = self.track_at(position) else {
            return false;
        };
        let Some((track, thumb)) = self.drawn.as_ref().and_then(|drawn| bar_of(drawn, bar)) else {
            return false;
        };
        let (at, length) = along(bar, track, position);
        let span = thumb.span(length);
        let grab = if span.contains(&at) {
            at - span.start
        } else {
            (span.end - span.start) / 2.0
        };
        let now = cx.background_executor().now();
        if let Some(scrolling) = self.scrolling() {
            scrolling.drag = Drag::Thumb { bar, grab };
            scrolling.thumbs.grab(bar, Grab::Dragging, now);
        }
        cx.notify();
        self.drag_thumb(position, cx);
        true
    }

    /// 行番号の左の帯の上を 1 回押した: 押した行に変更箇所の印があれば、持ち主に伝える（左のボタンは押した印、
    /// 右のボタンは印のメニュー。右のボタンは、メニューの項目の Action が持ち主のタブに届くようにフォーカスを取る）。
    /// カーソルも選択も動かさず、引くのも待たない。伝えたら `true`。印のない行・帯の外・2 回目からのクリックは、本文を
    /// 押したのと同じに扱う
    fn press_mark(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.click_count != 1 {
            return false;
        }
        let Some((row, half)) = self.strip_row(event.position) else {
            return false;
        };
        let Some(press) = self.mark_press(row, half) else {
            return false;
        };
        match event.button {
            MouseButton::Left => cx.emit(PaneEvent::MarkPressed { press }),
            MouseButton::Right => {
                if let Some(scrolling) = self.scrolling() {
                    window.focus(&scrolling.focus.clone(), cx);
                }
                let position = event.position;
                cx.emit(PaneEvent::MarkMenu { press, position });
            }
            _ => return false,
        }
        true
    }

    /// `position`（ウインドウの座標）が行番号の左の帯の上なら、その行（0 始まり）と、行の上半分か下半分か（Core の
    /// `Gutter::on_strip`・`pressed_row`。最後に描いた画面で決める）
    pub(super) fn strip_row(&self, position: Point<Pixels>) -> Option<(usize, RowHalf)> {
        let drawn = self.drawn.as_ref()?;
        let x = f32::from(position.x - drawn.bounds.left());
        if !drawn.gutter.on_strip(x) {
            return None;
        }
        let y = f32::from(position.y - drawn.text_origin.y);
        pressed_row(&drawn.list.rows, drawn.screen.line_height, y)
    }

    /// 編集するタブの本文の上で左のボタンを押した: フォーカスを置き、押した所のテキストの位置を持ち主に伝え、
    /// 引くのを待つ。伝えたら `true`
    fn press_text(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.offset_at(event.position) else {
            return false;
        };
        if let Some(scrolling) = self.scrolling() {
            scrolling.drag = Drag::Text;
            window.focus(&scrolling.focus.clone(), cx);
        }
        cx.emit(PaneEvent::Pressed {
            at,
            clicks: event.click_count,
            extend: event.modifiers.shift,
        });
        true
    }

    /// 本文の上（スクロールバーの溝の外）で右のボタンを `position` で押した: フォーカスを取り（メニューの項目の
    /// Action が持ち主のタブに届くように）、持ち主に伝える。伝えたら `true`
    fn press_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.drawn.is_none() || self.track_at(position).is_some() {
            return false;
        }
        if let Some(scrolling) = self.scrolling() {
            window.focus(&scrolling.focus.clone(), cx);
        }
        cx.emit(PaneEvent::ContextMenu { position });
        true
    }

    /// 押したまま `position` に動かした: つまみを引いているなら動かし、本文を引いているなら、その位置を持ち主に
    /// 伝える（本文の上下の外なら、1 画面の行ずつスクロールしてから）
    fn drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let dragging_text = matches!(
            self.scrolling(),
            Some(Scrolling {
                drag: Drag::Text,
                ..
            })
        );
        if !dragging_text {
            self.drag_thumb(position, cx);
            return;
        }
        let Some(drawn) = &self.drawn else {
            return;
        };
        let y = f32::from(position.y - drawn.text_origin.y);
        if y < 0.0 {
            self.scroll_rows(-1, cx);
        } else if y > drawn.screen.height {
            self.scroll_rows(1, cx);
        }
        if let Some(at) = self.offset_at(position) {
            cx.emit(PaneEvent::Dragged { at });
        }
    }

    /// つまみをつかんだまま、`position` に動かした（縦のつまみは、いちばん上の画面の行を、横のつまみは、本文の
    /// 左端に見せる x を変える）
    fn drag_thumb(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Scrolling {
            drag: Drag::Thumb { bar, grab },
            ..
        }) = self.scrolling()
        else {
            return;
        };
        let (bar, grab) = (*bar, *grab);
        let Some(drawn) = &self.drawn else {
            return;
        };
        let Some((track, thumb)) = bar_of(drawn, bar) else {
            return;
        };
        let (at, length) = along(bar, track, position);
        let fraction = thumb.fraction_at(at - grab, length);
        let scroll = match (bar, drawn.list.sideways) {
            (Bar::Vertical, _) => Scroll {
                top: top_at(self.lines(), fraction, &drawn.screen, &self.layout),
                ..self.scroll
            },
            (Bar::Sideways, Some(sideways)) => {
                sideways.scroll_at(fraction, self.scroll, &drawn.screen, &self.layout)
            }
            (Bar::Sideways, None) => return,
        };
        self.scroll_to(scroll, cx);
    }

    /// 左のボタンを離した: つまみを引いていたなら、つまみの出し方に伝える（そこから消えるまでを数え直す）
    fn release_thumb(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(scrolling) = self.scrolling() else {
            return;
        };
        if let Drag::Thumb { bar, .. } = scrolling.drag {
            scrolling.thumbs.grab(bar, Grab::Released, now);
            cx.notify();
        }
        scrolling.drag = Drag::Idle;
    }

    /// マウスが `position`（ウインドウの座標。この画面の上にない・ウインドウの外なら `None`）に来た: 溝の上に来た
    /// か、溝から離れたら、つまみの出し方に伝えて描き直す
    fn hover(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let over = position.and_then(|position| self.track_at(position));
        let now = cx.background_executor().now();
        if let Some(scrolling) = self.scrolling()
            && scrolling.thumbs.hover(over, now)
        {
            cx.notify();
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
        let scroll = self.scroll.down(rows, self.lines(), &self.layout);
        self.scroll_to(scroll, cx);
        cx.stop_propagation();
    }

    pub(super) fn scroll_to(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        if scroll != self.scroll {
            self.scroll = scroll;
            cx.notify();
        }
    }
}
