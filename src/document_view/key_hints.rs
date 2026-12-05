//! キーの案内: Vim が続きのキーを待ったまま少し間が空いたら、次に打てるキーと短い説明を、
//! ステータスバーのすぐ上の帯に並べる。
//!
//! 何を待っているか・その待ちで何が打てるか・どれだけ間を空けるかは Core（[`zz_core::vim::Waiting`]）が決める。
//! ここは、待ちが変わったらタイマーを掛け直し、切れたら帯を出すだけ。すぐ次を打つ人には一度も見えない。
//! 次のキー・Esc・フォーカスの移動で待ちが変わる（なくなる）ので、帯も消える。
//!
//! 帯は本文に重ねて描く（本文を動かさない）。色はステータスバーと同じものを使い、影や枠は足さない。
//! カーソルの行が帯にかかるとき（画面のいちばん下の行にいる）だけ、本文の上の端に出す。帯の高さは
//! 描くまで分からないので、始めの 1 フレームは下に見えない帯を描いて確かめる（[`Placement`]）。

use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement,
    Styled, Task, TestSupportExt as _, Window, canvas, div, px,
};
use zz_core::i18n::{Language, translate};
use zz_core::vim::{KEY_HINT_DELAY, KeyHints, Waiting};

use super::DocumentView;

/// 案内の帯（テストで位置を読む）
pub(super) const BAND_ID: &str = "key-hints";

/// 1 つの案内（キーと説明）の幅。帯の幅に入るだけ横に並べ、入らなければ次の段へ送る
const ENTRY_WIDTH: f32 = 264.;
/// キーの欄の幅（いちばん長い `( ) b` が入る）
const KEYS_WIDTH: f32 = 52.;

/// 案内を出す相手: 待ちと、そのときの打ちかけのキー。同じ待ちが続いても（`d` のあとの回数）、
/// キーを打つたびに打ちかけのキーが変わるので、間を数え直す
type Wait = (Waiting, String);

/// 案内の出し方の状態
#[derive(Default)]
pub(super) struct KeyHintBand {
    /// タイマーを掛けた（または帯を出している）待ち
    wait: Option<Wait>,
    /// 間が空いて、帯を出しているか
    shown: bool,
    /// 間を待つタイマー（捨てると止まる）
    timer: Option<Task<()>>,
    /// 帯を出す場所（待ちが変わるたびに決め直す）
    placement: Placement,
}

/// 帯を出す場所
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// まだ決めていない。下に見えない帯を描いて、カーソルの行にかかるかを確かめる 1 フレーム
    #[default]
    Measuring,
    /// ステータスバーのすぐ上
    Bottom,
    /// 本文の上の端（下に出すとカーソルの行が隠れるとき）
    Top,
}

/// 帯を置く足場: 本文の上の端のものと、ステータスバーのすぐ上のもの（出すのはどちらか 1 つ）
pub(super) struct KeyHintSlots {
    pub(super) top: Option<AnyElement>,
    pub(super) bottom: Option<AnyElement>,
}

/// 見せる文にした案内（キーと説明の並びと、最後に添える一言）
type Lines = (Vec<(&'static str, &'static str)>, Option<&'static str>);

/// 案内を、その言語の文にする
fn lines(hints: &KeyHints, language: Language) -> Lines {
    let entries = hints
        .entries
        .iter()
        .map(|hint| (hint.keys, translate(language, hint.description)))
        .collect();
    (entries, hints.note.map(|note| translate(language, note)))
}

impl DocumentView {
    /// 今、案内を出す相手になる待ち。Vim を使っていて、設定で切っておらず、本文（表ではない）にフォーカスがあるときだけ
    fn key_hint_wait(&self, window: &Window, cx: &Context<Self>) -> Option<Wait> {
        if !self.vim_enabled() || !self.config.vim.key_hints || self.shows_table() {
            return None;
        }
        let on_editor = self.state.read(cx).focus_handle(cx).is_focused(window);
        if !(on_editor || self.focus.holder.is_focused(window)) {
            return None;
        }
        Some((self.vim.waiting()?, self.vim.pending_keys()))
    }

    /// 待ちが変わっていたら、帯を消してタイマーを掛け直す（待ちがなくなったら、タイマーも捨てる）。
    /// 待ちを変える箇所が多い（キー・マウス・フォーカス・設定）ので、描くときに見る
    fn sync_key_hints(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wait = self.key_hint_wait(window, cx);
        if wait == self.key_hints.wait {
            return;
        }
        self.key_hints.shown = false;
        self.key_hints.placement = Placement::Measuring;
        self.key_hints.timer = wait.is_some().then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(KEY_HINT_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    this.key_hints.shown = true;
                    cx.notify();
                });
            })
        });
        self.key_hints.wait = wait;
    }

    /// タブに戻ってきたら、間を数え直す。描かれていない間は待ちの変わり目を見ていないので、その間に切れた
    /// タイマーで戻ったとたんに帯を出さないよう、掛けていた待ちを忘れる（次に描くときに掛け直す）
    pub(super) fn restart_key_hints(&mut self) {
        self.key_hints = KeyHintBand::default();
    }

    /// 出している案内（間が空くまでと、待ちがないときは `None`）
    pub(super) fn shown_key_hints(&self) -> Option<KeyHints> {
        let (waiting, _) = self.key_hints.wait.as_ref()?;
        self.key_hints.shown.then(|| waiting.hints())
    }

    /// 帯の場所を決める見えない要素。描かれた帯とカーソルの行が重なるかを見て、次のフレームから
    /// その場所に出す（描いている途中なので、状態を変えるのは描き終えてから）
    fn measure_key_hints(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let state = self.state.clone();
        let cursor = self.shown_cursor(cx);
        canvas(
            move |band, window, cx| {
                let caret = state.read(cx).range_to_bounds(&(cursor..cursor));
                let covered = caret.is_some_and(|caret| {
                    caret.bottom() > band.top() && caret.top() < band.bottom()
                });
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if this.key_hints.placement == Placement::Measuring {
                            this.key_hints.placement = if covered {
                                Placement::Top
                            } else {
                                Placement::Bottom
                            };
                            cx.notify();
                        }
                    });
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// 案内の帯。高さ 0 の足場から本文に重ねて描く: ふつうはステータスバーのすぐ上の足場から上へ、
    /// カーソルの行にかかるときは本文の上の端の足場から下へ
    pub(super) fn render_key_hints(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> KeyHintSlots {
        self.sync_key_hints(window, cx);
        let mut slots = KeyHintSlots {
            top: None,
            bottom: None,
        };
        let Some(hints) = self.shown_key_hints() else {
            return slots;
        };
        let placement = self.key_hints.placement;
        let measure = (placement == Placement::Measuring).then(|| self.measure_key_hints(cx));
        let (entries, note) = lines(&hints, crate::i18n::language());
        let theme = cx.theme();
        let entries = entries.into_iter().map(|(keys, description)| {
            h_flex()
                .w(px(ENTRY_WIDTH))
                .max_w_full()
                .gap_2()
                .child(
                    div()
                        .w(px(KEYS_WIDTH))
                        .flex_none()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.foreground)
                        .child(keys),
                )
                .child(div().min_w_0().truncate().child(description))
        });
        let band = div()
            .id(BAND_ID)
            .absolute()
            .left_0()
            .w_full()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_0p5()
            .text_xs()
            .text_color(theme.muted_foreground)
            .bg(theme.status_bar)
            .border_color(theme.border)
            .map(|band| match placement {
                Placement::Top => band.top_0().border_b_1(),
                Placement::Bottom => band.bottom_0().border_t_1(),
                Placement::Measuring => band.bottom_0().border_t_1().opacity(0.),
            })
            .children(entries)
            .children(note.map(|note| div().w_full().child(note)))
            .children(measure)
            .test_support();
        let slot = div()
            .relative()
            .flex_none()
            .w_full()
            .h_0()
            .child(band)
            .into_any_element();
        match placement {
            Placement::Top => slots.top = Some(slot),
            Placement::Bottom | Placement::Measuring => slots.bottom = Some(slot),
        }
        slots
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::vim::Place;

    /// 説明と一言は、その言語の文になる。キーはそのまま
    #[test]
    fn hints_are_translated() {
        let hints = Waiting::G(Place::Normal).hints();
        let (english, _) = lines(&hints, Language::En);
        let (japanese, _) = lines(&hints, Language::Ja);
        assert!(english.contains(&("g", "Go to the first line")));
        assert!(japanese.contains(&("g", "最初の行へ")));
        assert!(japanese.contains(&("t", "次のタブ")));
        assert_eq!(english.len(), japanese.len());
    }

    /// 日本語では、どの待ちの説明と一言にも訳がある（英語のまま出るものがない）
    #[test]
    fn every_hint_has_a_japanese_translation() {
        use zz_core::search::Direction;
        let after = |key: &'static str| {
            let mut harness = zz_core::vim::harness::Harness::new("a|b\n");
            harness.keys(key);
            harness.vim.waiting().expect("waiting")
        };
        let waits = [
            after("g"),
            after("vg"),
            after("dg"),
            after("gUg"),
            after("Z"),
            after("z"),
            after("d"),
            after("g~"),
            after("di"),
            after("\""),
            after("m"),
            after("'"),
            after("q"),
            after("@"),
            Waiting::Bracket(Direction::Forward),
            Waiting::Bracket(Direction::Backward),
        ];
        for waiting in waits {
            let hints = waiting.hints();
            let (english, english_note) = lines(&hints, Language::En);
            let (japanese, japanese_note) = lines(&hints, Language::Ja);
            for (english, japanese) in english.iter().zip(&japanese) {
                assert_eq!(english.0, japanese.0);
                assert_ne!(english.1, japanese.1, "{waiting:?}");
            }
            assert_eq!(english_note.is_some(), japanese_note.is_some());
            if english_note.is_some() {
                assert_ne!(english_note, japanese_note, "{waiting:?}");
            }
        }
    }
}
