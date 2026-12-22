//! 本文の画面（`TextPane`）: テキストを Core の表示の計算（`zz_core::layout`）で並べ、zz の `Element` で描く。
//!
//! 読むだけの画面（パレットのプレビュー）は、テキストを「読んだテキストを受け取って置き換える」入口
//! （[`TextPane::replace`]）からだけ受け取り、主のカーソルを頭に置いたまま、その行を現在行として描く。
//! 編集するタブ（[`Reach::Editing`]）は、持ち主が本文の型の今の中身と選択を渡し（[`TextPane::edited`]・
//! [`TextPane::select`]）、この画面はカーソルも描く。キーは持ち主が受け、この画面はホイールとスクロールバーを受ける。
//!
//! 1 フレームの流れ（Shell と Core の受け渡し）:
//!
//! 1. Core の `plan` が返した、測ってほしい文字列（`Piece`）を配置し（[`shape`]）、表示のキャッシュに入れる。
//!    空になるまで繰り返す
//! 2. Core の `view` が返した描くものの列（`DrawList`）を、配置した行と一緒に [`element`] が描く
//! 3. 前に描いたときからスクロールしていたら、そのスクロールバーのつまみを出す（[`thumbs`]）
//! 4. 描くものの列の「次に描き直す時」（カーソルの点滅）と、つまみが薄くなる時の早いほうに、描き直しを頼む
//!    （[`redraw`]）
//!
//! 字の大きさは、親の要素の字の大きさを受け継ぐ（等幅のフォント・太さ・借り先・行の高さは、この画面が決める）。

mod blink;
mod change_marks;
mod colors;
mod element;
mod input;
mod invisibles;
mod redraw;
mod shape;
mod thumbs;

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::base::input::Rope;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, Context, FocusHandle, Font, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Point, Render, ShapedLine, Styled as _, TextRun, Window, div,
    point, px, relative, size,
};
use zz_core::app::change_marks::Setting;
use zz_core::app::find::FindBarHighlight;
use zz_core::config::{CursorBlinking, TabWidth};
use zz_core::layout::cache::{LayoutCache, LineChange, Piece, PieceKey};
use zz_core::layout::cursor::Redraw;
use zz_core::layout::gutter::{Gutter, LineNumbers};
use zz_core::layout::line::{ScreenPoint, offset_at};
use zz_core::layout::row_labels::{RangeFill, RowLabel, RowLabels};
use zz_core::layout::screen::{ScreenRows, Viewport, VisibleLines, WrappedRows};
use zz_core::layout::scroll::{
    Fit, LineRow, Placement, Resize, Screen, Scroll, Sight, SoftWrap, follow, place, resized, sight,
};
use zz_core::layout::view::{
    self, CursorDisplay, CursorRole, CursorShape, DrawList, IndentGuides, Invisibles,
    SelectionShape, ViewInput, plan,
};
use zz_core::next::SearchHighlight;
use zz_core::pattern::match_marks::MatchMarkKind;
use zz_core::syntax::Language;
use zz_core::text::history::EmptyLastLine;
use zz_core::text::{RopeText, Selections, TextChanges, TextSource as _, floor_char_boundary};

use crate::theme::{MonoFallbacks as _, mono_font_weight};
use blink::Blink;
pub(crate) use change_marks::ChangeBase;
use change_marks::ChangeTracker;
use colors::Colors;
pub(crate) use colors::Highlight;
use element::TextElement;
use input::Input;
pub(crate) use input::{PaneEvent, Reach};
use invisibles::InvisibleMarks;
use redraw::RedrawTimer;
use shape::{ShapedPiece, Shapes, Typeface, shape_piece};
use thumbs::{Bar, ThumbLooks};
use zz_core::layout::positions::ShapedRun;

/// 行の高さ（字の大きさに対する割合）
const LINE_HEIGHT: f32 = 1.5;

/// 本文の上の空き（px）
const TOP_PADDING: f32 = 8.0;

/// 本文の右の空き（px）
const RIGHT_PADDING: f32 = 10.0;

/// 1 フレームで `plan` を繰り返す回数の上限（折り返して高くなった行で、見える行が変わる分）
const PLAN_ROUNDS: usize = 8;

/// 1 フレームで塗る検索の一致の数の上限（見えている行の分なので、ふつうは届かない）
const MATCH_LIMIT: usize = 10_000;

/// 本文の画面の見せ方。テキストのタブは設定と付帯情報から決め（[`TextPane::set_options`]）、読むだけの画面は
/// [`PaneOptions::reading`] のまま
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaneOptions {
    pub(crate) soft_wrap: SoftWrap,
    pub(crate) tab_width: TabWidth,
    /// カーソルを追うときに上下に空ける画面の行の数（Vim の 'scrolloff'。画面が低ければ Core が抑える）
    pub(crate) scroll_margin: usize,
    pub(crate) line_numbers: LineNumbers,
    /// カーソルの点滅（設定の `[cursor] blinking`）。フォーカスがないときとウインドウが前にないときは点滅させない
    pub(crate) blinking: CursorBlinking,
    /// 不可視文字を記号で描くか
    pub(crate) invisibles: Invisibles,
    /// 字下げの線を引くか
    pub(crate) indent_guides: IndentGuides,
    /// 変更箇所の印の帯（設定の `[editor] change_marks`。比べる相手は [`TextPane::compare_with`] で渡す）
    pub(crate) change_marks: Setting,
}

impl PaneOptions {
    /// 読むだけの画面（パレットのプレビュー）: 折り返さず、タブの幅は既定、余白なし、行番号を出す（カーソルは
    /// 描かない）
    pub(crate) const fn reading() -> Self {
        Self {
            soft_wrap: SoftWrap::Off,
            tab_width: TabWidth::DEFAULT,
            scroll_margin: 0,
            line_numbers: LineNumbers::Shown,
            blinking: CursorBlinking::Solid,
            invisibles: Invisibles::Hidden,
            indent_guides: IndentGuides::Hidden,
            change_marks: Setting::Off,
        }
    }
}

/// 次に描くときに、どこが見えるようにスクロールするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reveal {
    /// スクロールしない
    Nothing,
    /// 主のカーソル
    Cursor,
    /// テキストの位置（テキストの頭からのバイト）
    At(usize),
}

/// 本文の画面
pub(crate) struct TextPane {
    text: RopeText,
    selections: Selections,
    /// 選択の塗り方とカーソルの形（編集するタブはモードで決める）
    shape: SelectionShape,
    cursor_shape: CursorShape,
    /// 次に描くときに、どこが見えるようにスクロールするか
    reveal: Reveal,
    /// 次に描くときに画面が高くなっていたら、最後の行より下の余分な空きを詰めるか（検索バーを開いた・閉じた）
    fit: Fit,
    /// IME の変換中の文字の範囲（下線を引く）
    composition: Vec<Range<usize>>,
    /// 塗る検索の一致（Vim の 'hlsearch' か検索バーの一致。塗らなければ `None`）
    matches: Option<PaintedMatches>,
    /// ルーラーに出す一致（検索バーが数えた、ファイル全体の一致の近いものをまとめた範囲。出さなければ空）
    ruler_matches: Vec<Range<usize>>,
    /// 改行で終わるテキストの後ろの空の行を、行として描くか（編集するタブは Vim が決める。読むだけの画面は描かない）
    empty_last_line: EmptyLastLine,
    /// カーソルと現在行を描くか（持ち主が、描くたびにフォーカスを見て決める）
    cursor_display: CursorDisplay,
    options: PaneOptions,
    layout: LayoutCache,
    scroll: Scroll,
    shapes: Shapes,
    /// 配置したときのフォントと大きさ（変わったら、測ったものを全部捨てる）
    typeface: Option<(Font, Pixels)>,
    colors: Colors,
    input: Input,
    /// 最後に描いたもの（スクロールバーを押した所の判定とテストが読む）
    drawn: Option<Drawn>,
    blink: Blink,
    /// 次に描き直すタイマー（カーソルの点滅とつまみの出し方）
    redraw: RedrawTimer,
    /// 変更箇所の印
    changes: ChangeTracker,
    /// 行の飾り（差分の一覧の行番号の欄・記号・行の背景と、変わった文字の塗り）。行番号の代わりに飾りの欄を出す
    /// とき（[`LineNumbers::Labeled`]）だけ描く
    row_labels: Option<Rc<dyn RowLabels>>,
}

/// 最後に描いたもの
pub(super) struct Drawn {
    list: DrawList,
    screen: Screen,
    /// 画面の全体
    bounds: Bounds<Pixels>,
    /// 本文の左上（ウインドウの座標。ガターの右、上の余白の下）
    text_origin: Point<Pixels>,
    /// ガター（変更箇所の印の帯を押した所の判定が読む）
    gutter: Gutter,
    /// いちばん上に見えていた画面の行（行が変わったら、持ち主に知らせる。変わったら縦のつまみを出す）
    top: LineRow,
    /// 本文の左端に見えていた、行の頭からの x（px。変わったら横のつまみを出す）
    edge: f64,
    /// 主のカーソルの画面の行がどう見えていたか（次に描くときに画面の大きさが変わっていたら、Core の `resized` に
    /// 渡す）
    cursor: Sight,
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
    /// どの入力でスクロールするか（スクロールバーは [`Reach::Wheel`] でない画面だけが描く）
    reach: Reach,
    /// 縦と横のつまみの濃さ
    thumbs: ThumbLooks,
    /// カーソルごとの、上に描く文字（ブロックカーソルの書記素を、背景の色で配置したもの。`list.cursors` と同じ順）
    glyphs: Vec<Option<ShapedLine>>,
    /// 不可視文字の記号（描く不可視文字があるときだけ配置する）
    marks: Option<InvisibleMarks>,
}

/// 画面の行 1 つの、配置した行
pub(super) struct RowShapes {
    /// 文字列ごとの、本文の左端からの x と、配置した行
    pieces: Vec<(f32, ShapedLine)>,
    /// 行番号（折り返した続きの画面の行にはない）
    number: Option<ShapedLine>,
    /// 行の飾りの欄（折り返した続きの画面の行にはない）
    labels: LabelShapes,
}

/// 画面の行 1 つの、行の飾りの欄の配置した行（出さない欄は `None`）
#[derive(Default)]
pub(super) struct LabelShapes {
    old: Option<ShapedLine>,
    new: Option<ShapedLine>,
    sign: Option<ShapedLine>,
}

impl TextPane {
    /// 空の画面。`options` は見せ方、`reach` は、キーとマウスを受けるか
    pub(crate) fn new(options: PaneOptions, reach: Reach, cx: &mut Context<Self>) -> Self {
        let mut pane = Self {
            text: RopeText::new(""),
            selections: Selections::cursor(0),
            shape: SelectionShape::Exclusive,
            cursor_shape: CursorShape::Bar,
            reveal: Reveal::Nothing,
            fit: Fit::Skip,
            composition: Vec::new(),
            matches: None,
            ruler_matches: Vec::new(),
            empty_last_line: EmptyLastLine::Uncounted,
            cursor_display: CursorDisplay::Shown,
            options,
            layout: LayoutCache::default(),
            scroll: Scroll::default(),
            shapes: Shapes::default(),
            typeface: None,
            colors: Colors::default(),
            input: Input::new(reach, cx),
            drawn: None,
            blink: Blink::new(cx.background_executor().now()),
            redraw: RedrawTimer::default(),
            changes: ChangeTracker::new(),
            row_labels: None,
        };
        pane.place_changes(options.change_marks, cx);
        pane
    }

    /// テキストを `text`（言語 `language`）に置き換える。スクロール位置は頭に戻す。色を付けるかは、テキストの大きさで
    /// 決める（[`Highlight::by_size`]）
    pub(crate) fn replace(&mut self, text: Rope, language: &Language, cx: &mut Context<Self>) {
        self.text = RopeText(text);
        self.selections = Selections::cursor(0);
        self.layout.clear();
        self.shapes.clear();
        self.scroll = Scroll::default();
        let highlight = Highlight::by_size(language, self.text.len());
        self.colors
            .replace(self.text.rope(), language, highlight, cx);
        cx.notify();
    }

    /// テキストが変わった（編集するタブ）: `text`（言語 `language`。色を付けるかは `highlight`）を描く。`changes` は
    /// 前に渡してからの変更の一覧で、測ったもののうち変わった行だけを捨て（後ろの行の番号はずらす）、スクロール位置も
    /// 変わった行に合わせて保つ（一覧がなければ、測ったものを全部捨てる）。色は付け直すので、配置した行は全部捨てる
    pub(crate) fn edited(
        &mut self,
        text: RopeText,
        changes: &TextChanges,
        language: &Language,
        highlight: Highlight,
        cx: &mut Context<Self>,
    ) {
        self.text = text;
        self.selections = self.selections.clamped(&self.text);
        match changes {
            TextChanges::Each(changes) => {
                for change in changes {
                    let change = LineChange::of(change);
                    self.layout.edited(change);
                    self.scroll = self.scroll.edited(change);
                }
            }
            TextChanges::All => self.layout.clear(),
        }
        self.shapes.clear();
        self.colors
            .replace(self.text.rope(), language, highlight, cx);
        self.blink.restart(cx.background_executor().now());
        self.text_changed_for_marks(cx);
        cx.notify();
    }

    /// 配色が変わった（言語 `language`。色を付けるかは `highlight`）: 配色から決める色（CSV / TSV の列の色）を
    /// 付け直す
    pub(crate) fn theme_changed(
        &mut self,
        language: &Language,
        highlight: Highlight,
        cx: &mut Context<Self>,
    ) {
        self.colors
            .theme_changed(self.text.rope(), language, highlight, cx);
        self.shapes.clear();
        cx.notify();
    }

    /// 点滅を始めから数え直す（タブに戻ってきたとき。選んでいない間は描かないので、描くときに数え直す仕組みでは
    /// 気づけない）
    pub(crate) fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.blink.restart(cx.background_executor().now());
        cx.notify();
    }

    /// 選択の一覧と、塗り方・カーソルの形を替える（編集するタブ）。主のカーソルか形が変わったら、点滅を始めから
    /// 数え直す
    pub(crate) fn select(
        &mut self,
        selections: &Selections,
        shape: SelectionShape,
        cursor_shape: CursorShape,
        cx: &mut Context<Self>,
    ) {
        let selections = selections.clamped(&self.text);
        if selections.primary().head() != self.selections.primary().head()
            || cursor_shape != self.cursor_shape
        {
            self.blink.restart(cx.background_executor().now());
        }
        self.selections = selections;
        self.shape = shape;
        self.cursor_shape = cursor_shape;
        cx.notify();
    }

    /// 見せ方を替える（設定を読み直したとき）。タブの幅が変わったら、配置した行を捨てる（測ったものは、次に描く
    /// ときに表示のキャッシュが画面に合わせて捨てるか折り返し直す）。主のカーソルが見えるように追い直す
    pub(crate) fn set_options(&mut self, options: PaneOptions, cx: &mut Context<Self>) {
        if self.options == options {
            return;
        }
        if self.options.tab_width != options.tab_width {
            self.shapes.clear();
        }
        self.options = options;
        self.reveal = Reveal::Cursor;
        self.place_changes(options.change_marks, cx);
        cx.notify();
    }

    /// 行の飾りを替える（差分の一覧。なければ `None`）。描くのは、見せ方の行番号が飾りの欄
    /// （[`LineNumbers::Labeled`]）のときだけ
    pub(crate) fn label_rows(&mut self, labels: Option<Rc<dyn RowLabels>>, cx: &mut Context<Self>) {
        self.row_labels = labels;
        cx.notify();
    }

    /// 描く行の飾り（見せ方の行番号が飾りの欄のときだけ）
    fn shown_labels(&self) -> Option<Rc<dyn RowLabels>> {
        match self.options.line_numbers {
            LineNumbers::Labeled(_) => self.row_labels.clone(),
            LineNumbers::Shown | LineNumbers::Hidden => None,
        }
    }

    /// カーソルと現在行を描くかを替える。持ち主が描くたびに（この画面を描く前に）呼ぶので、描き直しは頼まない
    pub(crate) fn display_cursor(&mut self, display: CursorDisplay) {
        self.cursor_display = display;
    }

    /// 改行で終わるテキストの後ろの空の行を、行として描くかを替える（編集するタブ。Vim が行として覚えているか）
    pub(crate) fn count_empty_last_line(&mut self, empty: EmptyLastLine, cx: &mut Context<Self>) {
        if self.empty_last_line != empty {
            self.empty_last_line = empty;
            cx.notify();
        }
    }

    /// 描く行の数（改行で終わるテキストの後ろの空の行を描かないなら、その分少ない。Core の `drawn_lines`）
    fn lines(&self) -> usize {
        view::drawn_lines(&self.text, &self.selections, self.empty_last_line)
    }

    /// IME の変換中の文字の範囲を替える（下線を引く。変換していなければ空）
    pub(crate) fn mark_composition(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        if self.composition != ranges {
            self.composition = ranges;
            cx.notify();
        }
    }

    /// 塗る検索の一致を替える（塗らなければ `None`）
    pub(crate) fn highlight_matches(
        &mut self,
        matches: Option<PaintedMatches>,
        cx: &mut Context<Self>,
    ) {
        if self.matches != matches {
            self.matches = matches;
            cx.notify();
        }
    }

    /// ルーラーに出す一致を替える（出さなければ空）。替えたら true
    pub(crate) fn show_ruler_matches(
        &mut self,
        matches: &[Range<usize>],
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ruler_matches == matches {
            return false;
        }
        self.ruler_matches = matches.to_vec();
        cx.notify();
        true
    }

    /// 最後に描いた主のカーソルの四角（ウインドウの座標。IME の候補の窓を置く）。まだ描いていないか、主の
    /// カーソルが画面の外なら `None`
    pub(crate) fn cursor_bounds(&self) -> Option<Bounds<Pixels>> {
        let drawn = self.drawn.as_ref()?;
        let cursor = drawn
            .list
            .cursors
            .iter()
            .find(|cursor| cursor.role == CursorRole::Primary)?;
        let rect = cursor.rect;
        Some(Bounds::new(
            point(
                drawn.text_origin.x + px(rect.x),
                drawn.text_origin.y + px(rect.y),
            ),
            size(px(rect.width.max(1.0)), px(rect.height)),
        ))
    }

    /// 最後に描いた主のカーソルの上端が、本文の頭（上の余白の下）からどれだけ下にあるか（プレビューを開くとき、
    /// カーソルの行を同じ高さに見せる）。まだ描いていないか、主のカーソルが画面の外なら `None`
    pub(crate) fn cursor_top(&self) -> Option<Pixels> {
        let bounds = self.cursor_bounds()?;
        let drawn = self.drawn.as_ref()?;
        Some((bounds.top() - drawn.text_origin.y).max(px(0.)))
    }

    /// 最後に描いた主のカーソルの画面の行（画面の上の端から）と、画面の高さ（キーガイドの帯をどちらの端に出すかを決める）
    pub(crate) fn cursor_row(&self) -> Option<(std::ops::Range<Pixels>, Pixels)> {
        let cursor = self.cursor_bounds()?;
        let drawn = self.drawn.as_ref()?.bounds;
        let top = drawn.top();
        Some((cursor.top() - top..cursor.bottom() - top, drawn.size.height))
    }

    /// 次に描くときに、主のカーソルが見えるようにスクロールする（Core の `follow`）
    pub(crate) fn reveal_cursor(&mut self, cx: &mut Context<Self>) {
        self.reveal = Reveal::Cursor;
        cx.notify();
    }

    /// 次に描くときに、テキストの位置 `offset`（テキストの頭からのバイト）が見えるようにスクロールする（足した
    /// 選択など、主のカーソルでない所を見せる）
    pub(crate) fn reveal(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.reveal = Reveal::At(offset);
        cx.notify();
    }

    /// 次に描くときに、画面が高くなっていたら、最後の行より下の余分な空きを詰める（検索バーを開いた・閉じた。
    /// Core の `resized`）。カーソルの下の余白は残す
    pub(crate) fn fit_after_resize(&mut self, cx: &mut Context<Self>) {
        self.fit = Fit::Requested;
        cx.notify();
    }

    /// 画面の行 `rows` だけ下へ（負なら上へ）スクロールする（Vim の `Ctrl-E` `Ctrl-Y`）
    pub(crate) fn scroll_rows(&mut self, rows: isize, cx: &mut Context<Self>) {
        let scroll = self.scroll.down(rows, self.lines(), &self.layout);
        self.scroll_to(scroll, cx);
    }

    /// 主のカーソルの行を、画面の上・真ん中・下に置く（Vim の `zt` `zz` `zb`。最後に描いた画面の大きさで決める。
    /// まだ描いていなければ何もしない）
    pub(crate) fn place_cursor_line(&mut self, placement: Placement, cx: &mut Context<Self>) {
        let Some(drawn) = &self.drawn else {
            return;
        };
        let cursor = self.selections.primary().head();
        let scroll = place(
            self.scroll,
            cursor,
            placement,
            &self.text,
            &drawn.screen,
            &self.layout,
        );
        self.scroll_to(scroll, cx);
    }

    /// いちばん上に見えている行
    pub(crate) fn top_line(&self) -> usize {
        self.scroll.top.line
    }

    /// 今のスクロール位置（いちばん上の画面の行と、横に送った量。あとで [`Self::restore_scroll`] で戻す）
    pub(crate) fn scroll_position(&self) -> Scroll {
        self.scroll
    }

    /// スクロール位置を `scroll`（[`Self::scroll_position`] で取っておいたもの）に戻す。次に描くときにカーソルを
    /// 見せるよう頼んでいても、取りやめる（戻した位置のままにする）
    pub(crate) fn restore_scroll(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        self.reveal = Reveal::Nothing;
        self.scroll_to(scroll, cx);
    }

    /// 行 `line` の頭がいちばん上に来るようにスクロールする（描く最後の行までに抑える）
    pub(crate) fn scroll_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        let top = LineRow {
            line: line.min(self.lines().max(1) - 1),
            row: 0,
        };
        self.scroll_to(Scroll { top, ..self.scroll }, cx);
    }

    /// 最後に描いた画面の、見えている範囲（Vim の `H` `M` `L` `Ctrl-D` `Ctrl-F` が使う）: 全部見えている画面の行の
    /// 行と、1 画面の行数（見えている行の数）。余白は、カーソルを追うときに空ける画面の行の数と同じ。まだ描いて
    /// いなければ既定の値
    pub(crate) fn viewport(&self) -> Viewport {
        let Some(drawn) = &self.drawn else {
            return Viewport::default();
        };
        let full = drawn.screen.rows();
        // 一番上の画面の行が折り返した続きなら、その行の頭は見えていない
        let head_hidden = drawn
            .list
            .rows
            .first()
            .is_some_and(|row| row.number.is_none());
        let lines = VisibleLines::from_rows(
            drawn.list.rows.iter().take(full).map(|row| row.line),
            head_hidden,
        );
        Viewport {
            page_lines: lines.as_ref().map_or(1, |lines| lines.lines().count()),
            visible_lines: lines,
            scroll_margin: drawn.screen.margin(),
        }
    }

    /// 折り返した行の段（Vim の `gj` `gk` が使う。測った行のうち折り返した行の写し）。折り返さないなら `None`
    pub(crate) fn screen_rows(&self) -> Option<Box<dyn ScreenRows>> {
        match self.options.soft_wrap {
            SoftWrap::On => Some(Box::new(WrappedRows::of(&self.layout))),
            SoftWrap::Off => None,
        }
    }

    /// ウインドウの位置 `position` にあるテキストの位置（テキストの頭からのバイト。Core の `offset_at`）。最後に
    /// 描いた画面の行で決める: 描いた行より上なら一番上の、下なら一番下の画面の行。ガターの上は行の頭。まだ描いて
    /// いなければ `None`
    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let drawn = self.drawn.as_ref()?;
        let y = f32::from(position.y - drawn.text_origin.y);
        let rows = &drawn.list.rows;
        let row = rows
            .iter()
            .rev()
            .find(|row| row.y <= y)
            .or_else(|| rows.first())?;
        let line_start = self.text.line_start(row.line);
        let Some(layout) = self.layout.line(row.line) else {
            return Some(line_start);
        };
        let edge = match self.options.soft_wrap {
            SoftWrap::On => 0.0,
            SoftWrap::Off => self.scroll.left.edge(&self.layout, &drawn.screen),
        };
        let x = f64::from(f32::from(position.x - drawn.text_origin.x));
        let point = ScreenPoint {
            row: layout.row_of(row.bytes.start),
            x: x + edge,
        };
        Some(line_start + offset_at(layout, point))
    }

    /// テキストの位置 `offset` の字の左端の少し右の、画面の行の高さの真ん中（ウインドウの座標。マウスで押す所。
    /// テストとシナリオが押す）。最後に描いた画面の行になければ `None`
    #[cfg(any(test, feature = "scene-player"))]
    pub(crate) fn point_of(&self, offset: usize) -> Option<Point<Pixels>> {
        let drawn = self.drawn.as_ref()?;
        let line = self.text.line_of(offset);
        let in_line = offset - self.text.line_start(line);
        let layout = self.layout.line(line)?;
        let row = drawn.list.rows.iter().find(|row| {
            row.line == line && row.bytes.start <= in_line && in_line <= row.bytes.end
        })?;
        let x = layout.x_of(in_line) - layout.x_of(row.bytes.start);
        #[expect(clippy::cast_possible_truncation, reason = "画面の中の x は小さい")]
        let x = x as f32 + 1.0;
        Some(point(
            drawn.text_origin.x + px(x),
            drawn.text_origin.y + px(row.y + drawn.screen.line_height / 2.0),
        ))
    }

    /// ウインドウの座標 `position` を押したときのテキストの位置（押したときと同じ決め方。シナリオが、押す所が思った
    /// 位置に当たるかを確かめる）。まだ描いていなければ `None`
    #[cfg(feature = "scene-player")]
    pub(crate) fn offset_of_point(&self, position: Point<Pixels>) -> Option<usize> {
        self.offset_at(position)
    }

    /// キーを受けるフォーカス（ホイールだけを受ける画面にはない）
    pub(crate) fn focus_handle(&self) -> Option<&FocusHandle> {
        match &self.input {
            Input::Wheel(_) => None,
            Input::Scrolls(scrolling) | Input::Edits(scrolling) => Some(scrolling.focus()),
        }
    }

    /// 最後に描いた画面の全体（ウインドウの座標。テストで確かめる）
    #[cfg(test)]
    pub(crate) fn drawn_bounds(&self) -> Option<Bounds<Pixels>> {
        self.drawn.as_ref().map(|drawn| drawn.bounds)
    }

    /// 今のテキスト（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.text.rope().to_string()
    }

    /// ガター（行番号を出すか・印の帯の場所を取るか・行の数・数字の幅で決める）
    fn gutter(&self, look: &Look) -> Gutter {
        Gutter::of(
            self.options.line_numbers,
            self.changes.strip(),
            self.text.line_count(),
            look.digit_width,
        )
    }

    /// 描く画面の大きさ。`bounds` は画面の全体
    fn screen(&self, bounds: Bounds<Pixels>, gutter: Gutter, look: &Look) -> Screen {
        Screen {
            width: (f32::from(bounds.size.width) - gutter.width - RIGHT_PADDING).max(0.0),
            height: (f32::from(bounds.size.height) - TOP_PADDING).max(0.0),
            line_height: f32::from(look.line_height),
            space_width: look.space_width,
            soft_wrap: self.options.soft_wrap,
            tab_width: self.options.tab_width,
            scroll_margin: self.options.scroll_margin,
        }
    }

    /// 1 フレームで描くものを作る: 見えている文字列を配置して表示のキャッシュに入れ、描くものの列を作る。カーソルの
    /// 点滅とつまみの出し方で、次に描き直す時を仕掛ける
    fn frame(
        &mut self,
        bounds: Bounds<Pixels>,
        look: &Look,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        let now = cx.background_executor().now();
        let since = self.blink.elapsed(self.animating(window), now);
        let blinking = match since {
            Some(_) => self.options.blinking,
            None => CursorBlinking::Solid,
        };
        let typeface = Some((look.typeface.font.clone(), look.typeface.size));
        if self.typeface != typeface {
            self.typeface = typeface;
            self.layout.clear();
            self.shapes.clear();
        }
        self.shapes.recolor(self.colors.version());
        let gutter = self.gutter(look);
        let screen = self.screen(bounds, gutter, look);
        // 画面の幅・折り返すか・タブの幅が変わっていたら、測ったものを捨てるか折り返し直す
        self.layout.fit(&screen);
        let resolver = &*cx.theme().highlight_theme;
        let labels = self.shown_labels();
        let input = ViewInput {
            text: &self.text,
            selections: &self.selections,
            shape: self.shape,
            cursor_shape: self.cursor_shape,
            blinking,
            cursor_display: self.cursor_display,
            composition: &self.composition,
            matches: &[],
            current_match: None,
            ruler_matches: &self.ruler_matches,
            changes: self.changes.shown(),
            invisibles: self.options.invisibles,
            indent_guides: self.options.indent_guides,
            empty_last_line: self.empty_last_line,
            row_labels: labels.as_deref(),
            fills: &[],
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
        let mut measuring = Measuring {
            input: &input,
            screen: &screen,
            layout: &mut self.layout,
            shapes: &mut self.shapes,
            shape: &shape,
        };
        measuring.measure(self.scroll);
        // 画面の大きさが前に描いたときから変わっていたら、それに合わせて動かしてから、頼まれた所を見せる
        self.scroll = measuring.resized(self.drawn.as_ref(), &mut self.fit, self.scroll);
        self.scroll = measuring.reveal(&mut self.reveal, self.scroll);
        // 一致は測る所を変えないので、スクロール位置が決まってから求める
        let (matches, current_match) = painted_matches(
            self.matches.as_ref(),
            &self.text,
            self.scroll.top.line,
            &screen,
        );
        // 変わった文字の塗りも、見えている行の分だけ読む
        let fills = visible_fills(
            input.row_labels,
            self.scroll.top.line,
            &screen,
            self.text.line_count(),
        );
        let input = ViewInput {
            matches: &matches,
            current_match,
            fills: &fills,
            ..input
        };
        let since = since.unwrap_or(0);
        let list = view::view(&input, self.scroll, &screen, measuring.layout, since);
        measuring.keep_drawn(&list);
        let rows = self.row_shapes(&list, window, look, cx);
        let glyphs = list
            .cursors
            .iter()
            .map(|cursor| self.cursor_glyph(cursor, window, look, cx))
            .collect();
        let (thumbs, redraw) = self.remember_drawn(list.clone(), screen, bounds, gutter, now, cx);
        self.schedule_redraw(list.redraw.sooner(redraw), now, window, cx);
        Frame {
            marks: (!list.invisibles.is_empty())
                .then(|| InvisibleMarks::shape(window, &look.typeface, cx)),
            list,
            gutter,
            line_height: look.line_height,
            rows,
            reach: self.input.reach(),
            thumbs,
            glyphs,
        }
    }

    /// 描いたものと、主のカーソルの画面の行の見え方を覚える。前に描いたときからスクロールしていたら、そのつまみを
    /// 出し、いちばん上に見えている行が変わっていたら、持ち主に知らせる。つまみの濃さと、つまみのために次に描き
    /// 直す時を返す
    fn remember_drawn(
        &mut self,
        list: DrawList,
        screen: Screen,
        bounds: Bounds<Pixels>,
        gutter: Gutter,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> (ThumbLooks, Redraw) {
        let top = self.scroll.top;
        let edge = self.scroll.left.edge(&self.layout, &screen);
        let (thumbs, redraw) = self.show_thumbs(&list, top, edge, now);
        let scrolled = self
            .drawn
            .as_ref()
            .is_some_and(|drawn| drawn.top.line != top.line);
        let head = self.selections.primary().head();
        let cursor = sight(self.scroll, head, &self.text, &screen, &self.layout);
        self.drawn = Some(Drawn {
            list,
            screen,
            bounds,
            text_origin: point(
                bounds.left() + px(gutter.width),
                bounds.top() + px(TOP_PADDING),
            ),
            gutter,
            top,
            edge,
            cursor,
        });
        if scrolled {
            cx.emit(PaneEvent::Scrolled);
        }
        (thumbs, redraw)
    }

    /// 前に描いたときから、いちばん上の画面の行が変わっていたら縦の、本文の左端に見えている x が変わっていたら横の
    /// つまみを出す（描くつまみがあるときだけ。`list` は今描くもの）。今のつまみの濃さと、つまみのために次に描き直す
    /// 時を返す。スクロールバーを持たない画面は、つまみを描かず、描き直さない
    fn show_thumbs(
        &mut self,
        list: &DrawList,
        top: LineRow,
        edge: f64,
        now: Instant,
    ) -> (ThumbLooks, Redraw) {
        let before = self.drawn.as_ref().map(|drawn| (drawn.top, drawn.edge));
        let Some(thumbs) = self.input.thumbs() else {
            return (ThumbLooks::HIDDEN, Redraw::Never);
        };
        if let Some((before_top, before_edge)) = before {
            if before_top != top && !list.scrollbar.thumb.fills_track() {
                thumbs.scrolled(Bar::Vertical, now);
            }
            if (before_edge - edge).abs() > f64::EPSILON && list.sideways.is_some() {
                thumbs.scrolled(Bar::Sideways, now);
            }
        }
        thumbs.look(now)
    }

    /// 描く行ごとの、配置した文字列と行番号
    fn row_shapes(
        &self,
        list: &DrawList,
        window: &Window,
        look: &Look,
        cx: &App,
    ) -> Vec<RowShapes> {
        let current = self.text.line_of(self.selections.primary().head());
        list.rows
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
                    .filter(|_| self.options.line_numbers == LineNumbers::Shown)
                    .map(|number| {
                        let current = if row.line == current {
                            Current::Yes
                        } else {
                            Current::No
                        };
                        shape_number(window, number, current, look, cx)
                    }),
                labels: row
                    .label
                    .filter(|_| row.number.is_some())
                    .map_or_else(LabelShapes::default, |label| {
                        shape_labels(window, label, look, cx)
                    }),
            })
            .collect()
    }

    /// ブロックカーソルの上に描く文字: カーソルの書記素を、背景の色で配置したもの（行の終わり・ほかの形は `None`）
    fn cursor_glyph(
        &self,
        cursor: &view::CursorDraw,
        window: &Window,
        look: &Look,
        cx: &App,
    ) -> Option<ShapedLine> {
        if cursor.shape != CursorShape::Block {
            return None;
        }
        let line = self.text.line_of(cursor.offset);
        let start = self.text.line_start(line);
        let end = start + self.layout.line(line)?.grapheme_end(cursor.offset - start);
        let grapheme = self.text.slice(cursor.offset..end);
        if grapheme.is_empty() || grapheme.contains('\t') {
            return None;
        }
        let run = TextRun {
            len: grapheme.len(),
            font: look.typeface.font.clone(),
            color: crate::highlight::editor_background(cx),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        Some(
            window
                .text_system()
                .shape_line(grapheme.into(), look.typeface.size, &[run], None),
        )
    }
}

/// 本文に塗る検索の一致: Vim の検索（'hlsearch'）か、検索バーの一致（開いている間）。どれを今いる一致として
/// 濃くするかも、それぞれの Core の値が決める
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaintedMatches {
    Vim(SearchHighlight),
    FindBar(FindBarHighlight),
}

/// 塗る一致 `matches` の、見えている行（いちばん上の行 `top` から、画面の行の数より 1 つ多い行まで）の一致と、その
/// うち今いる一致（Vim の検索はカーソルのある一致か打っている間は飛ぶ先、検索バーは選んでいる一致）の番号。
/// 一致を求める手間は、見えている行の長さで決まる
fn painted_matches(
    matches: Option<&PaintedMatches>,
    text: &RopeText,
    top: usize,
    screen: &Screen,
) -> (Vec<Range<usize>>, Option<usize>) {
    let Some(matches) = matches else {
        return (Vec::new(), None);
    };
    let lines = top..(top + screen.visible_rows() + 1).min(text.line_count());
    let marks = match matches {
        PaintedMatches::Vim(search) => search.marks(text, lines),
        PaintedMatches::FindBar(found) => found.marks(text, lines, MATCH_LIMIT),
    };
    let current = marks
        .iter()
        .position(|mark| mark.kind == MatchMarkKind::Current);
    (marks.into_iter().map(|mark| mark.range).collect(), current)
}

/// 行の飾り `labels` の、見えている行（いちばん上の行 `top` から、画面の行の数より 1 つ多い行まで）の変わった文字の
/// 塗り（飾りがなければ空）
fn visible_fills(
    labels: Option<&dyn RowLabels>,
    top: usize,
    screen: &Screen,
    line_count: usize,
) -> Vec<RangeFill> {
    labels.map_or_else(Vec::new, |labels| {
        labels.fills(top..(top + screen.visible_rows() + 1).min(line_count))
    })
}

/// 見えている文字列を配置して、表示のキャッシュに入れる（1 フレームの間）
struct Measuring<'a, S> {
    input: &'a ViewInput<'a, RopeText>,
    screen: &'a Screen,
    layout: &'a mut LayoutCache,
    shapes: &'a mut Shapes,
    /// 文字列 1 つを配置する（Core に渡すグリフの位置と、描く配置した行）
    shape: &'a S,
}

impl<S: Fn(&Piece) -> (Vec<ShapedRun>, ShapedPiece)> Measuring<'_, S> {
    /// スクロール位置 `scroll` で、Core が測ってほしいと返す文字列（`plan`）がなくなるまで配置する（[`PLAN_ROUNDS`]
    /// 回まで）
    fn measure(&mut self, scroll: Scroll) {
        for _ in 0..PLAN_ROUNDS {
            let pieces = plan(self.input, scroll, self.screen, self.layout);
            if pieces.is_empty() {
                break;
            }
            for piece in &pieces {
                let (measured, shaped) = (self.shape)(piece);
                self.layout.insert(piece, &measured, self.screen);
                self.shapes.insert(piece.key(), shaped);
            }
        }
    }

    /// 描く文字列の配置した行だけを残す。測ってあるが、配置した行がない文字列（色が変わった）は、配置した行だけを
    /// 作り直す
    fn keep_drawn(&mut self, list: &DrawList) {
        let drawn: HashSet<PieceKey> = list
            .rows
            .iter()
            .flat_map(|row| row.pieces.iter().map(|piece| piece.key))
            .collect();
        for &key in &drawn {
            if self.shapes.get(key).is_none() {
                let (_, shaped) = (self.shape)(&view::piece(self.input.text, key));
                self.shapes.insert(key, shaped);
            }
        }
        self.shapes.retain(|key| drawn.contains(key));
    }

    /// 画面の大きさが前に描いたとき（`drawn`）から変わったあとのスクロール位置（Core の `resized`。`fit` は、高く
    /// なったら最後の行より下の余分な空きを詰めるかの頼みで、このフレームで使い切る）。まだ描いていなければ動かさ
    /// ない。動いたら、動いた先の見える行も配置する。上へ戻した先の行は測っていないことがあるので、測ってから
    /// もう 1 度求める
    fn resized(&mut self, drawn: Option<&Drawn>, fit: &mut Fit, scroll: Scroll) -> Scroll {
        let fit = std::mem::take(fit);
        let Some(drawn) = drawn else {
            return scroll;
        };
        let resize = Resize {
            before: drawn.screen,
            seen: drawn.cursor,
            fit,
        };
        let head = self.input.selections.primary().head();
        let lines = self.input.lines();
        let mut moved = scroll;
        for _ in 0..2 {
            moved = resized(
                scroll,
                &resize,
                head,
                lines,
                self.input.text,
                self.screen,
                self.layout,
            );
            if moved == scroll {
                break;
            }
            self.measure(moved);
        }
        moved
    }

    /// `reveal` の所が見えるようにスクロールした位置（動いた先の見える行も配置する）。`reveal` の頼みは、このフレームで
    /// 使い切る
    fn reveal(&mut self, reveal: &mut Reveal, scroll: Scroll) -> Scroll {
        let reveal = std::mem::replace(reveal, Reveal::Nothing);
        let text = self.input.text;
        match reveal {
            Reveal::Nothing => scroll,
            // カーソルの行は `plan` が測るので、測ったあとに追い、動いた先の見える行を測る
            Reveal::Cursor => {
                let head = self.input.selections.primary().head();
                let scroll = follow(scroll, head, text, self.screen, self.layout);
                self.measure(scroll);
                scroll
            }
            // ほかの所の行は測っていないことがある（測っていない行は、横には追えない）。追って見える所へ動かし、
            // 測ってから、もう 1 度追う
            Reveal::At(offset) => {
                let offset = floor_char_boundary(text, offset.min(text.len()));
                let mut scroll = scroll;
                for _ in 0..2 {
                    scroll = follow(scroll, offset, text, self.screen, self.layout);
                    self.measure(scroll);
                }
                scroll
            }
        }
    }
}

/// 現在行（主のカーソルの行）か
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Current {
    Yes,
    No,
}

/// 行番号の色: 現在行はテーマの現在行の行番号の色、ほかはテーマの行番号の色。テーマになければ、文字の色と薄い
/// 文字の色
fn number_color(current: Current, cx: &App) -> Hsla {
    let theme = cx.theme();
    let style = &theme.highlight_theme.style;
    match current {
        Current::Yes => style.editor_active_line_number.unwrap_or(theme.foreground),
        Current::No => style.editor_line_number.unwrap_or(theme.muted_foreground),
    }
}

/// 行番号 `number` を配置する（色は [`number_color`]）
fn shape_number(
    window: &Window,
    number: usize,
    current: Current,
    look: &Look,
    cx: &App,
) -> ShapedLine {
    shape_label(window, number.to_string(), number_color(current, cx), look)
}

/// 行の飾り `label` の欄を配置する。色は現在行かによらず、行番号の色（[`number_color`] の現在行でない色）
fn shape_labels(window: &Window, label: RowLabel, look: &Look, cx: &App) -> LabelShapes {
    let color = number_color(Current::No, cx);
    let shape = |text: String| shape_label(window, text, color, look);
    let sign = label.sign.symbol();
    LabelShapes {
        old: label.old.map(|old| shape(old.to_string())),
        new: label.new.map(|new| shape(new.to_string())),
        sign: (!sign.is_empty()).then(|| shape(sign.to_string())),
    }
}

/// ガターに出す文字列 `text` を、色 `color` で配置する
fn shape_label(window: &Window, text: String, color: Hsla, look: &Look) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: look.typeface.font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.into(), look.typeface.size, &[run], None)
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

impl gpui_kit::EventEmitter<PaneEvent> for TextPane {}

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
            Input::Edits(scrolling) => pane.track_focus(scrolling.focus()),
        }
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod ui_tests;
