//! 閉じるウインドウ（終了も）が、裏で書いている保存と終わる前の書き出しを書き終えるのを待つ間（[`ExitWait`]）と、
//! その間ウインドウを覆う画面（[`ExitWaitView`]）と、終わる前の書き出しの置き場（[`ExitDataWrites`]）。
//!
//! 待つのは画面のスレッドを止めずに、時間の上限なしで（[`super::close`]）。待つ間、覆いは閉じるウインドウの
//! フォーカスを取り、マウスを後ろへ渡さない（`occlude`）ので、閉じるウインドウは編集を受けない。キーは横取りしない
//! （フォーカスのある覆いはキーを受けない。終了のキーとメニューは、アプリ全体の受け口に届く）。
//!
//! - **出すまでの遅れ**: すぐ終わる保存で覆いがちらつかないよう、[`SHOW_DELAY`] が過ぎるまでは何も描かない
//!   （フォーカスとマウスは、はじめから取る）。過ぎたら、半透明の地の真ん中に「保存の終わりを待っています」と
//!   「待たずに終了」のボタンを出す。
//! - **書きかけになりうるという注記**: 待っている保存にその場で書いている保存（[`WritePhase::InPlace`]）があれば、
//!   ボタンの上に出す。書き方は裏のスレッドが決めるので、描くたびに見る（ボタンにマウスを載せると描き直す）。
//! - **キー**: ボタンはクリックだけで押す（打っている途中に覆いが出て、Enter で終了しないように）。
//! - **ウインドウを動かす**: 覆いはタイトルバーも覆うので、上の端を押して動かすとウインドウを動かす（問いの窓と同じ）。

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, TestSupportExt as _, Window, div, px,
};
use zz_core::app::save_method::WritePhase;

use crate::host::{HostFuture, WriteOutcome};
use crate::i18n::t;
use crate::theme::UiFallbacks as _;

/// 待っていると出すまでの時間（すぐ終わる保存では出さない）
pub(super) const SHOW_DELAY: Duration = Duration::from_millis(500);

/// 押して動かすとウインドウを動かす、覆いの上の端の高さ（問いの窓と同じ）
const TITLE_STRIP_HEIGHT: f32 = 34.;

/// ウインドウを閉じる前の待ち（[`super::close`]）
#[derive(Default)]
pub(super) enum ExitWait {
    /// 閉じようとしていない
    #[default]
    Open,
    /// 閉じるウインドウの保存か書き出しを、画面のスレッドを止めずに待っている
    Waiting(Waiting),
    /// 終わる前の書き出しを頼み、待ち終えた（「待たずに終了」を選んだ・OS からの終了でブロックして待った）。
    /// ウインドウが消えるとき・終了のときには、もう待たない
    Finished,
}

impl ExitWait {
    /// 画面のスレッドを止めずに待っているか
    pub(super) fn is_waiting(&self) -> bool {
        matches!(self, Self::Waiting(_))
    }

    /// 待っている間、中身の上に重ねる覆い
    pub(super) fn cover(&self) -> Option<&gpui_kit::Entity<ExitWaitView>> {
        match self {
            Self::Waiting(waiting) => Some(&waiting.cover),
            Self::Open | Self::Finished => None,
        }
    }
}

/// 待っている間の段と覆い
pub(super) struct Waiting {
    pub(super) stage: Stage,
    pub(super) cover: gpui_kit::Entity<ExitWaitView>,
    /// 覆いの「待たずに終了」を聞く
    pub(super) _quit: Subscription,
}

/// 何を待っているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// 裏で書いている保存（書き終えたら、終わる前の書き出しを頼む）
    Saves,
    /// 頼んだ、終わる前の書き出し
    Data,
}

/// 終了するとき・ウインドウを閉じるときに頼んだ、設定・データのフォルダの書く仕事の終わり（セッション・使用回数・
/// 状態ファイル・入力の記録）。画面のスレッドを止めずに待つ口と、ブロックして待つ口を持つので、写しで同じ置き場を
/// 指す
#[derive(Clone, Default)]
pub(super) struct ExitDataWrites(Rc<RefCell<Vec<HostFuture<()>>>>);

impl ExitDataWrites {
    /// 頼んだ書く仕事の終わりを足す
    pub(super) fn push(&self, write: HostFuture<()>) {
        self.0.borrow_mut().push(write);
    }

    /// 書き終えたものを除き、残っている数を返す
    fn poll_left(&self, cx: &mut TaskContext<'_>) -> usize {
        let mut writes = self.0.borrow_mut();
        writes.retain_mut(|write| write.as_mut().poll(cx).is_pending());
        writes.len()
    }

    /// 今、全部書き終えているか（裏の仕事がもう済んでいれば、待たずに閉じる）
    pub(super) fn finished_now(&self) -> bool {
        self.poll_left(&mut TaskContext::from_waker(Waker::noop())) == 0
    }

    /// 全部書き終えたら終わる Future（画面のスレッドを止めずに待つ）
    pub(super) fn finished(&self) -> impl Future<Output = ()> + use<> {
        let writes = self.clone();
        std::future::poll_fn(move |cx| {
            if writes.poll_left(cx) == 0 {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
    }

    /// `deadline` まで、画面のスレッドで書き終えるのを待つ（OS から直に終了を頼まれたとき。GPUI は終了の Future を
    /// 少ししか待たないので、ブロックして待つ）。書き終えなかった数を返す
    pub(super) fn wait_until(&self, deadline: Instant) -> usize {
        if self.finished_now() {
            return 0;
        }
        smol::block_on(smol::future::or(self.finished(), async {
            smol::Timer::at(deadline).await;
        }));
        self.0.borrow().len()
    }
}

/// 「待たずに終了」が押された（[`ExitWaitView`] が出す）
pub(super) struct QuitWithoutWaiting;

/// 書いて待っている間、閉じるウインドウを覆う画面
pub(super) struct ExitWaitView {
    /// 待っている保存（終わる前の書き出しを待つ段では空）
    saves: Vec<WriteOutcome>,
    focus: FocusHandle,
    shown: Shown,
    /// 覆いの上の端を押したまま（動かすとウインドウを動かす）
    pressed_on_title: bool,
    /// [`SHOW_DELAY`] が過ぎたら題とボタンを出す
    _delay: Task<()>,
}

/// 題とボタンを出したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// まだ（[`SHOW_DELAY`] を待っている）
    Not,
    /// 出した
    Drawn,
}

impl ExitWaitView {
    pub(super) fn new(saves: Vec<WriteOutcome>, cx: &mut Context<Self>) -> Self {
        let delay = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                log::debug!("app.exit_wait_shown");
                this.shown = Shown::Drawn;
                cx.notify();
            });
        });
        Self {
            saves,
            focus: cx.focus_handle(),
            shown: Shown::Not,
            pressed_on_title: false,
            _delay: delay,
        }
    }

    /// 待っている保存を替える（書き終えた保存のあとに始まった保存を待つ・書き出しを待つ段に移った）
    pub(super) fn set_saves(&mut self, saves: Vec<WriteOutcome>, cx: &mut Context<Self>) {
        self.saves = saves;
        cx.notify();
    }

    /// 待っている保存に、その場で書いている保存があるか（あれば、今終了すると書きかけのまま残りうる）
    fn writes_in_place(&self) -> bool {
        self.saves
            .iter()
            .any(|save| save.is_writing() && save.phase() == WritePhase::InPlace)
    }

    /// ほかの所がフォーカスを取っていたら、描き終えてから取り返す（描く途中ではフォーカスを変えない）。確かめの問いが
    /// 出ている間は問いのもの（取り合わない）
    fn keep_focus(&self, window: &Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(window) || window.has_active_prompt() {
            return;
        }
        cx.defer_in(window, |this, window, cx| {
            if !this.focus.is_focused(window) && !window.has_active_prompt() {
                window.focus(&this.focus, cx);
            }
        });
    }

    /// 覆いの上の端（タイトルバーの所）。押して動かすと、ウインドウを動かす
    fn title_strip(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("exit-wait-title-strip")
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(TITLE_STRIP_HEIGHT))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.pressed_on_title = true),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.pressed_on_title = false),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.pressed_on_title = false;
                    return;
                }
                if this.pressed_on_title {
                    this.pressed_on_title = false;
                    window.start_window_move();
                }
            }))
    }

    /// 真ん中の題・注記・ボタン
    fn panel(in_place: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let button = div()
            .id("exit-wait-quit")
            .px_3()
            .py_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .hover(|style| style.bg(theme.secondary_hover))
            .text_color(theme.danger)
            .cursor_pointer()
            .child(t("Quit Without Waiting"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(QuitWithoutWaiting)))
            .test_support();
        v_flex()
            .id("exit-wait-panel")
            .max_w(px(440.))
            .p_4()
            .gap_3()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .shadow_lg()
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(t("Waiting for saving to finish")),
            )
            .children(in_place.then(|| {
                div()
                    .id("exit-wait-in-place")
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(t(
                        "If you quit now, a file being saved may be left incomplete.",
                    ))
                    .test_support()
            }))
            .child(h_flex().justify_end().child(button))
            .test_support()
    }
}

impl EventEmitter<QuitWithoutWaiting> for ExitWaitView {}

impl Focusable for ExitWaitView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ExitWaitView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_focus(window, cx);
        let cover = div()
            .id("exit-wait")
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude();
        if self.shown == Shown::Not {
            return cover;
        }
        let in_place = self.writes_in_place();
        let title_strip = Self::title_strip(cx);
        let panel = Self::panel(in_place, cx);
        let theme = cx.theme();
        cover
            .bg(theme.overlay)
            .flex()
            .items_center()
            .justify_center()
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .text_color(theme.popover_foreground)
            // UI のフォントにない字（日本語など）を、OS が選ぶフォントから借りる（Linux だけ）
            .ui_fallbacks(cx)
            .child(title_strip)
            .child(panel)
    }
}
