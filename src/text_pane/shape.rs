//! 文字を配置する: Core が頼んだ文字列（[`Piece`]）を、タブで区切った文字列（[`Piece::runs`]）ごとに `shape_line`
//! で配置し、グリフの位置（Core の [`positions::ShapedRun`]）を表示のキャッシュに渡す。
//!
//! 配置した行（[`ShapedLine`]）は [`PieceKey`] ごとに覚えておき、描くときに使う（1 フレームの中で、同じ文字列を
//! 2 回配置しない）。色が変わったときは、位置の表（表示のキャッシュ）は捨てずに、配置した行だけを作り直す。

use std::collections::HashMap;
use std::ops::Range;

use gpui_kit::{Font, HighlightStyle, Hsla, Pixels, ShapedLine, SharedString, TextRun, Window};
use zz_core::layout::cache::{Piece, PieceKey};
use zz_core::layout::positions::{self, Glyph};

/// 配置した文字列 1 つ: タブで区切った文字列ごとの、文字列の左端からの x と、配置した行
pub(super) struct ShapedPiece {
    pub(super) runs: Vec<(f32, ShapedLine)>,
}

/// 配置した文字列の覚え書き
#[derive(Default)]
pub(super) struct Shapes {
    pieces: HashMap<PieceKey, ShapedPiece>,
    /// 配置したときの色の版（変わったら、配置した行だけを作り直す）
    colors: u64,
}

impl Shapes {
    pub(super) fn get(&self, key: PieceKey) -> Option<&ShapedPiece> {
        self.pieces.get(&key)
    }

    /// 配置した行を全部捨てる（テキストを置き換えた・フォントが変わった）
    pub(super) fn clear(&mut self) {
        self.pieces.clear();
    }

    /// 色の版が `version` でなければ、配置した行を捨てる
    pub(super) fn recolor(&mut self, version: u64) {
        if self.colors != version {
            self.colors = version;
            self.pieces.clear();
        }
    }

    pub(super) fn insert(&mut self, key: PieceKey, piece: ShapedPiece) {
        self.pieces.insert(key, piece);
    }

    /// `keep` にない文字列を捨てる（描いた文字列だけを覚えておく）
    pub(super) fn retain(&mut self, keep: impl Fn(&PieceKey) -> bool) {
        self.pieces.retain(|key, _| keep(key));
    }
}

/// 配置に使うフォント
pub(super) struct Typeface {
    pub(super) font: Font,
    pub(super) size: Pixels,
    pub(super) color: Hsla,
}

/// `piece` を配置する。`line_start` は行の頭（テキストの頭からのバイト）、`styles` はその文字列の範囲の色（範囲は
/// テキストの頭から）。返すのは、表示のキャッシュに渡す位置と、描くときに使う配置した行
pub(super) fn shape_piece(
    window: &Window,
    piece: &Piece,
    line_start: usize,
    styles: &[(Range<usize>, HighlightStyle)],
    typeface: &Typeface,
    tab_stop: f32,
) -> (Vec<positions::ShapedRun>, ShapedPiece) {
    let base = line_start + piece.start();
    let mut measured = Vec::new();
    let mut lines = Vec::new();
    for range in piece.runs() {
        let text = SharedString::from(piece.text()[range.clone()].to_string());
        let runs = styled_runs(range.start + base..range.end + base, styles, typeface);
        let line = window
            .text_system()
            .shape_line(text, typeface.size, &runs, None);
        measured.push(glyphs(&line));
        lines.push(line);
    }
    let lefts = positions::run_lefts(piece.text(), &measured, tab_stop);
    let runs = lefts.into_iter().zip(lines).collect();
    (measured, ShapedPiece { runs })
}

/// 配置した行のグリフの位置
fn glyphs(line: &ShapedLine) -> positions::ShapedRun {
    positions::ShapedRun {
        glyphs: line
            .runs
            .iter()
            .flat_map(|run| {
                run.glyphs.iter().map(|glyph| Glyph {
                    index: glyph.index,
                    x: f32::from(glyph.position.x),
                })
            })
            .collect(),
        width: f32::from(line.width),
    }
}

/// テキストの範囲 `range` の、色ごとの `TextRun`。色のない所は本文の色
fn styled_runs(
    range: Range<usize>,
    styles: &[(Range<usize>, HighlightStyle)],
    typeface: &Typeface,
) -> Vec<TextRun> {
    let run = |len: usize, style: Option<&HighlightStyle>| {
        let mut font = typeface.font.clone();
        if let Some(weight) = style.and_then(|style| style.font_weight) {
            font.weight = weight;
        }
        if let Some(font_style) = style.and_then(|style| style.font_style) {
            font.style = font_style;
        }
        TextRun {
            len,
            font,
            color: style
                .and_then(|style| style.color)
                .unwrap_or(typeface.color),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    };
    let len = range.len();
    let mut runs = Vec::new();
    let mut at = 0;
    for (styled, style) in styles {
        let start = styled.start.saturating_sub(range.start).min(len);
        let end = styled.end.saturating_sub(range.start).min(len);
        if start > at {
            runs.push(run(start - at, None));
            at = start;
        }
        if end > at {
            runs.push(run(end - at, Some(style)));
            at = end;
        }
    }
    if at < len {
        runs.push(run(len - at, None));
    }
    runs
}
