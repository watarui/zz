//! 確かめの問い（「閉じますか？［閉じる］［キャンセル］」のような小さな窓）を出す口。
//!
//! 問いは [`ask`] の 1 か所から出す（ほかの所が `window.prompt` を直に呼ぶと、ボタンの役割が落ちる。外へ出す口の
//! 表 `outflow_tests` が数を見張る）。ボタンの並びと役割は Core の [`Choices`] が持ち、ここで上流の
//! [`PromptButton`] に直す（[`buttons`]）。上流は `&str` のボタンには、英語の `"Cancel"` `"OK"` のときだけ役割を
//! 付けるので、訳したラベルをそのまま渡すと、日本語では取り消しのボタンにならない（macOS で Escape が効かない）。
//!
//! 役割と上流のボタンの対応（ふつうの肯定 = `Ok`、失う側の肯定 = `Other`、取り消し = `Cancel`）は zz の中だけの
//! 約束（上流の macOS が見るのは、取り消しかどうかだけ）。
//!
//! 問いの絵とキーは、どちらの OS でも zz のコンポーネント（[`view`]。[`install`] で上流の問いの絵を替える）。
//! OS の問いの窓（macOS のシート）は使わない: 既定のボタン・キーを決める口がなく、OS と言語で答え方が変わるため。
//!
//! 問いが出ている間（ウインドウの中に描く問いのとき）に、同じウインドウで次の問いを頼まれたら、出さずに取り消しと
//! 答える。上流は問いを 1 つしか持てず、2 つ目で先の問いが答えなしに消える（先の問いは残す）。利用者の操作から
//! 来たのではない問い（端末から開いたファイルの問いなど）は、取り消さずに先の問いの答えを待つ（[`answered`]）。
//!
//! 題・説明・ボタンの名前はログに書かない（タブ・ファイルの名前が入る）。

mod view;

use std::collections::HashMap;
use std::future::Future;

use gpui_kit::{App, Global, PromptButton, PromptLevel, Window, WindowId};
use zz_core::i18n::{UiLanguage, translate};
use zz_core::prompt::{Choices, Role};

pub use view::install;

/// 問いを出し、答えたボタンの役割を返す（答える前にウインドウが消えたら取り消し）。`title` は題、`detail` は
/// その下の説明。ほかの問いが出ていれば、出さずに取り消しを返す
pub fn ask(
    title: &str,
    detail: Option<&str>,
    choices: &Choices,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = Role> + use<> {
    let asked = if window.has_active_prompt() {
        log::debug!("prompt.refused reason=another_prompt");
        None
    } else {
        let buttons = buttons(choices, crate::i18n::language());
        let answer = window.prompt(PromptLevel::Warning, title, detail, &buttons, cx);
        Some((answer, Shown::open(window, cx)))
    };
    let choices = choices.clone();
    async move {
        match asked {
            // 答えを受けたら `shown` を落として、待っているもの（[`answered`]）を起こす
            Some((answer, shown)) => {
                let role = choices.role_of(answer.await.ok());
                drop(shown);
                role
            }
            None => Role::Cancel,
        }
    }
}

/// `window` に出ている問いに答えたら（ウインドウが消えても）終わる。問いが出ていなければすぐ終わる。答えのあとで、
/// 答えを受けた所が次の問いを出していることがあるので、問いを出す前に [`Window::has_active_prompt`] を見直す
pub fn answered(window: &Window, cx: &App) -> impl Future<Output = ()> + use<> {
    let waiting = window
        .has_active_prompt()
        .then(|| {
            cx.try_global::<ShownPrompts>()
                .and_then(|shown| shown.0.get(&window.window_handle().window_id()))
                .cloned()
        })
        .flatten();
    async move {
        if let Some(waiting) = waiting {
            // 送る側は送らずに落ちるだけなので、`recv` は答えたときに `Err` で終わる
            let _ = waiting.recv().await;
        }
    }
}

/// ウインドウごとの、出ている問い（[`answered`] が待つ受け口）
#[derive(Default)]
struct ShownPrompts(HashMap<WindowId, smol::channel::Receiver<()>>);

impl Global for ShownPrompts {}

/// 出ている問いの送る側。答えを受けて落とすと、[`answered`] で待っているものが起きる
struct Shown(
    #[expect(
        dead_code,
        reason = "送らずに、落ちることで受け口を閉じるためだけに持つ"
    )]
    smol::channel::Sender<()>,
);

impl Shown {
    /// `window` に問いを出したことを記す（答え終わった古い問いは消す）
    fn open(window: &Window, cx: &mut App) -> Self {
        let (sender, receiver) = smol::channel::bounded(1);
        let shown = cx.default_global::<ShownPrompts>();
        shown.0.retain(|_, receiver| !receiver.is_closed());
        shown.0.insert(window.window_handle().window_id(), receiver);
        Self(sender)
    }
}

/// 上流に渡すボタン（並びはそのまま。ラベルは `language` に訳す）
fn buttons(choices: &Choices, language: UiLanguage) -> Vec<PromptButton> {
    choices
        .as_slice()
        .iter()
        .map(|choice| {
            let label = translate(language, choice.label);
            match choice.role {
                Role::Affirm => PromptButton::ok(label),
                Role::Lose => PromptButton::new(label),
                Role::Cancel => PromptButton::cancel(label),
            }
        })
        .collect()
}

/// 上流のボタンの役割（[`buttons`] の逆。窓が、ラベルを訳したボタンから役割を読み戻す）
fn role_of(button: &PromptButton) -> Role {
    match button {
        PromptButton::Ok(_) => Role::Affirm,
        PromptButton::Other(_) => Role::Lose,
        PromptButton::Cancel(_) => Role::Cancel,
    }
}

#[cfg(test)]
mod tests;
