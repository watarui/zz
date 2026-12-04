//! 差分の一覧を、読み取り専用の文書として見せる。
//!
//! テキストはふつうの文書と同じエディタコンポーネントに入れるので、カーソル・選択・コピー・Vim の移動・検索が
//! そのまま使える。差分らしさ（行の色・変更前 / 変更後の行番号・`+` `−`）は上に重ねて描く:
//! エディタコンポーネントの行番号は出さずに左に余白を取り、見えている行の位置（`row_bounds`）を読んで、行ごとに描く。
//! 変わった文字は範囲の装飾で塗る。

use std::rc::Rc;

use gpui_kit::base::input::{RangeDecoration, RangeDecorationCollection, RangeDecorationStyle};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Hsla, IntoElement as _, Pixels, SharedString,
    Styled, TextAlign, TextRun, Window, canvas, fill, font, point, px, size,
};
use zz_core::app::diff::{LineInfo, LineKind, Listing};
use zz_core::app::document::{Document, DocumentEvent};
use zz_core::config::AppConfig;

use super::DocumentView;

/// 行番号の欄の 1 文字分の幅（文字の大きさに対する割合。等幅フォントの半角の幅より少し広め）
const CELL: f32 = 0.62;

/// 重ねて描く差分の情報
pub(super) struct Annotations {
    lines: Rc<[LineInfo]>,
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

impl Annotations {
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
            LineKind::Skipped | LineKind::Filler => Some(self.skipped),
        }
    }
}

impl DocumentView {
    /// 差分の一覧を見せる画面（読み取り専用。保存も復元もしない）
    pub fn listing(
        config: AppConfig,
        host: std::sync::Arc<dyn crate::host::Host>,
        listing: &Listing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(
            config,
            host,
            Document::scratch(),
            listing.text().to_string(),
            window,
            cx,
        );
        let (added, removed) = {
            let theme = cx.theme();
            (theme.success.opacity(0.4), theme.danger.opacity(0.4))
        };
        let marks: Vec<_> = listing
            .lines()
            .iter()
            .flat_map(|line| {
                let color = if line.kind == LineKind::Added {
                    added
                } else {
                    removed
                };
                line.highlights.iter().map(move |range| {
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color)
                })
            })
            .collect();
        let marks = this.state.update(cx, |state, cx| {
            state.create_range_decorations_collection(marks, cx)
        });
        this.annotations = Some(Annotations {
            lines: listing.lines().into(),
            old_digits: digits(listing.lines().iter().map(|line| line.old)),
            new_digits: digits(listing.lines().iter().map(|line| line.new)),
            _marks: marks,
        });
        this.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        // 読み取り専用にした知らせは出さない（最初からそういう画面なので）
        this.clear_message();
        this.sync_view_options(window, cx);
        this
    }

    /// 行の色・行番号・記号（エディタの上に重ねる）
    pub(super) fn render_annotations(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let annotations = self.annotations.as_ref()?;
        let lines = annotations.lines.clone();
        let columns = annotations.columns();
        let colors = Colors::new(cx);
        let theme = cx.theme();
        let font_size = theme.mono_font_size;
        let family = theme.mono_font_family.clone();
        let gutter = cells(columns.width, font_size);
        let shape = move |text: String, window: &mut Window| {
            let run = TextRun {
                len: text.len(),
                font: font(family.clone()),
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
        let state = self.state.clone();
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
                                LineKind::Same | LineKind::Skipped | LineKind::Filler => "",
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
    pub(super) fn is_listing(&self) -> bool {
        self.annotations.is_some()
    }

    /// 左に取る余白（差分の行番号の欄。ふつうの文書なら少しだけ）
    pub(super) fn left_padding(&self, cx: &App) -> Pixels {
        match &self.annotations {
            Some(annotations) => annotations.gutter_width(cx.theme().mono_font_size),
            None => px(10.),
        }
    }
}
