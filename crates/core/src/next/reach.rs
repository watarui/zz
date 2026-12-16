//! モーションの行き先を、Vim の状態（保つ列・印・最後の `f`）から決める。動きとオペレータの両方が使う。
//!
//! 行き先の計算は [`Moving::resolve`] にある。ここでは、覚えていることを読むモーション（印・`;` `,`）の行き先と、
//! 飛ぶ移動の前の位置を `''` とジャンプリストに覚えることを決める。

use super::command::{CharFind, Count, MarkName, Motion, SelectionEnd, VisualKind, Way};
use super::mark::Mark;
use super::motion::{Moved, Mover, Moving, Repeat, Screen};
use super::notice::Notice;
use super::state::Vim;
use super::step::Remember;
use super::text::{CursorEnd, VimText};
use crate::pattern::Direction;
use crate::text::RopeText;

/// モーションを打つと覚えること（`;` `,` のための最後の `f` `t`。動けなくても覚える。Neovim と同じ）
pub(super) const fn remembered(motion: Motion) -> Option<Remember> {
    match motion {
        Motion::FindChar { find, target } => Some(Remember::Find(find, target)),
        _ => None,
    }
}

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

    /// カーソルからのモーションの行き先。印・`;` `,` は覚えていることから決める。印を付けていなければ、その知らせ
    /// （E20）
    pub(super) fn resolve(
        &self,
        moving: &Moving<'_, '_, RopeText>,
        motion: Motion,
        count: Option<Count>,
    ) -> Result<Moved, Notice> {
        let from = self.cursor;
        match motion {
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
