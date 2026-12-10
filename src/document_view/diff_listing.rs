//! 差分の一覧を、読み取り専用の文書として見せる。
//!
//! テキストはふつうの文書と同じエディタコンポーネントに入れるので、カーソル・選択・コピー・Vim の移動・検索が
//! そのまま使える。差分らしさ（行の色・変更前 / 変更後の行番号・`+` `−`）は上に重ねて描く:
//! エディタコンポーネントの行番号は出さずに左に余白を取り、見えている行の位置（`row_bounds`）を読んで、行ごとに描く。
//! 変わった文字は範囲の装飾で塗る。

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{RangeDecoration, RangeDecorationCollection, RangeDecorationStyle};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Bounds, ClipboardItem, ContentMask, Context, Hsla, IntoElement as _, Pixels,
    SharedString, Styled, TextAlign, TextRun, Window, canvas, fill, point, px, size,
};
use zz_core::app::diff::{LineInfo, LineKind, Listing, change_starts, copy_text, copy_yanked};
use zz_core::app::document::Document;
use zz_core::config::AppConfig;
use zz_core::pattern::Direction;
use zz_core::text::TextSource as _;
use zz_core::vim::ModeKind;

use super::{Body, ChangeMarksView, DocumentView, DocumentViewEvent};
use crate::rope_text::RopeText;

/// 行番号の欄の 1 文字分の幅（文字の大きさに対する割合。等幅フォントの半角の幅より少し広め）
const CELL: f32 = 0.62;

/// 重ねて描く差分の情報
pub(super) struct DiffMarks {
    lines: Rc<[LineInfo]>,
    /// 変更の始まりの行（`]c` `[c` の行き先）
    changes: Vec<usize>,
    /// 変更前 / 変更後の行番号の桁数（その欄を出さないなら 0）
    old_digits: usize,
    new_digits: usize,
    /// 変わった文字の装飾（持っている間だけ描かれる）
    _marks: RangeDecorationCollection,
}

/// 左の余白の中の配置（1 文字分を単位にした位置）
#[derive(Clone, Copy)]
struct Columns {
    /// 変更前の行番号の右端
    old_right: usize,
    /// 変更後の行番号の右端
    new_right: usize,
    /// `+` `−` の左端
    sign: usize,
    /// 全体の幅
    width: usize,
}

impl DiffMarks {
    /// 変更の始まりの行
    pub(super) fn changes(&self) -> &[usize] {
        &self.changes
    }

    /// 一覧の `row` 段目（0 始まり）の、ファイルの行番号（1 始まり。[`LineInfo::file_line`]）
    pub(super) fn file_line(&self, row: usize) -> Option<usize> {
        self.lines.get(row)?.file_line()
    }

    fn columns(&self) -> Columns {
        // 左端に 1 文字分、欄の間に 1 文字分、記号の左右に 1 文字分ずつ空ける
        let old_right = 1 + self.old_digits;
        let new_right = if self.new_digits == 0 {
            old_right
        } else if self.old_digits == 0 {
            1 + self.new_digits
        } else {
            old_right + 1 + self.new_digits
        };
        let sign = new_right + 1;
        Columns {
            old_right,
            new_right,
            sign,
            width: sign + 2,
        }
    }

    /// 左に取る余白の幅
    pub(super) fn gutter_width(&self, font_size: Pixels) -> Pixels {
        cells(self.columns().width, font_size)
    }
}

fn cells(count: usize, font_size: Pixels) -> Pixels {
    // 桁数は小さい数なので f32 で足りる
    #[expect(clippy::cast_precision_loss, reason = "桁数は小さい")]
    let count = count as f32;
    font_size * CELL * count
}

fn digits(numbers: impl Iterator<Item = Option<usize>>) -> usize {
    numbers
        .flatten()
        .max()
        .map_or(0, |most| most.to_string().len())
}

/// 行の種類ごとの色
#[derive(Clone, Copy)]
struct Colors {
    added: Hsla,
    removed: Hsla,
    skipped: Hsla,
    number: Hsla,
}

impl Colors {
    fn new(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            added: theme.success.opacity(0.18),
            removed: theme.danger.opacity(0.18),
            skipped: theme.muted_foreground.opacity(0.12),
            number: theme
                .highlight_theme
                .style
                .editor_line_number
                .unwrap_or(theme.muted_foreground),
        }
    }

    fn tint(self, kind: LineKind) -> Option<Hsla> {
        match kind {
            LineKind::Same => None,
            LineKind::Added => Some(self.added),
            LineKind::Removed => Some(self.removed),
            LineKind::Skipped | LineKind::Filler | LineKind::NoNewline(_) => Some(self.skipped),
        }
    }
}

impl DocumentView {
    /// 差分の一覧を見せる画面（読み取り専用。保存も復元もしない）。
    ///
    /// 折り返すか（`wrap`）は作るときに決めて、エディタコンポーネントにも作るときに渡す。作ったあと最初に配置する
    /// 前に [`Self::set_soft_wrap`] で折り返すと、エディタコンポーネントは幅 0 で全文を折り返す（大きい差分で画面が止まる）。
    ///
    /// 一覧は受け取って、行ごとの情報をそのまま持つ（写さない。全行の一覧は 100 万行を超える）
    pub fn diff_listing(
        config: AppConfig,
        host: std::sync::Arc<dyn crate::host::Host>,
        listing: Listing,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (text, lines) = listing.into_parts();
        let document = Document::diff_listing(wrap, &text);
        let mut this = Self::new(config, host, document, text.into(), window, cx);
        // 変わった所の色づけと、行ごとの情報（行の数と変わった所の数に比例する）
        let _span = crate::instrument::span("diff.marks");
        let (added, removed) = {
            let theme = cx.theme();
            (theme.success.opacity(0.4), theme.danger.opacity(0.4))
        };
        let marks: Vec<_> = lines
            .iter()
            .flat_map(|line| {
                let color = if line.kind == LineKind::Added {
                    added
                } else {
                    removed
                };
                line.changed.iter().map(move |range| {
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color)
                })
            })
            .collect();
        let marks = this.editor.update(cx, |state, cx| {
            state.create_range_decorations_collection(marks, cx)
        });
        this.body = Body::DiffListing(DiffMarks {
            changes: change_starts(&lines),
            old_digits: digits(lines.iter().map(|line| line.old)),
            new_digits: digits(lines.iter().map(|line| line.new)),
            lines: lines.into(),
            _marks: marks,
        });
        // 差分の一覧では行番号を自分で描くので、エディタコンポーネントの行番号を消す
        this.sync_view_options(window, cx);
        this
    }

    /// 行の色・行番号・記号（エディタの上に重ねる）
    pub(super) fn render_diff_marks(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let diff_marks = self.body.diff_marks()?;
        let lines = diff_marks.lines.clone();
        let columns = diff_marks.columns();
        let colors = Colors::new(cx);
        let theme = cx.theme();
        let font_size = theme.mono_font_size;
        let mono_font = crate::theme::mono_font(cx);
        let gutter = cells(columns.width, font_size);
        let shape = move |text: String, window: &mut Window| {
            let run = TextRun {
                len: text.len(),
                font: mono_font.clone(),
                color: colors.number,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(SharedString::from(text), font_size, &[run], None)
        };
        let _ = window;
        let state = self.editor.clone();
        Some(
            canvas(
                move |_, _, cx| {
                    let state = state.read(cx);
                    let rows: Vec<_> = state
                        .visible_row_range()?
                        .filter_map(|row| Some((row, state.row_bounds(row)?)))
                        .collect();
                    Some((rows, state.input_bounds(), state.line_height()))
                },
                move |_, layout, window, cx| {
                    let Some((rows, input, line_height)) = layout else {
                        return;
                    };
                    // 余白はエディタコンポーネントの左にあるので、そこから右端までを使う。上下はエディタコンポーネントの中だけに描く
                    let left = input.origin.x - gutter;
                    let width = input.size.width + gutter;
                    let clip =
                        Bounds::new(point(left, input.origin.y), size(width, input.size.height));
                    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                        for (row, bounds) in rows {
                            let Some(line) = lines.get(row) else {
                                continue;
                            };
                            let top = bounds.origin.y;
                            if let Some(tint) = colors.tint(line.kind) {
                                let band =
                                    Bounds::new(point(left, top), size(width, bounds.size.height));
                                window.paint_quad(fill(band, tint));
                            }
                            let height = line_height.unwrap_or(bounds.size.height);
                            let mut label = |text: String, right: Option<usize>, at: usize| {
                                let shaped = shape(text, window);
                                let x = match right {
                                    Some(right) => left + cells(right, font_size) - shaped.width,
                                    None => left + cells(at, font_size),
                                };
                                let _ = shaped.paint(
                                    point(x, top),
                                    height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            };
                            if let Some(old) = line.old {
                                label(old.to_string(), Some(columns.old_right), 0);
                            }
                            if let Some(new) = line.new {
                                label(new.to_string(), Some(columns.new_right), 0);
                            }
                            let sign = match line.kind {
                                LineKind::Added => "+",
                                LineKind::Removed => "−",
                                LineKind::Same
                                | LineKind::Skipped
                                | LineKind::Filler
                                | LineKind::NoNewline(_) => "",
                            };
                            if !sign.is_empty() {
                                label(sign.to_string(), None, columns.sign);
                            }
                        }
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// 差分の一覧を見せているか
    pub(super) fn is_diff_listing(&self) -> bool {
        matches!(self.body, Body::DiffListing(_))
    }

    /// 左に取る余白（差分の行番号の欄。ふつうの文書なら少しだけ）
    pub(super) fn left_padding(&self, cx: &App) -> Pixels {
        match self.body.diff_marks() {
            Some(diff_marks) => diff_marks.gutter_width(cx.theme().mono_font_size),
            None => px(10.),
        }
    }
}

/// 変更の始まりの行（`]c` `[c` とパレットの「次の変更」「前の変更」の行き先）。差分の一覧は一覧の変更の始まり、
/// テキストは変更箇所の印の始まり（[`ChangeMarksView::refresh_starts`] のあとで読む）、表・プレビューは空（本文が
/// 隠れている）。
///
/// 画面のメソッドにしないのは、Vim に渡す `View` を作る間に、画面のほかの欄（Vim の状態機械）を書き換えるため
pub(super) fn changes_in<'a>(body: &'a Body, change_marks: &'a ChangeMarksView) -> &'a [usize] {
    match body {
        Body::DiffListing(diff_marks) => diff_marks.changes(),
        Body::Text => change_marks.starts(),
        Body::Table { .. } | Body::Preview(_) => &[],
    }
}

impl DocumentView {
    /// 差分の一覧の行の情報（ふつうの文書なら `None`）
    pub fn listing_lines(&self) -> Option<Rc<[LineInfo]>> {
        Some(self.body.diff_marks()?.lines.clone())
    }

    /// 変更の始まりの行（[`changes_in`]）
    fn change_starts(&self) -> &[usize] {
        changes_in(&self.body, &self.change_marks)
    }

    /// Vim でヤンクした文字列を写す前に、差分の一覧なら省略の行・空き行を除く（ふつうの文書ならそのまま）。
    /// 一覧はエディタコンポーネントのテキストから、範囲にかかる行だけを読む
    pub(super) fn listing_copy(&self, text: String, from: &[Range<usize>], cx: &App) -> String {
        let Some(diff_marks) = self.body.diff_marks() else {
            return text;
        };
        let listing = RopeText(self.editor.read(cx).text());
        copy_yanked(&listing, &diff_marks.lines, &text, from)
    }

    /// 差分の一覧で選んでいる所を、省略の行・空き行を除いてクリップボードに写す。
    /// 写したら true（ふつうの文書か、何も選んでいなければ false で、エディタコンポーネントに任せる）
    pub(super) fn copy_listing_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(diff_marks) = self.body.diff_marks() else {
            return false;
        };
        // エディタコンポーネントから複数の選択は読み出せないので、矩形選択は覚えておいた範囲を使う
        let pieces = if self.active_vim_mode() == Some(ModeKind::VisualBlock) {
            self.vim.block.clone()
        } else {
            vec![self.editor.read(cx).selected_range()]
        };
        if pieces.iter().all(Range::is_empty) {
            return false;
        }
        let copied = copy_text(
            &RopeText(self.editor.read(cx).text()),
            &diff_marks.lines,
            &pieces,
        );
        cx.write_to_clipboard(ClipboardItem::new_string(copied));
        cx.emit(DocumentViewEvent::ClipboardWritten);
        true
    }

    /// カーソルのある行（0 始まり）
    pub fn cursor_row(&self, cx: &App) -> usize {
        let state = self.editor.read(cx);
        RopeText(state.text()).line_of(state.cursor())
    }

    /// `row` 行目の先頭にカーソルを置き（Vim にも知らせる）、上下に 3 段を空けて見せる
    pub fn go_to_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = {
            let text = RopeText(self.editor.read(cx).text());
            text.line_start(row.min(text.line_of(text.len())))
        };
        self.place_cursor(offset, cx);
        self.send_to_vim(zz_core::vim::Event::SelectionChanged, window, cx);
        self.reveal_cursor(cx);
        cx.notify();
    }

    /// 次 / 前の変更の始まりへ（パレットから。Vim の `]c` `[c` と同じ行へ）。尽きたら動かない
    pub fn jump_to_change(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_marks.refresh_starts(cx);
        let line = self.cursor_row(cx);
        if let Some(row) = zz_core::vim::change_line(self.change_starts(), line, direction, 1) {
            self.go_to_row(row, window, cx);
        }
    }
}
