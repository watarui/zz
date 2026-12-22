//! 外から届く行（`:r` で読んだファイル・外部コマンドの出力と、`:{範囲}!` の出力）を、テキストに当てる。
//!
//! ファイルを読むのと外部コマンドを動かすのは呼ぶ側（Shell）。呼ぶ側は、Vim の頼みごと（`AppRequest::InsertLines`・
//! `AppRequest::Filter`）を受けたら、[`Editor::incoming_insertion`]・[`Editor::incoming_filter`] で頼みを作って持って
//! おき、届いた中身と一緒に [`Editor::receive_lines`] に渡す。待っている間に打てるので、届いたときに、まだ同じ所に
//! 当てられるかを確かめる。

use std::ops::Range;

use super::{Editing, Editor, edit_one};
use crate::next::text::VimText;
use crate::text::{Edit, RopeText, Selection, Selections, TextSource as _};
use crate::transform::command_output::{
    fit_filter_output, inserted_lines, moved_through, still_insertable,
};

/// 外から届く行を当てる頼み（[`Editor::receive_lines`]）。頼んだときのテキストを覚えておく
pub struct IncomingLines(Incoming);

/// 何を当てるか
enum Incoming {
    /// `:r`: 届いた中身を `at`（行の境目）に行として差し込む。`before` は頼んだときのテキスト
    Insert {
        before: RopeText,
        at: usize,
        /// 改行で終わらない最後の行の後ろなので、前に改行を足すか
        newline_before: bool,
    },
    /// `:{範囲}!`: `range` の行（頼んだときの中身は `input`）を、届いた出力で置き換える
    Filter { range: Range<usize>, input: String },
}

impl IncomingLines {
    /// 外部コマンドの標準入力に渡すもの（`:{範囲}!` は範囲の行。`:r` は空）
    #[must_use]
    pub fn input(&self) -> &str {
        match &self.0 {
            Incoming::Insert { .. } => "",
            Incoming::Filter { input, .. } => input,
        }
    }
}

/// 届いた行を当てた結果（[`Editor::receive_lines`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received {
    /// 当てた（入力と同じ出力のフィルタは、テキストを変えずに、やり直せる段だけを捨てた）
    Applied,
    /// 待っている間にテキストが変わった（IME で変換している途中も）ので、当てなかった。呼ぶ側が知らせる
    Stale,
    /// テキストを変える操作を止めている（[`Editing::Blocked`]）ので、当てなかった。呼ぶ側が知らせる
    Blocked,
}

impl Editor {
    /// `:r` を受けた: 届いた中身を、行 `line` の前（0 〜 行数。`AppRequest::InsertLines` の `at`）に差し込む頼みを作る
    #[must_use]
    pub fn incoming_insertion(&self, line: usize) -> IncomingLines {
        let text = VimText::new(self.text());
        let (at, newline_before) = if line == 0 {
            (0, false)
        } else {
            let above = (line - 1).min(text.last_line());
            let at = text.line_range_with_newline(above).end;
            (at, at == text.line_range(above).end)
        };
        IncomingLines(Incoming::Insert {
            before: self.buffer.snapshot(),
            at,
            newline_before,
        })
    }

    /// `:{範囲}!` を受けた: 行 `lines`（`AppRequest::Filter` の `lines`。空でない）を、届いた出力で置き換える頼みを作る
    #[must_use]
    pub fn incoming_filter(&self, lines: Range<usize>) -> IncomingLines {
        let last = lines.end.saturating_sub(1).max(lines.start);
        let range = VimText::new(self.text()).lines_range(lines.start, last);
        let input = self.text().slice(range.clone());
        IncomingLines(Incoming::Filter { range, input })
    }

    /// 外から届いた中身 `content` を、頼み `incoming` のとおりに当てる（元に戻す 1 段）。
    ///
    /// - 変換している途中と、待っている間に差し込む所より前か置き換える行が変わったときは、当てない
    /// - 入力と同じ出力のフィルタは、テキストを変えずに、やり直せる段を捨てる（Neovim は何も変えなくても段を作る）
    /// - カーソルは、差し込んだ最初の行・置き換えた範囲の頭。打つモードの途中なら、どのカーソルも打っている所のまま
    pub fn receive_lines(&mut self, incoming: IncomingLines, content: &str) -> Received {
        if self.buffer.composition().is_some() {
            return Received::Stale;
        }
        let (range, inserted, cursor) = match incoming.0 {
            Incoming::Insert {
                before,
                at,
                newline_before,
            } => {
                if !still_insertable(&before, self.text(), at, newline_before) {
                    return Received::Stale;
                }
                let insertion = inserted_lines(content, at, newline_before);
                (at..at, insertion.text, insertion.cursor)
            }
            Incoming::Filter { range, input } => {
                if range.end > self.text().len() || self.text().slice(range.clone()) != input {
                    return Received::Stale;
                }
                let output = fit_filter_output(content.to_string(), input.ends_with('\n'));
                let start = range.start;
                (range, output, start)
            }
        };
        if self.editing == Editing::Blocked {
            return Received::Blocked;
        }
        let typing = self.mode().types_text();
        let after = if typing {
            let moved = |at| moved_through(at, &range, inserted.len());
            self.buffer
                .selections()
                .map(|selection| Selection::cursor(moved(selection.head())))
        } else {
            Selections::cursor(cursor)
        };
        if self.text().slice(range.clone()) == inserted {
            self.buffer.history_mut().drop_redo();
            if !typing && self.command_line().is_none() {
                self.place_cursor(cursor);
            }
        } else {
            self.edit_alone(|buffer| edit_one(buffer, Edit::new(range, inserted), &after));
        }
        Received::Applied
    }
}
