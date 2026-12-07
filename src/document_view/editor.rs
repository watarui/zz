//! エディタコンポーネント（`EditorState` / `Editor`）の用意と、そこへの操作。
//!
//! テキスト本体はエディタコンポーネントが持つ。ここは作り方・描き方と、選択・置き換え・スクロール・アクションの
//! 送り方をまとめる（Vim や付帯情報の依頼を当てる側は、ここの関数を通してエディタコンポーネントを動かす）。
//!
//! Shell がテキストを変えるのは [`DocumentView::change_text`] だけで、読み取り専用のタブで止めるかもそこで決める
//! （[`DocumentView::admit_edit`]）。Vim・検索バー・表は、それぞれの状態機械を操作の前に戻すために前もって
//! 止めるが、待っている間に読み取り専用になった外部コマンドの結果のように前もって止められないものも、ここで止まる。
//!
//! 利用者がエディタコンポーネントに直接する編集（Vim を使わないときや Insert モードの打鍵・Backspace・改行）は、
//! 読み取り専用ならエディタコンポーネントが黙って捨てる。気づけるよう、止めて知らせる（打った文字は `vim_input` が
//! 先に受けて止め、編集のアクションは [`DocumentView::with_ignored_edit_notice`] が受ける）。

use zz_core::text::TextSource as _;

use crate::rope_text::{RopeText, diff_patch};
use std::ops::Range;

use gpui_kit::base::input::{
    Backspace, Delete, DeleteToBeginningOfLine, DeleteToEndOfLine, DeleteToNextWordEnd,
    DeleteToPreviousWordStart, Enter, Indent, IndentInline, Outdent, OutdentInline, Rope,
};
use gpui_kit::component::{
    ActiveTheme,
    input::{Editor, EditorState, GutterStyle, TabSize},
};
use gpui_kit::{
    Action, App, AppContext as _, Context, Div, Entity, Focusable as _, Hsla,
    InteractiveElement as _, SharedString, Styled, WeakEntity, Window, px, relative,
};
use zz_core::app::document::{Access, Document, Verdict};
use zz_core::config::{AppConfig, TabWidth};
use zz_core::syntax::Language;
use zz_core::vim::ScreenPosition;

use super::DocumentView;
use crate::highlight::{self, ColumnColors};

/// カーソルの上下に残す行数（Vim の 'scrolloff'）。エディタコンポーネントはカーソルを動かすたびにこの行数を空けて
/// スクロールするので、Vim の `zt` `Ctrl-E` なども同じ行数を空ける（[`zz_core::vim::Viewport::scroll_margin`]）。
/// 画面が低ければ、エディタコンポーネントと同じく半分までに抑える
pub(super) const SCROLL_MARGIN: usize = 3;

/// 見えている行数 `rows` の画面で、カーソルの上下に残す行数
pub(super) fn scroll_margin(rows: usize) -> usize {
    SCROLL_MARGIN.min(rows / 2)
}

/// エディタコンポーネントにフォーカスがあり、利用者の編集を受けない（読み取り専用の）とき true
fn refuses_direct_edits(state: &Entity<EditorState>, window: &Window, cx: &App) -> bool {
    let editor = state.read(cx);
    !editor.is_editable() && editor.focus_handle(cx).is_focused(window)
}

/// エディタコンポーネントが受けずに流してきたアクション `A` が、捨てられた編集なら知らせる。
///
/// このタブを借りる `cx.listener` にしないのは、[`DocumentView::change_text`] がこのタブを更新している最中に
/// エディタコンポーネントへアクションを送るから（エディタコンポーネントが受けなければ、ここに戻ってくる）。
/// 判定はエディタコンポーネントだけを読み、知らせはあとで出す
fn notice_ignored<A: Action>(
    element: Div,
    state: &Entity<EditorState>,
    view: &WeakEntity<DocumentView>,
) -> Div {
    let state = state.clone();
    let view = view.clone();
    element.on_action(move |_: &A, window, cx| {
        if !refuses_direct_edits(&state, window, cx) {
            return;
        }
        let view = view.clone();
        window.defer(cx, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                this.show_edit_blocked();
                cx.notify();
            });
        });
    })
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

/// インデントの線を出すか。字下げで構造を表す言語（plain text 以外）でだけ出す
pub(super) fn indent_guides(language: &Language) -> bool {
    !language.is_plain()
}

/// エディタコンポーネントの状態を作る（言語・行番号・折り返し・タブ幅・インデントの線は付帯情報と設定から。
/// 列の色は `column_colors`）
pub(super) fn new_state(
    config: &AppConfig,
    document: &Document,
    column_colors: &ColumnColors,
    text: SharedString,
    window: &mut Window,
    cx: &mut Context<DocumentView>,
) -> Entity<EditorState> {
    let _span = crate::instrument::span("editor.new_state");
    let language = document.language();
    let editor_language = highlight::editor_language(language);
    let plugs_in = highlight::plugs_in(language);
    let wrap = document.soft_wraps(config);
    let line_numbers = document.shows_line_numbers(config);
    let tab = tab_size(document.tab_width(config));
    let guides = indent_guides(language);
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language(editor_language)
            .line_number(line_numbers)
            .indent_guides(guides)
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

/// Shell がテキストを変える頼み（[`DocumentView::change_text`] に渡す）
pub(super) enum TextChange<'a> {
    /// 利用者の編集: 範囲を置き換える（範囲はテキストの長さで切る）
    Replace { range: Range<usize>, text: &'a str },
    /// 利用者の編集: テキストを変えるアクション（Backspace・改行・字下げ）を、その場でエディタコンポーネントに送る
    /// （フォーカスがなくても届く）。元に戻す・やり直すは送らない（[`DocumentView::undo_or_redo`] が Core の履歴で当てる）
    Action(&'a dyn Action),
    /// ファイルを読み直した中身で全体を置き換える。利用者の編集ではないので、読み取り専用のタブでも通す
    Reload { text: &'a str },
}

impl TextChange<'_> {
    /// 利用者の編集か（読み取り専用のタブで止めるもの）
    const fn is_edit(&self) -> bool {
        match self {
            Self::Replace { .. } | Self::Action(_) => true,
            Self::Reload { .. } => false,
        }
    }
}

impl DocumentView {
    /// エディタ本体（右クリックメニューは呼ぶ側が付ける）
    pub(super) fn render_editor(&self, cx: &Context<Self>) -> Editor {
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
        Editor::new(&self.editor)
            .bordered(false)
            .h(relative(1.))
            // 行番号の左の余白（差分の一覧では、行番号と記号を描く欄）
            .pl(self.left_padding(cx))
            .gutter_style(gutter)
            .line_height(relative(line_height))
            // 描くたびにエディタコンポーネントの読み取り専用を、この値で決め直す（渡さないと編集できるに戻る）。
            // 止めるのは利用者がエディタコンポーネントで直にする編集だけ。Shell の編集は `change_text` が止める
            .readonly(read_only)
    }

    /// テキストを変える（Shell がテキストを変える入口はここだけ）。読み取り専用のタブでは、利用者の編集を当てずに
    /// 知らせて [`Verdict::Block`] を返す。ファイルの読み直しは編集ではないので通す
    pub(super) fn change_text(
        &mut self,
        change: TextChange<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        if change.is_edit() && self.admit_edit(cx) == Verdict::Block {
            return Verdict::Block;
        }
        // 版は変化の知らせが届いてから上がるので、それまでに借りる人に古い写しを貸さない
        self.forget_text_copy();
        // 頼み 1 回の変更を、元に戻す履歴の 1 段にする（当てた直後に記録する。同じ更新の中で元に戻しても、
        // 履歴がテキストに追いついている）
        self.begin_history_step(cx);
        match change {
            TextChange::Replace { range, text } => {
                self.editor.update(cx, |state, cx| {
                    let len = state.text().len();
                    let range = range.start.min(len)..range.end.min(len);
                    state.set_selected_range(range, cx);
                    state.replace(text.to_string(), window, cx);
                });
            }
            TextChange::Reload { text } => {
                self.editor.update(cx, |state, cx| {
                    let all = 0..state.text().len();
                    state.set_selected_range(all, cx);
                    state.replace(text.to_string(), window, cx);
                });
            }
            TextChange::Action(action) => {
                // その場で処理される（後回しにされない）ので、戻ってきたときにはテキストが変わっている
                let handle = self.editor.read(cx).focus_handle(cx);
                handle.dispatch_action(action, window, cx);
            }
        }
        self.commit_history_step(cx);
        Verdict::Allow
    }

    /// 全文を `rewrite` で書き換える（ウインドウからの頼み。テーマを選んだときに、開いている設定ファイルの
    /// `theme.preset` の行を書き換える）。
    ///
    /// 変わった所だけを置き換える、利用者の編集 1 回にする（元に戻す 1 回で戻り、変更ありになる。読み取り専用なら
    /// 当てずに [`Verdict::Block`] を返す。知らせるのは [`Self::change_text`]）。カーソルは同じ文字の上に残す
    /// （変わった所の中にあれば、その頭へ）。変わる所がなければ何もしない。
    ///
    /// Vim の Insert・置換モードで打っている途中なら、打った分・あとで打つ分と別の段にし、Vim には入力がここで
    /// 切れたと知らせる（Vim の外でカーソルを動かしたときと同じ。知らせないと、Vim が覚えている入力の始まりが
    /// 書き換えでずれて、`Ctrl-U` などが違う所まで消す）
    pub fn rewrite_text(
        &mut self,
        rewrite: impl FnOnce(&str) -> String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let rewritten = Rope::from(rewrite(&self.text(cx)).as_str());
        let (patch, cursor) = {
            let state = self.editor.read(cx);
            (diff_patch(state.text(), &rewritten), state.cursor())
        };
        let Some(patch) = patch else {
            return Verdict::Allow;
        };
        // 読み取り専用なら、段も Vim も動かす前に断る
        if self.admit_edit(cx) == Verdict::Block {
            return Verdict::Block;
        }
        self.catch_up_history(cx);
        self.moved_while_typing(cursor, cx);
        let change = TextChange::Replace {
            range: patch.old_range(),
            text: patch.new_text(),
        };
        if self.change_text(change, window, cx) == Verdict::Block {
            return Verdict::Block;
        }
        self.cut_typing_step();
        let cursor = patch.map_offset(cursor);
        self.select(cursor..cursor, cx);
        cx.notify();
        Verdict::Allow
    }

    /// 利用者の編集を通すか。止めたら知らせる（Shell の読み取り専用の判定はここだけ。Vim と表は、状態機械を
    /// 操作の前に戻すために Core の側でも前もって止める）。
    ///
    /// テキストを変えるのは [`Self::change_text`] だが、メニューの編集（あとでエディタコンポーネントに回す）は、
    /// 状態を動かす前にここで尋ねる
    pub(super) fn admit_edit(&mut self, cx: &mut Context<Self>) -> Verdict {
        let verdict = self.document.judge_edit();
        if verdict == Verdict::Block {
            self.show_edit_blocked();
            cx.notify();
        }
        verdict
    }

    /// 利用者がエディタコンポーネントに直接する編集を、エディタコンポーネントが捨てるか
    /// （エディタコンポーネントにフォーカスがあり、読み取り専用のとき）
    pub(super) fn refuses_direct_edits(&self, window: &Window, cx: &App) -> bool {
        refuses_direct_edits(&self.editor, window, cx)
    }

    /// 読み取り専用のエディタコンポーネントが受けなかった編集のアクション（Backspace・Delete・改行・字下げ。
    /// ショートカットから来る）を受けて、止めたと知らせる。
    ///
    /// 読み取り専用のエディタコンポーネントは編集のアクションを受けず、親（このタブの画面）へ流す。
    /// 切り取り・貼り付け・元に戻すは [`DocumentView::with_edit_actions`] が受けて知らせるので、ここでは受け手の
    /// ないものだけを受ける
    pub(super) fn with_ignored_edit_notice(&self, element: Div, cx: &Context<Self>) -> Div {
        let state = &self.editor;
        let view = &cx.entity().downgrade();
        let element = notice_ignored::<Backspace>(element, state, view);
        let element = notice_ignored::<Delete>(element, state, view);
        let element = notice_ignored::<DeleteToBeginningOfLine>(element, state, view);
        let element = notice_ignored::<DeleteToEndOfLine>(element, state, view);
        let element = notice_ignored::<DeleteToPreviousWordStart>(element, state, view);
        let element = notice_ignored::<DeleteToNextWordEnd>(element, state, view);
        let element = notice_ignored::<Enter>(element, state, view);
        let element = notice_ignored::<IndentInline>(element, state, view);
        let element = notice_ignored::<OutdentInline>(element, state, view);
        let element = notice_ignored::<Indent>(element, state, view);
        notice_ignored::<Outdent>(element, state, view)
    }

    /// 矩形選択: 行ごとの範囲をすべて選ぶ（エディタコンポーネントの複数の選択）。最初の範囲を選び直してから足す
    pub(super) fn select_block(&self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let mut ranges = ranges.into_iter();
        let Some(first) = ranges.next() else {
            return;
        };
        self.editor.update(cx, |state, cx| {
            state.set_selected_range(first, cx);
            for range in ranges {
                state.add_selection(range, cx);
            }
        });
    }

    /// 表示を行単位でスクロールする（正なら下へ）
    pub(super) fn scroll_lines(&self, lines: isize, cx: &mut Context<Self>) {
        self.editor.update(cx, |state, cx| {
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
        self.editor.update(cx, |state, cx| {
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
        self.editor
            .update(cx, |state, cx| state.set_selected_range(range, cx));
    }
}
