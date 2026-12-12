//! 確かめの問いの窓（zz のコンポーネント）。[`install`] で、上流がウインドウに問いを出すときの絵をこれに替える。
//!
//! 上流は、問いをウインドウの根とは別の根として並べ、ウインドウいっぱいに描く。この窓は、ウインドウを半透明の覆いで覆い
//! （`occlude`: 後ろにクリック・ホイール・ホバーを渡さない）、真ん中に題・説明・ボタンを出す。外を押しても閉じない。
//!
//! - **キー**: 窓が出ている間、そのウインドウのキーは全部、割り当て（Action）を見る前に横取りして
//!   （`intercept_keystrokes`。[`take_keys`]）、Core の状態機械（[`PromptState`]）で答える・フォーカスを移す・
//!   何もしないを決め、後ろへは渡さない。横取りは窓を作るときに始まるので、窓を出した直後の 1 打鍵も後ろへ届かない。
//! - **キーの道で受けないわけ**: 上流は、キーの道の上では問いを、最後に描いた浮く要素（`deferred`）の親の下に置く。
//!   ふつうは上流の `Root` の下で、道に `Root` の文脈と受け口が入る（Tab・Shift-Tab をフォーカスを送る Action に
//!   割り当てている）。ポップアップのメニューが開いたまま問いが出ると（メニューを開いたまま `Cmd-W`。Linux は
//!   `Ctrl-W`）、メニューの下に置かれ、道にメニューの文脈（Enter・Space・Escape の割り当て）と、後ろのウインドウの
//!   受け口（文脈なしの割り当て。新しいタブなど）が入る。割り当ては `on_key_down` より先に当たるので、道で受けると
//!   これらが先に取る。
//! - **フォーカス**: 窓は `FocusHandle` を 1 つだけ持ち、どのボタンかは Core の状態（[`PromptState`]）が持つ。
//!   最初は取り消しのボタン。問いの間にほかの所がフォーカスを取ったら、取り返す（描いたあとに）。答えたら、上流が
//!   問いの前のフォーカスに戻す。
//! - **ウインドウを動かす**: 覆いはタイトルバーも覆う（後ろのタブ・ボタンを押させない）ので、タイトルバーの所の覆いを
//!   押して動かすと、ウインドウを動かす（[`PromptView::title_strip`]。上流のタイトルバーと同じく `start_window_move`）。
//!   Linux で自分で縁を描くウインドウでも、問いの間にウインドウを動かせる。
//! - **見た目**: 色はテーマから（地・枠・字はポップアップと同じ）。失う側の肯定（上流の `Other` のボタン）は字を
//!   危険の色に、フォーカスのあるボタンは外側に輪を引く（輪の分の幅はいつも取るので、フォーカスが移っても並びは
//!   動かない）。題は折り返す（切り詰めない: 何を閉じるかが読めること）。警告の印（`PromptLevel`）は描かない。
//!   問いは `Root` の面の外に描かれる（面の字の形を受け継がない）ので、UI のフォント・字の色・日本語の借り先は、
//!   ここで当てる。
//! - 場面・テストから押せるように、ボタンは `prompt.button-0` のような名前を持つ。

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex, window_corner_radii, window_paddings};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, ElementId, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, Keystroke, KeystrokeEvent, MouseButton,
    MouseMoveEvent, ParentElement as _, PromptButton, PromptHandle, PromptLevel, PromptResponse,
    Render, RenderablePromptHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};
use zz_core::prompt::{
    Button, PromptEffect, PromptEvent, PromptKey, PromptState, Role, is_choices,
};

use super::role_of;
use crate::theme::UiFallbacks as _;

/// 窓の幅の上限（ウインドウが狭ければ、ウインドウの幅から余白を引いた幅）
const MAX_WIDTH: f32 = 440.;
/// 窓とウインドウの縁の間（狭いウインドウのとき）
const MARGIN: f32 = 16.;
/// フォーカスの輪の太さ
const RING: f32 = 2.;
/// 押して動かすとウインドウを動かす、覆いの上の端の高さ（タイトルバーの高さ。タブバーの 33px より少し広く取る）
const TITLE_STRIP_HEIGHT: f32 = 34.;

/// 上流がウインドウに問いを出すときの絵を、この窓にする。起動のときに 1 度だけ呼ぶ（アプリと場面の再生器）。
/// テストの共通の支度では呼ばない（呼ぶと、テストの土台の答え方 `simulate_prompt_answer` を通らなくなる）
pub fn install(cx: &mut App) {
    cx.set_prompt_builder(build);
}

/// 上流が問いを出すたびに呼ぶ
fn build(
    _level: PromptLevel,
    title: &str,
    detail: Option<&str>,
    buttons: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let own = window.window_handle();
    let view = cx.new(|cx| PromptView::new(title, detail, buttons, own, cx));
    handle.with_view(view, window, cx)
}

/// 問いの窓
struct PromptView {
    title: SharedString,
    detail: Option<SharedString>,
    buttons: Vec<PromptButton>,
    /// ボタンの役割（`buttons` と同じ並び）
    roles: Vec<Role>,
    /// フォーカスのあるボタンと、答えたか（答えたあとはフォーカスを取り返さない。上流が問いの前のフォーカスに戻す）
    state: PromptState,
    /// ボタンの並びが作る口の並び（肯定・取り消しの 2 つ）か。違えばキーでは答えない（押せば答える）
    keys_answer: bool,
    focus: FocusHandle,
    /// 覆いの上の端を押したまま（動かすとウインドウを動かす）
    pressed_on_title: bool,
    /// このウインドウのキーの横取り（[`take_keys`]）。窓と一緒に外れる
    _keys: Subscription,
}

impl PromptView {
    fn new(
        title: &str,
        detail: Option<&str>,
        buttons: &[PromptButton],
        own: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        let roles: Vec<Role> = buttons.iter().map(role_of).collect();
        let keys_answer = is_choices(&roles);
        if !keys_answer {
            // 問いはどれも `ask` から出すので来ない。来たら、押したボタンでだけ答える
            log::warn!("prompt.unexpected_buttons count={}", roles.len());
        }
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(take_keys(this, own));
        Self {
            title: SharedString::from(title.to_owned()),
            detail: detail.map(|detail| SharedString::from(detail.to_owned())),
            buttons: buttons.to_vec(),
            roles,
            state: PromptState::new(),
            keys_answer,
            focus: cx.focus_handle(),
            pressed_on_title: false,
            _keys: keys,
        }
    }

    /// キーを 1 つ受ける
    fn press(&mut self, key: PromptKey, cx: &mut Context<Self>) {
        if self.keys_answer {
            self.handle(PromptEvent::Key(key), cx);
        }
    }

    /// `index` 番のボタンを押した
    fn click(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.keys_answer {
            // 作る口の並びでない問い: 押したボタンで答える（2 度目からは何もしない）
            if !self.state.is_answered() {
                self.state = PromptState::Answered;
                cx.emit(PromptResponse(index));
            }
            return;
        }
        if let Some(button) = Button::at(index) {
            self.handle(PromptEvent::Click(button), cx);
        }
    }

    /// Core の状態機械に渡し、答える・描き直すを当てる
    fn handle(&mut self, event: PromptEvent, cx: &mut Context<Self>) {
        match self.state.handle(event) {
            Some(PromptEffect::Answer(button)) => cx.emit(PromptResponse(button.index())),
            Some(PromptEffect::Redraw) => cx.notify(),
            None => {}
        }
    }

    /// 問いの間にほかの所がフォーカスを取っていたら、描き終えてから取り返す（描く途中ではフォーカスを変えない）
    fn keep_focus(&self, window: &Window, cx: &mut Context<Self>) {
        if self.state.is_answered() || self.focus.is_focused(window) {
            return;
        }
        cx.defer_in(window, |this, window, cx| {
            if !this.state.is_answered() && !this.focus.is_focused(window) {
                log::debug!("prompt.refocused");
                window.focus(&this.focus, cx);
            }
        });
    }

    /// ボタン 1 つ（外側の枠がフォーカスの輪）
    fn render_button(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let label = self.buttons.get(index).map(|button| button.label().clone());
        let losing = self.roles.get(index) == Some(&Role::Lose);
        let ring = if self.state.focused().map(Button::index) == Some(index) {
            theme.ring
        } else {
            gpui_kit::transparent_black()
        };
        div()
            .rounded(theme.radius + px(RING))
            .border(px(RING))
            .border_color(ring)
            .child(
                div()
                    .id(ElementId::Name(format!("button-{index}").into()))
                    .px_3()
                    .py_1()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .hover(|style| style.bg(theme.secondary_hover))
                    .text_color(if losing {
                        theme.danger
                    } else {
                        theme.secondary_foreground
                    })
                    .cursor_pointer()
                    .children(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.click(index, cx)))
                    .test_support(),
            )
    }
}

impl PromptView {
    /// 覆いの上の端（タイトルバーの所）。押して動かすと、ウインドウを動かす（上流のタイトルバーと同じく、押したあと
    /// 動いたときに `start_window_move`）。覆いはタイトルバーのタブやボタンを押させないので、ここで動かせるようにする
    fn title_strip(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .id("prompt-title-strip")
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
                    log::debug!("prompt.window_move");
                    window.start_window_move();
                }
            }))
            .test_support()
    }
}

impl EventEmitter<PromptResponse> for PromptView {}

impl Focusable for PromptView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PromptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_focus(window, cx);
        let buttons: Vec<_> = (0..self.buttons.len())
            .map(|index| self.render_button(index, cx))
            .collect();
        let title_strip = Self::title_strip(cx);
        let theme = cx.theme();
        // クライアント側で縁を描くウインドウ（Linux）は、影の分だけ内側が見えている所
        let paddings = window_paddings(window);
        let radii = window_corner_radii(window, cx);
        let viewport = window.viewport_size();
        let width = viewport.width - paddings.left - paddings.right;
        let height = viewport.height - paddings.top - paddings.bottom;
        let max_width = px(MAX_WIDTH).min(width - px(MARGIN * 2.)).max(px(0.));
        div()
            .id("prompt")
            .track_focus(&self.focus)
            .absolute()
            .top(paddings.top)
            .left(paddings.left)
            .w(width)
            .h(height)
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .bg(theme.overlay)
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .text_color(theme.popover_foreground)
            // UI のフォントにない字（日本語など）を、OS が選ぶフォントから借りる（Linux だけ）
            .ui_fallbacks(cx)
            .child(title_strip)
            .child(
                v_flex()
                    .id("dialog")
                    .max_w(max_width)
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
                            .child(self.title.clone()),
                    )
                    .children(self.detail.clone().map(|detail| {
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(detail)
                    }))
                    .child(h_flex().justify_end().gap_1().children(buttons))
                    .test_support(),
            )
            .test_support()
    }
}

/// 窓の出ている `own` のウインドウのキーを、割り当てを見る前に横取りして窓に渡す。受けたキーは後ろへ渡さない。
/// 答えると上流が窓を手放し、窓と一緒にこの横取りも外れる（答えたすぐあとのキーは、ふつうに届く）
fn take_keys(
    this: WeakEntity<PromptView>,
    own: AnyWindowHandle,
) -> impl FnMut(&KeystrokeEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        if window.window_handle() != own {
            return;
        }
        let key = prompt_key(&event.keystroke);
        if this.update(cx, |this, cx| this.press(key, cx)).is_ok() {
            cx.stop_propagation();
        }
    }
}

/// 打鍵を、問いの窓が見るキーに分ける。`Shift` は `Shift-Tab` だけ見る（大文字の字・ほかの修飾キーつきは `Other`）
pub(super) fn prompt_key(keystroke: &Keystroke) -> PromptKey {
    let modifiers = &keystroke.modifiers;
    let only_shift = modifiers.shift && modifiers.number_of_modifiers() == 1;
    let only_control = modifiers.control && modifiers.number_of_modifiers() == 1;
    let key = keystroke.key.as_str();
    if !modifiers.modified() {
        return match key {
            "enter" => PromptKey::Enter,
            "space" => PromptKey::Space,
            "escape" => PromptKey::Escape,
            "tab" => PromptKey::Tab,
            "left" => PromptKey::Left,
            "right" => PromptKey::Right,
            _ => single_char(key).map_or(PromptKey::Other, PromptKey::Char),
        };
    }
    if only_shift && key == "tab" {
        return PromptKey::BackTab;
    }
    if only_control {
        return single_char(key).map_or(PromptKey::Other, PromptKey::CtrlChar);
    }
    PromptKey::Other
}

/// 1 字だけのキーの名前なら、その字
fn single_char(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}
