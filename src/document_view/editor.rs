//! エディタコンポーネント（`EditorState` / `Editor`）の用意と、そこへの操作。
//!
//! テキスト本体はエディタコンポーネントが持つ。ここは作り方・描き方と、選択・置き換え・スクロール・アクションの
//! 送り方をまとめる（Vim や付帯情報の依頼を当てる側は、ここの関数を通してエディタコンポーネントを動かす）。

use zz_core::text::{TextSource as _, first_difference};

use crate::rope_text::RopeText;
use std::ops::Range;

use gpui_kit::component::{
    ActiveTheme,
    input::{Editor, EditorState, GutterStyle, TabSize},
};
use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, Focusable as _, Hsla, IntoElement, SharedString,
    Styled, Window, px, relative,
};
use zz_core::app::document::{Access, Document};
use zz_core::config::{AppConfig, TabWidth};
use zz_core::vim::ScreenPosition;

use super::DocumentView;
use super::context_menu::context_menu;
use crate::highlight::{self, ColumnColors};

/// カーソルの上下に残す行数（Vim の 'scrolloff'）。エディタコンポーネントはカーソルを動かすたびにこの行数を空けて
/// スクロールするので、Vim の `zt` `Ctrl-E` なども同じ行数を空ける（[`zz_core::vim::Viewport::scroll_margin`]）。
/// 画面が低ければ、エディタコンポーネントと同じく半分までに抑える
pub(super) const SCROLL_MARGIN: usize = 3;

/// 見えている行数 `rows` の画面で、カーソルの上下に残す行数
pub(super) fn scroll_margin(rows: usize) -> usize {
    SCROLL_MARGIN.min(rows / 2)
}

/// 画面に全部見えている段の数（端で欠けた段は数えない）。まだ描いていなければ `None`
pub(super) fn screen_rows(state: &EditorState) -> Option<usize> {
    let line_height = f64::from(f32::from(state.line_height()?));
    let height = f64::from(f32::from(state.text_bounds()?.size.height));
    if line_height <= 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "画面の高さを行の高さで割った段の数は小さい正の数"
    )]
    Some(((height / line_height).floor().max(1.0)) as usize)
}

/// エディタコンポーネントに渡すタブの設定（タブはいつもスペースにする）
pub(super) fn tab_size(width: TabWidth) -> TabSize {
    TabSize {
        tab_size: width.get(),
        hard_tabs: false,
    }
}

/// エディタコンポーネントの状態を作る（言語・行番号・折り返し・タブ幅は付帯情報と設定から。
/// 列の色は `column_colors`）
pub(super) fn new_state(
    config: &AppConfig,
    document: &Document,
    column_colors: &ColumnColors,
    text: SharedString,
    window: &mut Window,
    cx: &mut Context<DocumentView>,
) -> Entity<EditorState> {
    let _span = crate::telemetry::span("editor.new_state");
    let language = document.language();
    let editor_language = highlight::editor_language(language);
    let plugs_in = highlight::plugs_in(language);
    let wrap = document.wraps(config);
    let line_numbers = document.shows_line_numbers(config);
    let tab = tab_size(document.tab_width(config));
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language(editor_language)
            .line_number(line_numbers)
            .tab_size(tab)
            .soft_wrap(wrap)
            .cursor_surrounding_lines(Some(SCROLL_MARGIN))
            .default_value(text);
        // 差し込むと Tree-sitter のハイライトが使われなくなるので、列ごとの色かルールの言語のときだけ
        if plugs_in {
            state.set_highlighter_factory(highlight::factory(column_colors), cx);
        }
        state
    })
}

/// 本文の背景色（色分けのテーマが持つ。なければ画面の背景色）
pub(super) fn editor_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    theme
        .highlight_theme
        .style
        .editor_background
        .unwrap_or(theme.background)
}

impl DocumentView {
    /// エディタ本体
    pub(super) fn render_editor(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let read_only = self.document.access() == Access::ReadOnly;
        // 設定の検証で 0.5〜5 に収まっているので f32 で足りる
        #[expect(clippy::cast_possible_truncation, reason = "行の高さの倍率は小さい")]
        let line_height = self.config.editor.line_height as f32;
        // 行番号はテーマの行番号の色にして本文より沈ませ、本文との間に余白を取る
        let style = &cx.theme().highlight_theme.style;
        let mut gutter = GutterStyle::default().with_gap(px(20.));
        if let Some(color) = style.editor_line_number {
            gutter = gutter.with_line_number_color(color);
        }
        if let Some(color) = style.editor_active_line_number {
            gutter = gutter.with_active_line_number_color(color);
        }
        Editor::new(&self.state)
            .bordered(false)
            .h(relative(1.))
            // 行番号の左の余白（差分の一覧では、行番号と記号を描く欄）
            .pl(self.left_padding(cx))
            .gutter_style(gutter)
            .line_height(relative(line_height))
            // 描くたびにエディタコンポーネントの読み取り専用を、この値で決め直す（渡さないと編集できるに戻る）。
            // 止めるのは利用者の編集だけで、Shell の置き換え（`replace`）は通す
            .readonly(read_only)
            .context_menu(context_menu(read_only))
    }

    pub(super) fn replace(
        &self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forget_text_copy();
        self.state.update(cx, |state, cx| {
            let len = state.text().len();
            let range = range.start.min(len)..range.end.min(len);
            state.set_selected_range(range, cx);
            state.replace(text.to_string(), window, cx);
        });
    }

    /// 矩形選択: 行ごとの範囲をすべて選ぶ（エディタコンポーネントの複数の選択）。最初の範囲を選び直してから足す
    pub(super) fn select_block(&self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let mut ranges = ranges.into_iter();
        let Some(first) = ranges.next() else {
            return;
        };
        self.state.update(cx, |state, cx| {
            state.set_selected_range(first, cx);
            for range in ranges {
                state.add_selection(range, cx);
            }
        });
    }

    /// 表示を行単位でスクロールする（正なら下へ）
    pub(super) fn scroll_lines(&self, lines: isize, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let Some(line_height) = state.line_height() else {
                return;
            };
            let mut offset = state.scroll_offset();
            // 行数は画面に収まる程度なので f32 で足りる
            #[expect(clippy::cast_precision_loss, reason = "スクロールする行数は小さい")]
            let delta = line_height * lines as f32;
            offset.y -= delta;
            state.set_scroll_offset(offset, cx);
        });
    }

    /// カーソルの行を画面の上・真ん中・下へ（`zt` `zz` `zb`）。上下に [`scroll_margin`] の行を空ける。
    /// 折り返した行は、行全体（折り返した段をすべて）を 1 つとして置く
    pub(super) fn scroll_cursor_to(&self, position: ScreenPosition, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let (Some(line_height), Some(screen)) = (state.line_height(), screen_rows(state))
            else {
                return;
            };
            let line_height = f64::from(f32::from(line_height));
            let text = RopeText(state.text());
            let line = text.line_of(state.cursor());
            let display = state.display_map();
            let rows = display
                .buffer_line_to_display_row_range(line)
                .unwrap_or_else(|| {
                    let row = display.buffer_line_to_display_row(line);
                    row..row + 1
                });
            let margin = scroll_margin(screen);
            let top = match position {
                ScreenPosition::Top => rows.start.saturating_sub(margin),
                ScreenPosition::Center => (rows.start + rows.end).saturating_sub(screen) / 2,
                ScreenPosition::Bottom => (rows.end + margin).saturating_sub(screen),
            };
            #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
            let y = -(top as f64) * line_height;
            state.set_scroll_y_f64(y, cx);
        });
    }

    pub(super) fn select(&self, range: Range<usize>, cx: &mut Context<Self>) {
        // set_cursor_position はエディタにフォーカスを移すので使わない
        self.state
            .update(cx, |state, cx| state.set_selected_range(range, cx));
    }

    /// エディタコンポーネントにアクションを送る（フォーカスがなくても届く）
    /// 元に戻す / やり直すをエディタコンポーネントに送り、カーソルを変わり始めた所へ置く（Vim と同じ）。
    ///
    /// エディタコンポーネントは元に戻してもカーソルを動かさないので、送る前のテキスト（Rope の写しは安い）と
    /// 送ったあとのテキストを行ごとに比べて、最初に違う所を求める。置いたことは Vim に知らせ、
    /// Normal モードで置ける位置（改行の上でない所）に直してもらう
    pub(super) fn undo_or_redo(
        &mut self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.state.read(cx).text().clone();
        // その場で処理される（後回しにされない）ので、戻ってきたときにはテキストが変わっている
        self.dispatch_to_editor(action, window, cx);
        let changed = first_difference(&RopeText(&before), &RopeText(self.state.read(cx).text()));
        if let Some(offset) = changed {
            self.place_cursor(offset, cx);
            self.send(zz_core::vim::Event::SelectionChanged, window, cx);
        }
    }

    /// 送るのはテキストを変えるアクション（元に戻す・Backspace など）なので、全文の写しを捨てる
    pub(super) fn dispatch_to_editor(
        &self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forget_text_copy();
        let handle = self.state.read(cx).focus_handle(cx);
        handle.dispatch_action(action, window, cx);
    }
}
