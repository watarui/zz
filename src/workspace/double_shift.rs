//! Shift 2 回の見張り（ウインドウに 1 つ）。Shift だけを続けて 2 回押したら、すべてを検索（Search Everywhere）を
//! 開く（開いていれば閉じる。`ToggleSearchEverywhere` と同じ [`Workspace::search_everywhere`]）。
//!
//! 2 回と数えるかは Core の [`DoubleShift`] が決める。ここは起きたことを入力にして渡し、`true` が返ったら開くだけ。
//!
//! | 起きたこと | 受ける口 | 渡す入力 |
//! | --- | --- | --- |
//! | GPUI が配る `shift` だけの打鍵（修飾キー 1 つだけを押して、ほかのキーを挟まずに離した） | `intercept_keystrokes`（App に 1 つ。このウインドウの打鍵だけを見る） | `ShiftTapped(時刻)` |
//! | ほかの打鍵（Shift と一緒に押したキー・ほかの修飾キーだけの打鍵も） | 同じ | `KeyPressed` |
//! | マウスのボタンの押下 | 根のいちばん前に置いた `canvas` が登録する `on_mouse_event`（捕まえる段） | `MousePressed`。Shift を押していれば `ShiftClicked` |
//! | スクロール（ホイール・トラックパッド） | 同じ `canvas` が登録する `on_mouse_event`（捕まえる段） | `Scrolled`。Shift を押していれば `ShiftScrolled` |
//! | ウインドウが前面でなくなった | `observe_window_activation` | `WindowDeactivated` |
//!
//! - **打鍵の口を `intercept_keystrokes` にしたわけ**: `shift` の打鍵は、もとの知らせが修飾キーの変化のままなので、
//!   要素の `on_key_down` には来ない。`observe_keystrokes` は、Vim の横取りなどが止めたキーでは呼ばれない。
//!   横取りは、ほかの横取りが止めても登録したもの全部が呼ばれる。タブごとの横取り（`document_view::vim_input`）に
//!   置かないのは、タブの数だけ数えてしまうため。
//! - **マウスの口を `canvas` にしたわけ**: 要素の `capture_any_mouse_down` は、手前に `occlude` の要素（パレット・表表示の
//!   本文の場所）があると呼ばれない。`on_mouse_event` は当たり判定を見ないので、どこを押しても・どこでスクロールしても来る。
//!   Shift を押していたかは、押下・スクロールの知らせが持つ修飾キーで見る（「いま Shift が押されているか」は覚えない）。
//!   見るだけで止めない（`stop_propagation` しない）ので、本文・表・パレットのスクロールはそのまま動く。
//! - **渡さないとき**: 設定 `palette.double_shift = false`（読み直した設定がすぐ効く）・ウインドウが前面でないとき
//!   （`shift` の打鍵とスクロール）・`shift` の打鍵を受けたときにフォーカスのある入力欄が変換中のとき（その Shift は
//!   数え直しとして `KeyPressed` にする）・確かめの問いが出ているとき（同じく `KeyPressed`。問いの間のキーは後ろへ
//!   渡さない）。パレットの入力欄の変換中は見られない（入力欄は上流の `CommandState` の中にあり、読む口がない）。
//! - **前面でないときのスクロールを渡さないわけ**: スクロールは、前面でないウインドウにもポインタの下なら来る。ほかのアプリで
//!   Shift を押したままこのウインドウの上でスクロールすると、離した Shift はこのウインドウには来ないので、`ShiftScrolled` を
//!   渡すと「次の Shift を数えない」が残り、前面に戻ってからの Shift 2 回で開かなくなる。前面でなくなったときに
//!   `WindowDeactivated` で数え直しているので、渡さなくても数え方は変わらない。
//! - 開いたら、使用回数ではすべてを検索のコマンド（`palette.search_everywhere`）に数える（Action を送らずに開くので、
//!   受け口は数えない）。
//! - 時刻は、見張りを作ってからのミリ秒（Vim の `jk` と同じ形の `Millis`）。時計は GPUI の
//!   `BackgroundExecutor::now`（アプリでは本物の時刻、テストでは `advance_clock` で進む）。
//! - ログ（debug）は、`shift` の打鍵を受けたとき・数え直しが起きたとき・開いたときだけ（実機で `shift` が届くかを確かめるため。
//!   ふつうに打つキーごとには出さない）。

use std::time::Instant;

use gpui_kit::{
    App, Context, DispatchPhase, IntoElement, Keystroke, MouseDownEvent, ScrollEvent, Styled as _,
    Subscription, Window, canvas,
};
use zz_core::app::double_shift::{DoubleShift, DoubleShiftEvent};
use zz_core::command::CommandId;
use zz_core::key::Millis;

use super::Workspace;

/// Shift 2 回の見張りと、そのための購読
pub(super) struct DoubleShiftWatch {
    machine: DoubleShift,
    /// 時刻の起点（GPUI の時計）
    started: Instant,
    _subscriptions: [Subscription; 2],
}

impl DoubleShiftWatch {
    /// このウインドウの打鍵と、前面でなくなったことを見張り始める
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let own = window.window_handle();
        let workspace = cx.entity().downgrade();
        let keystrokes = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != own {
                return;
            }
            let _ = workspace.update(cx, |this, cx| {
                this.double_shift_keystroke(&event.keystroke, window, cx);
            });
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.double_shift_input(DoubleShiftEvent::WindowDeactivated, window, cx);
            }
        });
        Self {
            machine: DoubleShift::default(),
            started: cx.background_executor().now(),
            _subscriptions: [keystrokes, activation],
        }
    }

    /// 今の時刻（見張りを作ってからのミリ秒）
    fn now(&self, cx: &App) -> Millis {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.started);
        Millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
    }
}

impl Workspace {
    /// 根のいちばん前の子に置く、マウスの押下とスクロールを見張る要素（何も描かない。場所も取らない）
    pub(super) fn double_shift_mouse(cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let scrolled = workspace.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let input = if event.modifiers.shift {
                        DoubleShiftEvent::ShiftClicked
                    } else {
                        DoubleShiftEvent::MousePressed
                    };
                    let _ = workspace.update(cx, |this, cx| {
                        this.double_shift_input(input, window, cx);
                    });
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !window.is_window_active() {
                        return;
                    }
                    let input = if event.modifiers.shift {
                        DoubleShiftEvent::ShiftScrolled
                    } else {
                        DoubleShiftEvent::Scrolled
                    };
                    let _ = scrolled.update(cx, |this, cx| {
                        this.double_shift_input(input, window, cx);
                    });
                });
            },
        )
        .absolute()
    }

    /// このウインドウの打鍵。`shift` だけの打鍵（修飾キーなし）なら Shift 1 回、ほかは数え直し
    fn double_shift_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if keystroke.key != "shift" || keystroke.modifiers.modified() {
            self.double_shift_input(DoubleShiftEvent::KeyPressed, window, cx);
            return;
        }
        let (turned_on, active) = (self.config.palette.double_shift, window.is_window_active());
        if !(turned_on && active) {
            // GPUI から来た Shift の打鍵を数えない
            log::debug!("double_shift.ignored enabled={turned_on} window_active={active}");
            return;
        }
        // 確かめの問いが出ている間の Shift は、後ろへ渡さない（数え直しにする）
        if window.has_active_prompt() {
            log::debug!("double_shift.counted_as_key reason=prompt");
            self.double_shift_input(DoubleShiftEvent::KeyPressed, window, cx);
            return;
        }
        // 閉じる前に書き終えるのを待っている間も（覆いが編集を止めている。パレットを開かない）
        if self.exit_wait.is_waiting() {
            log::debug!("double_shift.counted_as_key reason=closing");
            self.double_shift_input(DoubleShiftEvent::KeyPressed, window, cx);
            return;
        }
        if self.composing(window, cx) {
            log::debug!("double_shift.counted_as_key reason=composing");
            self.double_shift_input(DoubleShiftEvent::KeyPressed, window, cx);
            return;
        }
        let at = self.double_shift.now(cx);
        self.double_shift_input(DoubleShiftEvent::ShiftTapped(at), window, cx);
    }

    /// 選んでいるタブの入力欄が変換中か（パレットの入力欄は見られない）
    fn composing(&self, window: &Window, cx: &App) -> bool {
        self.selected_content()
            .is_some_and(|content| content.is_composing(window, cx))
    }

    /// 見張りに入力を 1 つ渡す。2 回と数えたら、今の処理（キーの横取りの途中）が終わってから開く
    fn double_shift_input(
        &mut self,
        event: DoubleShiftEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.config.palette.double_shift {
            return;
        }
        let before = self.double_shift.machine;
        let opened = self.double_shift.machine.handle(event);
        let after = self.double_shift.machine;
        match event {
            // 2 回目: どこでも検索を開く（開いていれば閉じる）
            DoubleShiftEvent::ShiftTapped(at) if opened => {
                log::debug!("double_shift.fired at_ms={}", at.0);
            }
            DoubleShiftEvent::ShiftTapped(at) => log::debug!(
                "double_shift.shift at_ms={} from={} to={}",
                at.0,
                crate::logger::value(format_args!("{before:?}")),
                crate::logger::value(format_args!("{after:?}"))
            ),
            _ if after != before => log::debug!(
                "double_shift.restarted by={} from={} to={}",
                crate::logger::value(format_args!("{event:?}")),
                crate::logger::value(format_args!("{before:?}")),
                crate::logger::value(format_args!("{after:?}"))
            ),
            _ => {}
        }
        if opened {
            crate::usage::tally(cx).count_command(CommandId::ToggleSearchEverywhere);
            Self::later(window, cx, |this, window, cx| {
                this.search_everywhere(window, cx);
            });
        }
    }
}
