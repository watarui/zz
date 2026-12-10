//! 確かめの問いの窓（zz のコンポーネント）。[`install`] で、上流がウインドウに問いを出すときの絵をこれに替える。
//!
//! 上流は、問いをウインドウの根とは別の根として並べ、ウインドウいっぱいに描く。この窓は、ウインドウを半透明の覆いで覆い
//! （`occlude`: 後ろにクリック・ホイール・ホバーを渡さない）、真ん中に題・説明・ボタンを出す。外を押しても閉じない。
//!
//! - **キー**: どのキーも、覆いの `on_key_down` で受けて、Core の表（[`on_key`]）で答える・フォーカスを移す・
//!   何もしないを決め、後ろへは渡さない。問いはウインドウの中身とは別に描かれ、フォーカスのある道に本文の文脈（Vim）・
//!   タブの並びの文脈は入らないので、その割り当ては当たらない。文脈なしの割り当てに当たったキーも、窓の道に受け口が
//!   ないので、ここへ来る（先に取るのは、アプリ全体の受け口 `cx.on_action` だけ）。割り当て（Action）にしない
//!   わけ: 利用者のキーを読み直すと割り当てを全部外して作り直すので、ここで足した割り当ては消える。
//! - **Tab・Shift-Tab**: キーの道には上流の `Root` の文脈が入る（上流は、キーの道の上では問いを、直前に描いた浮く要素
//!   （`deferred`）の親の下に置く。ふつうは `Root`）。`Root` は Tab・Shift-Tab をフォーカスを送る Action に割り当てていて、その受け口も道にあるので、
//!   そのままでは `on_key_down` に来ず、フォーカスが窓の外へ出る。だから、窓を作るときに Tab・Shift-Tab に
//!   割り当てられている Action を引いて（[`actions_on_tab`]。上流の Action の型は公開されていないので、型でなく
//!   割り当てから引く）、窓が先に（泡の段で窓は `Root` より手前）受けて、窓のキーの Tab・Shift-Tab として扱う。
//! - **フォーカス**: 窓は `FocusHandle` を 1 つだけ持ち、どのボタンかは番号（`focused`）で持つ。最初は取り消しの
//!   ボタン。問いの間にほかの所がフォーカスを取ったら、取り返す（描いたあとに）。答えたら、上流が問いの前の
//!   フォーカスに戻す。
//! - **見た目**: 色はテーマから（地・枠・字はポップアップと同じ）。失う側の肯定（上流の `Other` のボタン）は字を
//!   危険の色に、フォーカスのあるボタンは外側に輪を引く（輪の分の幅はいつも取るので、フォーカスが移っても並びは
//!   動かない）。題は折り返す（切り詰めない: 何を閉じるかが読めること）。警告の印（`PromptLevel`）は描かない。
//!   問いは `Root` の面の外に描かれる（面の字の形を受け継がない）ので、UI のフォント・字の色・日本語の借り先は、
//!   ここで当てる。
//! - 場面・テストから押せるように、ボタンは `prompt.button-0` のような名前を持つ。

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex, window_corner_radii, window_paddings};
use gpui_kit::{
    Action, App, AppContext as _, Context, ElementId, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, Keystroke, ParentElement as _,
    PromptButton, PromptHandle, PromptLevel, PromptResponse, Render, RenderablePromptHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    px,
};
use zz_core::prompt::{Outcome, PromptKey, Role, initial_focus, on_key};

use super::role_of;
use crate::theme::UiFallbacks as _;

/// 窓の幅の上限（ウインドウが狭ければ、ウインドウの幅から余白を引いた幅）
const MAX_WIDTH: f32 = 440.;
/// 窓とウインドウの縁の間（狭いウインドウのとき）
const MARGIN: f32 = 16.;
/// フォーカスの輪の太さ
const RING: f32 = 2.;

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
    let view = cx.new(|cx| PromptView::new(title, detail, buttons, cx));
    handle.with_view(view, window, cx)
}

/// 問いの窓
struct PromptView {
    title: SharedString,
    detail: Option<SharedString>,
    buttons: Vec<PromptButton>,
    /// ボタンの役割（`buttons` と同じ並び）
    roles: Vec<Role>,
    /// フォーカスのあるボタンの番号
    focused: usize,
    focus: FocusHandle,
    /// 答えたか（答えたあとはフォーカスを取り返さない。上流が問いの前のフォーカスに戻す）
    answered: bool,
    /// Tab・Shift-Tab に割り当てられている Action と、窓のキーとしての読み（[`actions_on_tab`]）
    tab_actions: Vec<(Box<dyn Action>, PromptKey)>,
}

impl PromptView {
    fn new(
        title: &str,
        detail: Option<&str>,
        buttons: &[PromptButton],
        cx: &mut Context<Self>,
    ) -> Self {
        let roles: Vec<Role> = buttons.iter().map(role_of).collect();
        Self {
            title: SharedString::from(title.to_owned()),
            detail: detail.map(|detail| SharedString::from(detail.to_owned())),
            buttons: buttons.to_vec(),
            focused: initial_focus(&roles),
            roles,
            focus: cx.focus_handle(),
            answered: false,
            tab_actions: actions_on_tab(cx),
        }
    }

    /// キーを 1 つ受ける
    fn press(&mut self, key: PromptKey, cx: &mut Context<Self>) {
        match on_key(&self.roles, self.focused, key) {
            Outcome::Answer(index) => self.answer(index, cx),
            Outcome::Focus(index) => {
                self.focused = index;
                cx.notify();
            }
            Outcome::Nothing => {}
        }
    }

    /// `index` 番のボタンで答える（2 度目からは何もしない）
    fn answer(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.answered {
            return;
        }
        self.answered = true;
        cx.emit(PromptResponse(index));
    }

    /// 問いの間にほかの所がフォーカスを取っていたら、描き終えてから取り返す（描く途中ではフォーカスを変えない）
    fn keep_focus(&self, window: &Window, cx: &mut Context<Self>) {
        if self.answered || self.focus.is_focused(window) {
            return;
        }
        cx.defer_in(window, |this, window, cx| {
            if !this.answered && !this.focus.is_focused(window) {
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
        let ring = if index == self.focused {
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
                    .on_click(cx.listener(move |this, _, _, cx| this.answer(index, cx)))
                    .test_support(),
            )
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
        let theme = cx.theme();
        // クライアント側で縁を描くウインドウ（Linux）は、影の分だけ内側が見えている所
        let paddings = window_paddings(window);
        let radii = window_corner_radii(window, cx);
        let viewport = window.viewport_size();
        let width = viewport.width - paddings.left - paddings.right;
        let height = viewport.height - paddings.top - paddings.bottom;
        let max_width = px(MAX_WIDTH).min(width - px(MARGIN * 2.)).max(px(0.));
        let mut prompt = div().id("prompt");
        for (action, key) in &self.tab_actions {
            let key = *key;
            prompt = prompt.on_boxed_action(
                action.as_ref(),
                cx.listener(move |this, _: &dyn Action, _, cx| this.press(key, cx)),
            );
        }
        prompt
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                this.press(prompt_key(&event.keystroke), cx);
            }))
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

/// Tab・Shift-Tab に割り当てられている Action（どの文脈のものも。上流の `Root` のフォーカスを送る Action など）と、
/// 窓のキーとしての読み。窓はこれらを自分の道で先に受ける
fn actions_on_tab(cx: &App) -> Vec<(Box<dyn Action>, PromptKey)> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    [("tab", PromptKey::Tab), ("shift-tab", PromptKey::BackTab)]
        .into_iter()
        .filter_map(|(text, key)| Some((Keystroke::parse(text).ok()?, key)))
        .flat_map(|(keystroke, key)| {
            keymap
                .all_bindings_for_input(&[keystroke])
                .into_iter()
                .map(move |binding| (binding.action().boxed_clone(), key))
        })
        .collect()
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
