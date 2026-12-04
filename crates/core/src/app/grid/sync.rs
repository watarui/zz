//! テキストとの同期。テキストの置き換えを頼み（[`Command::Replace`]）、当たったという知らせ
//! （[`Event::TextChanged`](super::Event::TextChanged)）を受けてから、あとにすること（[`After`]）をする。
//! 自分が頼んでいない変化や、表の外（検索など）で決まった位置には、カーソルが付いていく。

use super::{Caret, Command, Mode, Pending, Step};
use crate::sheet::CellPos;
use crate::transform::edit::Replacement;

/// 頼んだ置き換えが当たったあとにすること
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum After {
    /// カーソルを置く
    Cursor(CellPos),
    /// カーソルを置く。絞り込みで隠れている行なら、近くの見える行に置く（行を消したあと）
    Near(CellPos),
    /// カーソルを置いて、そのセルを書き始める
    Edit(CellPos),
}

impl Step<'_, '_> {
    /// この返事で置き換えを頼んだか（頼んだら、もう 1 つは頼めない）
    pub(super) fn replacing(&self) -> bool {
        self.out
            .iter()
            .any(|command| matches!(command, Command::Replace(_)))
    }

    /// テキストの置き換えを頼み、当たったあとにすることを覚えておく。変わらないとき
    /// （と、この返事でもう頼んでいたとき）は、置き換えずに今すぐする
    pub(super) fn replace(&mut self, replacement: Option<Replacement>, after: After) {
        match replacement {
            Some(replacement) if !self.replacing() => {
                self.grid.after = Some(after);
                self.out.push(Command::Replace(replacement));
            }
            _ => self.settle(after),
        }
    }

    fn settle(&mut self, after: After) {
        match after {
            After::Cursor(pos) => self.grid.cursor = self.sheet().clamp(pos),
            After::Near(pos) => {
                let pos = self.sheet().clamp(pos);
                let row = self.shown().nearest(pos.row).unwrap_or(pos.row);
                self.grid.cursor = CellPos::new(row, pos.column);
            }
            After::Edit(pos) => {
                self.grid.cursor = self.sheet().clamp(pos);
                self.start_editing(None, Caret::SelectAll);
            }
        }
    }

    /// カーソルを動かす。この返事で置き換えを頼んでいたら、当たったあとにもそこへ置く
    pub(super) fn move_to(&mut self, pos: CellPos) {
        self.grid.cursor = pos;
        if self.replacing() {
            self.grid.after = Some(After::Cursor(pos));
        }
    }

    pub(super) fn text_changed(&mut self, offset: usize) {
        if let Some(after) = self.grid.after.take() {
            self.settle(after);
        } else {
            // 自分が頼んでいない変化（元に戻す・置換・AI の書き換え）
            if self.editing() {
                self.out.push(Command::CloseEditor);
            }
            self.jump(offset);
        }
    }

    /// 表の外（検索など）で位置が決まった。書いている途中なら動かない
    pub(super) fn located(&mut self, offset: usize) {
        if !self.editing() {
            self.jump(offset);
        }
    }

    /// 表表示にした。前の表示で待っていた用事は捨てる
    pub(super) fn opened(&mut self, offset: usize) {
        self.grid.after = None;
        self.jump(offset);
    }

    /// テキストのオフセットのセルへ、打ちかけのキーと選択を捨てて動く
    fn jump(&mut self, offset: usize) {
        self.grid.pending = Pending::default();
        self.grid.mode = Mode::Normal;
        self.grid.cursor = self.sheet().locate(offset);
    }
}
