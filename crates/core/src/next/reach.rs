//! モーションの行き先を、Vim の状態（保つ列・印・最後の `f`）から決める。動きとオペレータの両方が使う。
//!
//! 行き先の計算は [`Moving::resolve`] にある。ここでは、覚えていることを読むモーション（印・`;` `,`・検索）の
//! 行き先と、飛ぶ移動の前の位置を `''` とジャンプリストに覚えることを決める。

use super::command::{CharFind, Count, MarkName, Motion, SelectionEnd, VisualKind, Way};
use super::mark::Mark;
use super::motion::{Moved, Mover, Moving, Reach, Repeat, Screen, Wanted};
use super::notice::Notice;
use super::state::Vim;
use super::step::Remember;
use super::text::{CursorEnd, DisplayColumn, VimText};
use crate::pattern::Direction;
use crate::text::RopeText;

impl Vim {
    /// モーションを読む様子（`mover` は動かすもの）
    pub(super) fn moving<'a, 'b>(
        &self,
        text: &'a VimText<'b, RopeText>,
        screen: Screen<'a>,
        mover: Mover,
    ) -> Moving<'a, 'b, RopeText> {
        Moving {
            text,
            screen,
            tab_width: self.settings.tab_width,
            column: self.kept_column(text),
            mover,
        }
    }

    /// カーソルからのモーションの行き先。印・`;` `,`・`n` `N` は覚えていることから決める。モーションを打つと
    /// 覚えること（`;` `,` のための最後の `f` `t`、`*` `#` の検索、検索の強調。どれも動けなくても覚える。Neovim と
    /// 同じ）は `remember` に足す。印を付けていない（E20）・見つからない（E486）などは、その知らせ
    pub(super) fn resolve(
        &self,
        moving: &Moving<'_, '_, RopeText>,
        motion: Motion,
        count: Option<Count>,
        remember: &mut Vec<Remember>,
    ) -> Result<Moved, Notice> {
        let from = self.cursor;
        let end = moving.mover.end();
        match motion {
            Motion::FindChar { find, target } => {
                remember.push(Remember::Find(find, target));
                Ok(moving.resolve(motion, from, count))
            }
            Motion::SearchAgain(way) => self
                .search_again(way, count, moving.text, end, remember)
                .map(Moved::To),
            Motion::SearchWord { direction, word } => self
                .search_word(direction, word, count, moving.text, end, remember)
                .map(Moved::To),
            Motion::Mark { name, jump } => match self.mark_position(name, moving.text) {
                Some(at) => Ok(moving.mark(at, jump)),
                None => Err(Notice::MarkNotSet),
            },
            Motion::RepeatFind(way) => {
                let Some((find, target)) = self.memory.last_find else {
                    return Ok(Moved::Failed);
                };
                let find = match way {
                    Way::Same => find,
                    Way::Reversed => CharFind {
                        direction: reversed(find.direction),
                        ..find
                    },
                };
                Ok(moving.find(
                    find,
                    target,
                    from,
                    count.map_or(1, Count::get),
                    Repeat::Again,
                ))
            }
            // `Ctrl-O` のあとの `g$` は、行末なら最後の文字の後ろの列を保つ（入り直すときに行末へ動く。`>g$` の
            // あとの列も。Neovim は、`Ctrl-O` のあとは行末にもカーソルを置ける）
            Motion::ScreenRowEnd if self.paused() && end == CursorEnd::LastChar => {
                Ok(match moving.resolve(motion, from, count) {
                    Moved::To(
                        reach @ Reach {
                            to,
                            column: Wanted::Set(DisplayColumn::At(_)),
                            ..
                        },
                    ) => {
                        let next = moving.text.next(to);
                        let line_end = moving.text.line_range(moving.text.line(to)).end;
                        let column = if next == line_end { next } else { to };
                        let column = moving.text.display_column(column, moving.tab_width);
                        Moved::To(Reach {
                            column: Wanted::Set(DisplayColumn::At(column)),
                            ..reach
                        })
                    }
                    moved => moved,
                })
            }
            _ => Ok(moving.resolve(motion, from, count)),
        }
    }

    /// 飛ぶ移動の前の位置 `from` を `''` とジャンプリストに覚える。カーソルを置ける所へ寄せた行き先 `to` が
    /// 動く前と同じなら、ジャンプリストにだけ覚える（Neovim の `setpcmark` と `checkpcmark`）
    pub(super) fn jumped(
        &self,
        text: &VimText<'_, RopeText>,
        from: usize,
        to: usize,
    ) -> Vec<Remember> {
        let before = Mark::at(text, from);
        let to = match self.cursor_end() {
            CursorEnd::LastChar => text.clamp_normal(to),
            CursorEnd::Newline => to,
        };
        if before == Mark::at(text, to) {
            return vec![Remember::Jump(before)];
        }
        vec![Remember::Context(before), Remember::Jump(before)]
    }

    /// 印の今の位置（丸めたもの）。付けていなければ `None`
    pub(super) fn mark_position(
        &self,
        name: MarkName,
        text: &VimText<'_, RopeText>,
    ) -> Option<usize> {
        let mark = match name {
            MarkName::Letter(letter) => self.memory.marks.letter(letter)?,
            MarkName::Context => self.memory.marks.context()?,
            MarkName::LastInsert => self.memory.last_insert?,
            MarkName::LastSelection(end) => {
                let last = self.memory.last_visual?;
                let (start, finish) = if (last.anchor.line, last.anchor.column)
                    <= (last.head.line, last.head.column)
                {
                    (last.anchor, last.head)
                } else {
                    (last.head, last.anchor)
                };
                // 行単位の選択なら、`'<` は最初の行の頭、`'>` は最後の行の終わり（Neovim と同じ）
                let lines = last.kind == VisualKind::Line;
                match end {
                    SelectionEnd::Start if lines => Mark { column: 0, ..start },
                    SelectionEnd::End if lines => Mark {
                        column: usize::MAX,
                        ..finish
                    },
                    SelectionEnd::Start => start,
                    SelectionEnd::End => finish,
                }
            }
        };
        Some(mark.offset(text))
    }
}

pub(super) const fn reversed(direction: Direction) -> Direction {
    match direction {
        Direction::Forward => Direction::Backward,
        Direction::Backward => Direction::Forward,
    }
}
