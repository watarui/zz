//! エディタコンポーネント（`EditorState` / `Editor`）の用意と、そこへの操作。
//!
//! テキスト本体はエディタコンポーネントが持つ。ここは作り方・描き方と、選択・置き換え・スクロール・アクションの
//! 送り方をまとめる（Vim や付帯情報の依頼を当てる側は、ここの関数を通してエディタコンポーネントを動かす）。
//!
//! Shell がテキストを変えるのは [`DocumentView::change_text`] だけで、読み取り専用のタブと Markdown のプレビューの
//! 間に止めるかもそこで決める（[`DocumentView::admit_edit`]）。Vim・検索バー・表は、それぞれの状態機械を操作の前に
//! 戻すために前もって止めるが、待っている間に読み取り専用になった外部コマンドの結果のように前もって止められない
//! ものも、ここで止まる。
//!
//! Vim のキーの依頼でなく Shell が自分の都合で書き換えるもの（テーマを選んだときの設定ファイル・ファイルの読み直し・
//! 裏で動かした外部コマンドの出力・変更箇所の印の変更を戻す）は、[`DocumentView::change_text_outside_vim`] を通し、
//! Vim の Insert・置換モードで打っている途中の段と分ける。保存で足す末尾の改行は、わざと打っている段に入れるので
//! [`DocumentView::change_text`] を直に通す。
//!
//! 利用者がエディタコンポーネントに直接する編集（Vim を使わないときや Insert モードの打鍵・Backspace・改行）は、
//! 読み取り専用ならエディタコンポーネントが黙って捨てる。気づけるよう、止めて知らせる（打った文字は `vim_input` が
//! 先に受けて止め、編集のアクションは [`DocumentView::with_ignored_edit_notice`] が受ける）。

use zz_core::text::TextSource;
use zz_core::text::history::SavedLines;

use crate::rope_text::{RopeText, diff_patch_str};
use std::borrow::Cow;
use std::ops::Range;

use gpui_kit::base::input::{
    Backspace, BufferPoint, Delete, DeleteToBeginningOfLine, DeleteToEndOfLine,
    DeleteToNextWordEnd, DeleteToPreviousWordStart, Enter, Indent, IndentInline, Outdent,
    OutdentInline,
};
use gpui_kit::component::{
    ActiveTheme,
    input::{Editor, EditorState, GutterStyle, TabSize},
};
use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement as _, Pixels, SharedString, Size, Styled, WeakEntity,
    Window, canvas, px, relative,
};
use zz_core::app::change_marks::Restoration;
use zz_core::app::document::{Document, Verdict};
use zz_core::config::{AppConfig, TabWidth};
use zz_core::syntax::Language;
use zz_core::vim::{Event, ScreenPosition, Vim};

use super::DocumentView;
use crate::highlight::{self, ColumnColors, FieldTints};
use crate::theme::MonoFallbacks as _;

/// カーソルの上下に残す段の数（Vim の 'scrolloff'）。キーでカーソルを動かしたあと・検索バーで一致へ動いたり
/// 置き換えたりしたあと・元に戻したあと・差分の一覧で変更へ動いたあと・同じ語を選ぶ（Cmd-D）で出現を足したあと・
/// `zz file:line` で行を指して開いたあとに、zz がこの段の数を空けてスクロールする（[`DocumentView::reveal`]）。
/// マウス・ホイール・表表示・スクロールだけの頼みでは空けない。Vim の `zt` `Ctrl-E` なども同じ数を空ける
/// （[`zz_core::vim::Viewport::scroll_margin`]）。画面が低ければ [`scroll_margin`] で抑える。
///
/// ファイルの終わりでも、最後の行の下の空き（エディタコンポーネントが最後の行より下までスクロールさせる所）を
/// 使って空ける。Neovim は最後の行より下へはスクロールしないので、そこは違う（利用者が決めた）。
/// 検索バーを閉じて本文が高くなったときは、その空きのうちこの段の数より余分な所を詰める
/// （[`Screen::fitted_top`]。[`LayoutWatch`]）
pub(super) const SCROLL_MARGIN: usize = 3;

/// 全部見えている段の数が `rows` の画面で、カーソルの上下に残す段の数。カーソルの段と上下の余白が画面に
/// 収まるよう、`(rows - 1) / 2` までに抑える（低い画面ではカーソルが真ん中に来る）
pub(super) fn scroll_margin(rows: usize) -> usize {
    SCROLL_MARGIN.min(rows.saturating_sub(1) / 2)
}

/// 段の端数を、欠けていないとみなす幅（エディタコンポーネントの位置は f32 を通るので、ぴったりにならない）
const ROW_SLACK: f64 = 1e-3;

/// 本文の見えている所。段（折り返したあとの画面の行）の数で数える
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Screen {
    /// 一番上に見えている位置（文書の頭からの段の数。端数があれば、一番上の段は上の端で欠けている）
    top: f64,
    /// 見えている高さ（段の数。端数は下の端で欠けた段）
    height: f64,
}

impl Screen {
    /// エディタコンポーネントの今の見えている所。高さはエディタコンポーネントが行を並べる枠（上下の余白の内側）。
    /// まだ描いていなければ `None`
    pub(super) fn of(state: &EditorState) -> Option<Self> {
        let line_height = f64::from(f32::from(state.line_height()?));
        let height = f64::from(f32::from(state.text_bounds()?.size.height));
        if line_height <= 0.0 {
            return None;
        }
        Some(Self {
            top: -state.scroll_y_f64() / line_height,
            height: height / line_height,
        })
    }

    /// 全部見えている段の数（端で欠けた段は数えない。少なくとも 1）
    pub(super) fn rows(&self) -> usize {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "画面の高さを行の高さで割った段の数は小さい正の数"
        )]
        let rows = (self.height + ROW_SLACK).floor().max(1.0) as usize;
        rows
    }

    /// 全部見えている段（0 始まり。上下の端で欠けた段は含まない）
    pub(super) fn full_rows(&self) -> Range<usize> {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "段の番号は小さい正の数"
        )]
        let range = (self.top - ROW_SLACK).ceil().max(0.0) as usize
            ..(self.top + self.height + ROW_SLACK).floor().max(0.0) as usize;
        range
    }

    /// カーソルの段 `row` の上下に [`scroll_margin`] の段が全部見えるよう動かすなら、新しい一番上の段。
    /// 今の位置で空いていれば `None`（動かさない）。
    ///
    /// 動かすときは、足りない側の余白がちょうどになる所まで（下へなら一番下の余白が、上へなら一番上の余白が
    /// ちょうど）。一番上は段の頭にそろえる（`zt` `Ctrl-E` と同じく、一番上の段を欠けさせない）。
    /// 文書の頭より上・最後の行の下の空きより下へは、エディタコンポーネントが止める
    pub(super) fn revealed_top(&self, row: usize) -> Option<usize> {
        let rows = self.rows();
        let margin = scroll_margin(rows);
        let full = self.full_rows();
        // 上: `row - margin` の段から見えている
        let highest = row.saturating_sub(margin);
        if full.start > highest {
            return Some(highest);
        }
        // 下: `row + margin` の段まで見えている
        let bottom = row + margin + 1;
        if full.end < bottom {
            return Some(bottom.saturating_sub(rows));
        }
        None
    }

    /// 最後の段（文書の `text_rows` 段の最後）より下の空きのうち、カーソルの段 `row` の下の [`scroll_margin`] の段を
    /// 除いた余分な空きを詰めるなら、新しい一番上の段。余分な空きがなければ `None`（動かさない）。
    ///
    /// 上へ戻すだけで、下へは動かさない。戻すのは、一番下に最後の段かカーソルの下の余白の終わり（遠い方）が来る所か、
    /// ファイルの頭まで。頭まで戻ったら、上には余白を空けない（[`Self::revealed_top`] と同じ。Vim の 'scrolloff' も、
    /// 見えている一番上がテキストの頭なら上には残さない）。
    ///
    /// 戻すのは、本文が高くなって増えた `grown` 段までにする（それより前からあった空きは、利用者がホイールで
    /// 自分で空けたものなので残す）。高くなった分は段の端数を含むので、近い段の頭にそろえる。どれだけでも戻して
    /// よいときは `f64::INFINITY`
    pub(super) fn fitted_top(&self, row: usize, text_rows: usize, grown: f64) -> Option<usize> {
        let rows = self.rows();
        let bottom = text_rows.max(row + scroll_margin(rows) + 1);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "段の番号は小さい正の数（負なら 0 に、無限大は max で 0 に）"
        )]
        let lowest = (self.top - grown).round().max(0.0) as usize;
        let top = bottom.saturating_sub(rows).max(lowest);
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        let higher = (top as f64) < self.top - ROW_SLACK;
        higher.then_some(top)
    }

    /// 一番上を段 `top` の頭にそろえて、同じ高さで見る所
    fn scrolled_to(self, top: usize) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        let top = top as f64;
        Self { top, ..self }
    }

    /// 見せ方 `how` で、カーソルの段 `row` を見せるときの新しい一番上の段（`text_rows` は文書の段の数、`grown` は
    /// 本文が高くなって増えた段の数）。今の位置のままでよければ `None`
    fn settled_top(&self, row: usize, text_rows: usize, how: Reveal, grown: f64) -> Option<usize> {
        match how {
            Reveal::Margin => self.revealed_top(row),
            Reveal::Fit => self.fitted_top(row, text_rows, grown),
        }
    }
}

/// 位置をどう見せるか（[`Screen::settled_top`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reveal {
    /// 位置の段の上下に [`scroll_margin`] の段を空ける（[`Screen::revealed_top`]）
    Margin,
    /// 最後の行より下の余分な空きを、本文が高くなった分まで詰めるだけ（位置の段の下の余白は残す。
    /// [`Screen::fitted_top`]）
    Fit,
}

/// 位置を見せるのに、どうスクロールするか（[`DocumentView::reveal`]）
enum RevealPlan {
    /// まだ配置していない（段を数えられない）
    NotLaidOut,
    /// 上下に余白が空いている
    InView,
    /// 一番上をこの段にすれば空く（`y` はそのときのエディタコンポーネントの縦のスクロールの位置）
    ScrollTo { top: usize, y: f64 },
}

/// 配置のあとに見せ直すための見張り（[`DocumentView::reveal_after_layout`]）。
///
/// 段の数は、エディタコンポーネントが配置してからでないと数えられない。開いたばかりのタブでカーソルを置いたとき
/// （`zz file:line`）は、配置したあとに見せる。
///
/// 検索バーを開いた・閉じたときは、次の配置で本文が高くなっていたら最後の行より下の余分な空きを詰める
/// （[`Screen::fitted_top`]。バーで低い本文でカーソルの下に余白を空けるためスクロールした位置が、閉じて本文が
/// 高くなってもそのまま残り、上が隠れて下が空くのを防ぐ）。詰めるのは高くなった分までで、利用者がホイールで
/// 最後の行より下へ自分で空けた分は残す。
///
/// 本文の枠の大きさ（幅か高さ）が変わったとき（ウインドウの大きさを変えた・検索バーを開いた）は、前の描画で
/// 見えていたカーソルが外れたか、余白が欠けたなら、上下に余白を空けて見せ直す（[`Resized`]）。見せ直した位置は
/// 次の描画から当たる（1 回だけ前の位置で描く）
#[derive(Debug, Default)]
pub(super) struct LayoutWatch {
    /// 前の描画の本文の枠（エディタコンポーネントが行を並べる所）の大きさ
    size: Option<Size<Pixels>>,
    /// 前の描画で、カーソルの段がどう見えていたか（幅が変わると折り返しで段が動くので、今の配置からは決められない）
    cursor: Sight,
    /// まだ配置していないときに頼まれた、見せる位置
    pending: Option<usize>,
    /// 検索バーを開いた・閉じた: 次の配置で本文が高くなっていたら、最後の行より下の余分な空きを詰める
    fit: bool,
}

/// カーソルの段がどう見えているか（[`LayoutWatch`] が前の描画のものを覚える）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sight {
    /// 見えていない（上下の端で欠けている・ホイールで外へ出した）か、まだ配置していない
    #[default]
    Hidden,
    /// 全部見えている。その上と下に全部見えている段の数
    Shown { above: usize, below: usize },
}

impl Sight {
    /// 見えている所 `screen` で、カーソルの段 `row` がどう見えているか
    fn of(screen: &Screen, row: usize) -> Self {
        let full = screen.full_rows();
        if full.contains(&row) {
            Self::Shown {
                above: row - full.start,
                below: full.end - 1 - row,
            }
        } else {
            Self::Hidden
        }
    }
}

/// 本文の枠の大きさ（幅か高さ）が変わったとき（ウインドウの大きさを変えた・検索バーを開いた）、前に見えていた
/// カーソルを見せ直すか（[`DocumentView::reveal_after_layout`]）。Vim は画面の大きさが変わってもカーソルを
/// 見せたままにする
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resized {
    /// 見えたまま・カーソルは前から見えていなかった（ホイールで外へ出していた）
    Keep,
    /// 前は見えていたカーソルを、上下に余白を空けて見せ直す
    RevealCursor,
}

impl Resized {
    /// 大きさが変わる前の描画で `before` のように見えていたカーソル（今の段は `row`）を、今の `screen` で
    /// 見せ直すか。外れたか、上か下の余白が前より狭まって [`scroll_margin`] に足りなくなったら見せ直す。
    ///
    /// 低くすると下の端が隠れ、幅を変えると折り返しで段が動く（狭めるとカーソルは下へ、広げると上へ）。
    /// 前から足りなかった余白（ホイールでカーソルを端の段に置いた）は、さらに狭まらなければ、そのためには
    /// 動かさない。前から見えていなかった（ホイールで外へ出していた）なら動かさない
    fn after(before: Sight, screen: &Screen, row: usize) -> Self {
        let Sight::Shown {
            above: was_above,
            below: was_below,
        } = before
        else {
            return Self::Keep;
        };
        let margin = scroll_margin(screen.rows());
        match Sight::of(screen, row) {
            Sight::Shown { above, below }
                if above >= margin.min(was_above) && below >= margin.min(was_below) =>
            {
                Self::Keep
            }
            Sight::Shown { .. } | Sight::Hidden => Self::RevealCursor,
        }
    }
}

/// `offset`（テキストの長さで切る）のある段（折り返したあとの画面の行。0 始まり）
pub(super) fn display_row(state: &EditorState, offset: usize) -> usize {
    let text = RopeText(state.text());
    let offset = offset.min(text.len());
    let line = text.line_of(offset);
    let column = offset - text.line_start(line);
    state
        .display_map()
        .buffer_pos_to_display_pos(BufferPoint::new(line, column))
        .row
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

/// エディタコンポーネントの `range` を `text` に置き換える（範囲を選んで置き換える。上流はカーソルを入れた文字列の
/// 後ろに置く）。範囲の端が `\r` と `\n` の間なら広げて当てる（[`keep_crlf_whole`]）。広げずに当てたなら true
/// （カーソルは `range.start + text.len()`）
pub(super) fn replace_in(
    state: &mut EditorState,
    range: Range<usize>,
    text: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) -> bool {
    let (widened, text) = keep_crlf_whole(&RopeText(state.text()), range.clone(), text);
    let kept = widened == range;
    state.set_selected_range(widened, cx);
    // 借りた文字列のまま渡す（上流は受け取った文字列を自分の持ち方に写すので、`String` に写してから渡すと、
    // 大きい置き換えで同じ大きさの写しが 1 つ増える）
    state.replace(&*text, window, cx);
    kept
}

/// エディタコンポーネントに渡す範囲と文字列。エディタコンポーネントは `\r\n` の間の位置を手前へ寄せる（選んだ範囲の
/// 終わりが `\r` と `\n` の間なら、`\r` を置き換えずに残す）ので、範囲の端が `\r` と `\n` の間なら 1 バイト広げ、
/// 文字列にもその `\r`（頭）・`\n`（終わり）を足す。当てた結果は `range` を `text` にしたものと同じ
fn keep_crlf_whole<'a>(
    source: &(impl TextSource + ?Sized),
    range: Range<usize>,
    text: &'a str,
) -> (Range<usize>, Cow<'a, str>) {
    let splits = |at: usize| at > 0 && at < source.len() && source.slice(at - 1..at + 1) == "\r\n";
    let (head, tail) = (splits(range.start), splits(range.end));
    if !head && !tail {
        return (range, Cow::Borrowed(text));
    }
    let mut widened = String::with_capacity(text.len() + 2);
    if head {
        widened.push('\r');
    }
    widened.push_str(text);
    if tail {
        widened.push('\n');
    }
    let range = range.start - usize::from(head)..range.end + usize::from(tail);
    (range, Cow::Owned(widened))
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

/// エディタコンポーネントに渡す言語の名前。色を付けないタブ（[`Document::highlights`]。開いたときのテキストが
/// 大きい・`:set nosyntax`）は文法の一覧にない名前にする（[`highlight::unhighlighted_language`]。ハイライタを
/// 作らず、折りたたみの候補もない。括弧の補完と字下げは元の言語のまま）。項目を伏せているタブは、色を付けなくても
/// 言語の名前のまま（伏せる項目の字を消すハイライトを差し込む）
pub(super) fn editor_language(document: &Document) -> String {
    if document.highlights() || document.masks_fields() {
        highlight::editor_language(document.language())
    } else {
        highlight::unhighlighted_language(document.language())
    }
}

/// ハイライトを差し込むか: 列の色・ルール・固定長のレコードの言語で、色を付けるタブ（[`editor_language`]）。
/// 項目を伏せているタブは、色付けを切っても差し込む（字を消すのはハイライト）
pub(super) fn plugs_in(document: &Document) -> bool {
    (document.highlights() || document.masks_fields()) && highlight::plugs_in(document.language())
}

/// エディタコンポーネントの状態を作る（言語・行番号・折り返し・タブ幅・インデントの線は付帯情報と設定から。
/// 列の色は `column_colors`、固定長のレコードの項目の色は `tints`）
pub(super) fn new_state(
    config: &AppConfig,
    document: &Document,
    column_colors: &ColumnColors,
    tints: FieldTints,
    text: SharedString,
    window: &mut Window,
    cx: &mut Context<DocumentView>,
) -> Entity<EditorState> {
    let _span = crate::instrument::span("editor.new_state");
    let editor_language = editor_language(document);
    let plugs_in = plugs_in(document);
    let wrap = document.soft_wraps(config);
    let line_numbers = document.shows_line_numbers(config);
    let tab = tab_size(document.tab_width(config));
    let guides = indent_guides(document.language());
    highlight::register_editing_rules(cx);
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language(editor_language)
            .line_number(line_numbers)
            .indent_guides(guides)
            .tab_size(tab)
            .soft_wrap(wrap)
            .cursor_surrounding_lines(Some(SCROLL_MARGIN))
            .default_value(text);
        // 差し込むと Tree-sitter のハイライトが使われなくなるので、列ごとの色・ルール・レコードの言語のときだけ
        if plugs_in {
            let factory = highlight::factory(
                column_colors,
                tints,
                document.field_masking(),
                document.highlights(),
                document.language(),
            );
            state.set_highlighter_factory(factory, cx);
        }
        state
    })
}

/// 今の行の印の色: エディタコンポーネントが今の行に塗る背景（塗らなければ `None`）と、今の行の行番号の色
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CurrentLineMark {
    pub(super) background: Option<Hsla>,
    pub(super) number: Hsla,
}

/// Shell がテキストを変える頼み（[`DocumentView::change_text`] に渡す）
pub(super) enum TextChange<'a> {
    /// 利用者の編集: 範囲を置き換える（範囲はテキストの長さで切る）。元に戻す段は変わった行だけを保存する
    Replace { range: Range<usize>, text: &'a str },
    /// [`Self::Replace`] と同じだが、元に戻す段が保存する行を添える（Vim の置き換えの依頼のとおり。Neovim の
    /// `u_save` の範囲で、元に戻したカーソルを決める）
    ReplaceSaving {
        range: Range<usize>,
        text: &'a str,
        saved: SavedLines,
    },
    /// 利用者の編集: テキストを変えるアクション（Backspace・改行・字下げ）を、その場でエディタコンポーネントに送る
    /// （フォーカスがなくても届く）。元に戻す・やり直すは送らない（[`DocumentView::undo_or_redo`] が Core の履歴で当てる）
    Action(&'a dyn Action),
    /// ファイルを読み直した中身で全体を置き換える。利用者の編集ではないので、読み取り専用のタブとプレビューの間も通す
    Reload { text: &'a str },
}

impl TextChange<'_> {
    /// 利用者の編集か（読み取り専用のタブとプレビューの間に止めるもの）
    const fn is_edit(&self) -> bool {
        match self {
            Self::Replace { .. } | Self::ReplaceSaving { .. } | Self::Action(_) => true,
            Self::Reload { .. } => false,
        }
    }
}

impl DocumentView {
    /// エディタ本体（右クリックメニューは呼ぶ側が付ける）
    pub(super) fn render_editor(&self, cx: &Context<Self>) -> Editor {
        let read_only = self.document.editor_read_only();
        // 設定の検証で 0.5〜5 に収まっているので f32 で足りる
        #[expect(clippy::cast_possible_truncation, reason = "行の高さの倍率は小さい")]
        let line_height = self.config.editor.line_height as f32;
        // 行番号はテーマの行番号の色にして本文より沈ませ、本文との間に余白を取る。今の行の行番号は印の色
        let style = &cx.theme().highlight_theme.style;
        let mut gutter = GutterStyle::default()
            .with_gap(px(20.))
            .with_active_line_number_color(self.current_line_mark(cx).number);
        if let Some(color) = style.editor_line_number {
            gutter = gutter.with_line_number_color(color);
        }
        Editor::new(&self.editor)
            .bordered(false)
            .h(relative(1.))
            // 行番号の左の余白（差分の一覧では、行番号と記号を描く欄）
            .pl(self.left_padding(cx))
            .gutter_style(gutter)
            // 字の太さは設定のもの（フォントの名前と大きさはエディタコンポーネントがテーマから取る）。
            // 本文のフォントにない字（日本語など）は、OS が選ぶフォントから借りる
            .font_weight(crate::theme::mono_font_weight(cx))
            .mono_fallbacks(cx)
            .line_height(relative(line_height))
            // 描くたびにエディタコンポーネントの読み取り専用を、この値で決め直す（渡さないと編集できるに戻る）。
            // 止めるのは利用者がエディタコンポーネントで直にする編集だけ。Shell の編集は `change_text` が止める
            .readonly(read_only)
    }

    /// テキストを変える（Shell がテキストを変える入口はここだけ）。読み取り専用のタブとプレビューの間は、利用者の
    /// 編集を当てずに知らせて [`Verdict::Block`] を返す。ファイルの読み直しは編集ではないので通す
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
                self.replace_text(range, text, SavedLines::Changed, window, cx);
            }
            TextChange::ReplaceSaving { range, text, saved } => {
                self.replace_text(range, text, saved, window, cx);
            }
            TextChange::Reload { text } => {
                // 付帯情報は読み直しのあとの最初の変化を読み直しのものとして待っている（そのテキストを保存した
                // ものにする）。版が前に配ったときと同じでも、変化を必ず 1 回配る
                self.history.forget_distributed();
                // 違う所だけを置き換える（1 行だけ違う大きなファイルを、全文入れ直させない）
                let patch = diff_patch_str(self.editor.read(cx).text(), text);
                if let Some(patch) = patch {
                    self.editor.update(cx, |state, cx| {
                        replace_in(state, patch.old_range(), patch.new_text(), window, cx);
                    });
                } else {
                    // 同じ中身なので、エディタコンポーネントは変化を知らせない。自分で 1 回配る
                    cx.defer_in(window, Self::text_changed);
                }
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

    /// `range` を `text` に置き換え、頼んだ置き換えとして、置き換える前のカーソルと一緒に記録する（差分で記録すると、
    /// 前と後で同じ頭の文字が削られ、元に戻したカーソルが置き換えた所の頭からずれる。`saved` は元に戻す段が
    /// 保存する行）。カーソルは置き換えた文字列の後ろ。
    ///
    /// 何も変わらないなら、エディタコンポーネントには当てない（カーソルだけ置く）。頼んだ範囲と文字列が大きければ
    /// （[`Self::shrinks_before_applying`]）、前と後で同じ頭と末尾を削った所だけを当てる（全体を置き換える頼みで
    /// 数文字しか変わらなくても、全文を入れ直させない）。記録するのは頼んだ置き換え
    fn replace_text(
        &mut self,
        range: Range<usize>,
        text: &str,
        saved: SavedLines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (len, cursor) = {
            let state = self.editor.read(cx);
            (state.text().len(), state.selected_range().start)
        };
        let range = range.start.min(len)..range.end.min(len);
        // 履歴の写しは、区切りを開いたときに今のテキストに追いついている
        let patch = self.history.replacing(range.clone(), text, saved).ok();
        let end = range.start + text.len();
        self.editor.update(cx, |state, cx| {
            let _span = crate::instrument::span("editor.replace");
            let placed = match &patch {
                Some(patch) if patch.is_noop() => false,
                Some(patch) if Self::shrinks_before_applying(range.len() + text.len()) => {
                    if let Some((changed, replacement)) = patch.changed() {
                        replace_in(state, changed, replacement, window, cx);
                    }
                    false
                }
                // 小さい置き換えと、パッチにできない範囲（文字の途中）は、頼んだとおりに当てる
                _ => replace_in(state, range.clone(), text, window, cx),
            };
            // 削って当てた・広げて当てた・当てなかったなら、上流が置いたカーソルは頼んだ終わりと違う
            if !placed {
                state.set_selected_range(end..end, cx);
            }
        });
        self.catch_up_replaced(patch, cursor, cx);
    }

    /// Vim の外から本文を書き換える（Vim のキーの依頼ではなく、Shell が自分の都合で変える: テーマを選んだときの
    /// 設定ファイルの書き換え・ファイルの読み直し・裏で動かした外部コマンドの出力）。当てるのは [`Self::change_text`]。
    ///
    /// Vim の Insert・置換モードで打っている途中なら、打った分とも、あとで打つ分とも別の段にし、Vim には入力が
    /// ここで切れたと知らせる（Vim の外でカーソルを動かしたときと同じ。知らせないと、Vim が覚えている入力の
    /// 始まりが書き換えでずれて、`Ctrl-U` `Ctrl-W` が違う所まで消し、`.` が書き換えた所まで繰り返す）。
    /// 読み取り専用・プレビューで利用者の編集を止めるなら、段も Vim も動かす前に断る
    pub(super) fn change_text_outside_vim(
        &mut self,
        change: TextChange<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        if change.is_edit() && self.admit_edit(cx) == Verdict::Block {
            return Verdict::Block;
        }
        self.catch_up_history(cx);
        let cursor = self.editor.read(cx).cursor();
        self.moved_while_typing(cursor, cx);
        let verdict = self.change_text(change, window, cx);
        self.cut_typing_step();
        verdict
    }

    /// 全文を `rewrite` で書き換える（テストが、入力の外からの書き換えの代わりに使う）。
    ///
    /// 変わった所だけを置き換える、利用者の編集 1 回にする（元に戻す 1 回で戻り、変更ありになる。読み取り専用なら
    /// 当てずに [`Verdict::Block`] を返す。知らせるのは [`Self::change_text`]）。カーソルは同じ文字の上に残す
    /// （変わった所の中にあれば、その頭へ）。変わる所がなければ何もしない。
    /// Vim の Insert・置換モードで打っている途中なら、打った分・あとで打つ分と別の段にする
    /// （[`Self::change_text_outside_vim`]）
    #[cfg(test)]
    pub fn rewrite_text(
        &mut self,
        rewrite: impl FnOnce(&str) -> String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let rewritten = gpui_kit::base::input::Rope::from(rewrite(&self.text(cx)).as_str());
        let (patch, cursor) = {
            let state = self.editor.read(cx);
            (
                crate::rope_text::diff_patch(state.text(), &rewritten),
                state.cursor(),
            )
        };
        let Some(patch) = patch else {
            return Verdict::Allow;
        };
        let change = TextChange::Replace {
            range: patch.old_range(),
            text: patch.new_text(),
        };
        if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
            return Verdict::Block;
        }
        let cursor = patch.map_offset(cursor);
        self.select(cursor..cursor, cx);
        cx.notify();
        Verdict::Allow
    }

    /// 変更箇所の印の変更を戻す置き換え `restoration` を、置き換え 1 回の利用者の編集として当てる（元に戻す 1 回で
    /// 戻り、変更ありになる。読み取り専用・プレビューなら当てずに [`Verdict::Block`] を返す。知らせるのは
    /// [`Self::change_text`]）。
    ///
    /// カーソルは戻した行の頭へ置く。`keep_cursor` なら今の文字の上に残す（置き換えた所の中にあれば、戻した行の頭へ）。
    /// Vim で動かしているなら、Vim に置ける所へ直してもらう。Insert・置換モードで打っている途中なら、打った分と別の
    /// 段にする（[`Self::change_text_outside_vim`]）
    pub(super) fn apply_restoration(
        &mut self,
        restoration: Restoration,
        keep_cursor: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let Restoration { range, text } = restoration;
        let kept = keep_cursor.then(|| self.shown_cursor(cx));
        // 改行で終わらないテキストの終わりへ戻すときは、頭に足した改行の後ろ（戻した行）に置く
        let after_newline = {
            let now = RopeText(self.editor.read(cx).text());
            range.start == 0 || now.line_start(now.line_of(range.start)) == range.start
        };
        let lead = usize::from(!after_newline && text.starts_with('\n'));
        let (start, end, inserted) = (range.start, range.end, text.len());
        let change = TextChange::Replace { range, text: &text };
        if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
            return Verdict::Block;
        }
        let mut cursor = match kept {
            Some(at) if at < start => at,
            Some(at) if at >= end => at - (end - start) + inserted,
            _ => start + lead,
        };
        let vim_places = !self.typing_directly() && !self.shows_table();
        if vim_places {
            cursor = self
                .vim
                .machine
                .off_trailing_line(&RopeText(self.editor.read(cx).text()), cursor);
        }
        self.place_cursor(cursor, cx);
        if vim_places {
            self.send_to_vim(Event::SelectionChanged, window, cx);
        }
        self.reveal_cursor(cx);
        cx.notify();
        Verdict::Allow
    }

    /// 利用者の編集を通すか。止めたら知らせる（Shell の読み取り専用とプレビューの判定はここだけ。Vim と表は、
    /// 状態機械を操作の前に戻すために Core の側でも前もって止める）。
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
            let (Some(line_height), Some(screen)) = (state.line_height(), Screen::of(state)) else {
                return;
            };
            let screen = screen.rows();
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
                // Neovim と同じく、割り切れないときは下側を 1 段多く残す（10 段なら上に 4 段、下に 5 段）
                ScreenPosition::Center => (rows.start + rows.end + 1).saturating_sub(screen) / 2,
                ScreenPosition::Bottom => (rows.end + margin).saturating_sub(screen),
            };
            #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
            let y = -(top as f64) * line_height;
            state.set_scroll_y_f64(y, cx);
        });
    }

    /// カーソル（描いている所。Visual モードでは選択の動く側の端）の段の上下に [`scroll_margin`] の段が見えるよう、
    /// 表示を縦にスクロールする（[`Self::reveal`]）。キーでカーソルを動かしたあと・元に戻したあとに呼ぶ
    pub(super) fn reveal_cursor(&mut self, cx: &mut Context<Self>) {
        self.reveal(self.shown_cursor(cx), cx);
    }

    /// 今の処理が済んでから、検索バーが選んだ所の頭（`start`）を、選んでいなければ描いているカーソル
    /// （[`Self::shown_cursor`]）を [`Self::reveal`] で見せる。
    ///
    /// 検索バーが選択を置いた・置き換えたあとに呼ぶ。一致を選んだなら、Vim を使うかによらず一致の頭を見せる
    /// （Vim を使わないときの描くカーソルは一致の後ろだが、そこを見せると、画面より長い一致の頭が画面の外に出る）。
    /// 後回しにするのは、検索バーのボタンで置き換えたとき、Vim がカーソルを置ける位置へ直す（1 つ置換して次の一致が
    /// なく、カーソルが置き換えた文字の後ろに残ったときなど）のがマウスを離したとき（後回しの仕事）だから。直したあとの
    /// 所を見せる。
    /// 検索バーの選択は Vim に知らせない（Vim は次のキーでエディタコンポーネントの選択から読む。Visual モードは、
    /// 一致を選んだときに抜けている）
    pub(super) fn reveal_later(start: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        window.defer(cx, move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                let at = start.unwrap_or_else(|| this.shown_cursor(cx));
                this.reveal(at, cx);
            });
        });
    }

    /// 検索バーを開いた・閉じたとき: 次に配置したあと、本文が高くなっていたら最後の行より下の余分な空きを詰める
    /// （[`Screen::fitted_top`]。カーソルの下の余白は残す）。
    ///
    /// 閉じて高くなったときは、カーソルの上下に余白を空け直すことはしない（ホイールでカーソルを画面の外へ出して
    /// いても、閉じただけではカーソルへ戻らない）。開いて低くなったときは、見えていたカーソルの下の余白が欠けた
    /// なら見せ直す（[`Self::reveal_after_layout`]。ウインドウの大きさを変えたときと同じ）
    pub(super) fn fit_after_next_layout(&mut self, cx: &mut Context<Self>) {
        if self.shows_table() {
            return;
        }
        self.layout_watch.fit = true;
        cx.notify();
    }

    /// `offset` の段の上下に [`scroll_margin`] の段が見えるよう、表示を縦にスクロールする。もう空いていれば今の
    /// 位置のまま（[`Screen::revealed_top`]）。まだ配置していなければ、配置したあとに見せる
    /// （[`Self::reveal_after_layout`]）。
    ///
    /// エディタコンポーネントも自分でカーソルを見える所へ寄せるが、zz が選択を置いたとき（Vim・検索バー・元に戻すの
    /// 依頼）は余白を空けず、矢印キーでは下の余白が 1 段少ない。選択範囲を置いたときは、選択の動かない側の端
    /// （Visual モードの起点・検索の一致の頭）へ寄せる。その寄せ方より後に、ここで決め直す（どちらも次の描画で
    /// 当たる位置を置くので、後に置いたほうが残る）。動かさなくてよいときも今の位置を置き直すのは、起点へ寄せるのを
    /// 打ち消すため。表表示ではエディタを隠しているので何もしない
    pub(super) fn reveal(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.shows_table() {
            return;
        }
        let y = match self.plan_reveal(offset, Reveal::Margin, px(0.), cx) {
            RevealPlan::NotLaidOut => {
                self.layout_watch.pending = Some(offset);
                return;
            }
            RevealPlan::InView => None,
            RevealPlan::ScrollTo { y, .. } => Some(y),
        };
        self.editor.update(cx, |state, cx| {
            let y = y.unwrap_or_else(|| state.scroll_y_f64());
            state.set_scroll_y_f64(y, cx);
        });
    }

    /// `offset`（テキストの長さで切る）の段を見せ方 `how` で見せるのに、どうスクロールするか
    /// （[`Screen::settled_top`]。`grown` は本文の枠が高くなった分）
    fn plan_reveal(&self, offset: usize, how: Reveal, grown: Pixels, cx: &App) -> RevealPlan {
        let state = self.editor.read(cx);
        let (Some(line_height), Some(screen)) = (state.line_height(), Screen::of(state)) else {
            return RevealPlan::NotLaidOut;
        };
        let row = display_row(state, offset);
        let display = state.display_map();
        let line_height = f64::from(f32::from(line_height));
        // 増えた段は、全部見えている段の数の差で数える（前の下の端で欠けていた段も、増えた空きに入る）
        let before = Screen {
            height: screen.height - f64::from(f32::from(grown)) / line_height,
            ..screen
        };
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        let grown = screen.rows().saturating_sub(before.rows()) as f64;
        #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
        screen
            .settled_top(row, display.display_row_count(), how, grown)
            .map_or(RevealPlan::InView, |top| RevealPlan::ScrollTo {
                top,
                y: -(top as f64) * line_height,
            })
    }

    /// エディタコンポーネントがこの描画で配置したあとに見る（[`LayoutWatch`]）: 配置する前に頼まれていた位置を
    /// 見せる（余白が足りないときだけ動かす）。検索バーを開いた・閉じて本文が高くなったなら、最後の行より下の
    /// 余分な空きを詰める（[`Screen::fitted_top`]）。本文の枠の大きさが変わったなら、前に見えていたカーソルを
    /// 見せ直す（[`Resized`]）。
    /// 動かしたら true（もう 1 度描く）
    fn reveal_after_layout(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(size) = self.editor.read(cx).text_bounds().map(|bounds| bounds.size) else {
            return false;
        };
        let last = self.layout_watch.size.replace(size);
        // 前にどう見えていたかは、前の描画で覚えたもので決める（幅が変わると折り返しで段が動くので、今の段を
        // 前の大きさで見ても決められない）
        let now = self.cursor_on_screen(cx);
        let sight = now.map_or(Sight::Hidden, |(screen, row)| Sight::of(&screen, row));
        let seen = std::mem::replace(&mut self.layout_watch.cursor, sight);
        let grown = last.map_or(px(0.), |last| (size.height - last.height).max(px(0.)));
        let fit = std::mem::take(&mut self.layout_watch.fit) && grown > px(0.);
        let resized = match (last, now) {
            (Some(last), Some((screen, row))) if last != size => Resized::after(seen, &screen, row),
            _ => Resized::Keep,
        };
        // 配置する前に頼まれた位置は、初めての配置で見せる（前の大きさがないので、高くなって詰めることはない）
        let (offset, how) = match (self.layout_watch.pending.take(), fit, resized) {
            (Some(offset), _, _) => (offset, Reveal::Margin),
            (None, true, _) => (self.shown_cursor(cx), Reveal::Fit),
            (None, false, Resized::RevealCursor) => (self.shown_cursor(cx), Reveal::Margin),
            (None, false, Resized::Keep) => return false,
        };
        if self.shows_table() {
            return false;
        }
        let RevealPlan::ScrollTo { top, y } = self.plan_reveal(offset, how, grown, cx) else {
            return false;
        };
        self.editor
            .update(cx, |state, cx| state.set_scroll_y_f64(y, cx));
        // 動かした位置が当たるのは次の配置。それまでにまた大きさが変わっても（ウインドウの端をドラッグしている間）、
        // 動かしたあとの見え方と比べる
        if let Some((screen, row)) = now {
            self.layout_watch.cursor = Sight::of(&screen.scrolled_to(top), row);
        }
        true
    }

    /// カーソル（[`Self::shown_cursor`]）の行と、その段の頭が本文の枠（エディタコンポーネントが行を並べる所）の上から
    /// どれだけ下に見えているか（枠の外なら枠の端に丸める）。まだ配置していなければ高さは `None`。
    /// プレビューを開くとき、同じ高さにその行のブロックを見せるのに使う
    pub(super) fn cursor_line_and_height(&self, cx: &App) -> (usize, Option<Pixels>) {
        let cursor = self.shown_cursor(cx);
        let state = self.editor.read(cx);
        let line = RopeText(state.text()).line_of(cursor.min(state.text().len()));
        let height = state
            .line_height()
            .zip(Screen::of(state))
            .map(|(line_height, screen)| {
                #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
                let rows =
                    (display_row(state, cursor) as f64 - screen.top).clamp(0.0, screen.height);
                #[expect(clippy::cast_possible_truncation, reason = "画面の中の高さ")]
                let rows = rows as f32;
                line_height * rows
            });
        (line, height)
    }

    /// 今の配置で見えている所と、カーソルの段（まだ描いていなければ `None`）
    fn cursor_on_screen(&self, cx: &App) -> Option<(Screen, usize)> {
        let state = self.editor.read(cx);
        Some((
            Screen::of(state)?,
            display_row(state, self.shown_cursor(cx)),
        ))
    }

    /// 本文に重ねる大きさ 0 の `canvas`。エディタコンポーネントがこの描画で配置したあと（prepaint）に
    /// [`Self::reveal_after_layout`] を呼び、動かしたらもう 1 度描く
    pub(super) fn watch_layout(cx: &Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        canvas(
            move |_, window, cx| {
                let moved = view.update(cx, Self::reveal_after_layout).unwrap_or(false);
                if moved {
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    /// 今の行に印（背景と行番号の色）を付けるか。Vim が決め（[`Vim::marks_current_line`]。Visual の選択が画面に
    /// 残っている間は付けない）、Vim を使わないときはいつも付ける
    pub(super) fn marks_current_line(&self) -> bool {
        self.active_vim().is_none_or(Vim::marks_current_line)
    }

    /// 今の行の印の色。付けないときは、背景を塗らず、行番号はほかの行と同じ色（どちらも上流のエディタコンポーネントの
    /// 既定と同じく、テーマになければ文字の色・控えめな文字の色）
    pub(super) fn current_line_mark(&self, cx: &App) -> CurrentLineMark {
        let theme = cx.theme();
        let style = &theme.highlight_theme.style;
        if self.marks_current_line() {
            CurrentLineMark {
                background: style.editor_active_line,
                number: style.editor_active_line_number.unwrap_or(theme.foreground),
            }
        } else {
            CurrentLineMark {
                background: None,
                number: style.editor_line_number.unwrap_or(theme.muted_foreground),
            }
        }
    }

    pub(super) fn select(&self, range: Range<usize>, cx: &mut Context<Self>) {
        // set_cursor_position はエディタにフォーカスを移すので使わない
        self.editor
            .update(cx, |state, cx| state.set_selected_range(range, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use zz_core::text::StringText;

    proptest! {
        /// `\r\n` の間の端を広げても、当てた結果は同じ。広げた範囲は元の範囲を含み、端は `\r\n` の間にない
        #[test]
        fn widening_around_a_crlf_gives_the_same_text(
            text in "[ab\r\n]{0,12}",
            ends in any::<(prop::sample::Index, prop::sample::Index)>(),
            new in "[ab\r\n]{0,4}",
        ) {
            let (a, b) = (ends.0.index(text.len() + 1), ends.1.index(text.len() + 1));
            let (start, end) = (a.min(b), a.max(b));
            let (range, widened) = keep_crlf_whole(&StringText::new(text.as_str()), start..end, &new);
            let mut expected = text.clone();
            expected.replace_range(start..end, &new);
            let mut applied = text.clone();
            applied.replace_range(range.clone(), &widened);
            prop_assert_eq!(applied, expected);
            prop_assert!(range.start <= start && end <= range.end);
            let splits = |at: usize| at > 0 && at < text.len() && &text[at - 1..=at] == "\r\n";
            prop_assert!(!splits(range.start) && !splits(range.end), "{range:?}");
        }
    }

    #[test]
    fn the_margin_is_three_rows_unless_the_screen_is_low() {
        assert_eq!(scroll_margin(46), 3);
        assert_eq!(scroll_margin(7), 3);
        assert_eq!(scroll_margin(6), 2);
        assert_eq!(scroll_margin(2), 0);
        assert_eq!(scroll_margin(0), 0);
    }

    #[test]
    fn rows_cut_at_the_edges_are_not_counted() {
        let screen = Screen {
            top: 0.0,
            height: 46.8,
        };
        assert_eq!((screen.rows(), screen.full_rows()), (46, 0..46));
        // 上の端で欠けた段は数えない
        let screen = Screen {
            top: 0.5,
            height: 46.0,
        };
        assert_eq!((screen.rows(), screen.full_rows()), (46, 1..46));
    }

    #[test]
    fn revealing_moves_only_as_far_as_the_margin_needs() {
        let screen = Screen {
            top: 10.0,
            height: 46.0,
        };
        // 上下に 3 段空いていれば動かさない
        assert_eq!(screen.revealed_top(13), None);
        assert_eq!(screen.revealed_top(52), None);
        // 下の余白がちょうど 3 段になる所まで
        assert_eq!(screen.revealed_top(53), Some(11));
        // 上の余白がちょうど 3 段になる所まで。文書の頭の近くでは頭まで
        assert_eq!(screen.revealed_top(12), Some(9));
        assert_eq!(screen.revealed_top(1), Some(0));
        // 低い画面では余白を抑えて、カーソルを真ん中に
        let low = Screen {
            top: 0.0,
            height: 5.0,
        };
        assert_eq!(low.revealed_top(10), Some(8));
    }

    #[test]
    fn a_resize_reveals_the_cursor_only_when_it_loses_the_margin_it_had() {
        // 大きさが変わったあとの画面: 段 10..56 が全部見えている
        let screen = Screen {
            top: 10.0,
            height: 46.0,
        };
        let shown = |above, below| Sight::Shown { above, below };
        // 前から見えていなければ、見える所に来ても動かさない
        assert_eq!(Resized::after(Sight::Hidden, &screen, 54), Resized::Keep);
        // 外れたら見せ直す
        assert_eq!(
            Resized::after(shown(20, 25), &screen, 60),
            Resized::RevealCursor
        );
        // 余白が狭まって足りなくなったら見せ直す（下に 1 段）
        assert_eq!(
            Resized::after(shown(20, 3), &screen, 54),
            Resized::RevealCursor
        );
        // 狭まっても足りていれば動かさない（下に 5 段）
        assert_eq!(Resized::after(shown(20, 25), &screen, 50), Resized::Keep);
        // 前から足りなかった余白は、狭まらなければ動かさない（上に 0 段のまま）
        assert_eq!(Resized::after(shown(0, 45), &screen, 10), Resized::Keep);
    }

    #[test]
    fn fitting_takes_up_only_the_extra_space_below_the_last_row() {
        // 40 段の画面で一番上が 2 段目、文書は 31 段（最後の改行の後ろの空の行を含む）、カーソルは 30 段目（0 始まり 29）
        let screen = Screen {
            top: 2.0,
            height: 40.0,
        };
        // 最後の段の下に空きが 11 段。カーソルの下の 3 段を残しても余るので、ファイルの頭まで戻す
        assert_eq!(screen.fitted_top(29, 31, f64::INFINITY), Some(0));
        // 長い文書の終わり: 一番下がカーソルの下の余白の終わり（最後の段の下 2 段）になる所まで
        let screen = Screen {
            top: 180.0,
            height: 30.0,
        };
        assert_eq!(screen.fitted_top(199, 201, f64::INFINITY), Some(173));
        // 一番下が最後の段になる所まで（カーソルは上の方）
        assert_eq!(screen.fitted_top(150, 201, f64::INFINITY), Some(171));
        // 余分な空きがなければ動かさない（下へは動かさない）
        let screen = Screen {
            top: 173.0,
            height: 30.0,
        };
        assert_eq!(screen.fitted_top(199, 201, f64::INFINITY), None);
        assert_eq!(screen.fitted_top(150, 300, f64::INFINITY), None);
        // 端数のある位置からは、段の頭にそろえて戻す
        let screen = Screen {
            top: 0.5,
            height: 40.0,
        };
        assert_eq!(screen.fitted_top(15, 17, f64::INFINITY), Some(0));
    }

    /// 戻すのは高くなって増えた段までで、その前からあった空き（ホイールで空けたもの）は残す
    #[test]
    fn fitting_takes_back_only_the_rows_the_screen_grew() {
        // 201 段の文書の最後の段にカーソル。一番下が 210 段目まで（カーソルの下の 3 段より 6 段余分）
        let screen = Screen {
            top: 180.0,
            height: 30.0,
        };
        // 4 段だけ高くなったなら、4 段だけ戻す（もとの 2 段の余分は残す）
        assert_eq!(screen.fitted_top(200, 201, 4.0), Some(176));
        // 余分な空きより多く高くなったなら、余分な空きの分だけ（カーソルの下の 3 段は残す）
        assert_eq!(screen.fitted_top(200, 201, 10.0), Some(174));
        assert_eq!(screen.settled_top(200, 201, Reveal::Fit, 4.0), Some(176));
        // 高くなっていなければ動かさない
        assert_eq!(screen.fitted_top(200, 201, 0.0), None);
    }

    /// 余白を空けるだけなら、余分な空きは詰めない。詰めるだけなら、カーソルの上下を空け直さない
    #[test]
    fn settling_either_reveals_or_fits() {
        let screen = Screen {
            top: 180.0,
            height: 30.0,
        };
        // 余白だけなら、空いているので動かさない
        assert_eq!(
            screen.settled_top(199, 201, Reveal::Margin, f64::INFINITY),
            None
        );
        // 詰めると、カーソルの下にちょうど 3 段
        assert_eq!(
            screen.settled_top(199, 201, Reveal::Fit, f64::INFINITY),
            Some(173)
        );
        // 詰めるだけなら、カーソルへは戻らない（一番下が最後の段になる所まで）
        assert_eq!(
            screen.settled_top(100, 201, Reveal::Fit, f64::INFINITY),
            Some(171)
        );
    }

    proptest! {
        /// 詰めたあと、一番下は最後の段とカーソルの下の余白の終わりの遠い方か、ファイルの頭まで戻っている。
        /// 上へしか動かさない
        #[test]
        fn fitted_screen_has_no_extra_space_below(
            top in 0.0f64..300.0,
            height in 1.0f64..80.0,
            text_rows in 1usize..400,
            row in 0usize..400,
        ) {
            let row = row % text_rows;
            let screen = Screen { top, height };
            let rows = screen.rows();
            let bottom = text_rows.max(row + scroll_margin(rows) + 1);
            if let Some(fitted) = screen.fitted_top(row, text_rows, f64::INFINITY) {
                #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
                let moved = fitted as f64;
                prop_assert!(moved < top, "{screen:?} {fitted}");
                prop_assert!(fitted + rows >= bottom, "{screen:?} {fitted}");
                prop_assert!(fitted == 0 || fitted + rows == bottom, "{screen:?} {fitted}");
            }
        }

        /// 高くなって増えた段 `grown` より上へは戻さない。上へしか動かさない
        #[test]
        fn fitting_never_takes_back_more_than_the_screen_grew(
            top in 0.0f64..300.0,
            height in 1.0f64..80.0,
            grown in 0.0f64..40.0,
            text_rows in 1usize..400,
            row in 0usize..400,
        ) {
            let row = row % text_rows;
            let screen = Screen { top, height };
            if let Some(fitted) = screen.fitted_top(row, text_rows, grown) {
                #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
                let moved = fitted as f64;
                prop_assert!(moved < top, "{screen:?} {fitted}");
                prop_assert!(moved >= top - grown - 0.5, "{screen:?} {grown} {fitted}");
            }
        }
    }

    proptest! {
        /// 動かしたあと（動かさないならそのまま）、カーソルの段の上下に余白の段が全部見えている
        #[test]
        fn revealed_screen_shows_the_margin(
            top in 0.0f64..300.0,
            height in 1.0f64..80.0,
            row in 0usize..400,
        ) {
            let screen = Screen { top, height };
            let margin = scroll_margin(screen.rows());
            #[expect(clippy::cast_precision_loss, reason = "段の数は小さい")]
            let moved = screen
                .revealed_top(row)
                .map_or(screen, |top| Screen { top: top as f64, height });
            let full = moved.full_rows();
            prop_assert!(full.start <= row.saturating_sub(margin), "{moved:?} {row}");
            prop_assert!(row + margin < full.end, "{moved:?} {row}");
        }
    }
}
