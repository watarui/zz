//! 外から届く行（`:r` で読んだファイル・外部コマンドの出力と、`:{範囲}!` の出力）を、テキストに当てる。
//!
//! ファイルを読むのと外部コマンドを動かすのは呼ぶ側（Shell）。呼ぶ側は、Vim の頼みごと（`AppRequest::InsertLines`・
//! `AppRequest::Filter`）に入っている頼み（[`IncomingLines`]）を持っておき、届いた中身と一緒に
//! [`Editor::receive_lines`] に渡す。待っている間に打てるので、届いたときに、まだ同じ所に当てられるかを確かめる。

use super::{Editing, Editor, edit_one};
use crate::next::incoming::{Incoming, IncomingLines};
use crate::text::{Edit, Selection, Selections, TextSource as _};
use crate::transform::command_output::{
    fit_filter_output, inserted_lines, moved_through, still_insertable,
};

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
                if !still_insertable(&before.0, self.text(), at, newline_before) {
                    return Received::Stale;
                }
                let insertion = inserted_lines(content, at, newline_before);
                (at..at, insertion.text, insertion.cursor)
            }
            Incoming::Filter { range, input } => {
                if range.end > self.text().len()
                    || self.text().slice(range.clone()) != input.as_str()
                {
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
