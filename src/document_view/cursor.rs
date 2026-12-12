//! 本文のカーソルを描く。
//!
//! 点滅の見え方（[`CursorBlinking`]）は `zz-core` の [`cursor::frame`]。ここは見え方を受け取って描き、
//! 次に描き直す時（毎フレームか、何ミリ秒後か）を仕掛ける。
//!
//! 点滅は GPUI の時計（`BackgroundExecutor::now`。描き直すタイマーと同じ時計）で数える。ふだんの起動では本物の時計と
//! 同じで、テストでは進めたときだけ進む試験用の時計になる。本物の時計で数えると、テストの機械が遅くて止めずに見せる間
//! （`HOLD_MS`）を過ぎたときだけ毎フレーム描き直す点滅に入り、フレームを進めるテストで次のフレームの仕事がなくならない。
//! 長い行（[`zz_core::layout::LONG_LINE_BYTES`] より長い行）が見えている間は点滅させずに見せたままにする（点滅のたびに
//! 全体を描き直すと、長い行の配置を繰り返す）。
//!
//! カーソルの位置は、配置が変わらない間は覚えたものを使う（[`super::layout_memo::LayoutMemo`]）。
//!
//! - Normal モードと Visual モードのブロックカーソルは、いつもここで描く（エディタコンポーネントのカーソルは幅 1px の縦線だけ）。
//!   四角を塗り、その中にカーソルの下の文字を背景色で描く。縮んだり薄くなったりすると、下の文字が見えてくる。
//!   Visual モードでは選択の動く側の端の文字に描き、選んでいる間もどこにカーソルがあるかわかるようにする。
//! - 置換モードの下線（Neovim の既定の 'guicursor'）は、エディタコンポーネントが描けないので、いつもここで描く。
//! - Insert モード（Vim OFF も）の縦線は、`blink` と `solid` ならエディタコンポーネントに任せる。`smooth` / `phase` / `expand` は
//!   エディタコンポーネントが描けないので、エディタコンポーネントのカーソルを透明にしてここで描く。エディタコンポーネントは描くたびにテーマから色を設定し直すので、
//!   エディタコンポーネントの配置のあと（`canvas` の prepaint）で毎回透明にする（[`DocumentView::restyle_editor`]）。複数カーソルのときは位置を読めないのでエディタコンポーネントに任せる。

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{DiagnosticColors, EditorState, InputEditorStyle};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Focusable as _, Hsla, IntoElement as _, Pixels,
    ShapedLine, SharedString, Styled as _, Task, TextAlign, TextRun, Window, canvas, fill, point,
    px, size,
};
use zz_core::config::CursorBlinking;
use zz_core::layout::cursor::{self, CursorFrame, Redraw};
use zz_core::text::{floor_char_boundary, last_char_on_line, next_char};
use zz_core::vim::{ModeKind, Vim};

use super::DocumentView;
use super::layout_memo::{CursorBox, shows_long_line};
use crate::highlight::editor_background;
use crate::rope_text::RopeText;

/// 自分で描く縦線のカーソルの幅（下線の太さの下限）
const LINE_WIDTH: Pixels = px(2.);

/// 下線のカーソルの太さ（行の高さに対する割合。Neovim の既定の `hor20`）
const UNDERLINE_RATIO: f32 = 0.2;

/// カーソルの形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    /// 文字を覆う四角（Normal モード）
    Block,
    /// 縦線（Insert モード・Vim OFF）
    Line,
    /// 下線（置換モード）
    Underline,
}

/// カーソルの点滅の状態
pub(super) struct Blink {
    /// カーソルを最後に描いたモードと位置（変わったら点滅をやめて見せる）
    drawn: Option<(ModeKind, usize)>,
    /// カーソルの位置かモードが最後に変わった時（点滅はここから数える）
    since: Instant,
    /// カーソルを次に描き直すタイマー（点滅の切り替わる時刻と、捨てると止まる処理）
    timer: Option<(Instant, Task<()>)>,
    /// 最後に描いたブロックの中の字（描かなければ `None`。テストで見る）
    #[cfg(test)]
    glyph: Option<String>,
}

impl Blink {
    /// `now` は GPUI の時計の今（`BackgroundExecutor::now`。以下の `now` も同じ）
    pub(super) fn new(now: Instant) -> Self {
        Self {
            drawn: None,
            since: now,
            timer: None,
            #[cfg(test)]
            glyph: None,
        }
    }

    /// 最後に描いたものを忘れる（次に合わせるとき、点滅を始めから数え直す）
    pub(super) fn forget(&mut self) {
        self.drawn = None;
    }

    /// 最後に描いたブロックの中の字（テストが読む）
    #[cfg(test)]
    pub(super) fn glyph(&self) -> Option<&str> {
        self.glyph.as_deref()
    }

    /// 点滅を数え始めた時（テストが読む）
    #[cfg(test)]
    pub(super) fn started(&self) -> Instant {
        self.since
    }

    /// 描くモードと位置を合わせる。変わっていたら点滅を始めから数え直し、true を返す（描き直しが要る）
    fn follow(&mut self, mode: ModeKind, offset: usize, now: Instant) -> bool {
        let drawn = (mode, offset);
        if self.drawn == Some(drawn) {
            return false;
        }
        self.drawn = Some(drawn);
        self.since = now;
        true
    }

    /// 今の見え方と、次に描き直す時（`animate` でなければ、点滅させずに見せたまま）
    fn frame(
        &self,
        blinking: CursorBlinking,
        animate: bool,
        now: Instant,
    ) -> (CursorFrame, Redraw) {
        if animate {
            let since = now.saturating_duration_since(self.since).as_millis();
            cursor::frame(blinking, u64::try_from(since).unwrap_or(u64::MAX))
        } else {
            (CursorFrame::VISIBLE, Redraw::Never)
        }
    }

    /// 描き直すタイマーを止める（カーソルを描かないとき）
    fn stop(&mut self) {
        self.timer = None;
    }

    /// 次に描き直す時を仕掛ける
    fn schedule(
        &mut self,
        redraw: Redraw,
        now: Instant,
        window: &Window,
        cx: &mut Context<DocumentView>,
    ) {
        match redraw {
            Redraw::EveryFrame => {
                self.timer = None;
                window.request_animation_frame();
            }
            Redraw::After(ms) => {
                let due = now + Duration::from_millis(ms);
                // 同じころに仕掛けたものが残っていれば、それを待つ
                if self
                    .timer
                    .as_ref()
                    .is_some_and(|(at, _)| *at <= due + Duration::from_millis(5))
                {
                    return;
                }
                let timer = cx.background_executor().timer(Duration::from_millis(ms));
                let task = cx.spawn(async move |this, cx| {
                    timer.await;
                    let _ = this.update(cx, |this, cx| {
                        this.cursor.timer = None;
                        cx.notify();
                    });
                });
                self.timer = Some((due, task));
            }
            Redraw::Never => self.timer = None,
        }
    }
}

impl DocumentView {
    /// カーソルの位置かモードが変わった: 点滅をやめて、しばらく見せたままにする
    pub(super) fn sync_cursor(&mut self, cx: &mut Context<Self>) {
        let mode = self.active_vim_mode().unwrap_or(ModeKind::Insert);
        let now = cx.background_executor().now();
        if self.cursor.follow(mode, self.shown_cursor(cx), now) {
            cx.notify();
        }
    }

    /// ここで描くカーソルの形と、点滅させるか。描かない（エディタコンポーネントに任せる・出さない）なら `None`。
    /// 表表示では呼ばない（本文に重ねるものは描かない。[`DocumentView::render_body`]）
    pub(super) fn cursor_look(&self, window: &Window, cx: &App) -> Option<(Look, bool)> {
        if !self.has_focus(window, cx) {
            return None;
        }
        let editor_focused = self.editor.read(cx).focus_handle(cx).is_focused(window);
        let mode = self.active_vim_mode();
        if mode.is_some_and(|mode| mode == ModeKind::Normal || mode.is_visual()) {
            // ほかの入力欄（検索バーなど）にフォーカスがある間も、位置がわかるように点滅させずに見せる
            let focused = editor_focused || self.focus.holder.is_focused(window);
            return Some((Look::Block, focused && window.is_window_active()));
        }
        if mode == Some(ModeKind::Replace) {
            return editor_focused.then(|| (Look::Underline, window.is_window_active()));
        }
        let custom = matches!(
            self.config.cursor.blinking,
            CursorBlinking::Smooth | CursorBlinking::Phase | CursorBlinking::Expand
        );
        // 選択が複数あるときは、足したカーソルもエディタコンポーネントに描かせる（ここで描けるのは主のカーソルだけ）。
        // 足した範囲の覚え（`occurrences`）は打つと消えるが、エディタコンポーネントの選択は残るので、そちらで数える
        let single = || self.editor.read(cx).selections().len() <= 1;
        (self.typing_directly() && custom && editor_focused && single())
            .then(|| (Look::Line, window.is_window_active()))
    }

    /// エディタコンポーネントの見た目のうち、テーマのままにしないもの（縦線のカーソルを透明にする・今の行の背景を
    /// 塗らない）を当てる大きさ 0 の `canvas`。上流の `Input` は描くたびにテーマから見た目を入れ直すので、そのあと
    /// （配置のあとの prepaint。塗るのはそのあと）に毎回当てる。フォーカスがなくても当てる。テーマのままでよければ `None`
    pub(super) fn restyle_editor(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        // 縦線のカーソルを自分で描くなら、エディタコンポーネントのカーソルは透明にする
        let own_caret = self
            .cursor_look(window, cx)
            .is_some_and(|(look, _)| look != Look::Block);
        if !own_caret && self.marks_current_line() {
            return None;
        }
        let caret = if own_caret {
            Hsla::transparent_black()
        } else {
            cx.theme().caret
        };
        let style = editor_style(cx, caret, self.current_line_mark(cx).background);
        let state = self.editor.clone();
        Some(
            canvas(
                move |_, _, cx| state.update(cx, |state, _| state.set_editor_style(style)),
                |_, (), _, _| {},
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// カーソルを本文に重ねて描く
    pub(super) fn render_cursor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some((look, animate)) = self.cursor_look(window, cx) else {
            self.cursor.stop();
            return None;
        };
        let animate = animate && !shows_long_line(self.editor.read(cx));
        let now = cx.background_executor().now();
        let (frame, redraw) = self.cursor.frame(self.config.cursor.blinking, animate, now);
        self.cursor.schedule(redraw, now, window, cx);

        let theme = cx.theme();
        let color = theme.caret.opacity(frame.opacity);
        let offset = self.shown_cursor(cx);
        let (next, under) = {
            let text = self.editor.read(cx).text();
            let next = next_char(&RopeText(text), offset);
            let under = text.slice(offset..next).to_string();
            (next, under)
        };
        // ブロックの中に背景色で描く文字（空白や改行は描かない。伏せている所の字も描かない）
        let glyph = (look == Look::Block
            && under.chars().any(|c| !c.is_whitespace())
            && !self.records.is_masked_at(offset, &self.document, cx))
        .then(|| {
            shape(
                window,
                &under,
                editor_background(cx).opacity(frame.opacity),
                cx,
            )
        });
        #[cfg(test)]
        {
            self.cursor.glyph = glyph.as_ref().map(|_| under.clone());
        }
        let space = shape(window, " ", color, cx).width;
        let state = self.editor.clone();
        let memo = self.match_marks.layout().clone();
        Some(
            canvas(
                move |_, _, cx| {
                    let _span = crate::instrument::span("cursor.prepaint");
                    let state = state.read(cx);
                    let (caret, width) = memo.cursor(state, (offset..next, space), || {
                        cursor_box(state, offset..next, space)
                    })?;
                    Some((caret, width, state.input_bounds()))
                },
                move |_, layout, window, cx| {
                    let Some((caret, width, input)) = layout else {
                        return;
                    };
                    if frame.is_hidden() || !input.contains(&caret.origin) {
                        return;
                    }
                    let height = caret.size.height;
                    let shown = height * frame.scale;
                    let top = caret.top() + (height - shown) / 2.;
                    let block = match look {
                        Look::Block => Bounds::new(point(caret.left(), top), size(width, shown)),
                        Look::Line => {
                            Bounds::new(point(caret.left(), top), size(LINE_WIDTH, shown))
                        }
                        Look::Underline => {
                            let thick = shown * UNDERLINE_RATIO;
                            let thick = if thick < LINE_WIDTH {
                                LINE_WIDTH
                            } else {
                                thick
                            };
                            Bounds::new(
                                point(caret.left(), caret.bottom() - thick),
                                size(width, thick),
                            )
                        }
                    };
                    window.paint_quad(fill(block, color));
                    if let Some(glyph) = glyph {
                        window.with_content_mask(Some(ContentMask { bounds: block }), |window| {
                            glyph
                                .paint(caret.origin, height, TextAlign::Left, None, window, cx)
                                .ok();
                        });
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// ブロックカーソルを描く位置。
    ///
    /// Normal モードで行末より右を押すと、エディタコンポーネントはカーソルを行末（改行の上）に置き、Vim はボタンを離したときに
    /// 行の最後の文字へ戻す。押している間も行末に描くと一瞬ずれて見えるので、離したときの位置に先に描く。
    ///
    /// Visual モードでは、選択の動く側の端の文字に描く（エディタコンポーネントの選択の端は、その文字の後ろにある）。
    /// Vim の覚えている端が今のテキストの外や文字の途中にあっても（テキストが先に変わった直後など）、
    /// テキストの中の文字の境界にして返す（描くときにテキストを切り出すので、外のままだと落ちる）。
    ///
    /// Normal モードのまま選択がある（検索バーが一致を選んだ）ときは、選択の頭に描く。Vim は選択の頭をカーソルとして
    /// 読むので、バーを閉じて打つキー（`x` など）はそこに効く（Neovim の `/foo<CR>` のあとも一致の頭）。
    /// エディタコンポーネントのカーソル（選択の後ろ）に描くと、描く所・ステータスバーとキーの効く所が食い違う。
    /// 押して選び直している途中（ドラッグで選んでいる途中）は、離したときに Vim が Visual モードにするので、
    /// エディタコンポーネントのカーソルに描く。押していても選択が置いたまま（検索バーのボタンなど、本文の外を
    /// 押している）なら、離しても Vim は選択の頭を読むので、頭に描く（押している間だけ一致の後ろに描かない）。
    ///
    /// ステータスバーの行・列、上下に余白を空けて見せる位置、キーガイドの帯をよける行も、ここを読む
    pub(super) fn shown_cursor(&self, cx: &App) -> usize {
        let state = self.editor.read(cx);
        if let Some(head) = self.active_vim().and_then(Vim::visual_head) {
            return floor_char_boundary(&RopeText(state.text()), head);
        }
        let offset = state.cursor();
        if self.active_vim_mode() != Some(ModeKind::Normal) {
            return offset;
        }
        let selection = state.selected_range();
        let pressed = self.focus.mouse_pressed();
        let selecting = pressed && !self.selection.placed(&selection);
        if pressed && selection.is_empty() {
            last_char_on_line(&RopeText(state.text()), offset)
        } else if !selecting && !selection.is_empty() {
            selection.start
        } else {
            offset
        }
    }
}

/// カーソルの文字（`under`）の枠（左上と高さ。幅は 0）と文字の幅（全角・タブ）。エディタコンポーネントが最後に
/// 配置したもので、配置の前は `None`。
///
/// 位置を尋ねる手間は行頭からの長さに比例するので、文字の範囲を 1 度に尋ね、同じ段に収まって幅があれば、その左上と
/// 幅を使う。改行の上・テキストの終わり・折り返しの境目など、同じ段にないか幅がないときは、カーソルの位置を
/// 尋ね直して、幅は `space`（半角の幅）にする
pub(super) fn cursor_box(
    state: &EditorState,
    under: Range<usize>,
    space: Pixels,
) -> Option<CursorBox> {
    let whole = state.range_to_bounds(&under);
    if let (Some(whole), Some(line_height)) = (whole, state.line_height())
        && whole.size.height < line_height * 1.5
        && whole.size.width > px(0.)
    {
        let caret = Bounds::new(whole.origin, size(px(0.), whole.size.height));
        return Some((caret, whole.size.width));
    }
    let caret = state.range_to_bounds(&(under.start..under.start))?;
    let width = whole
        .filter(|bounds| bounds.top() == caret.top() && bounds.size.width > px(0.))
        .map_or(space, |bounds| bounds.size.width);
    Some((caret, width))
}

/// 1 文字（か空白 1 つ）を本文の文字の形にする
pub(super) fn shape(window: &Window, text: &str, color: Hsla, cx: &App) -> ShapedLine {
    let theme = cx.theme();
    let run = TextRun {
        len: text.len(),
        font: crate::theme::mono_font(cx),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(
        SharedString::from(text.to_string()),
        theme.mono_font_size,
        &[run],
        None,
    )
}

/// 本文のエディタコンポーネントの見た目。上流の `Input` が描くたびにテーマから作るものと同じで、縦線のカーソルの
/// 色（`caret`）と今の行の背景（`current_line`）だけを渡したものにする。地の色も上流と同じ決め方（テーマの本文の色、
/// なければ入力欄の地の色）にする（違うと、テーマが本文の色を書いていなければ、上書きするたびに地の色が変わる）
pub(super) fn editor_style(cx: &App, caret: Hsla, current_line: Option<Hsla>) -> InputEditorStyle {
    let theme = cx.theme();
    let style = &theme.highlight_theme.style;
    InputEditorStyle {
        foreground: theme.foreground,
        muted_foreground: theme.muted_foreground,
        background: style
            .editor_background
            .unwrap_or_else(|| theme.input_background()),
        border: theme.border,
        selection: theme.selection,
        caret,
        diagnostics: DiagnosticColors {
            error: style.status.error(cx),
            warning: style.status.warning(cx),
            info: style.status.info(cx),
            hint: style.status.hint(cx),
        },
        highlight_styles: theme.highlight_theme.clone(),
        editor_invisible: style.editor_invisible,
        editor_active_line: current_line,
        editor_gutter_background: style.editor_gutter_background,
        // 折りたたみは使わない
        fold_icon_renderer: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blink_restarts_only_when_mode_or_position_changes() {
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let mut blink = Blink::new(start);
        assert!(blink.follow(ModeKind::Normal, 3, start));
        assert!(!blink.follow(ModeKind::Normal, 3, later));
        assert_eq!(blink.started(), start, "同じなら数え直さない");
        assert!(blink.follow(ModeKind::Normal, 4, later));
        assert_eq!(blink.started(), later);
        assert!(blink.follow(ModeKind::Insert, 4, later));
        blink.forget();
        assert!(blink.follow(ModeKind::Insert, 4, later));
    }

    #[test]
    fn cursor_stays_visible_without_animation() {
        let start = Instant::now();
        let blink = Blink::new(start);
        for blinking in [CursorBlinking::Blink, CursorBlinking::Smooth] {
            assert_eq!(
                blink.frame(blinking, false, start + Duration::from_secs(1)),
                (CursorFrame::VISIBLE, Redraw::Never)
            );
        }
    }
}
