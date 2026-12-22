//! オペレータと Visual の編集を当てる範囲（[`Span`]・[`Operand`]）。
//!
//! 範囲は、モーションの行き先（[`reach_span`]）か Visual の選択（[`Vim::selected`]）から作る。Vim の範囲の決まり
//! （排他的な範囲が次の行の頭で終わったら前の行の終わりまでにする、`dvj` で形を変える、など）は [`reach_span`] に
//! 集める。範囲から、行ごとの範囲（[`Span::rows`]）とレジスタの形（[`Span::register`]）を作る。

use std::ops::Range;

use super::command::VisualKind;
use super::motion::{Reach, Reaching, Wanted};
use super::register::{Register, RegisterKind, RegisterOne};
use super::state::{Vim, Visual};
use super::step::Place;
use super::text::block::Block;
use super::text::{DisplayColumn, VimText};
use crate::config::TabWidth;
use crate::text::{Edit, RopeText, TextSource};

/// オペレータを当てる範囲の形
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Span {
    /// 文字単位（終わりを含まない）
    Chars(Range<usize>),
    /// 行単位（最初と最後の行）
    Lines {
        first: usize,
        last: usize,
    },
    Block(Block),
}

/// 行単位の `d` `>` `<` のあとにカーソルを置く列
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Landing {
    /// 保っていた列（Neovim の既定 `nostartofline`）
    Column(DisplayColumn),
    /// 最初の空白でない文字（排他的な範囲を行単位に直した `d`。Neovim の `end_adjusted`）
    FirstNonBlank,
}

/// オペレータを当てる範囲と、当てたあとのカーソルを決めるもの
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Operand {
    pub span: Span,
    /// 範囲の頭（動く前の位置と行き先の前の方）。ヤンク・大文字小文字・コメントのあとのカーソル
    pub start: usize,
    pub landing: Landing,
    /// 消したものを `"1` に入れるか
    pub register_one: RegisterOne,
}

/// 範囲の形の決め方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shaping {
    /// モーションの形のまま（`v` `V` `Ctrl-V` で替えたものも）
    AsReached,
    /// 排他的な範囲を行単位に直した（Vim の `:help exclusive-linewise`）
    ExclusiveLinewise,
}

impl Landing {
    /// 行 `line` に着くときの、当てたあとのカーソル
    pub(super) const fn place(self, line: usize) -> Place {
        match self {
            Self::Column(column) => Place::Column { line, column },
            Self::FirstNonBlank => Place::FirstNonBlank { line },
        }
    }
}

impl Span {
    /// 最初と最後の行
    pub(super) fn lines<T: TextSource + ?Sized>(&self, text: &VimText<'_, T>) -> (usize, usize) {
        match self {
            Self::Chars(range) => (
                text.line(range.start),
                text.line(text.previous(range.end).max(range.start)),
            ),
            Self::Lines { first, last } => (*first, *last),
            Self::Block(block) => (block.first(), block.lines.end.saturating_sub(1)),
        }
    }

    /// 行ごとの範囲（改行は含まない。上から）
    pub(super) fn rows<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
    ) -> Vec<Range<usize>> {
        let (first, last) = self.lines(text);
        match self {
            Self::Chars(range) => (first..=last)
                .map(|line| {
                    let line_range = text.line_range(line);
                    let start = range.start.max(line_range.start);
                    start..range.end.min(line_range.end).max(start)
                })
                .collect(),
            Self::Lines { .. } => (first..=last).map(|line| text.line_range(line)).collect(),
            Self::Block(block) => block.ranges(text, tab_width),
        }
    }

    /// 行ごとの範囲の文字列を `transform` で変える編集（上の行から）
    pub(super) fn transformed<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
        transform: impl Fn(&str) -> String,
    ) -> Vec<Edit> {
        self.rows(text, tab_width)
            .into_iter()
            .map(|row| {
                let part = transform(&text.substring(row.clone()));
                Edit::new(row, part)
            })
            .collect()
    }

    /// 矩形なら行末までにする（ほかはそのまま）
    pub(super) fn to_line_end(&self) -> Self {
        match self {
            Self::Block(block) => Self::Block(block.to_line_end()),
            span => span.clone(),
        }
    }

    /// 範囲の頭（行単位なら最初の行の頭、矩形なら左上の角）
    pub(super) fn start<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
    ) -> usize {
        match self {
            Self::Chars(range) => range.start,
            Self::Lines { first, .. } => text.line_range(*first).start,
            Self::Block(block) => block.corner(text, tab_width),
        }
    }

    /// 範囲そのもの（矩形なら行ごと。行単位は、最後の行の改行を含めない）
    pub(super) fn pieces<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
    ) -> Vec<Range<usize>> {
        match self {
            Self::Chars(range) => vec![range.clone()],
            Self::Lines { first, last } => vec![text.lines_content(*first, *last)],
            Self::Block(block) => block.ranges(text, tab_width),
        }
    }

    /// 範囲のテキストを、レジスタの形にする（行単位はどの行も改行で終わる。Neovim と同じ。矩形は行ごとの文字列を
    /// 改行でつなぐ）
    pub(super) fn register<T: TextSource + ?Sized>(
        &self,
        text: &VimText<'_, T>,
        tab_width: TabWidth,
    ) -> Register {
        match self {
            Self::Chars(range) => Register {
                text: text.substring(range.clone()),
                kind: RegisterKind::Charwise,
            },
            Self::Lines { first, last } => {
                let mut lines = text.substring(text.lines_content(*first, *last));
                lines.push('\n');
                Register {
                    text: lines,
                    kind: RegisterKind::Linewise,
                }
            }
            Self::Block(block) => Register {
                text: block
                    .ranges(text, tab_width)
                    .into_iter()
                    .map(|range| text.substring(range))
                    .collect::<Vec<_>>()
                    .join("\n"),
                kind: RegisterKind::Blockwise,
            },
        }
    }
}

/// モーションの行き先 `reach` までの範囲の形（`from` は動く前の位置）。`forced` はオペレータのあとの `v` `V`
/// `Ctrl-V`
pub(super) fn reach_span<T: TextSource + ?Sized>(
    text: &VimText<'_, T>,
    from: usize,
    reach: Reach,
    forced: Option<VisualKind>,
    tab_width: TabWidth,
) -> (Span, Shaping) {
    let (mut to, mut kind) = (reach.to, reach.kind);
    if let Some(force) = forced {
        // 排他的な範囲が行末で終わるなら、先に最後の文字までの包含にする。行単位の行き先は、短い行では最後の
        // 文字（Neovim の `motion_force`）
        let line = text.line_range(text.line(to));
        if kind == Reaching::Exclusive && to == line.end && to > line.start {
            to = text.previous(to);
            kind = Reaching::Inclusive;
        } else if kind == Reaching::Lines {
            to = text.clamp_normal(to);
        }
        kind = match (force, kind) {
            // 行末へ動くモーション（`$` `g_`）なら、どの行も行末まで（Neovim の `curswant` が `MAXCOL`）
            (VisualKind::Block, _) => {
                let block = Block::of(text, from, to, tab_width);
                let block = if reach.column == Wanted::Set(DisplayColumn::End) {
                    block.to_line_end()
                } else {
                    block
                };
                return (Span::Block(block), Shaping::AsReached);
            }
            (VisualKind::Line, _) => Reaching::Lines,
            (VisualKind::Char, Reaching::Lines | Reaching::Inclusive) => Reaching::Exclusive,
            (VisualKind::Char, Reaching::Exclusive) => Reaching::Inclusive,
        };
    }
    let (lower, upper) = (from.min(to), from.max(to));
    let first = text.line(lower);
    let last = text.line(upper);
    match kind {
        Reaching::Lines => (Span::Lines { first, last }, Shaping::AsReached),
        // 包含でも、最後の行の改行は含めない
        Reaching::Inclusive => {
            let end = text.next(upper).min(text.line_range(last).end.max(upper));
            (Span::Chars(lower..end), Shaping::AsReached)
        }
        // 次の行の頭で終わったら、前の行の終わりまでにする。始まりより前が空白だけなら行単位
        // （行頭からの `d}`、空の行の `dw`）
        Reaching::Exclusive if last > first && upper == text.line_range(last).start => {
            let last = last - 1;
            if lower <= text.indent_end(first) {
                (Span::Lines { first, last }, Shaping::ExclusiveLinewise)
            } else {
                (
                    Span::Chars(lower..text.line_range(last).end),
                    Shaping::AsReached,
                )
            }
        }
        Reaching::Exclusive => (Span::Chars(lower..upper), Shaping::AsReached),
    }
}

impl Vim {
    /// Visual の選択の範囲（`visual` は今の Visual）。範囲の頭は、オペレータを当てたあとのカーソル: 前の端。
    /// 行単位なら、起点の行の頭とカーソルの前の方（`Vjy` は起点の行の頭、`Vky` は上の行のカーソルの列。Vim と
    /// 同じ）、矩形なら左上の角
    pub(super) fn selected(&self, text: &VimText<'_, RopeText>, visual: Visual) -> Operand {
        let (anchor, head) = (visual.anchor, self.cursor);
        let (lower, upper) = (anchor.min(head), anchor.max(head));
        let (span, start) = match visual.kind {
            // 改行の上まで選んだら改行も含める。ただし最後の行の改行は含めない
            VisualKind::Char => {
                let end = text.next(upper).min(text.content_end().max(lower));
                (Span::Chars(lower..end), lower)
            }
            VisualKind::Line => {
                let (first, last) = self.selected_lines(text, visual);
                let start = text.line_range(text.line(anchor)).start.min(head);
                (Span::Lines { first, last }, start)
            }
            VisualKind::Block => {
                let block = self.block(text, anchor, head);
                let start = block.corner(text, self.settings.tab_width);
                (Span::Block(block), start)
            }
        };
        Operand {
            span,
            start,
            landing: Landing::Column(self.kept_column(text)),
            register_one: RegisterOne::Lines,
        }
    }

    /// Visual で選んだ最初と最後の行（両端のある行）
    pub(super) fn selected_lines(
        &self,
        text: &VimText<'_, RopeText>,
        visual: Visual,
    ) -> (usize, usize) {
        let (anchor, head) = (text.line(visual.anchor), text.line(self.cursor));
        (anchor.min(head), anchor.max(head))
    }
}
