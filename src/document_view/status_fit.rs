//! 狭いウインドウのステータスバーの収め方（[`zz_core::layout::status_fit`]）に渡す幅を測る。
//!
//! 縮めない物（モード表示・位置・ボタン）の幅は、配置したあと（prepaint）でないと分からない。そこで、描いた
//! フレームで測って覚え、次に描くときの収め方をそれで決める。文（通知メッセージ・レコードの案内・キーガイドの
//! 案内）の幅は、覚えたステータスバーの文字の形（フォントと大きさ）で、描くときに今の文を組んで測る（切り詰めて
//! 描いていても、切り詰めない幅が要るため）。
//!
//! 配置したあとに測り直して決めた収め方が、そのフレームで使ったものと違えば、もう 1 度描く。収め方は縮めない物の
//! 幅を変えないので、2 度目で落ち着く。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Bounds, Font, FontWeight, Hsla, IntoElement as _, Pixels, Rems, SharedString,
    Styled as _, TextRun, Window, canvas, rems,
};
use zz_core::layout::status_fit::{StatusFit, StatusWidths, status_fit};

/// ステータスバーの左と右の間
pub(super) const BETWEEN: Rems = rems(1.);
/// ステータスバーの右側の項目の間
pub(super) const ITEM_GAP: Rems = rems(0.5);
/// キーガイドの案内を描かないときの、右端の余白
pub(super) const END_PAD: Rems = rems(0.75);
/// キーガイドの案内の左右の余白
pub(super) const HINT_PAD: Rems = rems(0.75);
/// キーガイドの案内の文字の太さ
pub(super) const HINT_WEIGHT: FontWeight = FontWeight::MEDIUM;

/// 描くときに分かっている、ステータスバーの文と形
#[derive(Debug, Clone)]
pub(super) struct StatusTexts {
    /// モード表示の右の文（打ちかけのキーと通知メッセージ。検索の間は空）
    pub notice: String,
    /// レコードの案内（固定長のレコードのタブだけ）
    pub records: Option<String>,
    /// キーガイドの案内に出すキー（案内を出すタブだけ）
    pub hint: Option<String>,
    /// 選択の要約を描くなら、その右の間（描かないなら 0）
    pub summary_gap: Rems,
}

/// 配置したあとに測ったもの
#[derive(Debug, Clone)]
struct Placed {
    /// ステータスバーの幅（論理ピクセル）
    bar: f32,
    /// 左側の、左端から最後の子（通知メッセージか、検索の入力欄）の左端までの幅（間を含む）
    left: f32,
    /// 縮めない右側の、位置の左端から、レコードの案内の左端（なければ最後のボタンの右端）までの幅
    right: f32,
    /// ステータスバーの文字のフォント
    font: Font,
    /// ステータスバーの文字の大きさ
    font_size: Pixels,
}

/// ステータスバーの幅を測って覚えるもの（タブの画面に 1 つ）。描くとき（`&self`）と配置したあと（`'static` の
/// 呼び返し）の両方から読み書きするので、`Rc` に入れて `Cell` で持つ
#[derive(Default)]
pub(super) struct StatusMeasure {
    /// 最後に配置したときに測ったもの（まだ配置していなければ `None`）
    placed: RefCell<Option<Placed>>,
    /// 配置している途中の左側の幅（[`Placed::left`]）
    left: Cell<f32>,
    /// 配置している途中の、縮めない右側の幅（[`Placed::right`]）
    right: Cell<f32>,
    /// 最後に描いたときの収め方
    used: Cell<Option<StatusFit>>,
}

impl StatusMeasure {
    /// 今の文で描く収め方（覚えた幅から決める。まだ配置していなければ全部を出す）。描いたものとして覚える
    pub(super) fn fit(&self, texts: &StatusTexts, window: &Window) -> StatusFit {
        let fit = self.decide(texts, window);
        self.used.set(Some(fit));
        fit
    }

    /// 覚えた幅と今の文から決めた収め方
    fn decide(&self, texts: &StatusTexts, window: &Window) -> StatusFit {
        let placed = self.placed.borrow();
        let Some(placed) = placed.as_ref() else {
            return StatusFit::WHOLE;
        };
        let rem = window.rem_size();
        let length = |length: Rems| f32::from(length.to_pixels(rem));
        let width = |text: &str, font: &Font| natural_width(text, font, placed.font_size, window);
        let hint_font = Font {
            weight: HINT_WEIGHT,
            ..placed.font.clone()
        };
        status_fit(StatusWidths {
            bar: placed.bar,
            fixed: placed.left
                + length(BETWEEN)
                + length(texts.summary_gap)
                + placed.right
                + length(END_PAD),
            notice: width(&texts.notice, &placed.font),
            records: texts
                .records
                .as_deref()
                .map_or(0., |records| width(records, &placed.font)),
            key_guide_hint: texts.hint.as_deref().map(|keys| {
                length(ITEM_GAP) + width(keys, &hint_font) + length(HINT_PAD) * 2. - length(END_PAD)
            }),
        })
    }

    /// 左側に付ける: 子を配置したら、左端から最後の子の左端までの幅を覚える
    pub(super) fn measure_left(
        self: &Rc<Self>,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let this = Rc::clone(self);
        move |children, _, _| {
            if let (Some(first), Some(last)) = (children.first(), children.last()) {
                this.left.set(f32::from(last.left() - first.left()));
            }
        }
    }

    /// 縮めない右側（位置・ボタン・レコードの案内）に付ける: 子を配置したら、位置の左端から、レコードの案内の左端
    /// （`records` が偽なら最後のボタンの右端）までの幅を覚える
    pub(super) fn measure_fixed(
        self: &Rc<Self>,
        records: bool,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let this = Rc::clone(self);
        move |children, _, _| {
            if let (Some(first), Some(last)) = (children.first(), children.last()) {
                let end = if records { last.left() } else { last.right() };
                this.right.set(f32::from(end - first.left()));
            }
        }
    }

    /// ステータスバーのいちばんあとの子にする、見えない箱（ステータスバーと同じ大きさ）。配置したら、ステータスバーの
    /// 幅と文字の形を覚える。覚えたもので決め直した収め方が、描いたものと違えば、もう 1 度描く
    pub(super) fn finish(self: &Rc<Self>, texts: StatusTexts) -> AnyElement {
        let this = Rc::clone(self);
        canvas(
            move |bounds, window, _| {
                let style = window.text_style();
                this.placed.replace(Some(Placed {
                    bar: f32::from(bounds.size.width),
                    left: this.left.get(),
                    right: this.right.get(),
                    font: style.font(),
                    font_size: style.font_size.to_pixels(window.rem_size()),
                }));
                if this.used.get() != Some(this.decide(&texts, window)) {
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
        .into_any_element()
    }
}

/// `text` を、そのフォントと大きさで組んだ幅（論理ピクセル）。GPUI が文を配置するときと同じく、行ごとに組んだ
/// いちばん広い行の幅を切り上げる
fn natural_width(text: &str, font: &Font, size: Pixels, window: &Window) -> f32 {
    text.split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let run = TextRun {
                len: line.len(),
                font: font.clone(),
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = window.text_system().shape_line(
                SharedString::from(line.to_string()),
                size,
                &[run],
                None,
            );
            f32::from(shaped.width).ceil()
        })
        .fold(0., f32::max)
}
