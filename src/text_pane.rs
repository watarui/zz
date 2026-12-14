//! 本文の画面（`TextPane`）: テキストを Core の表示の計算（`zz_core::layout`）で並べ、zz の `Element` で描く。
//!
//! 今は読むだけの画面で、編集・IME・カーソルは持たない（主のカーソルは頭に置いたままで、その行を現在行として描く）。
//! テキストは「読んだテキストを受け取って置き換える」入口（[`TextPane::replace`]）からだけ入る。
//!
//! 1 フレームの流れ（Shell と Core の受け渡し）:
//!
//! 1. Core の `plan` が返した、測ってほしい文字列（`Piece`）を配置し（[`shape`]）、表示のキャッシュに入れる。
//!    空になるまで繰り返す
//! 2. Core の `view` が返した描くものの列（`DrawList`）を、配置した行と一緒に [`element`] が描く
//!
//! 字の大きさは、親の要素の字の大きさを受け継ぐ（等幅のフォント・太さ・借り先・行の高さは、この画面が決める）。

mod colors;
mod element;
mod input;
mod shape;

use std::collections::HashSet;

use gpui_kit::base::input::Rope;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, Context, Font, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, ShapedLine, Styled as _, TextRun, Window, div, relative,
};
use zz_core::config::{CursorBlinking, TabWidth};
use zz_core::layout::cache::{LayoutCache, Piece, PieceKey};
use zz_core::layout::gutter::Gutter;
use zz_core::layout::scroll::{Screen, Scroll, SoftWrap};
use zz_core::layout::view::{
    self, CursorShape, DrawList, Invisibles, SelectionShape, ViewInput, plan,
};
use zz_core::syntax::Language;
use zz_core::text::{RopeText, Selections, TextSource as _};

use crate::theme::{MonoFallbacks as _, mono_font_weight};
use colors::Colors;
use element::TextElement;
use input::Input;
pub(crate) use input::Reach;
use shape::{ShapedPiece, Shapes, Typeface, shape_piece};

/// 行の高さ（字の大きさに対する割合。エディタコンポーネントと同じ）
const LINE_HEIGHT: f32 = 1.5;

/// 本文の上の空き（px）
const TOP_PADDING: f32 = 8.0;

/// 本文の右の空き（px）
const RIGHT_PADDING: f32 = 10.0;

/// 1 フレームで `plan` を繰り返す回数の上限（折り返して高くなった行で、見える行が変わる分）
const PLAN_ROUNDS: usize = 8;

/// 本文の画面
pub(crate) struct TextPane {
    text: RopeText,
    selections: Selections,
    soft_wrap: SoftWrap,
    layout: LayoutCache,
    scroll: Scroll,
    shapes: Shapes,
    /// 配置したときのフォントと大きさ（変わったら、測ったものを全部捨てる）
    typeface: Option<(Font, Pixels)>,
    colors: Colors,
    input: Input,
    /// 最後に描いたもの（スクロールバーを押した所の判定とテストが読む）
    drawn: Option<Drawn>,
}

/// 最後に描いたもの
pub(super) struct Drawn {
    list: DrawList,
    screen: Screen,
    /// 画面の全体
    bounds: Bounds<Pixels>,
}

/// 描くのに要る、フォントの値（フレームごとに、受け継いだ字のスタイルから作る）
pub(super) struct Look {
    typeface: Typeface,
    line_height: Pixels,
    /// 数字 1 つの幅（行番号の列の幅を決める）
    digit_width: f32,
    space_width: f32,
}

/// 1 フレームで描くもの: 描くものの列と、それを描くのに使う配置した行
pub(super) struct Frame {
    list: DrawList,
    gutter: Gutter,
    line_height: Pixels,
    /// 画面の行ごとの、配置した行
    rows: Vec<RowShapes>,
    /// どの入力でスクロールするか（スクロールバーは [`Reach::Scrolling`] の画面だけが描く）
    reach: Reach,
}

/// 画面の行 1 つの、配置した行
pub(super) struct RowShapes {
    /// 文字列ごとの、本文の左端からの x と、配置した行
    pieces: Vec<(f32, ShapedLine)>,
    /// 行番号（折り返した続きの画面の行にはない）
    number: Option<ShapedLine>,
}

impl TextPane {
    /// 空の画面。`reach` は、キーとマウスを受けるか
    pub(crate) fn new(soft_wrap: SoftWrap, reach: Reach, cx: &mut Context<Self>) -> Self {
        Self {
            text: RopeText::new(""),
            selections: Selections::cursor(0),
            soft_wrap,
            layout: LayoutCache::default(),
            scroll: Scroll::default(),
            shapes: Shapes::default(),
            typeface: None,
            colors: Colors::default(),
            input: Input::new(reach, cx),
            drawn: None,
        }
    }

    /// テキストを `text`（言語 `language`）に置き換える。スクロール位置は頭に戻す
    pub(crate) fn replace(&mut self, text: Rope, language: &Language, cx: &mut Context<Self>) {
        self.text = RopeText(text);
        self.selections = Selections::cursor(0);
        self.layout.clear();
        self.shapes.clear();
        self.scroll = Scroll::default();
        self.colors.replace(self.text.rope(), language, cx);
        cx.notify();
    }

    /// 今のテキスト（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.text.rope().to_string()
    }

    /// 描く画面の大きさ。`bounds` は画面の全体
    fn screen(&self, bounds: Bounds<Pixels>, gutter: Gutter, look: &Look) -> Screen {
        Screen {
            width: (f32::from(bounds.size.width) - gutter.width - RIGHT_PADDING).max(0.0),
            height: (f32::from(bounds.size.height) - TOP_PADDING).max(0.0),
            line_height: f32::from(look.line_height),
            space_width: look.space_width,
            soft_wrap: self.soft_wrap,
            tab_width: TabWidth::DEFAULT,
            scroll_margin: 0,
        }
    }

    /// 1 フレームで描くものを作る: 見えている文字列を配置して表示のキャッシュに入れ、描くものの列を作る
    fn frame(&mut self, bounds: Bounds<Pixels>, look: &Look, window: &Window, cx: &App) -> Frame {
        let typeface = Some((look.typeface.font.clone(), look.typeface.size));
        if self.typeface != typeface {
            self.typeface = typeface;
            self.layout.clear();
            self.shapes.clear();
        }
        self.shapes.recolor(self.colors.version());
        let gutter = Gutter::new(self.text.line_count(), look.digit_width);
        let screen = self.screen(bounds, gutter, look);
        let resolver = &*cx.theme().highlight_theme;
        let input = ViewInput {
            text: &self.text,
            selections: &self.selections,
            shape: SelectionShape::Exclusive,
            cursor_shape: CursorShape::Bar,
            blinking: CursorBlinking::Solid,
            composition: &[],
            matches: &[],
            current_match: None,
            changes: &[],
            invisibles: Invisibles::Hidden,
        };
        let shape = |piece: &Piece| {
            let line_start = self.text.line_start(piece.key().line);
            let range = line_start + piece.start()..line_start + piece.start() + piece.text().len();
            let styles = self.colors.styles(&range, resolver);
            shape_piece(
                window,
                piece,
                line_start,
                &styles,
                &look.typeface,
                screen.tab_stop(),
            )
        };
        for _ in 0..PLAN_ROUNDS {
            let pieces = plan(&input, self.scroll, &screen, &self.layout);
            if pieces.is_empty() {
                break;
            }
            for piece in &pieces {
                let (measured, shaped) = shape(piece);
                self.layout.insert(piece, &measured, &screen);
                self.shapes.insert(piece.key(), shaped);
            }
        }
        let list = view::view(&input, self.scroll, &screen, &self.layout, 0);
        // 測ってあるが、配置した行がない文字列（色が変わった）は、配置した行だけを作り直す
        let drawn: HashSet<PieceKey> = list
            .rows
            .iter()
            .flat_map(|row| row.pieces.iter().map(|piece| piece.key))
            .collect();
        for &key in &drawn {
            if self.shapes.get(key).is_none() {
                let (_, shaped) = shape(&view::piece(&self.text, key));
                self.shapes.insert(key, shaped);
            }
        }
        self.shapes.retain(|key| drawn.contains(key));
        let current = self.text.line_of(self.selections.primary().head());
        let rows = list
            .rows
            .iter()
            .map(|row| RowShapes {
                pieces: row
                    .pieces
                    .iter()
                    .filter_map(|piece| Some((piece.x, self.shapes.get(piece.key)?)))
                    .flat_map(|(x, shaped): (f32, &ShapedPiece)| {
                        shaped
                            .runs
                            .iter()
                            .map(move |(left, line)| (x + left, line.clone()))
                    })
                    .collect(),
                number: row
                    .number
                    .map(|number| shape_number(window, number, row.line == current, look, cx)),
            })
            .collect();
        self.drawn = Some(Drawn {
            list: list.clone(),
            screen,
            bounds,
        });
        Frame {
            list,
            gutter,
            line_height: look.line_height,
            rows,
            reach: self.input.reach(),
        }
    }
}

/// 行番号 `number` を配置する。現在行の行番号は本文の色、ほかは薄い色
fn shape_number(
    window: &Window,
    number: usize,
    current: bool,
    look: &Look,
    cx: &App,
) -> ShapedLine {
    let theme = cx.theme();
    let color = if current {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    let label = number.to_string();
    let run = TextRun {
        len: label.len(),
        font: look.typeface.font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(label.into(), look.typeface.size, &[run], None)
}

impl Look {
    /// 受け継いだ字のスタイルから
    fn current(window: &Window, cx: &App) -> Self {
        let style = window.text_style();
        let rem = window.rem_size();
        let size = style.font_size.to_pixels(rem);
        let typeface = Typeface {
            font: style.font(),
            size,
            color: cx.theme().foreground,
        };
        let width = |text: &'static str| {
            let run = TextRun {
                len: text.len(),
                font: typeface.font.clone(),
                color: typeface.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(text.into(), size, &[run], None)
                    .width,
            )
        };
        Self {
            digit_width: width("0"),
            space_width: width(" "),
            line_height: style.line_height_in_pixels(rem),
            typeface,
        }
    }
}

impl Render for TextPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let family = cx.theme().mono_font_family.clone();
        let pane = div()
            .size_full()
            .font_family(family)
            .font_weight(mono_font_weight(cx))
            .mono_fallbacks(cx)
            .line_height(relative(LINE_HEIGHT))
            .child(TextElement::new(cx.entity()));
        match &self.input {
            Input::Wheel(_) => pane,
            Input::Scrolls(scrolling) => pane
                .track_focus(scrolling.focus())
                .on_key_down(cx.listener(Self::key_down)),
        }
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod ui_tests;
