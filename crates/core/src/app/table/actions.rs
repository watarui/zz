//! 行と列を足す・消す・並べ替える（メニューやコマンドパレットの [`TableCommand`] と、Vim の `o` `O`）。
//!
//! 並べ替えは、計算を頼んで（[`TableEffect::Sort`]）、返った結果を確かめてから置き換えを頼む
//! （[`TableEvent::Sorted`](super::TableEvent::Sorted)）。結果を待つ間にテキストが変わったら、結果は捨てる。

use std::ops::Range;

use super::sync::After;
use super::{Mode, Pending, Selection, Shape, Step, TableCommand, TableEffect, insert_at};
use crate::next::command::PutSide;
use crate::sheet::edit::SortKeys;
use crate::sheet::sort_query::Sorted;
use crate::sheet::{CellPos, Rect, Sheet, edit, sort_query};
use crate::transform::edit::TextEdit;

/// 行を並べ替える計算（鍵の読み取りと並べ替え）。どのスレッドで動かしてもよい
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortJob {
    /// 頼んだときの世代（結果に添えて返す）
    pub generation: u64,
    rows: Range<usize>,
    keys: SortKeys,
}

impl SortJob {
    /// 頼んだときのテキストと索引で並べ替えた置き換え（並びが変わらなければ `None`）
    #[must_use]
    pub fn run(&self, sheet: &Sheet, text: &str) -> Option<TextEdit> {
        edit::sort_rows(sheet, text, self.rows.clone(), &self.keys)
    }
}

/// 結果を待っている並べ替え
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sorting {
    generation: u64,
    /// 当てたら知らせる鍵の並び（並べ替えバーから頼んだときだけ）
    announce: Option<Sorted>,
}

/// メニューの操作を当てる先（選択をやめる前に読んでおく）
struct Target {
    /// 選んでいる範囲（なければカーソルのセル）
    rect: Rect,
    cursor: CellPos,
    /// 並べ替える行: 行を選んでいればその行、そうでなければ見出しを除くすべての行
    rows: Range<usize>,
}

impl Step<'_, '_> {
    /// メニューの操作を、選んでいる範囲（なければカーソルのセル）に当てる
    pub(super) fn act(&mut self, action: TableCommand) {
        let Some(target) = self.begin_action() else {
            return;
        };
        let Target { rect, cursor, rows } = target;
        let (sheet, text) = (self.view.sheet, self.view.text);
        let row = |at: usize| {
            let lines = [edit::blank_row(sheet)];
            (
                edit::insert_rows(sheet, text, at, &lines),
                CellPos::new(at, cursor.column),
            )
        };
        let column = |at: usize| {
            (
                edit::insert_column(sheet, text, at),
                CellPos::new(cursor.row, at),
            )
        };
        let (replacement, pos) = match action {
            TableCommand::InsertRowAbove => row(rect.top()),
            TableCommand::InsertRowBelow => row(rect.bottom() + 1),
            TableCommand::DeleteRows => {
                let rows = self.displayed_within(rect.rows());
                let after = After::Near(CellPos::new(rect.top(), cursor.column));
                self.replace(edit::delete_rows(sheet, text, &rows), after);
                return;
            }
            TableCommand::InsertColumnLeft => column(rect.left()),
            TableCommand::InsertColumnRight => column(rect.right() + 1),
            TableCommand::DeleteColumns => (
                edit::delete_columns(sheet, text, &rect.columns()),
                CellPos::new(cursor.row, rect.left()),
            ),
            TableCommand::Sort(sort) => {
                self.request_sort(rows, SortKeys::one(cursor.column, sort), None);
                return;
            }
        };
        self.replace(replacement, After::Cursor(pos));
    }

    /// 並べ替えバーから: 鍵の並びで 1 回で並べ替え（元に戻すも 1 回）、当てたら鍵の並びを知らせる。
    /// 並べる行は [`TableCommand::Sort`] と同じ
    pub(super) fn sort_by(&mut self, keys: &SortKeys) {
        let Some(target) = self.begin_action() else {
            return;
        };
        let announce = sort_query::describe(keys);
        self.request_sort(target.rows, keys.clone(), Some(announce));
    }

    /// 並べ替えの計算を頼む（前に頼んだものの結果は捨てる）
    fn request_sort(&mut self, rows: Range<usize>, keys: SortKeys, announce: Option<Sorted>) {
        self.table.sorts += 1;
        let generation = self.table.sorts;
        self.table.sorting = Some(Sorting {
            generation,
            announce,
        });
        self.out.push(TableEffect::Sort(SortJob {
            generation,
            rows,
            keys,
        }));
    }

    /// 並べ替えの計算が済んだ。待っている世代の結果なら、今のカーソルを保って置き換えを頼む。
    /// 待つ間にセルを書き始めていたら、確定してから当てる（確定でテキストが変わるなら、結果は捨てる）
    pub(super) fn sorted(&mut self, generation: u64, replacement: Option<TextEdit>) {
        let Some(sorting) = self
            .table
            .sorting
            .take_if(|sorting| sorting.generation == generation)
        else {
            return;
        };
        let Some(target) = self.begin_action() else {
            return;
        };
        if let Some(sorted) = sorting.announce {
            self.out.push(TableEffect::NotifySorted(sorted));
        }
        self.replace(replacement, After::Cursor(target.cursor));
    }

    /// テキストが変わった・表を開き直した: 待っている並べ替えの結果は、前のテキストで計算したものなので捨てる
    pub(super) fn forget_sorting(&mut self) {
        self.table.sorting = None;
    }

    /// メニューの操作を始める: 書きかけのセルを確定し、選択をやめる。当てる先を返す
    /// （書き換えられない・入力欄の中身を書き込むところなら `None`）
    fn begin_action(&mut self) -> Option<Target> {
        self.finish_editing();
        // 入力欄の中身を書き込むところなら、そちらを先に済ませる（置き換えは 1 回に 1 つ）
        if self.replacing() || !self.editable() {
            return None;
        }
        let rows = match self.table.selection(self.sheet()) {
            Some(Selection {
                rect,
                shape: Shape::Rows,
            }) => rect.rows(),
            _ => self.view.header_row.map_or(0, |row| row + 1)..self.sheet().row_count(),
        };
        let target = Target {
            rect: self.target().rect,
            cursor: self.table.cursor,
            rows,
        };
        self.table.mode = Mode::Normal;
        self.table.pending = Pending::default();
        Some(target)
    }

    /// `o` `O`: 空の行を入れて、その先頭のセルを書き始める
    pub(super) fn open_row(&mut self, side: PutSide, count: Option<usize>) {
        if !self.editable() {
            return;
        }
        let at = insert_at(side, self.table.cursor.row);
        let lines = vec![edit::blank_row(self.sheet()); count.unwrap_or(1)];
        let replacement = edit::insert_rows(self.sheet(), self.view.text, at, &lines);
        self.replace(replacement, After::Edit(CellPos::new(at, 0)));
    }
}
