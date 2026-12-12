//! テキストとの同期。テキストの置き換えを頼み（[`TableEffect::Replace`]）、当たったという知らせ
//! （[`TableEvent::TextChanged`](super::TableEvent::TextChanged)）を受けてから、あとにすること（[`After`]）をする。
//! 自分が頼んでいない変化や、表の外（検索など）で決まった位置には、カーソルが付いていく。
//! ただし、表で編集する前のテキストに戻ったら（元に戻した）、編集する前にカーソルがあったセルへ戻る（[`Return`]）。

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use super::{Caret, Mode, Pending, Step, TableEffect};
use crate::sheet::CellPos;
use crate::transform::edit::TextEdit;

/// 覚えておく [`Return`] の数（古いものから捨てる）
const RETURNS: usize = 100;

/// 表が頼んだ置き換えの前のテキスト（の指紋）と、そのときのカーソル。元に戻してテキストがこの形に戻ったら、
/// カーソルもここへ戻す（並べ替えなら、並べ替える前に選んでいたセル）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Return {
    text: u64,
    cursor: CellPos,
}

/// テキストの指紋。全文を持たずに、前と同じテキストに戻ったかを見分ける
/// （偶然に重なっても、カーソルを置く場所を間違えるだけ）
fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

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
            .any(|effect| matches!(effect, TableEffect::Replace(_)))
    }

    /// テキストの置き換えを頼み、当たったあとにすることを覚えておく。変わらないとき
    /// （と、この返事でもう頼んでいたとき）は、置き換えずに今すぐする
    pub(super) fn replace(&mut self, replacement: Option<TextEdit>, after: After) {
        match replacement {
            Some(replacement) if !self.replacing() => {
                self.table.after = Some(after);
                self.table.leaving = Some(Return {
                    text: fingerprint(self.view.text),
                    cursor: self.table.cursor,
                });
                self.out.push(TableEffect::Replace(replacement));
            }
            _ => self.settle(after),
        }
    }

    fn settle(&mut self, after: After) {
        match after {
            After::Cursor(pos) => self.table.cursor = self.sheet().clamp(pos),
            After::Near(pos) => {
                let pos = self.sheet().clamp(pos);
                let row = self.shown().nearest(pos.row).unwrap_or(pos.row);
                self.table.cursor = CellPos::new(row, pos.column);
            }
            After::Edit(pos) => {
                self.table.cursor = self.sheet().clamp(pos);
                self.start_editing(None, Caret::SelectAll);
            }
        }
    }

    /// カーソルを動かす。この返事で置き換えを頼んでいたら、当たったあとにもそこへ置く
    pub(super) fn move_to(&mut self, pos: CellPos) {
        self.table.cursor = pos;
        if self.replacing() {
            self.table.after = Some(After::Cursor(pos));
        }
    }

    pub(super) fn text_changed(&mut self, offset: usize) {
        self.forget_sorting();
        if let Some(after) = self.table.after.take() {
            if let Some(leaving) = self.table.leaving.take() {
                let returns = &mut self.table.returns;
                if returns.len() == RETURNS {
                    returns.remove(0);
                }
                returns.push(leaving);
            }
            self.settle(after);
        } else {
            // 自分が頼んでいない変化（元に戻す・置換・ファイルの読み直し）
            if self.editing() {
                self.out.push(TableEffect::CloseCellEditor);
            }
            let pos = self
                .returned_to()
                .unwrap_or_else(|| self.sheet().locate(offset));
            self.jump(pos);
        }
    }

    /// 表で編集する前のテキストに戻った（元に戻した）なら、編集する前にカーソルがあったセル。
    /// 同じテキストから何度か編集していたら、いちばん新しい編集の前
    fn returned_to(&self) -> Option<CellPos> {
        if self.table.returns.is_empty() {
            return None;
        }
        let text = fingerprint(self.view.text);
        self.table
            .returns
            .iter()
            .rev()
            .find(|point| point.text == text)
            .map(|point| point.cursor)
    }

    /// 表の外（検索など）で位置が決まった。書いている途中なら動かない
    pub(super) fn located(&mut self, offset: usize) {
        if !self.editing() {
            self.jump(self.sheet().locate(offset));
        }
    }

    /// 表表示にした。前の表示で待っていた用事は捨てる
    pub(super) fn opened(&mut self, offset: usize) {
        self.table.after = None;
        self.table.leaving = None;
        self.forget_sorting();
        self.jump(self.sheet().locate(offset));
    }

    /// セルへ、打ちかけのキーと選択を捨てて動く
    pub(super) fn jump(&mut self, pos: CellPos) {
        self.table.pending = Pending::default();
        self.table.mode = Mode::Normal;
        self.table.cursor = self.sheet().clamp(pos);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Draft, Table, View};
    use super::*;
    use crate::app::document::Access;
    use crate::sheet::shown::Shown;
    use crate::sheet::{Delimiter, Sheet, edit};

    /// 1 回の返事で置き換えを 2 つ頼もうとしても、画面に頼むのは 1 つ目だけで、2 つ目は置き換えずにあとの用事だけを
    /// 今すぐする。2 つ目の置き換えは、1 つ目を当てる前のテキストで位置を求めたものなので、1 つ目のあとに当てると
    /// 違う所を書き換える。今のキーやマウスの経路は 2 つを頼まない（`any_keys_keep_table_intact`）が、それは呼ぶ側が
    /// 気を付けているからで（`begin_action`）、ここで止めておけば、呼ぶ側が増えても壊れない
    #[test]
    fn a_second_replacement_in_one_reply_is_not_requested() {
        let text = "a,b\nc,d\n";
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let shown = Shown::all(sheet.row_count());
        let view = View {
            sheet: &sheet,
            text,
            shown: &shown,
            page_rows: 4,
            header_row: None,
            access: Access::Editable,
            draft: Draft { text: "", caret: 0 },
        };
        let mut table = Table::default();
        let mut step = Step {
            table: &mut table,
            view: &view,
            out: Vec::new(),
        };
        let first = edit::set_cell(&sheet, text, CellPos::new(0, 0), "first");
        let second = edit::set_cell(&sheet, text, CellPos::new(1, 1), "second");
        assert!(first.is_some() && second.is_some());
        step.replace(first.clone(), After::Cursor(CellPos::new(0, 1)));
        step.replace(second, After::Cursor(CellPos::new(1, 0)));
        let replaces: Vec<_> = step
            .out
            .iter()
            .filter_map(|effect| match effect {
                TableEffect::Replace(replacement) => Some(replacement.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(replaces, first.into_iter().collect::<Vec<_>>());
        // 2 つ目のあとの用事（カーソルを置く）は今すぐした。1 つ目のあとの用事は、当たったという知らせを待つ
        assert_eq!(table.cursor, CellPos::new(1, 0));
        assert_eq!(table.after, Some(After::Cursor(CellPos::new(0, 1))));
    }
}
