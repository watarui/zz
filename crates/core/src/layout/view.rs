//! 描くものの列: 測ってほしい文字列を並べる [`plan`] と、画面に描くものをデータで返す [`view`]。
//!
//! Shell は、次の順に呼ぶ。
//!
//! 1. [`plan`] が返した文字列を配置して [`LayoutCache::insert`] で入れる。空になるまで繰り返す（折り返すとき、
//!    測った行が高くなると、見える行が変わるため）
//! 2. カーソルを動かしたなら [`super::scroll::follow`] でスクロール位置を動かし、もう 1 度 1 を繰り返す
//! 3. [`view`] が返した [`DrawList`] を描く
//!
//! 色は入れない。「選択」「今の一致」のような種類だけを入れ、Shell がテーマの色にする。座標は、本文の範囲の左上から
//! の px（スクロールバーだけは、溝の長さに対する割合）。

use std::collections::BTreeSet;
use std::ops::Range;

use super::as_f32;
use super::cache::{LayoutCache, Part, Piece, PieceKey};
use super::chunks::LineSpan;
use super::cursor::{self, CursorFrame, Redraw};
use super::indent_guides;
use super::invisibles::Invisible;
use super::line::LineLayout;
use super::outline::{Contour, Span, outline};
use super::row_labels::{FillKind, RangeFill, RowLabel, RowLabels};
use super::scroll::{LineRow, Screen, Scroll, SoftWrap};
use crate::config::CursorBlinking;
use crate::text::{Selection, Selections, TextSource, floor_char_boundary, next_char};

/// 選択の角の半径（px）
pub const SELECTION_RADIUS: f32 = 4.0;

/// 検索の一致の角の半径（px）
pub const MATCH_RADIUS: f32 = 3.0;

/// 縦線のカーソルの幅（px。Shell はこの四角のとおりに描く）
pub const BAR_WIDTH: f32 = 2.0;

/// 下線のカーソルの太さ（px。Shell はこの四角のとおりに描く）
pub const UNDERLINE: f32 = 2.0;

/// 変換中の文字の下線の太さ（px）
pub const COMPOSITION_UNDERLINE: f32 = 1.0;

/// 選んだ改行の幅（空白の幅に対する割合）
pub const NEWLINE_WIDTH: f32 = 0.5;

/// スクロールバーのつまみの最短の長さ（px）
pub const THUMB_MIN_LENGTH: f32 = 48.0;

/// 選択をどう塗るか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionShape {
    /// `anchor` と `head` の間だけ（Insert モード・ふつうのエディタ。空の選択は塗らない）
    Exclusive,
    /// 終わりの端の書記素まで（Visual モード）
    Inclusive,
    /// 両端の行の全部（Visual Line モード）
    Lines,
    /// 矩形選択: 行ごとの選択を、終わりの端の書記素まで、それぞれ別に塗る。カーソルは主の選択の分だけ
    Block,
}

/// カーソルの形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

/// カーソルを描くか。描かないなら、現在行も塗らず、点滅で描き直さない（左右に並べた差分の一覧の、フォーカスのない側）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorDisplay {
    Shown,
    Hidden,
}

/// 不可視文字の記号を出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invisibles {
    Shown,
    Hidden,
}

/// 字下げの線を引くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentGuides {
    Shown,
    Hidden,
}

/// 変更箇所のマーク 1 つ（行は 0 始まり）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangedLines {
    /// 足した行
    Added(Range<usize>),
    /// 変えた行
    Modified(Range<usize>),
    /// 消した所: `before` の行の上の境目（行数なら、テキストの終わり）
    Removed { before: usize },
}

/// [`plan`] と [`view`] が読む、本文の状態
#[derive(Debug, Clone)]
pub struct ViewInput<'a, T: TextSource + ?Sized> {
    pub text: &'a T,
    pub selections: &'a Selections,
    pub shape: SelectionShape,
    pub cursor_shape: CursorShape,
    pub blinking: CursorBlinking,
    /// カーソルと現在行を描くか
    pub cursor_display: CursorDisplay,
    /// 変換中の文字の範囲（選択ごとに 1 つ。本文の型の [`crate::text::Composition::ranges`]。変換していなければ空）
    pub composition: &'a [Range<usize>],
    /// 本文に塗る検索の一致（頭の位置の順。見えている行の分）
    pub matches: &'a [Range<usize>],
    /// 今の一致の番号（`matches` の中。なければ `None`）
    pub current_match: Option<usize>,
    /// ルーラーに出す一致（頭の位置の順。ファイル全体の一致の、近いものをまとめた範囲。出さなければ空）
    pub ruler_matches: &'a [Range<usize>],
    pub changes: &'a [ChangedLines],
    pub invisibles: Invisibles,
    pub indent_guides: IndentGuides,
    /// 改行で終わるテキストの後ろの空の行を、行として描くか（[`drawn_lines`]）
    pub empty_last_line: EmptyLastLine,
    /// 行の飾り（差分の一覧の行番号の欄・記号・行の背景。なければ `None`）。見えている行の分だけ読む
    pub row_labels: Option<&'a dyn RowLabels>,
    /// 本文に塗る範囲（差分の変わった文字。頭の位置の順。見えている行の分）。検索の一致と同じく画面の行ごとに
    /// 求め、角は丸めない
    pub fills: &'a [RangeFill],
}

impl<T: TextSource + ?Sized> ViewInput<'_, T> {
    /// 描く行の数（[`drawn_lines`]）
    #[must_use]
    pub fn lines(&self) -> usize {
        drawn_lines(self.text, self.selections, self.empty_last_line)
    }
}

/// 改行で終わるテキストの後ろの空の行を、描くときに行に数えるか（[`drawn_lines`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyLastLine {
    /// 数えない: 最後の改行は最後の行の終わりの印（ファイルのテキスト）
    Uncounted,
    /// 数える: 最後の改行の後ろも 1 行（差分の一覧）
    Counted,
}

/// 描く行の数。改行で終わるテキストの後ろの空の行は、行に数えないなら（[`EmptyLastLine::Uncounted`]）描かない
/// （Neovim と同じく、最後の改行の後ろに空の行も行番号も出さない）。どれかの選択の `head` がその行にあれば描く
/// （Vim を切って最後に改行を打ったときなど、カーソルの置き場がなくならないように）
#[must_use]
pub fn drawn_lines<T: TextSource + ?Sized>(
    text: &T,
    selections: &Selections,
    empty_last_line: EmptyLastLine,
) -> usize {
    let count = text.line_count();
    let last = count - 1;
    let trailing = last > 0 && text.line_start(last) == text.len();
    let cursor_on_it = || {
        selections
            .as_slice()
            .iter()
            .any(|selection| selection.head() >= text.len())
    };
    if trailing && empty_last_line == EmptyLastLine::Uncounted && !cursor_on_it() {
        last
    } else {
        count
    }
}

/// 四角（px）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 画面の行 1 つ
#[derive(Debug, Clone, PartialEq)]
pub struct RowDraw {
    pub line: usize,
    /// 行の中のバイトの範囲
    pub bytes: Range<usize>,
    /// 上端
    pub y: f32,
    /// 文字を描く左右の端（この外は切って描く）
    pub left: f32,
    pub right: f32,
    /// 行番号（1 始まり。折り返した続きの画面の行は `None`）
    pub number: Option<usize>,
    /// 描く配置した文字列と、その左端の x（行を測っていなければ空）
    pub pieces: Vec<PieceDraw>,
    /// 行の飾り（[`ViewInput::row_labels`] があるときだけ）。折り返した続きの画面の行にも、行の背景を塗るために
    /// 同じ飾りを入れる（欄と記号は、行番号のある画面の行にだけ描く）
    pub label: Option<RowLabel>,
}

/// 配置した文字列 1 つを描く位置
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PieceDraw {
    pub key: PieceKey,
    pub x: f32,
}

/// 一致が今の一致か
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    Current,
    Other,
}

/// 検索の一致 1 つ
#[derive(Debug, Clone, PartialEq)]
pub struct MatchDraw {
    pub kind: MatchKind,
    pub contours: Vec<Contour>,
}

/// 主のカーソルか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorRole {
    Primary,
    Secondary,
}

/// カーソル 1 つ
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CursorDraw {
    /// カーソルの位置（テキストの頭からのバイト。ブロックカーソルは、この書記素を上に描く）
    pub offset: usize,
    pub rect: Rect,
    pub shape: CursorShape,
    /// 濃さと高さの割合（点滅）
    pub frame: CursorFrame,
    pub role: CursorRole,
}

/// 字下げの線の太さ（px）
pub const GUIDE_WIDTH: f32 = 1.0;

/// 字下げの線のうち、カーソルのある塊の線か（[`super::indent_guides`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideRole {
    Active,
    Other,
}

/// 字下げの線 1 本の、画面の行 1 つ分
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuideDraw {
    /// 線の四角（左端が線を引く桁の所。幅は [`GUIDE_WIDTH`]）
    pub rect: Rect,
    pub role: GuideRole,
}

/// 本文に塗る範囲の、画面の行 1 つ分の四角
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillDraw {
    pub kind: FillKind,
    pub rect: Rect,
}

/// 不可視文字の記号 1 つ
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InvisibleDraw {
    pub kind: Invisible,
    /// 記号を描く所（その文字の場所。改行は行の終わりの空白 1 つ分）
    pub rect: Rect,
}

/// 変更の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Removed,
}

/// ガターの変更箇所のマーク 1 つ（消した所は `top == bottom` の境目）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GutterMark {
    pub kind: ChangeKind,
    pub top: f32,
    pub bottom: f32,
}

/// ルーラーのマークの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    Change(ChangeKind),
    Match,
}

/// ルーラーのマーク 1 つ（溝の長さに対する割合。消した所は `top == bottom`）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RulerMark {
    pub kind: MarkKind,
    pub top: f32,
    pub bottom: f32,
}

/// ルーラーのマークの最低の高さ（px）。これより低いマークは、真ん中を保って伸ばす
pub const RULER_MIN_MARK_HEIGHT: f32 = 6.0;

/// ルーラーのマーク 1 つを描く四角（[`Scrollbar::ruler`]。不透明な色の種類は、重なるマークをまとめた 1 つのこともある）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RulerRect {
    pub kind: MarkKind,
    /// 溝の左上からの px
    pub rect: Rect,
}

/// スクロールバーのつまみの両端（溝の長さに対する割合。0 が溝の頭、1 が溝の終わり）。縦のつまみは上端と下端、横の
/// つまみは左端と右端。縦と横で、溝の割合と px の行き来を同じ計算にするため、両端だけを持つ型にする
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thumb {
    pub start: f32,
    pub end: f32,
}

impl Thumb {
    /// 長さ `track` px の溝の中の、つまみの頭と終わり（px）。短すぎるつまみは [`THUMB_MIN_LENGTH`] まで伸ばし、
    /// 伸ばした分だけ、頭が動ける範囲を縮める（いちばん頭で溝の頭、いちばん終わりで溝の終わりに着く）
    #[must_use]
    pub fn span(self, track: f32) -> Range<f32> {
        let (length, movable) = self.lengths(track);
        let start = if movable > 0.0 {
            (self.start / movable) * (track - length)
        } else {
            0.0
        };
        start..start + length
    }

    /// つまみの頭を溝の `start` px に置いたときの、つまみの頭の割合（縦は [`top_at`]、横は
    /// [`SidewaysBar::scroll_at`] に渡す。[`Self::span`] の逆）
    #[must_use]
    pub fn fraction_at(self, start: f32, track: f32) -> f32 {
        let (length, movable) = self.lengths(track);
        let room = track - length;
        if room > 0.0 {
            (start / room).clamp(0.0, 1.0) * movable
        } else {
            0.0
        }
    }

    /// 溝の全体を占めるか（溝に収まらない分がない。つまみは描かない）
    #[must_use]
    pub fn fills_track(self) -> bool {
        self.start <= 0.0 && self.end >= 1.0
    }

    /// つまみの長さ（px）と、つまみの頭が動ける割合
    fn lengths(self, track: f32) -> (f32, f32) {
        let share = (self.end - self.start).clamp(0.0, 1.0);
        let length = (share * track).max(THUMB_MIN_LENGTH).min(track.max(0.0));
        (length, 1.0 - share)
    }
}

/// 縦のスクロールバー（溝の長さに対する割合。測っていない行は画面の行 1 つと見積もる）
#[derive(Debug, Clone, PartialEq)]
pub struct Scrollbar {
    pub thumb: Thumb,
    pub marks: Vec<RulerMark>,
}

impl Scrollbar {
    /// 幅 `width` px・長さ `track` px の溝に描く、ルーラーのマークの四角（[`Self::marks`] の順。あとのものが前のものの
    /// 上に重なる）。変更箇所のマークは溝の左の 3 分の 1、一致は真ん中の 3 分の 1 に置く（右の 3 分の 1 は空ける）。
    /// [`RULER_MIN_MARK_HEIGHT`] より低いマークは、真ん中を保って伸ばし、溝の中に収める。
    ///
    /// `opaque` が真を返す種類（不透明な色で塗る種類）は、続けて描く同じ種類の四角のうち、縦に重なるか接するものを、
    /// それらを囲む 1 つの四角にまとめる。不透明な色は下の色を消すので、続けて塗る同じ色の四角は、和を 1 度塗っても
    /// 同じ絵になる（同じ種類の四角は溝の同じ列にあるので、和も四角）。透ける色は重ねた分だけ濃くなるので、まとめない。
    /// 大きいテキストを全体で置き換えた直後は変更箇所のマークが数万あるので、描く四角を溝の長さに見合う数に減らす
    #[must_use]
    pub fn ruler(
        &self,
        width: f32,
        track: f32,
        opaque: impl Fn(MarkKind) -> bool,
    ) -> Vec<RulerRect> {
        let third = width / 3.0;
        let track = track.max(0.0);
        self.marks
            .iter()
            .map(|mark| {
                let start = mark.top.clamp(0.0, 1.0) * track;
                let end = mark.bottom.clamp(mark.top, 1.0) * track;
                let height = (end - start).max(RULER_MIN_MARK_HEIGHT).min(track);
                let y = (start + (end - start - height) / 2.0)
                    .min(track - height)
                    .max(0.0);
                let x = match mark.kind {
                    MarkKind::Change(_) => 0.0,
                    MarkKind::Match => third,
                };
                RulerRect {
                    kind: mark.kind,
                    rect: Rect {
                        x,
                        y,
                        width: third,
                        height,
                    },
                }
            })
            .fold(Vec::new(), |mut painted: Vec<RulerRect>, next| {
                if let Some(last) = painted.last_mut()
                    && last.kind == next.kind
                    && opaque(next.kind)
                    && next.rect.y <= last.rect.y + last.rect.height
                    && last.rect.y <= next.rect.y + next.rect.height
                {
                    let top = last.rect.y.min(next.rect.y);
                    let bottom =
                        (last.rect.y + last.rect.height).max(next.rect.y + next.rect.height);
                    last.rect.y = top;
                    last.rect.height = bottom - top;
                } else {
                    painted.push(next);
                }
                painted
            })
    }
}

/// 横のスクロールバー（折り返さないときだけ。溝の全体は、行の頭から `width` px までに当たる）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidewaysBar {
    /// つまみの左端と右端（溝の長さに対する割合）
    pub thumb: Thumb,
    /// 溝の全体に当たる幅（px。行の頭から）
    pub width: f64,
}

impl SidewaysBar {
    /// つまみの左端を溝の割合 `fraction`（[`Thumb::fraction_at`]）に置いたときのスクロール位置（`scroll` を横に
    /// だけ送る。送れる所は [`Scroll::right`] と同じ）
    #[must_use]
    pub fn scroll_at(
        &self,
        fraction: f32,
        scroll: Scroll,
        screen: &Screen,
        cache: &LayoutCache,
    ) -> Scroll {
        let edge = f64::from(fraction.clamp(0.0, 1.0)) * self.width;
        scroll.right(edge - scroll.left.edge(cache, screen), screen, cache)
    }
}

/// 描くものの列
#[derive(Debug, Clone, PartialEq)]
pub struct DrawList {
    /// 画面の行（上から）
    pub rows: Vec<RowDraw>,
    /// 現在行（主のカーソルのある行の、見えている画面の行）の背景
    pub current_line: Option<Rect>,
    pub selections: Vec<Contour>,
    pub matches: Vec<MatchDraw>,
    /// 本文に塗る範囲（[`ViewInput::fills`] の範囲ごとに、画面の行ごと）
    pub fills: Vec<FillDraw>,
    pub cursors: Vec<CursorDraw>,
    /// 変換中の文字の下線（変換中の文字の範囲ごとに、画面の行ごと）
    pub composition: Vec<Rect>,
    pub invisibles: Vec<InvisibleDraw>,
    /// 字下げの線（画面の行ごとに、引く本数だけ）
    pub indent_guides: Vec<GuideDraw>,
    pub gutter: Vec<GutterMark>,
    /// 縦のスクロールバー（つまみとルーラー）
    pub scrollbar: Scrollbar,
    /// 横のスクロールバー（折り返さず、見えている行が本文より広いか、右へ送ってあるときだけ）
    pub sideways: Option<SidewaysBar>,
    /// 次に描き直す時（カーソルの点滅が決める）
    pub redraw: Redraw,
}

/// 見えている範囲で、まだ測っていない文字列（と、主のカーソルの行の分）
#[must_use]
pub fn plan<T: TextSource + ?Sized>(
    input: &ViewInput<'_, T>,
    scroll: Scroll,
    screen: &Screen,
    cache: &LayoutCache,
) -> Vec<Piece> {
    let text = input.text;
    let edge = edge(scroll, screen, cache);
    let mut lines: BTreeSet<usize> = visible_rows(text, input.lines(), scroll, screen, cache)
        .into_iter()
        .map(|at| at.line)
        .collect();
    let cursor = primary_head(input);
    let cursor_line = text.line_of(cursor);
    lines.insert(cursor_line);
    let mut pieces = Vec::new();
    for line in lines {
        let span = LineSpan::of(text, line);
        let layout = cache.line(line);
        if screen.soft_wrap == SoftWrap::On || !span.is_chunked() {
            if layout.is_none() {
                pieces.push(Piece::whole(line, text.line(line).into_owned()));
            }
            continue;
        }
        let estimate;
        let chunks = if let Some(layout) = layout {
            layout
        } else {
            estimate = LineLayout::chunked(span.len, screen.space_width);
            &estimate
        };
        let width = f64::from(screen.width);
        let mut wanted: BTreeSet<usize> =
            (chunks.chunk_at_x(edge)..=chunks.chunk_at_x(edge + width)).collect();
        if line == cursor_line {
            wanted.insert(span.chunk_of(text, cursor - span.start));
        }
        for chunk in wanted {
            if layout.is_some_and(|layout| layout.has_chunk(chunk)) {
                continue;
            }
            pieces.push(chunk_piece(text, &span, line, chunk));
        }
    }
    pieces
}

/// 測った文字列 `key` を、もう 1 度配置するための文字列（色が変わって、配置した行だけを作り直すとき）
#[must_use]
pub fn piece<T: TextSource + ?Sized>(text: &T, key: PieceKey) -> Piece {
    match key.part {
        Part::Whole => Piece::whole(key.line, text.line(key.line).into_owned()),
        Part::Chunk(chunk) => chunk_piece(text, &LineSpan::of(text, key.line), key.line, chunk),
    }
}

/// 長い行 `line`（`span`）のかたまり `chunk`
fn chunk_piece<T: TextSource + ?Sized>(
    text: &T,
    span: &LineSpan,
    line: usize,
    chunk: usize,
) -> Piece {
    let range = span.chunk_range(text, chunk);
    let content = text.slice(span.start + range.start..span.start + range.end);
    Piece::chunk(line, chunk, range.start, span.len, content)
}

/// 画面に描くもの。`since_ms` は、最後にカーソルを動かしてからの時間（ミリ秒。点滅に使う）
#[must_use]
pub fn view<T: TextSource + ?Sized>(
    input: &ViewInput<'_, T>,
    scroll: Scroll,
    screen: &Screen,
    cache: &LayoutCache,
    since_ms: u64,
) -> DrawList {
    let text = input.text;
    let edge = edge(scroll, screen, cache);
    let rows: Vec<Row<'_>> = visible_rows(text, input.lines(), scroll, screen, cache)
        .into_iter()
        .enumerate()
        .map(|(index, at)| Row::new(text, cache, at, index, edge, screen))
        .collect();
    let screen_view = ScreenView {
        text,
        rows: &rows,
        screen,
    };
    let (frame, redraw) = cursor::frame(input.blinking, since_ms);
    let (current_line, cursors, redraw) = match input.cursor_display {
        CursorDisplay::Shown => (
            screen_view.current_line(text.line_of(primary_head(input))),
            screen_view.cursors(input, frame),
            redraw,
        ),
        CursorDisplay::Hidden => (None, Vec::new(), Redraw::Never),
    };
    DrawList {
        rows: rows
            .iter()
            .map(|row| row.draw(edge, screen, input.row_labels))
            .collect(),
        current_line,
        selections: screen_view.selections(input),
        matches: screen_view.matches(input),
        fills: screen_view.fills(input.fills),
        cursors,
        composition: screen_view.composition(input.composition),
        invisibles: match input.invisibles {
            Invisibles::Shown => screen_view.invisibles(),
            Invisibles::Hidden => Vec::new(),
        },
        indent_guides: match input.indent_guides {
            IndentGuides::Shown => {
                screen_view.indent_guides(text.line_of(primary_head(input)), input.lines())
            }
            IndentGuides::Hidden => Vec::new(),
        },
        gutter: screen_view.gutter(input.changes, input.lines()),
        scrollbar: scrollbar(input, scroll, screen, cache),
        sideways: sideways_bar(rows.iter().filter_map(|row| row.layout), edge, screen),
        redraw,
    }
}

/// 横のスクロールバー。折り返さず、見えている行 `layouts` のいちばん右の端に行の終わりの空白 1 つを足した所か、
/// 今の左端 `edge` から画面の幅の所が、本文の幅を超えるときだけ（横に送れる範囲は [`Scroll::right`] と同じく、
/// 行の終わりの空白 1 つまで。見えている行がどれも短くても、右へ送ってあれば、戻れるように出す）。測っていない行は
/// 数えない
fn sideways_bar<'a>(
    layouts: impl Iterator<Item = &'a LineLayout>,
    edge: f64,
    screen: &Screen,
) -> Option<SidewaysBar> {
    if screen.soft_wrap == SoftWrap::On {
        return None;
    }
    let widest = layouts
        .map(|layout| layout.x_of(layout.len()))
        .fold(0.0, f64::max);
    let view = f64::from(screen.width);
    let width = (widest + f64::from(screen.space_width)).max(edge + view);
    (width > view && view > 0.0).then(|| SidewaysBar {
        thumb: Thumb {
            start: as_f32(edge / width),
            end: as_f32((edge + view) / width),
        },
        width,
    })
}

/// 主の選択の `head`
fn primary_head<T: TextSource + ?Sized>(input: &ViewInput<'_, T>) -> usize {
    input.selections.primary().head().min(input.text.len())
}

/// 画面の左端の、行の頭からの px（折り返すなら 0）
fn edge(scroll: Scroll, screen: &Screen, cache: &LayoutCache) -> f64 {
    match screen.soft_wrap {
        SoftWrap::On => 0.0,
        SoftWrap::Off => scroll.left.edge(cache, screen),
    }
}

/// いちばん上から、一部でも見えている画面の行（描く行の終わりまで。`lines` は描く行の数: [`drawn_lines`]）
fn visible_rows<T: TextSource + ?Sized>(
    text: &T,
    lines: usize,
    scroll: Scroll,
    screen: &Screen,
    cache: &LayoutCache,
) -> Vec<LineRow> {
    let lines = lines.clamp(1, text.line_count());
    let count = screen.visible_rows();
    let mut rows = Vec::with_capacity(count);
    let mut line = scroll.top.line.min(lines - 1);
    let mut row = scroll.top.row.min(cache.row_count(line) - 1);
    while rows.len() < count && line < lines {
        rows.push(LineRow { line, row });
        row += 1;
        if row >= cache.row_count(line) {
            (line, row) = (line + 1, 0);
        }
    }
    rows
}

/// 見えている画面の行 1 つ
struct Row<'a> {
    line: usize,
    /// 行の頭（テキストの頭からのバイト）
    line_start: usize,
    /// 行の長さ（改行を除く）
    line_len: usize,
    /// 改行で終わる行か
    newline: bool,
    /// 行の中の何番目の画面の行か
    nth: usize,
    /// 行の中のバイトの範囲
    bytes: Range<usize>,
    /// 行の最後の画面の行か
    last: bool,
    y: f32,
    /// 画面の x が 0 の所の、行の頭からの px
    origin: f64,
    layout: Option<&'a LineLayout>,
}

impl<'a> Row<'a> {
    fn new<T: TextSource + ?Sized>(
        text: &T,
        cache: &'a LayoutCache,
        at: LineRow,
        index: usize,
        edge: f64,
        screen: &Screen,
    ) -> Self {
        let span = LineSpan::of(text, at.line);
        let layout = cache.line(at.line);
        let (bytes, last, origin) = match layout {
            Some(layout) => {
                let bytes = layout.row_range(at.row);
                let last = at.row + 1 >= layout.rows().len();
                let origin = layout.x_of(bytes.start) + edge;
                (bytes, last, origin)
            }
            None => (0..span.len, true, edge),
        };
        Self {
            line: at.line,
            line_start: span.start,
            line_len: span.len,
            newline: at.line + 1 < text.line_count(),
            nth: at.row,
            bytes,
            last,
            y: as_f32(super::as_f64(index)) * screen.line_height,
            origin,
            layout,
        }
    }

    /// 行の中の位置の、画面の x（画面の外の遠い所は、画面の幅の 1 つ分の外までに抑える）
    fn x(&self, offset: usize, screen: &Screen) -> f32 {
        let x = self.layout.map_or(0.0, |layout| layout.x_of(offset)) - self.origin;
        let limit = f64::from(screen.width);
        as_f32(x.clamp(-limit, 2.0 * limit))
    }

    /// 行の中の位置の書記素の右端の、画面の x（行の終わりは空白 1 つ分の右）
    fn right(&self, offset: usize, screen: &Screen) -> f32 {
        match self.layout {
            Some(layout) if offset < self.line_len => {
                let x = layout.right_of(offset) - self.origin;
                let limit = f64::from(screen.width);
                as_f32(x.clamp(-limit, 2.0 * limit))
            }
            _ => self.x(offset, screen) + screen.space_width,
        }
    }

    /// テキストの位置が、この画面の行にあるなら、行の中の位置
    fn local(&self, offset: usize) -> Option<usize> {
        let local = offset.checked_sub(self.line_start)?;
        let inside = self.bytes.contains(&local) || (self.last && local == self.bytes.end);
        (inside && local <= self.line_len).then_some(local)
    }

    /// 描く画面の行。行の飾り `labels` があれば、その行の飾りを入れる（飾りのある行の数より後ろの行には入れない）
    fn draw(&self, edge: f64, screen: &Screen, labels: Option<&dyn RowLabels>) -> RowDraw {
        let pieces = match self.layout {
            None => Vec::new(),
            Some(layout) if layout.is_chunked() => {
                let right = edge + f64::from(screen.width);
                layout
                    .measured_chunks()
                    .into_iter()
                    .filter(|chunk| chunk.x < right && chunk.x + chunk.width > edge)
                    .map(|chunk| PieceDraw {
                        key: PieceKey {
                            line: self.line,
                            part: Part::Chunk(chunk.index),
                        },
                        x: as_f32(chunk.x - edge),
                    })
                    .collect()
            }
            Some(_) => vec![PieceDraw {
                key: PieceKey {
                    line: self.line,
                    part: Part::Whole,
                },
                x: as_f32(-self.origin),
            }],
        };
        RowDraw {
            line: self.line,
            bytes: self.bytes.clone(),
            y: self.y,
            left: self.x(self.bytes.start, screen),
            right: self.x(self.bytes.end, screen),
            number: (self.nth == 0).then_some(self.line + 1),
            pieces,
            label: labels
                .filter(|labels| self.line < labels.line_count())
                .map(|labels| labels.label(self.line)),
        }
    }

    /// テキストの範囲 `range` のうち、この画面の行にある所の左右の端。`newline` なら、行の終わりの改行も範囲に入る
    fn span(&self, range: &Range<usize>, screen: &Screen) -> Option<Span> {
        let start = range.start.saturating_sub(self.line_start);
        let end = range.end.checked_sub(self.line_start)?;
        let low = start.max(self.bytes.start);
        let high = end.min(self.bytes.end);
        let newline = self.last && self.newline && start <= self.line_len && end > self.line_len;
        if low >= high && !newline {
            return None;
        }
        let extra = if newline {
            screen.space_width * NEWLINE_WIDTH
        } else {
            0.0
        };
        let left = self.x(low.min(self.bytes.end), screen);
        let right = self.x(high.max(low).min(self.bytes.end), screen) + extra;
        Some(Span { left, right })
    }
}

/// 見えている画面の行から、描くものを作る
struct ScreenView<'a, 'b, T: TextSource + ?Sized> {
    text: &'a T,
    rows: &'a [Row<'b>],
    screen: &'a Screen,
}

impl<T: TextSource + ?Sized> ScreenView<'_, '_, T> {
    /// 見えている所のバイトの範囲（テキストの頭から）
    fn visible_bytes(&self) -> Range<usize> {
        match (self.rows.first(), self.rows.last()) {
            (Some(first), Some(last)) => {
                first.line_start + first.bytes.start..last.line_start + last.line_len + 1
            }
            _ => 0..0,
        }
    }

    /// テキストの範囲の、角を丸めた輪郭（見えている画面の行の分だけ）
    fn outline(&self, range: &Range<usize>, radius: f32) -> Vec<Contour> {
        let spans: Vec<(usize, Span)> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| row.span(range, self.screen).map(|span| (index, span)))
            .collect();
        let Some(&(first, _)) = spans.first() else {
            return Vec::new();
        };
        let top = self.rows[first].y;
        let rows: Vec<Span> = spans.into_iter().map(|(_, span)| span).collect();
        outline(&rows, top, self.screen.line_height, radius)
    }

    fn current_line(&self, line: usize) -> Option<Rect> {
        let mut rows = self.rows.iter().filter(|row| row.line == line);
        let first = rows.next()?;
        let last = rows.next_back().unwrap_or(first);
        Some(Rect {
            x: 0.0,
            y: first.y,
            width: self.screen.width,
            height: last.y + self.screen.line_height - first.y,
        })
    }

    /// 選択の範囲（塗り方に合わせる）
    fn painted(&self, input: &ViewInput<'_, T>, selection: Selection) -> Range<usize> {
        let range = selection.range();
        match input.shape {
            SelectionShape::Exclusive => range,
            SelectionShape::Inclusive | SelectionShape::Block => {
                range.start..self.grapheme_end(range.end)
            }
            SelectionShape::Lines => {
                let first = self.text.line_of(range.start);
                let last = self.text.line_of(range.end);
                // 改行で終わる行は、改行まで（次の行の頭まで）
                let end = if last + 1 < self.text.line_count() {
                    self.text.line_start(last + 1)
                } else {
                    self.text.len()
                };
                self.text.line_start(first)..end
            }
        }
    }

    /// `offset` の書記素の終わり（測った行なら書記素、測っていなければ文字）。行の終わりなら改行の後ろ（Vim は
    /// 行の終わりの改行も 1 文字として選ぶ: 空の行・`v$`）
    fn grapheme_end(&self, offset: usize) -> usize {
        let line = self.text.line_of(offset);
        let start = self.text.line_start(line);
        match self.rows.iter().find(|row| row.line == line) {
            Some(Row {
                layout: Some(layout),
                line_len,
                ..
            }) if offset - start < *line_len => start + layout.grapheme_end(offset - start),
            _ => next_char(self.text, offset),
        }
    }

    fn selections(&self, input: &ViewInput<'_, T>) -> Vec<Contour> {
        let visible = self.visible_bytes();
        input
            .selections
            .as_slice()
            .iter()
            .map(|&selection| self.painted(input, selection))
            .filter(|range| {
                !range.is_empty() && range.end >= visible.start && range.start < visible.end
            })
            .flat_map(|range| self.outline(&range, SELECTION_RADIUS))
            .collect()
    }

    fn matches(&self, input: &ViewInput<'_, T>) -> Vec<MatchDraw> {
        let visible = self.visible_bytes();
        let first = input
            .matches
            .partition_point(|range| range.end < visible.start);
        input.matches[first..]
            .iter()
            .enumerate()
            .take_while(|(_, range)| range.start < visible.end)
            .filter(|(_, range)| !range.is_empty())
            .map(|(index, range)| MatchDraw {
                kind: if input.current_match == Some(first + index) {
                    MatchKind::Current
                } else {
                    MatchKind::Other
                },
                contours: self.outline(range, MATCH_RADIUS),
            })
            .filter(|found| !found.contours.is_empty())
            .collect()
    }

    /// 本文に塗る範囲の、画面の行ごとの四角（見えている所にかかる範囲だけ。空の範囲は塗らない）
    fn fills(&self, fills: &[RangeFill]) -> Vec<FillDraw> {
        let visible = self.visible_bytes();
        let first = fills.partition_point(|fill| fill.range.end < visible.start);
        fills[first..]
            .iter()
            .take_while(|fill| fill.range.start < visible.end)
            .filter(|fill| !fill.range.is_empty())
            .flat_map(|fill| {
                self.rows.iter().filter_map(move |row| {
                    let span = row.span(&fill.range, self.screen)?;
                    Some(FillDraw {
                        kind: fill.kind,
                        rect: Rect {
                            x: span.left,
                            y: row.y,
                            width: span.right - span.left,
                            height: self.screen.line_height,
                        },
                    })
                })
            })
            .collect()
    }

    fn cursors(&self, input: &ViewInput<'_, T>, frame: CursorFrame) -> Vec<CursorDraw> {
        let primary = input.selections.primary_index();
        input
            .selections
            .as_slice()
            .iter()
            .enumerate()
            .filter(|&(index, _)| input.shape != SelectionShape::Block || index == primary)
            .filter_map(|(index, selection)| {
                let offset = selection.head().min(self.text.len());
                let (row, local) = self
                    .rows
                    .iter()
                    .find_map(|row| row.local(offset).map(|local| (row, local)))?;
                let left = row.x(local, self.screen);
                let right = row.right(local, self.screen);
                let height = self.screen.line_height;
                let rect = match input.cursor_shape {
                    CursorShape::Block => Rect {
                        x: left,
                        y: row.y,
                        width: right - left,
                        height,
                    },
                    CursorShape::Bar => Rect {
                        x: left,
                        y: row.y,
                        width: BAR_WIDTH,
                        height,
                    },
                    CursorShape::Underline => Rect {
                        x: left,
                        y: row.y + height - UNDERLINE,
                        width: right - left,
                        height: UNDERLINE,
                    },
                };
                Some(CursorDraw {
                    offset,
                    rect,
                    shape: input.cursor_shape,
                    frame,
                    role: if index == primary {
                        CursorRole::Primary
                    } else {
                        CursorRole::Secondary
                    },
                })
            })
            .collect()
    }

    /// 変換中の文字の範囲ごとの、画面の行ごとの下線（空の範囲は引かない）
    fn composition(&self, ranges: &[Range<usize>]) -> Vec<Rect> {
        ranges
            .iter()
            .filter(|range| !range.is_empty())
            .flat_map(|range| {
                self.rows.iter().filter_map(move |row| {
                    let span = row.span(range, self.screen)?;
                    Some(Rect {
                        x: span.left,
                        y: row.y + self.screen.line_height - COMPOSITION_UNDERLINE,
                        width: span.right - span.left,
                        height: COMPOSITION_UNDERLINE,
                    })
                })
            })
            .collect()
    }

    fn invisibles(&self) -> Vec<InvisibleDraw> {
        let mut found = Vec::new();
        let mut line_text: Option<(usize, String)> = None;
        for row in self.rows {
            let Some(layout) = row.layout else {
                continue;
            };
            let height = self.screen.line_height;
            // 行の終わりの改行
            if row.last && row.newline {
                let x = row.x(row.line_len, self.screen);
                found.push(InvisibleDraw {
                    kind: Invisible::Newline,
                    rect: Rect {
                        x,
                        y: row.y,
                        width: self.screen.space_width,
                        height,
                    },
                });
            }
            // 画面の行の文字（長い行は、見えている測ったかたまりの分だけ読む）
            let ranges: Vec<Range<usize>> = if layout.is_chunked() {
                let right = row.origin + f64::from(self.screen.width);
                layout
                    .measured_chunks()
                    .into_iter()
                    .filter(|chunk| chunk.x < right && chunk.x + chunk.width > row.origin)
                    .map(|chunk| chunk.bytes)
                    .collect()
            } else {
                vec![row.bytes.clone()]
            };
            for range in ranges {
                let content = if layout.is_chunked() {
                    self.text
                        .slice(row.line_start + range.start..row.line_start + range.end)
                } else {
                    let cached = match line_text.take() {
                        Some((line, content)) if line == row.line => content,
                        _ => self.text.line(row.line).into_owned(),
                    };
                    let part = cached.get(range.clone()).unwrap_or_default().to_string();
                    line_text = Some((row.line, cached));
                    part
                };
                for (at, ch) in content.char_indices() {
                    let Some(kind) = Invisible::classify(ch) else {
                        continue;
                    };
                    let local = range.start + at;
                    let x = row.x(local, self.screen);
                    let right = row.right(local, self.screen);
                    if right <= 0.0 || x >= self.screen.width {
                        continue;
                    }
                    found.push(InvisibleDraw {
                        kind,
                        rect: Rect {
                            x,
                            y: row.y,
                            width: right - x,
                            height,
                        },
                    });
                }
            }
        }
        found
    }

    /// 字下げの線。見えている行の字下げと、その上下の空白でない行（[`indent_guides::SCAN_LINES`] 行まで探す）から
    /// 本数を決め、行の最初の画面の行にだけ引く（折り返した続きの画面の行は、頭から文字があるので引かない）。
    /// `cursor_line` は主のカーソルの行、`lines` は描く行の数
    fn indent_guides(&self, cursor_line: usize, lines: usize) -> Vec<GuideDraw> {
        let (Some(first), Some(last)) = (self.rows.first(), self.rows.last()) else {
            return Vec::new();
        };
        let width = self.screen.tab_width.get();
        let indent = |line: usize| indent_guides::indent_columns(&self.line_head(line), width);
        let shown = first.line..last.line + 1;
        let indents: Vec<Option<usize>> = shown.clone().map(indent).collect();
        let above = (first.line.saturating_sub(indent_guides::SCAN_LINES)..first.line)
            .rev()
            .find_map(indent)
            .unwrap_or(0);
        let below = (shown.end..lines.min(shown.end + indent_guides::SCAN_LINES))
            .find_map(indent)
            .unwrap_or(0);
        let cursor = shown
            .contains(&cursor_line)
            .then(|| cursor_line - first.line);
        let guides = indent_guides::guides(&indents, above, below, width, cursor);
        let step = as_f32(super::as_f64(width)) * self.screen.space_width;
        self.rows
            .iter()
            .filter(|row| row.nth == 0)
            .flat_map(|row| {
                let line = guides
                    .get(row.line - first.line)
                    .copied()
                    .unwrap_or_default();
                (0..line.count).filter_map(move |level| {
                    let x = as_f32(f64::from(step * as_f32(super::as_f64(level))) - row.origin);
                    (0.0..self.screen.width).contains(&x).then_some(GuideDraw {
                        rect: Rect {
                            x,
                            y: row.y,
                            width: GUIDE_WIDTH,
                            height: self.screen.line_height,
                        },
                        role: if line.active == Some(level) {
                            GuideRole::Active
                        } else {
                            GuideRole::Other
                        },
                    })
                })
            })
            .collect()
    }

    /// 行 `line` の頭（字下げを数えるのに足りる分。[`indent_guides::SCAN_BYTES`] までを、文字の境目で切る）
    fn line_head(&self, line: usize) -> String {
        let span = LineSpan::of(self.text, line);
        let end = span.start + span.len.min(indent_guides::SCAN_BYTES);
        self.text
            .slice(span.start..floor_char_boundary(self.text, end).max(span.start))
    }

    /// 見えている変更箇所のマーク。`lines` は描く行の数（[`drawn_lines`]）。
    ///
    /// マークは数万になることがある（大きいテキストを全体で置き換えた直後）ので、見えている行の外にあるマークは、
    /// 画面の行を探さずに捨てる（画面の行は行の昇順。マークの並びの順は問わない）
    fn gutter(&self, changes: &[ChangedLines], lines: usize) -> Vec<GutterMark> {
        let height = self.screen.line_height;
        let (Some(top), Some(bottom)) = (self.rows.first(), self.rows.last()) else {
            return Vec::new();
        };
        let visible = top.line..=bottom.line;
        changes
            .iter()
            .filter_map(|change| match change {
                ChangedLines::Added(lines) | ChangedLines::Modified(lines) => {
                    if lines.end <= *visible.start() || lines.start > *visible.end() {
                        return None;
                    }
                    let mut rows = self.rows.iter().filter(|row| lines.contains(&row.line));
                    let first = rows.next()?;
                    let last = rows.next_back().unwrap_or(first);
                    let kind = if matches!(change, ChangedLines::Added(_)) {
                        ChangeKind::Added
                    } else {
                        ChangeKind::Modified
                    };
                    Some(GutterMark {
                        kind,
                        top: first.y,
                        bottom: last.y + height,
                    })
                }
                ChangedLines::Removed { before } => {
                    // 見えている行より上の境目は、どの画面の行の上にもなく、テキストの終わりの境目でもない（描く
                    // 行より後ろの境目は、見えている行より後ろ）
                    if *before < *visible.start() {
                        return None;
                    }
                    let first = visible.contains(before).then(|| {
                        self.rows
                            .iter()
                            .find(|row| row.line == *before && row.nth == 0)
                    });
                    let y = if let Some(row) = first.flatten() {
                        row.y
                    } else {
                        // 描く行より後ろで消した所（テキストの終わり。描かない最後の改行の後ろの空の行も）は、
                        // 最後に描く行の下の境目
                        (*before >= lines && bottom.last && bottom.line + 1 >= lines)
                            .then_some(bottom.y + height)?
                    };
                    Some(GutterMark {
                        kind: ChangeKind::Removed,
                        top: y,
                        bottom: y,
                    })
                }
            })
            .collect()
    }
}

/// 行より上の画面の行の数の見積もり（測っていない行は 1 つ）
struct RowEstimate {
    /// 折り返した測った行ごとの（行, その行までの、1 つより多い画面の行の数の合計）
    extra: Vec<(usize, usize)>,
}

impl RowEstimate {
    fn new(cache: &LayoutCache) -> Self {
        let mut sum = 0;
        let extra = cache
            .lines()
            .filter(|(_, layout)| layout.rows().len() > 1)
            .map(|(line, layout)| {
                sum += layout.rows().len() - 1;
                (line, sum)
            })
            .collect();
        Self { extra }
    }

    /// 行 `line` より上の画面の行の数
    fn before(&self, line: usize) -> usize {
        let index = self.extra.partition_point(|&(measured, _)| measured < line);
        line + index.checked_sub(1).map_or(0, |index| self.extra[index].1)
    }
}

impl RowEstimate {
    /// 頭から `row` 番目（0 始まり）の画面の行。テキストの終わりより後ろは、最後の行の最後の画面の行
    fn at(&self, row: usize, line_count: usize, cache: &LayoutCache) -> LineRow {
        // `before(line) <= row` の、いちばん後ろの行（`before` は行について増える）
        let (mut low, mut high) = (0, line_count);
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            if self.before(middle) <= row {
                low = middle;
            } else {
                high = middle;
            }
        }
        LineRow {
            line: low,
            row: (row - self.before(low).min(row)).min(cache.row_count(low) - 1),
        }
    }
}

/// スクロールバーの溝の割合 `fraction`（つまみの上端の位置。[`Thumb::fraction_at`]）に、いちばん上に見せる
/// 画面の行。溝の長さは、つまみと同じく「全部の画面の行 + 画面の分 − 1」で、測っていない行は画面の行 1 つと数える。
/// `lines` は描く行の数（[`drawn_lines`]。1 以上）
#[must_use]
pub fn top_at(lines: usize, fraction: f32, screen: &Screen, cache: &LayoutCache) -> LineRow {
    let lines = lines.max(1);
    let estimate = RowEstimate::new(cache);
    let total = estimate.before(lines);
    let length = super::as_f64(total + screen.visible_rows() - 1);
    let row = (f64::from(fraction.clamp(0.0, 1.0)) * length).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0 以上で、画面の行の数より小さい"
    )]
    let row = row as usize;
    estimate.at(row.min(total - 1), lines, cache)
}

fn scrollbar<T: TextSource + ?Sized>(
    input: &ViewInput<'_, T>,
    scroll: Scroll,
    screen: &Screen,
    cache: &LayoutCache,
) -> Scrollbar {
    let text = input.text;
    let estimate = RowEstimate::new(cache);
    let rows_before = |line| estimate.before(line);
    let total = rows_before(input.lines());
    let visible = screen.visible_rows();
    // いちばん上は最後の行まで送れるので、溝の長さは「全部の画面の行 + 画面の分 − 1」
    let length = super::as_f64(total + visible - 1);
    let ratio = |rows: usize| as_f32((super::as_f64(rows) / length).min(1.0));
    let top = rows_before(scroll.top.line) + scroll.top.row;
    let mut marks: Vec<RulerMark> = input
        .changes
        .iter()
        .map(|change| {
            let (kind, lines) = match change {
                ChangedLines::Added(lines) => (ChangeKind::Added, lines.clone()),
                ChangedLines::Modified(lines) => (ChangeKind::Modified, lines.clone()),
                ChangedLines::Removed { before } => (ChangeKind::Removed, *before..*before),
            };
            RulerMark {
                kind: MarkKind::Change(kind),
                top: ratio(rows_before(lines.start)),
                bottom: ratio(rows_before(lines.end)),
            }
        })
        .collect();
    // 一致は、頭の行から終わりの行まで（終わりが行頭ちょうどなら、その行は入れない）。続く一致が同じ行なら
    // 1 つのマークにする。数え直す前の古い一致がテキストの外にあれば出さない
    let lines = input.lines();
    let mut spans: Vec<(usize, usize)> = input
        .ruler_matches
        .iter()
        .filter(|range| range.start <= text.len())
        .map(|range| {
            let start = floor_char_boundary(text, range.start);
            let end = floor_char_boundary(text, range.end.min(text.len())).max(start);
            let first = text.line_of(start);
            let last = text.line_of(end);
            let last = if last > first && text.line_start(last) == end {
                last - 1
            } else {
                last
            };
            (first, last)
        })
        .collect();
    spans.dedup();
    marks.extend(spans.into_iter().map(|(first, last)| RulerMark {
        kind: MarkKind::Match,
        top: ratio(rows_before(first.min(lines))),
        bottom: ratio(rows_before((last + 1).min(lines))),
    }));
    Scrollbar {
        thumb: Thumb {
            start: ratio(top),
            end: ratio(top + visible),
        },
        marks,
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
