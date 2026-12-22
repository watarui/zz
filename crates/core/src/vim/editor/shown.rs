//! 選択とカーソルの見せ方: 描く選択の一覧とその塗り方・カーソルの形と位置。
//!
//! 本文の型には、Visual の選択を、選んだ文字の範囲（動く側の端の文字の後ろまで）で入れる。画面は、カーソルを主の選択の
//! `head` に描くので、描く選択は、Vim の位置（起点とカーソルの文字）から作り直す。

use std::ops::Range;

use super::{Editor, Keys};
use crate::layout::view::{CursorShape, SelectionShape};
use crate::mode::ModeKind;
use crate::text::{RopeText, Selection, Selections};
use crate::vim::command::VisualKind;
use crate::vim::state::{CommandLine, Mode, Vim, Visual};
use crate::vim::text::{DisplayColumn, VimText};

impl Editor {
    /// 描く選択の一覧（主の選択の `head` がカーソル）。[`Self::selection_shape`] の塗り方で描く
    #[must_use]
    pub fn drawn_selections(&self) -> Selections {
        match &self.keys {
            Keys::Vim(vim) => match drawn_visual(vim) {
                Some(visual) if visual.kind == VisualKind::Block => {
                    drawn_block(vim, visual, self.text())
                }
                Some(visual) => Selections::single(Selection::new(visual.anchor, vim.cursor)),
                None => self.buffer.selections().clone(),
            },
            Keys::Plain(_) => self.buffer.selections().clone(),
        }
    }

    /// 描く選択の塗り方: 文字単位の Visual は動く側の端の文字まで、行単位は両端の行の全部、矩形は行ごと。Visual から
    /// 開いたコマンドラインの間も、その選択を同じく塗る。ほかは範囲だけ
    #[must_use]
    pub fn selection_shape(&self) -> SelectionShape {
        match self.vim().and_then(drawn_visual).map(|visual| visual.kind) {
            Some(VisualKind::Char) => SelectionShape::Inclusive,
            Some(VisualKind::Line) => SelectionShape::Lines,
            Some(VisualKind::Block) => SelectionShape::Block,
            None => SelectionShape::Exclusive,
        }
    }

    /// カーソルの形: Insert モードと Vim を切っているときは縦線、置換モードは下線、ほかはブロック
    #[must_use]
    pub const fn cursor_shape(&self) -> CursorShape {
        match (&self.keys, self.mode()) {
            (Keys::Plain(_), _) | (_, ModeKind::Insert) => CursorShape::Bar,
            (_, ModeKind::Replace) => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }

    /// 描くカーソル: Vim のカーソル（打っている途中の検索なら、見つけた範囲の頭）。文字をそのまま打てる間は、主の選択の
    /// 動く側の端（IME の変換中なら、変換中の文字の後ろ）。ステータスバーの行と列、上下に余白を空けて見せる所もここを読む
    #[must_use]
    pub fn shown_cursor(&self) -> usize {
        match &self.keys {
            Keys::Vim(vim) if !self.typing_directly() => {
                found(vim).map_or(vim.cursor, |found| found.start)
            }
            Keys::Vim(_) | Keys::Plain(_) => self.buffer.selections().primary().head(),
        }
    }

    /// 確定したテキストと、そのカーソル（セッションに残すもの）。IME の変換中なら、変換を始める前のもの
    #[must_use]
    pub fn committed(&self) -> (&RopeText, usize) {
        match self.composition() {
            Some(composition) => (
                composition.before(),
                composition.selections_before().primary().head(),
            ),
            None => (self.text(), self.shown_cursor()),
        }
    }

    /// 主の選択の範囲（空ならカーソルの位置）。Visual なら、動く側の端の文字の後ろまで（行単位なら行の全部、矩形なら
    /// 動く側の端の行の分）
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        self.buffer.selections().primary().range()
    }

    /// 選択の一覧の範囲（上の行から）。矩形なら、矩形に届く行だけ（どの行も届かなければカーソルの所）
    #[must_use]
    pub fn block_selections(&self) -> Vec<Range<usize>> {
        let selections = self.buffer.selections();
        let ranges = selections.as_slice().iter().map(|one| one.range());
        if self.mode() != ModeKind::VisualBlock {
            return ranges.collect();
        }
        let reached: Vec<Range<usize>> = ranges.filter(|range| !range.is_empty()).collect();
        if reached.is_empty() {
            vec![selections.primary().range()]
        } else {
            reached
        }
    }
}

/// 打っている途中の検索で見つけた範囲
const fn found(vim: &Vim) -> Option<&Range<usize>> {
    match &vim.mode {
        Mode::CommandLine(CommandLine::Search { found, .. }) => found.as_ref(),
        _ => None,
    }
}

/// 塗る Visual の選択: Visual モードか、Visual から開いたコマンドライン（検索で見つけた範囲があれば、そちらを見せる）
const fn drawn_visual(vim: &Vim) -> Option<Visual> {
    match &vim.mode {
        Mode::Visual(visual) => Some(*visual),
        Mode::CommandLine(
            CommandLine::Search {
                visual,
                found: None,
                ..
            }
            | CommandLine::Ex { visual, .. },
        ) => *visual,
        Mode::CommandLine(CommandLine::Search { .. }) | Mode::Normal | Mode::Typing(_) => None,
    }
}

/// 描く矩形: 矩形に届く行ごとの選択（両端は矩形の左右の端の文字で、カーソルの側が `head`）。カーソルの行は、矩形に
/// 届かなくても（空の行・短い行）カーソルの所に置き、主の選択にする
fn drawn_block(vim: &Vim, visual: Visual, text: &RopeText) -> Selections {
    let text = VimText::new(text);
    let tab_width = vim.settings.tab_width;
    let block = vim.block(&text, visual.anchor, vim.cursor);
    let column = |at: usize| text.display_column(at, tab_width);
    // カーソルが矩形の左端の側にある（右端が行末まで（`$`）なら、右端の側）
    let on_left =
        vim.column != Some(DisplayColumn::End) && column(vim.cursor) < column(visual.anchor);
    let cursor_line = text.line(vim.cursor);
    let mut primary = 0;
    let mut all = Vec::new();
    for (line, range) in (block.first()..).zip(block.ranges(&text, tab_width)) {
        let last = text.previous(range.end).max(range.start);
        if line == cursor_line {
            primary = all.len();
            all.push(match (range.is_empty(), on_left) {
                (true, _) => Selection::cursor(vim.cursor),
                (false, true) => Selection::new(last, vim.cursor),
                (false, false) => Selection::new(range.start, vim.cursor),
            });
        } else if !range.is_empty() {
            all.push(if on_left {
                Selection::new(last, range.start)
            } else {
                Selection::new(range.start, last)
            });
        }
    }
    Selections::new(all, primary).unwrap_or_else(|| Selections::cursor(vim.cursor))
}
